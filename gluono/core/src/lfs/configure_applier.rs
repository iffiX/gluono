//! Applies the plan of configuring a repository's LFS: writes the files,
//! commits them alone, `.git/info/attributes` aside, converts the files
//! already committed in a second commit, and pushes. Each commit is
//! `git commit` with the person's signing and hooks, and with Gluono's
//! identity when the person configured none.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use crate::constants::{
    LFS_ADDRESS_SETTINGS_PATTERN, LFS_ATTRIBUTES_FILE_NAME, LFS_COMMIT_EMAIL, LFS_COMMIT_NAME,
    LFS_CONFIG_FILE_NAME, LFS_CONVERT_INDEX_FILE_NAME, LFS_INDEX_LOCK_NAME,
    LFS_INFO_ATTRIBUTES_LABEL, LFS_INFO_ATTRIBUTES_NAME, LFS_LOCAL_OBJECTS_DIR,
    LFS_RUN_LOCK_FILE_NAME, LFS_RUN_LOCK_STEP, LFS_RUN_LOCK_WAIT, LFS_RUN_RECORD_FILE_NAME,
};
use crate::errors::{GitCommandError, LfsConfigureError, Refusal, RepositoryLfsError};
use crate::lfs::configure_leftover::{
    LfsFoundFile, LfsRunFile, LfsRunRecord, LfsTemporaryFile, is_convert_index, is_temporary_of,
    temporary_name,
};
use crate::lfs::{
    LfsAddressSetting, LfsAttributeFiles, LfsAttributesBytes, LfsCommittedFiles,
    LfsConfigureLeftover, LfsConfigurePlan, LfsPlannedFile, read_listed_pointers,
};
use crate::sites::{is_remote_of, push_scope_refusal};
use crate::system::{GitIdentity, GitIndexEntry, GitLfsProgress, GitOperator};

/// Returns the failure of a push: the refusal `workflow_scope_missing` when
/// the site refused a workflow file for the token's scopes, else git's
/// failure.
fn push_failure(error: GitCommandError) -> RepositoryLfsError {
    match &error {
        GitCommandError::Failed { output, .. } => match push_scope_refusal(output) {
            Some(refusal) => refusal.into(),
            None => error.into(),
        },
        GitCommandError::Run(_) => error.into(),
    }
}

/// Returns a folder as its canonical path when it is the top folder of a
/// git working tree.
///
/// # Errors
///
/// * [`RepositoryLfsError::Refused`] with the code `folder_missing`, or
///   `folder_not_repository` for a folder that is not the top of a working
///   tree.
/// * [`RepositoryLfsError::Git`] when git failed to run.
pub fn top_folder(git: &GitOperator, folder: &Path) -> Result<PathBuf, RepositoryLfsError> {
    let canonical = fs::canonicalize(folder)
        .ok()
        .filter(|canonical| canonical.is_dir())
        .ok_or_else(|| Refusal::folder_missing(folder))?;
    let top_level = git
        .top_level(&canonical)
        .map_err(GitCommandError::from)?
        .and_then(|top_level| fs::canonicalize(top_level).ok());
    if top_level.as_ref() != Some(&canonical) {
        return Err(Refusal::folder_not_repository(folder).into());
    }
    Ok(canonical)
}

/// Returns whether a configure's commits in a folder carry Gluono's identity:
/// git has no author or no committer the person configured for the folder's
/// repository.
///
/// # Errors
///
/// Returns a [`GitCommandError`] when git could not be run.
pub fn is_gluono_identity(git: &GitOperator, folder: &Path) -> Result<bool, GitCommandError> {
    Ok(!git.is_identity_configured(folder)?)
}

/// Returns a file's bytes, or `None` when there is no such file.
fn read_bytes(path: &Path) -> Result<Option<Vec<u8>>, RepositoryLfsError> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(RepositoryLfsError::File {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Returns the index entries of a path, every stage of it.
fn entries_of(entries: &[GitIndexEntry], path: &str) -> Vec<GitIndexEntry> {
    entries
        .iter()
        .filter(|entry| entry.path == path)
        .cloned()
        .collect()
}

/// Replaces a file with bytes. They go into a file beside it, flushed to the
/// disk, which is then renamed over it.
fn replace_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace_bytes_noting(path, bytes, &mut |_| Ok(()))
}

/// Replaces a file with bytes as [`replace_bytes`] does, and passes the
/// moment the file system keeps for the new file to a callback before the
/// rename. An error of the callback stops the replacement.
fn replace_bytes_noting(
    path: &Path,
    bytes: &[u8],
    note: &mut dyn FnMut(SystemTime) -> io::Result<()>,
) -> io::Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temporary = path.with_file_name(temporary_name(&name, std::process::id()));
    let written = File::create(&temporary).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()
    });
    let replaced = written
        .and_then(|()| fs::metadata(&temporary)?.modified())
        .and_then(&mut *note)
        .and_then(|()| fs::rename(&temporary, path));
    if replaced.is_err() {
        // The new file is removed. The first error is the one returned.
        let _ = fs::remove_file(&temporary);
    }
    replaced
}

/// Removes a file. A missing file is no failure.
fn remove_if_present(path: &Path) -> Result<(), RepositoryLfsError> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(RepositoryLfsError::File {
            path: path.to_path_buf(),
            source: error,
        }),
        _ => Ok(()),
    }
}

/// Returns the names of the files of a folder, or none when it cannot be
/// read.
fn file_names(folder: &Path) -> Vec<String> {
    fs::read_dir(folder)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default()
}

/// Writes a configure run's record, whole or not at all.
fn write_record(path: &Path, record: &LfsRunRecord) -> Result<(), RepositoryLfsError> {
    serde_json::to_vec(record)
        .map_err(io::Error::other)
        .and_then(|bytes| replace_bytes(path, &bytes))
        .map_err(|source| RepositoryLfsError::File {
            path: path.to_path_buf(),
            source,
        })
}

/// The applier of a repository's LFS plan, in the top folder of its working
/// tree.
#[derive(Debug)]
pub struct LfsConfigureApplier<'a> {
    git: &'a GitOperator,
    folder: PathBuf,
    /// A test's stop of the run at a point, as the system's stop.
    #[cfg(test)]
    stop: Option<fn(LfsRunPoint)>,
}

impl<'a> LfsConfigureApplier<'a> {
    /// Returns the applier of a repository whose working tree's top folder
    /// is `folder`.
    ///
    /// # Errors
    ///
    /// * [`RepositoryLfsError::Refused`] with the code `folder_missing`, or
    ///   `folder_not_repository` for a folder that is not the top of a
    ///   working tree.
    /// * [`RepositoryLfsError::Git`] when git failed to run.
    pub fn new(git: &'a GitOperator, folder: &Path) -> Result<Self, RepositoryLfsError> {
        Ok(Self {
            git,
            folder: top_folder(git, folder)?,
            #[cfg(test)]
            stop: None,
        })
    }

    /// Returns the top folder of the working tree.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Returns `.lfsconfig` and `.gitattributes` of the commit at HEAD, and
    /// every other attributes file git applies: each `.gitattributes` with
    /// its bytes at HEAD and `.git/info/attributes` with its bytes, and
    /// their tracked patterns in the working tree. It also returns what a
    /// stopped run left, and `.git/info/attributes` as it was before that
    /// run.
    ///
    /// # Errors
    ///
    /// * [`RepositoryLfsError::Git`] when git failed.
    /// * [`RepositoryLfsError::File`] when an attributes file that exists
    ///   cannot be read.
    pub fn committed_files(&self) -> Result<LfsCommittedFiles, RepositoryLfsError> {
        let run_paths = self.run_paths()?;
        let leftover = match self.find_leftover(&run_paths)? {
            None => None,
            Some(_) => match LfsRunLock::take(&run_paths.lock, Duration::ZERO) {
                Some(_lock) => self.find_leftover(&run_paths)?,
                None => None,
            },
        };
        let info_before = leftover
            .iter()
            .flat_map(|leftover| &leftover.put_backs)
            .find(|put_back| put_back.name == LFS_INFO_ATTRIBUTES_LABEL)
            .and_then(|put_back| put_back.bytes.clone());
        let attribute_files = LfsAttributeFiles::read(self.git, &self.folder)?;
        let other_patterns = attribute_files
            .tracked_patterns()
            .into_iter()
            .filter(|pattern| !pattern.is_top())
            .collect();
        let paths: Vec<&str> = attribute_files
            .paths()
            .into_iter()
            .filter(|path| *path != LFS_ATTRIBUTES_FILE_NAME)
            .collect();
        let mut other_files = Vec::with_capacity(paths.len());
        for path in paths {
            let bytes =
                if path == LFS_INFO_ATTRIBUTES_LABEL {
                    match &info_before {
                        Some(before) => before.clone(),
                        None => {
                            let info = self.info_attributes_path()?;
                            Some(fs::read(&info).map_err(|source| RepositoryLfsError::File {
                                path: info,
                                source,
                            })?)
                        }
                    }
                } else {
                    self.git.committed_file(&self.folder, path)?
                };
            other_files.push(LfsAttributesBytes {
                path: path.to_owned(),
                bytes,
            });
        }
        let address_settings = self
            .git
            .scoped_config_entries(&self.folder, LFS_ADDRESS_SETTINGS_PATTERN)
            .map_err(GitCommandError::from)?
            .into_iter()
            .map(|entry| LfsAddressSetting {
                scope: entry.scope,
                key: entry.key,
                value: entry.value,
            })
            .collect();
        Ok(LfsCommittedFiles {
            other_files,
            other_patterns,
            address_settings,
            lfs_config: self
                .git
                .committed_file(&self.folder, LFS_CONFIG_FILE_NAME)?,
            git_attributes: self
                .git
                .committed_file(&self.folder, LFS_ATTRIBUTES_FILE_NAME)?,
            leftover,
        })
    }

    /// Runs a plan: the removal of what a stopped run left when the plan
    /// names it and the run finds it again, the first commit, the removal
    /// of the clone's LFS settings the plan names, the conversion when the
    /// plan asks for it, and the push when the plan asks for it and the
    /// branch holds commits its remote branch lacks. Before the push, a plan
    /// that uploads the site's objects uploads those the clone has. It
    /// passes each step's start and end, each result and each progress line
    /// of a transfer to a callback, and returns what it made.
    ///
    /// # Arguments
    ///
    /// * `repository` - The site's host and the repository, as `github.com`
    ///   and `owner/name`. A branch with no upstream is pushed to the remote
    ///   that names it.
    /// * `on_event` - Called with each event of the run, in order.
    ///
    /// # Errors
    ///
    /// * [`LfsConfigureError::Commit`] when the removal of a stopped run's
    ///   leftover failed, or the first commit was refused or failed. The
    ///   plan's files and their index entries are then as before the first
    ///   commit, and the refusal `lfs_file_uncommitted` changes nothing.
    /// * [`LfsConfigureError::Settings`] when a setting could not be
    ///   removed. The first commit stays.
    /// * [`LfsConfigureError::Convert`] when the conversion failed.
    /// * [`LfsConfigureError::Push`] when the push failed, with git's
    ///   output, or with the refusal `workflow_scope_missing` when the site
    ///   refused a workflow file for the token's scopes.
    pub fn apply(
        &self,
        plan: &LfsConfigurePlan,
        repository: Option<(&str, &str)>,
        on_event: &mut dyn FnMut(LfsConfigureEvent<'_>),
    ) -> Result<LfsConfigureOutcome, LfsConfigureError> {
        let identity = self.commit_identity().map_err(LfsConfigureError::Commit)?;
        let paths = self.run_paths().map_err(LfsConfigureError::Commit)?;
        let lock = LfsRunLock::take(&paths.lock, LFS_RUN_LOCK_WAIT);
        let mut record = None;
        if lock.is_some() {
            let found = self
                .find_leftover(&paths)
                .map_err(LfsConfigureError::Commit)?;
            if let Some(found) = found.filter(|found| plan.leftover.as_ref() == Some(found)) {
                self.remove_leftover(&found, &paths)
                    .map_err(LfsConfigureError::Commit)?;
            }
            if fs::symlink_metadata(&paths.record).is_err() {
                record = Some(paths.record.as_path());
            }
        }
        let mut is_committed = false;
        if !plan.files.is_empty() {
            on_event(LfsConfigureEvent::Started(LfsConfigureStep::Commit));
            is_committed = self
                .commit_files(plan, identity, record)
                .map_err(LfsConfigureError::Commit)?;
            if is_committed {
                on_event(LfsConfigureEvent::Committed);
            }
            on_event(LfsConfigureEvent::Ended(LfsConfigureStep::Commit));
        }
        if !plan.removed_settings.is_empty() {
            on_event(LfsConfigureEvent::Started(LfsConfigureStep::RemoveSettings));
            self.remove_settings(&plan.removed_settings)
                .map_err(|error| LfsConfigureError::Settings {
                    is_committed,
                    error,
                })?;
            on_event(LfsConfigureEvent::SettingsRemoved(&plan.removed_settings));
            on_event(LfsConfigureEvent::Ended(LfsConfigureStep::RemoveSettings));
        }
        let mut converted = Vec::new();
        if plan.is_convert {
            on_event(LfsConfigureEvent::Started(LfsConfigureStep::Convert));
            converted =
                self.convert(plan, identity)
                    .map_err(|error| LfsConfigureError::Convert {
                        is_committed,
                        error,
                    })?;
            if !converted.is_empty() {
                on_event(LfsConfigureEvent::Converted(&converted));
            }
            on_event(LfsConfigureEvent::Ended(LfsConfigureStep::Convert));
        }
        let mut missing_objects = Vec::new();
        if plan.is_push && plan.is_upload_site_objects {
            on_event(LfsConfigureEvent::Started(LfsConfigureStep::Upload));
            missing_objects = self
                .upload_site_objects(repository, &mut |progress| {
                    on_event(LfsConfigureEvent::Transfer(progress));
                })
                .map_err(LfsConfigureError::Push)?;
            on_event(LfsConfigureEvent::Ended(LfsConfigureStep::Upload));
        }
        let push = if plan.is_push {
            self.push_due(repository).map_err(LfsConfigureError::Push)?
        } else {
            None
        };
        if let Some(push) = &push {
            let upstream = match push {
                LfsPush::AsConfigured => None,
                LfsPush::SetUpstream { remote, branch } => Some((remote.as_str(), branch.as_str())),
            };
            on_event(LfsConfigureEvent::Started(LfsConfigureStep::Push));
            self.git
                .push(&self.folder, upstream, &mut |progress| {
                    on_event(LfsConfigureEvent::Transfer(progress));
                })
                .map_err(|error| LfsConfigureError::Push(push_failure(error)))?;
            on_event(LfsConfigureEvent::Ended(LfsConfigureStep::Push));
        }
        let is_pushed = push.is_some();
        drop(lock);
        Ok(LfsConfigureOutcome {
            is_committed,
            converted,
            is_pushed,
            missing_objects,
        })
    }

    /// Removes each setting from the clone's own configuration, every value
    /// of its key.
    fn remove_settings(&self, settings: &[LfsAddressSetting]) -> Result<(), RepositoryLfsError> {
        let mut removed: Vec<&str> = Vec::new();
        for setting in settings {
            if removed.contains(&setting.key.as_str()) {
                continue;
            }
            self.git.unset_local_config(&self.folder, &setting.key)?;
            removed.push(&setting.key);
        }
        Ok(())
    }

    /// Uploads the LFS objects the site's branches reach and the clone has,
    /// through the first remote that names the repository, and returns the
    /// oids of those the clone lacks. A clone with no such remote uploads
    /// nothing.
    fn upload_site_objects(
        &self,
        repository: Option<(&str, &str)>,
        on_progress: &mut dyn FnMut(GitLfsProgress),
    ) -> Result<Vec<String>, RepositoryLfsError> {
        let Some((host, name)) = repository else {
            return Ok(Vec::new());
        };
        let remote = self
            .git
            .remotes(&self.folder)
            .map_err(GitCommandError::from)?
            .into_iter()
            .find(|remote| is_remote_of(&remote.address, host, name));
        let Some(remote) = remote else {
            return Ok(Vec::new());
        };
        let revision = format!("--remotes={}", remote.name);
        let pointers = read_listed_pointers(self.git, &self.folder, &[revision.as_str()])
            .map_err(GitCommandError::from)?;
        let objects = self
            .git
            .git_path(&self.folder, LFS_LOCAL_OBJECTS_DIR)
            .map_err(GitCommandError::from)?;
        let (present, missing): (Vec<String>, Vec<String>) = pointers
            .into_iter()
            .map(|pointer| pointer.oid.as_str().to_owned())
            .partition(|oid| {
                let (Some(first), Some(second)) = (oid.get(0..2), oid.get(2..4)) else {
                    return false;
                };
                objects.join(first).join(second).join(oid).is_file()
            });
        if !present.is_empty() {
            self.git
                .lfs_push_objects(&self.folder, &remote.name, &present, on_progress)?;
        }
        Ok(missing)
    }

    /// Returns whether a push of the current branch has commits to send:
    /// HEAD holds commits the remote branch lacks, or git alone can tell.
    ///
    /// # Arguments
    ///
    /// * `repository` - The site's host and the repository, as `github.com`
    ///   and `owner/name`.
    ///
    /// # Errors
    ///
    /// Returns [`RepositoryLfsError::Git`] when git failed.
    pub fn is_push_due(
        &self,
        repository: Option<(&str, &str)>,
    ) -> Result<bool, RepositoryLfsError> {
        Ok(self.push_due(repository)?.is_some())
    }

    /// Returns the push the current branch needs, or `None` when its remote
    /// branch holds every commit of HEAD. A branch with no upstream and a
    /// remote that names the repository gets that remote as its upstream.
    fn push_due(
        &self,
        repository: Option<(&str, &str)>,
    ) -> Result<Option<LfsPush>, RepositoryLfsError> {
        if !self.git.has_head(&self.folder)? {
            return Ok(None);
        }
        let Some(branch) = self.git.current_branch(&self.folder)? else {
            return Ok(Some(LfsPush::AsConfigured));
        };
        if let Some(upstream) = self.git.upstream(&self.folder, &branch)? {
            let Some(push_ref) = upstream.push_ref else {
                return Ok(Some(LfsPush::AsConfigured));
            };
            return Ok(self
                .is_ahead_of(&push_ref)?
                .then_some(LfsPush::AsConfigured));
        }
        let remote = match repository {
            Some((host, name)) => self
                .git
                .remotes(&self.folder)
                .map_err(GitCommandError::from)?
                .into_iter()
                .find(|remote| is_remote_of(&remote.address, host, name)),
            None => None,
        };
        let Some(remote) = remote else {
            return Ok(Some(LfsPush::AsConfigured));
        };
        let tracking = format!("refs/remotes/{}/{branch}", remote.name);
        Ok(self
            .is_ahead_of(&tracking)?
            .then_some(LfsPush::SetUpstream {
                remote: remote.name,
                branch,
            }))
    }

    /// Returns whether HEAD holds a commit a remote-tracking ref lacks. A
    /// ref that names no commit lacks every one.
    fn is_ahead_of(&self, tracking: &str) -> Result<bool, RepositoryLfsError> {
        if !self.git.has_commit(&self.folder, tracking)? {
            return Ok(true);
        }
        Ok(self.git.commits_missing_from(&self.folder, tracking)? > 0)
    }

    /// Returns the identity of a configure's commits: Gluono's when git has
    /// no author or no committer the person configured, else `None`.
    fn commit_identity(&self) -> Result<Option<GitIdentity<'static>>, RepositoryLfsError> {
        if !is_gluono_identity(self.git, &self.folder)? {
            return Ok(None);
        }
        Ok(Some(GitIdentity {
            name: LFS_COMMIT_NAME,
            email: LFS_COMMIT_EMAIL,
        }))
    }

    /// Writes the plan's files, adds those the first commit holds to the
    /// index and commits them alone with the plan's message. It returns
    /// whether it made the commit, and changes nothing when the plan has no
    /// file.
    ///
    /// A committed file of the plan with changes the commit at HEAD lacks
    /// is refused, before anything is written. The changes a stopped earlier
    /// run left, the plan's bytes in the working tree and in the index or
    /// none in the index, are no such changes. `.git/info/attributes` is
    /// written and never added. A failed write, `git add` or commit puts
    /// back each file and each index entry of the plan as it was.
    ///
    /// # Arguments
    ///
    /// * `record_path` - Where the run keeps its record from before its
    ///   first write to the end of the commit, or `None` for no record. A
    ///   failure whose files could not all be put back keeps it.
    fn commit_files(
        &self,
        plan: &LfsConfigurePlan,
        identity: Option<GitIdentity<'_>>,
        record_path: Option<&Path>,
    ) -> Result<bool, RepositoryLfsError> {
        let names: Vec<&str> = plan
            .files
            .iter()
            .filter(|file| file.is_committed())
            .map(|file| file.name.as_str())
            .collect();
        if !names.is_empty() {
            for changed in self.git.changed_files(&self.folder, &names)? {
                let left = plan
                    .files
                    .iter()
                    .find(|file| file.name == changed)
                    .map(|file| self.is_left_by_earlier_run(file))
                    .transpose()?;
                if left != Some(true) {
                    return Err(Refusal::lfs_file_uncommitted(&changed).into());
                }
            }
        }
        let mut written = Vec::with_capacity(plan.files.len());
        for file in &plan.files {
            let path = self.file_path(&file.name)?;
            written.push(LfsWrittenFile {
                before: read_bytes(&path)?,
                path,
                bytes: &file.bytes,
            });
        }
        let entries = self.git.index_entries(&self.folder, &names)?;
        let mut record = match record_path {
            Some(record_path) => {
                let mut files = Vec::with_capacity(plan.files.len());
                for (file, written) in plan.files.iter().zip(&written) {
                    files.push(LfsRunFile {
                        name: file.name.clone(),
                        head: if file.is_committed() {
                            self.git.committed_file(&self.folder, &file.name)?
                        } else {
                            None
                        },
                        before: written.before.clone(),
                        planned: file.bytes.clone(),
                        written_at: None,
                    });
                }
                let record = LfsRunRecord {
                    files,
                    entries: entries.clone(),
                    is_adding: false,
                };
                write_record(record_path, &record)?;
                Some((record_path, record))
            }
            None => None,
        };
        self.reach(LfsRunPoint::RecordWritten);
        let committed = self.write_and_commit(plan, &names, &written, identity, &mut record);
        let record_path = record.map(|(path, _)| path);
        if let Err(failure) = committed {
            return Err(match self.restore(&names, &written, &entries) {
                Ok(()) => {
                    if let Some(record_path) = record_path {
                        // A record left behind names files as they were before the run,
                        // and the next run removes it.
                        let _ = fs::remove_file(record_path);
                    }
                    failure
                }
                Err(restore) => RepositoryLfsError::NotRestored {
                    failure: Box::new(failure),
                    restore: Box::new(restore),
                },
            });
        }
        self.reach(LfsRunPoint::Committed);
        if let Some(record_path) = record_path {
            // A record left behind names files HEAD now holds, and the next run
            // removes it.
            let _ = fs::remove_file(record_path);
        }
        committed
    }

    /// Writes each file of the plan, then adds and commits the committed
    /// ones. It returns whether it made the commit. The record notes the
    /// moment of each written file before its rename, and the start of
    /// the add.
    fn write_and_commit(
        &self,
        plan: &LfsConfigurePlan,
        names: &[&str],
        written: &[LfsWrittenFile<'_>],
        identity: Option<GitIdentity<'_>>,
        record: &mut Option<(&Path, LfsRunRecord)>,
    ) -> Result<bool, RepositoryLfsError> {
        for (index, file) in written.iter().enumerate() {
            replace_bytes_noting(&file.path, file.bytes, &mut |moment| {
                self.reach(LfsRunPoint::TemporaryWritten);
                let Some((record_path, record)) = record.as_mut() else {
                    return Ok(());
                };
                if let Some(noted) = record.files.get_mut(index) {
                    noted.written_at = Some(moment);
                }
                write_record(record_path, record).map_err(io::Error::other)
            })
            .map_err(|source| RepositoryLfsError::File {
                path: file.path.clone(),
                source,
            })?;
            self.reach(LfsRunPoint::FileWritten);
        }
        if names.is_empty() {
            return Ok(false);
        }
        if let Some((record_path, record)) = record.as_mut() {
            record.is_adding = true;
            write_record(record_path, record)?;
        }
        self.reach(LfsRunPoint::Adding);
        self.git.force_add(&self.folder, names)?;
        self.reach(LfsRunPoint::Added);
        self.git
            .commit_only(&self.folder, &plan.message, names, identity)?;
        Ok(true)
    }

    /// Puts back each written file's bytes, or removes a file that did not
    /// exist, and puts back the index entries of the committed files. A file
    /// or an entry that is as it was is left alone. Every one is tried, and
    /// the first failure is returned.
    fn restore(
        &self,
        names: &[&str],
        written: &[LfsWrittenFile<'_>],
        entries: &[GitIndexEntry],
    ) -> Result<(), RepositoryLfsError> {
        let mut first = None;
        for file in written {
            let restored = match read_bytes(&file.path) {
                Ok(now) if now == file.before => Ok(()),
                Ok(_) => match &file.before {
                    Some(bytes) => replace_bytes(&file.path, bytes),
                    None => fs::remove_file(&file.path),
                }
                .map_err(|source| RepositoryLfsError::File {
                    path: file.path.clone(),
                    source,
                }),
                Err(error) => Err(error),
            };
            if let Err(error) = restored {
                first.get_or_insert(error);
            }
        }
        let restored = self.restore_index_entries(names, entries);
        if let Err(error) = restored {
            first.get_or_insert(error);
        }
        first.map_or(Ok(()), Err)
    }

    /// Puts back the index entries of paths that differ from the entries
    /// they had.
    fn restore_index_entries(
        &self,
        names: &[&str],
        entries: &[GitIndexEntry],
    ) -> Result<(), RepositoryLfsError> {
        let now = self.git.index_entries(&self.folder, names)?;
        let (mut removed, mut added) = (Vec::new(), Vec::new());
        for name in names {
            let (was, is) = (entries_of(entries, name), entries_of(&now, name));
            if was != is {
                removed.extend(is);
                added.extend(was);
            }
        }
        Ok(self
            .git
            .replace_index_entries(&self.folder, &removed, &added)?)
    }

    /// Converts the committed files a tracked pattern matches into LFS
    /// pointers, in a commit of their own with the plan's conversion
    /// message, and returns their paths. No commit is made when none needs
    /// converting.
    ///
    /// A file counts when its version at HEAD is no pointer, its index entry
    /// equals HEAD's and its working tree file holds HEAD's bytes. A file
    /// the person changed is left out. The commit is built in a temporary
    /// index from HEAD, and the repository's own index then takes the new
    /// entries of the converted files alone. A failed commit leaves HEAD,
    /// the index and the working tree as they were.
    fn convert(
        &self,
        plan: &LfsConfigurePlan,
        identity: Option<GitIdentity<'_>>,
    ) -> Result<Vec<String>, RepositoryLfsError> {
        if !self.git.has_head(&self.folder)? {
            return Ok(Vec::new());
        }
        let candidates = self.unchanged_tracked_files()?;
        if candidates.is_empty() {
            return Ok(Vec::new());
        }
        let index_name = format!("{LFS_CONVERT_INDEX_FILE_NAME}{}", std::process::id());
        let index = self
            .git
            .git_path(&self.folder, &index_name)
            .map_err(GitCommandError::from)?;
        match fs::remove_file(&index) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(RepositoryLfsError::File {
                    path: index,
                    source: error,
                });
            }
            _ => {}
        }
        // The path from the top folder, since git cannot open a verbatim Windows
        // path, as `\\?\C:\...`.
        let index_for_git = index.strip_prefix(&self.folder).unwrap_or(&index);
        let converted =
            self.commit_conversion(index_for_git, &candidates, &plan.convert_message, identity);
        // A temporary index left behind holds nothing the repository reads.
        let _ = fs::remove_file(&index);
        let converted = converted?;
        if !converted.is_empty() {
            self.git.reset_paths(&self.folder, &converted)?;
        }
        Ok(converted)
    }

    /// Returns the files a configure run keeps in the git directory.
    fn run_paths(&self) -> Result<LfsRunPaths, RepositoryLfsError> {
        let record = self
            .git
            .git_path(&self.folder, LFS_RUN_RECORD_FILE_NAME)
            .map_err(GitCommandError::from)?;
        Ok(LfsRunPaths {
            lock: record.with_file_name(LFS_RUN_LOCK_FILE_NAME),
            record,
        })
    }

    /// Returns the path of a file the plan names: a file of the working
    /// tree, or `.git/info/attributes`.
    fn file_path(&self, name: &str) -> Result<PathBuf, RepositoryLfsError> {
        if name == LFS_INFO_ATTRIBUTES_LABEL {
            self.info_attributes_path()
        } else {
            Ok(self.folder.join(name))
        }
    }

    /// Returns what a configure run the system stopped left: the record of
    /// a run, its files that hold the run's changes, and the temporary files
    /// of a run. Returns `None` when there is none, and when a file holds a
    /// change the record does not explain. The caller holds the lock of a
    /// run, so no run in flight wrote any of them.
    fn find_leftover(
        &self,
        paths: &LfsRunPaths,
    ) -> Result<Option<LfsConfigureLeftover>, RepositoryLfsError> {
        let recorded = read_bytes(&paths.record)?;
        let record: Option<LfsRunRecord> = recorded
            .as_deref()
            .and_then(|bytes| serde_json::from_slice(bytes).ok());
        let mut temporary_paths = Vec::new();
        if let Some(git_dir) = paths.record.parent() {
            for name in file_names(git_dir) {
                if is_convert_index(&name) || is_temporary_of(&name, LFS_RUN_RECORD_FILE_NAME) {
                    temporary_paths.push(git_dir.join(name));
                }
            }
        }
        for file in record.iter().flat_map(|record| &record.files) {
            let path = self.file_path(&file.name)?;
            let (Some(folder), Some(base)) = (path.parent(), path.file_name()) else {
                continue;
            };
            let base = base.to_string_lossy();
            for name in file_names(folder) {
                if is_temporary_of(&name, &base) {
                    temporary_paths.push(folder.join(name));
                }
            }
        }
        temporary_paths.sort();
        temporary_paths.dedup();
        if recorded.is_none() && temporary_paths.is_empty() {
            return Ok(None);
        }
        let put_backs = match &record {
            Some(record) => record.put_backs(&self.found_files(record)?),
            None => Some(Vec::new()),
        };
        let Some(put_backs) = put_backs else {
            return Ok(None);
        };
        let temporary_files = temporary_paths
            .into_iter()
            .map(|path| self.left_file(path))
            .collect();
        let index_lock = if recorded.is_some() {
            let lock = self
                .git
                .git_path(&self.folder, LFS_INDEX_LOCK_NAME)
                .map_err(GitCommandError::from)?;
            fs::symlink_metadata(&lock)
                .is_ok()
                .then(|| self.left_file(lock))
        } else {
            None
        };
        Ok(Some(LfsConfigureLeftover {
            put_backs,
            temporary_files,
            is_recorded: recorded.is_some(),
            index_lock,
        }))
    }

    /// Returns a file a stopped run left, named by its path from the top
    /// folder with `/` between its parts, or by its whole path outside it.
    fn left_file(&self, path: PathBuf) -> LfsTemporaryFile {
        LfsTemporaryFile {
            name: path.strip_prefix(&self.folder).map_or_else(
                |_| path.display().to_string(),
                |relative| relative.to_string_lossy().replace('\\', "/"),
            ),
            path,
        }
    }

    /// Returns each file of a record as it is now.
    fn found_files(&self, record: &LfsRunRecord) -> Result<Vec<LfsFoundFile>, RepositoryLfsError> {
        let names: Vec<&str> = record
            .files
            .iter()
            .filter(|file| file.is_committed())
            .map(|file| file.name.as_str())
            .collect();
        let entries = self.git.index_entries(&self.folder, &names)?;
        let mut found = Vec::with_capacity(record.files.len());
        for file in &record.files {
            let path = self.file_path(&file.name)?;
            let bytes = read_bytes(&path)?;
            let modified = fs::metadata(&path)
                .and_then(|metadata| metadata.modified())
                .ok();
            found.push(if file.is_committed() {
                LfsFoundFile {
                    head: self.git.committed_file(&self.folder, &file.name)?,
                    bytes,
                    modified,
                    entries: entries_of(&entries, &file.name),
                    planned_oid: if record.is_adding {
                        Some(
                            self.git
                                .hash_bytes_at(&self.folder, &file.name, &file.planned)?,
                        )
                    } else {
                        None
                    },
                }
            } else {
                LfsFoundFile {
                    head: None,
                    bytes,
                    modified,
                    entries: Vec::new(),
                    planned_oid: None,
                }
            });
        }
        Ok(found)
    }

    /// Removes git's lock of the index a stopped run left, puts back each
    /// file and index entry of its leftover, removes its temporary files,
    /// then its record. A stop in between leaves the record, and the next
    /// run finds the rest.
    fn remove_leftover(
        &self,
        leftover: &LfsConfigureLeftover,
        paths: &LfsRunPaths,
    ) -> Result<(), RepositoryLfsError> {
        if let Some(lock) = &leftover.index_lock {
            remove_if_present(&lock.path)?;
        }
        for put_back in &leftover.put_backs {
            let Some(bytes) = &put_back.bytes else {
                continue;
            };
            let path = self.file_path(&put_back.name)?;
            match bytes {
                Some(bytes) => replace_bytes(&path, bytes)
                    .map_err(|source| RepositoryLfsError::File { path, source })?,
                None => remove_if_present(&path)?,
            }
        }
        self.reach(LfsRunPoint::PuttingBack);
        let (mut removed, mut added) = (Vec::new(), Vec::new());
        for (now, before) in leftover
            .put_backs
            .iter()
            .filter_map(|put_back| put_back.entries.as_ref())
        {
            removed.extend(now.iter().cloned());
            added.extend(before.iter().cloned());
        }
        self.git
            .replace_index_entries(&self.folder, &removed, &added)?;
        for file in &leftover.temporary_files {
            remove_if_present(&file.path)?;
        }
        if leftover.is_recorded {
            remove_if_present(&paths.record)?;
        }
        Ok(())
    }

    /// Passes a point of the run to the stop a test set.
    fn reach(&self, point: LfsRunPoint) {
        #[cfg(test)]
        if let Some(stop) = self.stop {
            stop(point);
        }
        #[cfg(not(test))]
        let _ = point;
    }

    /// Returns the path of `.git/info/attributes` in the git directory.
    fn info_attributes_path(&self) -> Result<PathBuf, RepositoryLfsError> {
        Ok(self
            .git
            .git_path(&self.folder, LFS_INFO_ATTRIBUTES_NAME)
            .map_err(GitCommandError::from)?)
    }

    /// Returns whether a file's changes are the plan's bytes a stopped earlier
    /// run left: in the working tree, and in the index or not added.
    fn is_left_by_earlier_run(&self, file: &LfsPlannedFile) -> Result<bool, RepositoryLfsError> {
        let path = self.folder.join(&file.name);
        if fs::read(&path).ok().as_deref() != Some(file.bytes.as_slice()) {
            return Ok(false);
        }
        if self.git.is_staged_as_committed(&self.folder, &file.name)? {
            return Ok(true);
        }
        let staged = self.git.staged_file(&self.folder, &file.name)?;
        Ok(staged.as_deref() == Some(file.bytes.as_slice()))
    }

    /// Returns the files of HEAD that a tracked pattern matches and the
    /// person left unchanged: the index entry is HEAD's, and the working tree
    /// file holds HEAD's bytes before any filter.
    fn unchanged_tracked_files(&self) -> Result<Vec<String>, RepositoryLfsError> {
        let committed = self.git.committed_blobs(&self.folder)?;
        let paths: Vec<String> = committed.keys().cloned().collect();
        let tracked: Vec<String> = self
            .git
            .attribute_values(&self.folder, "filter", &paths, None)?
            .into_iter()
            .filter(|(_, value)| value == "lfs")
            .map(|(path, _)| path)
            .collect();
        let staged = self.git.staged_paths(&self.folder)?;
        let present: Vec<String> = tracked
            .into_iter()
            .filter(|path| !staged.contains(path) && !path.contains('\n') && !path.starts_with('"'))
            .filter(|path| {
                fs::symlink_metadata(self.folder.join(path))
                    .is_ok_and(|metadata| metadata.is_file())
            })
            .collect();
        let hashes = self.git.hash_files_unfiltered(&self.folder, &present)?;
        let unchanged: BTreeMap<&String, &String> = present.iter().zip(hashes.iter()).collect();
        Ok(present
            .iter()
            .filter(|path| unchanged.get(path).copied() == committed.get(*path))
            .cloned()
            .collect())
    }

    /// Fills the temporary index from HEAD, cleans the candidates into it
    /// again, and commits it when a file changed. Returns the changed paths.
    fn commit_conversion(
        &self,
        index: &Path,
        candidates: &[String],
        message: &str,
        identity: Option<GitIdentity<'_>>,
    ) -> Result<Vec<String>, RepositoryLfsError> {
        self.git.read_head_into(&self.folder, index)?;
        self.git.renormalize_into(&self.folder, index, candidates)?;
        self.reach(LfsRunPoint::Converting);
        let converted = self.git.staged_paths_in(&self.folder, index)?;
        if !converted.is_empty() {
            self.git
                .commit_index(&self.folder, index, message, identity)?;
        }
        Ok(converted)
    }
}

/// What a configure run made.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LfsConfigureOutcome {
    /// Whether the first commit was made.
    pub is_committed: bool,
    /// The files the second commit converted, as paths from the top.
    pub converted: Vec<String>,
    /// Whether the current branch was pushed.
    pub is_pushed: bool,
    /// The oids of the objects the site's branches reach that the clone
    /// lacks, so the push uploaded none of them.
    pub missing_objects: Vec<String>,
}

/// A step of a configure run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LfsConfigureStep {
    /// The first commit, with the writes of the plan's files.
    Commit,
    /// The removal of the clone's own LFS settings.
    RemoveSettings,
    /// The conversion of the committed files, in the second commit.
    Convert,
    /// The upload of the objects of the site's branches.
    Upload,
    /// The push of the branch, with git-lfs's upload of its objects.
    Push,
}

impl LfsConfigureStep {
    /// Returns the step's name, as the state document and the log write it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Commit => "commit",
            Self::RemoveSettings => "remove_settings",
            Self::Convert => "convert",
            Self::Upload => "upload",
            Self::Push => "push",
        }
    }
}

/// An event of a configure run, passed to the caller as it happens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LfsConfigureEvent<'a> {
    /// A step started.
    Started(LfsConfigureStep),
    /// The progress line of the running step's transfer.
    Transfer(GitLfsProgress),
    /// The first commit was made.
    Committed,
    /// These settings were removed from the clone's own configuration.
    SettingsRemoved(&'a [LfsAddressSetting]),
    /// The second commit converted these files.
    Converted(&'a [String]),
    /// A step ended with success.
    Ended(LfsConfigureStep),
}

/// A file a configure writes, with its bytes before the run.
struct LfsWrittenFile<'a> {
    /// The file.
    path: PathBuf,
    /// Its bytes before the run, or `None` when it did not exist.
    before: Option<Vec<u8>>,
    /// The bytes the plan writes.
    bytes: &'a [u8],
}

/// The files a configure run keeps in the git directory.
struct LfsRunPaths {
    /// The run's record.
    record: PathBuf,
    /// The file a run locks.
    lock: PathBuf,
}

/// The lock of a configure run on a repository. The system releases it
/// when it stops the run, and the file stays.
struct LfsRunLock {
    file: File,
}

impl LfsRunLock {
    /// Takes the lock, waiting up to a time for another run. Returns `None`
    /// when another run keeps it or the file cannot be opened.
    fn take(path: &Path, wait: Duration) -> Option<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .ok()?;
        let started = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Some(Self { file }),
                Err(TryLockError::WouldBlock) if started.elapsed() < wait => {
                    thread::sleep(LFS_RUN_LOCK_STEP);
                }
                Err(_) => return None,
            }
        }
    }
}

impl Drop for LfsRunLock {
    fn drop(&mut self) {
        // Closing the file releases the lock as well.
        let _ = self.file.unlock();
    }
}

/// A point between two steps of a configure run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LfsRunPoint {
    /// The record is written, and no file yet.
    RecordWritten,
    /// A file's bytes are in the file beside it, before the record notes
    /// them and the rename.
    TemporaryWritten,
    /// A file is renamed over its own.
    FileWritten,
    /// The record says the add starts.
    Adding,
    /// The files are added.
    Added,
    /// The first commit is made, and its record is there.
    Committed,
    /// The conversion's temporary index is filled.
    Converting,
    /// A stopped run's files are put back, and its index entries not yet.
    PuttingBack,
}

/// The push a branch needs.
enum LfsPush {
    /// `git push` with the person's settings.
    AsConfigured,
    /// The branch pushed to a remote's branch of its name, which becomes its
    /// upstream.
    SetUpstream {
        /// The remote, as `origin`.
        remote: String,
        /// The branch, as `main`.
        branch: String,
    },
}

#[cfg(test)]
// A test fails by panicking.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
mod tests {
    use std::cell::Cell;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use super::*;
    use crate::backends::RepositoryPrefix;
    use crate::errors::RefusalCode;
    use crate::lfs::{LfsConfigureChoice, LfsStorageChoice};

    /// A change of the person's to a scratch clone.
    type Change = fn(&Scratch);

    thread_local! {
        /// The point a test stops the run at.
        static STOP_AT: Cell<Option<LfsRunPoint>> = const { Cell::new(None) };
    }

    /// Stops the run at the point the test named, as the system's stop does:
    /// no step after it runs.
    fn stop(point: LfsRunPoint) {
        if STOP_AT.get() == Some(point) {
            panic!("stopped at {point:?}");
        }
    }

    /// A scratch clone with one commit, and a git with an identity and the
    /// LFS filter.
    struct Scratch {
        _scratch: tempfile::TempDir,
        global: PathBuf,
        folder: PathBuf,
        git: GitOperator,
    }

    impl Scratch {
        fn new() -> Option<Self> {
            let scratch = tempfile::tempdir().unwrap();
            let global = scratch.path().join("gitconfig");
            fs::write(
                &global,
                "[user]\n\tname = Test\n\temail = test@example.invalid\n\
                 [init]\n\tdefaultBranch = main\n\
                 [filter \"lfs\"]\n\tclean = git-lfs clean -- %f\n\
                 \tsmudge = git-lfs smudge -- %f\n\tprocess = git-lfs filter-process\n\
                 \trequired = true\n",
            )
            .unwrap();
            let git = GitOperator::new(Some(global.clone()));
            if git.version().is_err() {
                return None;
            }
            let folder = scratch.path().join("atlas");
            fs::create_dir_all(&folder).unwrap();
            let clone = Self {
                _scratch: scratch,
                global,
                folder,
                git,
            };
            clone.run(&["init", "-q"]);
            fs::write(clone.folder.join("readme.txt"), "atlas\n").unwrap();
            fs::write(clone.folder.join("cover.psd"), "a large picture\n").unwrap();
            clone.run(&["add", "-A"]);
            clone.run(&["commit", "-q", "-m", "first"]);
            Some(clone)
        }

        fn run(&self, arguments: &[&str]) -> String {
            let mut command = std::process::Command::new("git");
            for name in crate::constants::ENV_GIT_LOCAL_VARIABLES {
                command.env_remove(name);
            }
            let output = command
                .arg("-C")
                .arg(&self.folder)
                .args(arguments)
                .env("GIT_CONFIG_GLOBAL", &self.global)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .output()
                .unwrap();
            assert!(output.status.success(), "git {arguments:?}: {output:?}");
            String::from_utf8_lossy(&output.stdout).into_owned()
        }

        fn applier(&self, stop_at: Option<LfsRunPoint>) -> LfsConfigureApplier<'_> {
            STOP_AT.set(stop_at);
            let mut applier = LfsConfigureApplier::new(&self.git, &self.folder).unwrap();
            applier.stop = Some(stop);
            applier
        }

        /// Returns the plan of tracking patterns in the storage `nas`.
        fn plan(&self, patterns: &[&str], is_convert: bool) -> LfsConfigurePlan {
            let committed = self.applier(None).committed_files().unwrap();
            let choice = LfsConfigureChoice {
                storage: Some(LfsStorageChoice::Storage("nas".to_owned())),
                tracked_patterns: patterns
                    .iter()
                    .map(|pattern| (*pattern).to_owned())
                    .collect(),
                is_convert,
                is_push: false,
                message: None,
            };
            let prefix = RepositoryPrefix::new("acme", "atlas").unwrap();
            LfsConfigurePlan::new(
                &committed,
                &choice,
                Some(&prefix),
                &["nas".to_owned()],
                23245,
                Some(false),
            )
            .unwrap()
        }

        /// Runs a plan to the point named, where it stops as the system's
        /// stop would, or to its end.
        fn apply(
            &self,
            plan: &LfsConfigurePlan,
            stop_at: Option<LfsRunPoint>,
        ) -> Option<Result<LfsConfigureOutcome, LfsConfigureError>> {
            let applier = self.applier(stop_at);
            let ran = catch_unwind(AssertUnwindSafe(|| applier.apply(plan, None, &mut |_| {})));
            STOP_AT.set(None);
            ran.ok()
        }

        /// Returns the bytes of `.gitattributes` at HEAD.
        fn head_attributes(&self) -> String {
            self.run(&["show", "HEAD:.gitattributes"])
        }

        /// Returns the files of the clone and of its git directory whose
        /// names hold `gluono-`, and the record.
        fn run_files(&self) -> Vec<String> {
            let mut names: Vec<String> = file_names(&self.folder)
                .into_iter()
                .chain(file_names(&self.folder.join(".git")))
                .chain(file_names(&self.folder.join(".git/info")))
                .filter(|name| name.contains("gluono-") && name != LFS_RUN_LOCK_FILE_NAME)
                .collect();
            names.sort();
            names
        }
    }

    /// Stops a run that tracks `*.psd` at a point, then runs one that tracks
    /// `*.bin`, and returns what the second plan named.
    fn stop_then_track_bin(clone: &Scratch, point: LfsRunPoint) -> Vec<String> {
        let first = clone.plan(&["*.psd"], false);
        assert!(clone.apply(&first, Some(point)).is_none(), "{point:?}");
        let second = clone.plan(&["*.bin"], false);
        let named = second
            .leftover
            .as_ref()
            .map(LfsConfigureLeftover::named_files)
            .unwrap_or_default();
        clone.apply(&second, None).unwrap().unwrap();
        named
    }

    #[test]
    fn a_run_stopped_at_any_point_of_its_first_commit_is_put_back_by_a_run_of_another_choice() {
        let Some(_) = Scratch::new() else {
            return;
        };
        let both = vec![".lfsconfig".to_owned(), ".gitattributes".to_owned()];
        for (point, expected) in [
            (LfsRunPoint::RecordWritten, Vec::new()),
            (
                LfsRunPoint::TemporaryWritten,
                vec![".lfsconfig.gluono-{pid}.tmp".to_owned()],
            ),
            (LfsRunPoint::FileWritten, vec![".lfsconfig".to_owned()]),
            (LfsRunPoint::Adding, both.clone()),
            (LfsRunPoint::Added, both.clone()),
        ] {
            let clone = Scratch::new().unwrap();
            let named = stop_then_track_bin(&clone, point);
            let expected: Vec<String> = expected
                .iter()
                .map(|name| name.replace("{pid}", &std::process::id().to_string()))
                .collect();
            assert_eq!(named, expected, "{point:?}");
            assert_eq!(
                clone.head_attributes(),
                "*.bin filter=lfs diff=lfs merge=lfs -text\n",
                "{point:?}"
            );
            assert_eq!(clone.run(&["status", "--porcelain"]), "", "{point:?}");
            assert_eq!(clone.run(&["rev-list", "--count", "HEAD"]), "2\n");
            assert!(
                clone.run_files().is_empty(),
                "{point:?}: {:?}",
                clone.run_files()
            );
        }
    }

    #[test]
    fn a_run_stopped_after_its_commit_leaves_the_commit_and_the_next_run_goes_on_from_it() {
        let Some(clone) = Scratch::new() else {
            return;
        };
        assert!(stop_then_track_bin(&clone, LfsRunPoint::Committed).is_empty());
        assert_eq!(
            clone.head_attributes(),
            "*.bin filter=lfs diff=lfs merge=lfs -text\n"
        );
        assert_eq!(clone.run(&["rev-list", "--count", "HEAD"]), "3\n");
        assert_eq!(clone.run(&["status", "--porcelain"]), "");
        assert!(clone.run_files().is_empty(), "{:?}", clone.run_files());
    }

    #[test]
    fn a_run_stopped_in_its_conversion_leaves_a_temporary_index_the_next_run_removes() {
        let Some(clone) = Scratch::new() else {
            return;
        };
        if crate::system::GitLfsOperator::new(Some(clone.global.clone()))
            .version()
            .is_err()
        {
            return;
        }
        let first = clone.plan(&["*.psd"], true);
        assert!(clone.apply(&first, Some(LfsRunPoint::Converting)).is_none());
        let index = format!("{LFS_CONVERT_INDEX_FILE_NAME}{}", std::process::id());
        assert_eq!(clone.run_files(), std::slice::from_ref(&index));
        let second = clone.plan(&["*.psd", "*.bin"], true);
        assert_eq!(
            second.leftover.as_ref().unwrap().named_files(),
            [format!(".git/{index}")]
        );
        let outcome = clone.apply(&second, None).unwrap().unwrap();
        assert_eq!(outcome.converted, ["cover.psd"]);
        assert!(clone.run_files().is_empty(), "{:?}", clone.run_files());
    }

    #[test]
    fn a_stop_while_putting_back_is_finished_by_the_next_run() {
        let Some(clone) = Scratch::new() else {
            return;
        };
        let first = clone.plan(&["*.psd"], false);
        assert!(clone.apply(&first, Some(LfsRunPoint::Added)).is_none());
        let second = clone.plan(&["*.bin"], false);
        assert!(
            clone
                .apply(&second, Some(LfsRunPoint::PuttingBack))
                .is_none()
        );
        // The files are put back, and their index entries not yet.
        assert_eq!(
            clone.run(&[
                "status",
                "--porcelain",
                "--",
                ".gitattributes",
                ".lfsconfig"
            ]),
            "AD .gitattributes\nAD .lfsconfig\n"
        );
        let third = clone.plan(&["*.bin"], false);
        assert_eq!(
            third.leftover.as_ref().unwrap().named_files(),
            [".lfsconfig", ".gitattributes"]
        );
        clone.apply(&third, None).unwrap().unwrap();
        assert_eq!(
            clone.head_attributes(),
            "*.bin filter=lfs diff=lfs merge=lfs -text\n"
        );
        assert_eq!(clone.run(&["status", "--porcelain"]), "");
        assert!(clone.run_files().is_empty(), "{:?}", clone.run_files());
    }

    #[test]
    fn a_change_of_the_person_s_after_a_stop_is_never_put_back_and_is_refused_as_before() {
        let Some(_) = Scratch::new() else {
            return;
        };
        let edited = "*.psd filter=lfs diff=lfs merge=lfs -text\n*.wav filter=lfs\n";
        let changes: [(&str, Change); 3] = [
            ("edited", |clone| {
                fs::write(
                    clone.folder.join(".gitattributes"),
                    "*.psd filter=lfs diff=lfs merge=lfs -text\n*.wav filter=lfs\n",
                )
                .unwrap();
            }),
            ("touched", |clone| {
                File::options()
                    .write(true)
                    .open(clone.folder.join(".gitattributes"))
                    .unwrap()
                    .set_modified(SystemTime::now() + Duration::from_secs(60))
                    .unwrap();
            }),
            ("unstaged", |clone| {
                clone.run(&["rm", "-q", "--cached", ".gitattributes"]);
                clone.run(&["add", "-N", ".gitattributes"]);
            }),
        ];
        for (name, change) in changes {
            let clone = Scratch::new().unwrap();
            let first = clone.plan(&["*.psd"], false);
            assert!(clone.apply(&first, Some(LfsRunPoint::Added)).is_none());
            change(&clone);
            let bytes = fs::read(clone.folder.join(".gitattributes")).unwrap();
            let status = clone.run(&["status", "--porcelain"]);
            let second = clone.plan(&["*.bin"], false);
            assert_eq!(second.leftover, None, "{name}");
            let error = clone.apply(&second, None).unwrap().unwrap_err();
            match error {
                LfsConfigureError::Commit(RepositoryLfsError::Refused(refusal)) => {
                    assert_eq!(refusal.code(), RefusalCode::LfsFileUncommitted, "{name}");
                }
                other => panic!("{name}: {other:?}"),
            }
            assert_eq!(
                fs::read(clone.folder.join(".gitattributes")).unwrap(),
                bytes
            );
            assert_eq!(clone.run(&["status", "--porcelain"]), status, "{name}");
            if name == "edited" {
                assert_eq!(String::from_utf8_lossy(&bytes), edited);
            }
        }
    }

    #[test]
    fn git_s_lock_a_stopped_run_left_is_named_and_removed_before_the_restore() {
        let Some(clone) = Scratch::new() else {
            return;
        };
        let first = clone.plan(&["*.psd"], false);
        assert!(clone.apply(&first, Some(LfsRunPoint::Added)).is_none());
        // git stopped with the run, holding its lock of the index.
        let lock = clone.folder.join(".git/index.lock");
        fs::write(&lock, b"").unwrap();
        let second = clone.plan(&["*.bin"], false);
        let leftover = second.leftover.as_ref().unwrap();
        assert_eq!(leftover.index_lock_name(), Some(".git/index.lock"));
        assert_eq!(leftover.named_files(), [".lfsconfig", ".gitattributes"]);
        clone.apply(&second, None).unwrap().unwrap();
        assert!(!lock.exists());
        assert_eq!(
            clone.head_attributes(),
            "*.bin filter=lfs diff=lfs merge=lfs -text\n"
        );
        assert_eq!(clone.run(&["status", "--porcelain"]), "");
        assert!(clone.run_files().is_empty(), "{:?}", clone.run_files());
    }

    #[test]
    fn git_s_lock_with_no_record_of_a_stopped_run_is_left_and_refuses_as_before() {
        let Some(clone) = Scratch::new() else {
            return;
        };
        let lock = clone.folder.join(".git/index.lock");
        fs::write(&lock, b"").unwrap();
        let plan = clone.plan(&["*.bin"], false);
        assert_eq!(plan.leftover, None);
        let error = clone.apply(&plan, None).unwrap().unwrap_err();
        assert!(
            matches!(
                error,
                LfsConfigureError::Commit(RepositoryLfsError::Git(GitCommandError::Failed { .. }))
            ),
            "{error:?}"
        );
        assert!(lock.exists());
        assert!(!clone.folder.join(".gitattributes").exists());
        assert!(!clone.folder.join(".lfsconfig").exists());
    }

    #[test]
    fn a_pattern_a_stopped_run_removed_from_the_info_attributes_comes_back() {
        let Some(clone) = Scratch::new() else {
            return;
        };
        let info = clone.folder.join(".git/info/attributes");
        fs::create_dir_all(info.parent().unwrap()).unwrap();
        let line = "*.iso filter=lfs diff=lfs merge=lfs -text\n";
        fs::write(&info, line).unwrap();
        let first = clone.plan(&["*.psd"], false);
        assert!(first.file(LFS_INFO_ATTRIBUTES_LABEL).is_some());
        assert!(clone.apply(&first, Some(LfsRunPoint::Added)).is_none());
        assert_eq!(fs::read_to_string(&info).unwrap(), "");
        let second = clone.plan(&["*.bin", "*.iso (.git/info/attributes)"], false);
        assert_eq!(
            second.leftover.as_ref().unwrap().named_files(),
            [".lfsconfig", ".gitattributes", ".git/info/attributes"]
        );
        assert!(second.file(LFS_INFO_ATTRIBUTES_LABEL).is_none());
        clone.apply(&second, None).unwrap().unwrap();
        assert_eq!(fs::read_to_string(&info).unwrap(), line);
        assert_eq!(clone.run(&["status", "--porcelain"]), "");
    }

    fn failed_push(output: &str) -> GitCommandError {
        GitCommandError::Failed {
            command: "push".to_owned(),
            code: Some(1),
            output: output.to_owned(),
        }
    }

    #[test]
    fn a_push_refused_for_the_workflow_scope_is_the_refusal_and_any_other_is_git_s() {
        let refused = push_failure(failed_push(
            " ! [remote rejected] main -> main (refusing to allow an OAuth App to create or \
             update workflow `.github/workflows/demo.yml` without `workflow` scope)\n",
        ));
        match refused {
            RepositoryLfsError::Refused(refusal) => {
                assert_eq!(refusal.code(), RefusalCode::WorkflowScopeMissing);
            }
            other => panic!("not a refusal: {other:?}"),
        }
        let other = push_failure(failed_push(" ! [rejected] main -> main (fetch first)\n"));
        assert!(matches!(
            other,
            RepositoryLfsError::Git(GitCommandError::Failed { .. })
        ));
    }
}
