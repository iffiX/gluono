//! Applies the plan of configuring a repository's LFS: writes the files,
//! commits them alone, `.git/info/attributes` aside, converts the files
//! already committed in a second commit, and pushes. Each commit is
//! `git commit` with the person's signing and hooks, and with Gluono's
//! identity when the person configured none.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::constants::{
    LFS_ADDRESS_SETTINGS_PATTERN, LFS_ATTRIBUTES_FILE_NAME, LFS_COMMIT_EMAIL, LFS_COMMIT_NAME,
    LFS_CONFIG_FILE_NAME, LFS_CONVERT_INDEX_FILE_NAME, LFS_INFO_ATTRIBUTES_LABEL,
    LFS_INFO_ATTRIBUTES_NAME, LFS_LOCAL_OBJECTS_DIR,
};
use crate::errors::{GitCommandError, LfsConfigureError, Refusal, RepositoryLfsError};
use crate::lfs::{
    LfsAddressSetting, LfsAttributeFiles, LfsAttributesBytes, LfsCommittedFiles, LfsConfigurePlan,
    LfsPlannedFile, read_listed_pointers,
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
    let mut temporary_name = path.file_name().unwrap_or_default().to_os_string();
    temporary_name.push(format!(".gluono-{}.tmp", std::process::id()));
    let temporary = path.with_file_name(temporary_name);
    let written = File::create(&temporary).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()
    });
    let replaced = written.and_then(|()| fs::rename(&temporary, path));
    if replaced.is_err() {
        // The new file is removed. The first error is the one returned.
        let _ = fs::remove_file(&temporary);
    }
    replaced
}

/// The applier of a repository's LFS plan, in the top folder of its working
/// tree.
#[derive(Debug)]
pub struct LfsConfigureApplier<'a> {
    git: &'a GitOperator,
    folder: PathBuf,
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
        })
    }

    /// Returns the top folder of the working tree.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Returns `.lfsconfig` and `.gitattributes` of the commit at HEAD, and
    /// every other attributes file git applies: each `.gitattributes` with
    /// its bytes at HEAD and `.git/info/attributes` with its bytes, and
    /// their tracked patterns in the working tree.
    ///
    /// # Errors
    ///
    /// * [`RepositoryLfsError::Git`] when git failed.
    /// * [`RepositoryLfsError::File`] when an attributes file that exists
    ///   cannot be read.
    pub fn committed_files(&self) -> Result<LfsCommittedFiles, RepositoryLfsError> {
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
            let bytes = if path == LFS_INFO_ATTRIBUTES_LABEL {
                let info = self.info_attributes_path()?;
                Some(
                    fs::read(&info)
                        .map_err(|source| RepositoryLfsError::File { path: info, source })?,
                )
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
        })
    }

    /// Runs a plan: the first commit, the removal of the clone's LFS
    /// settings the plan names, the conversion when the plan asks for it,
    /// and the push when the plan asks for it and the branch holds commits
    /// its remote branch lacks. Before the push, a plan that uploads the
    /// site's objects uploads those the clone has. It passes each step's
    /// start and end, each result and each progress line of a transfer to a
    /// callback, and returns what it made.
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
    /// * [`LfsConfigureError::Commit`] when the first commit was refused or
    ///   failed. The plan's files and their index entries are then as before
    ///   the run, and the refusal `lfs_file_uncommitted` changes nothing.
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
        let mut is_committed = false;
        if !plan.files.is_empty() {
            on_event(LfsConfigureEvent::Started(LfsConfigureStep::Commit));
            is_committed = self
                .commit_files(plan, identity)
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
    fn commit_files(
        &self,
        plan: &LfsConfigurePlan,
        identity: Option<GitIdentity<'_>>,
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
            let path = if file.is_committed() {
                self.folder.join(&file.name)
            } else {
                self.info_attributes_path()?
            };
            written.push(LfsWrittenFile {
                before: read_bytes(&path)?,
                path,
                bytes: &file.bytes,
            });
        }
        let entries = self.git.index_entries(&self.folder, &names)?;
        let committed = self.write_and_commit(plan, &names, &written, identity);
        if let Err(failure) = committed {
            return Err(match self.restore(&names, &written, &entries) {
                Ok(()) => failure,
                Err(restore) => RepositoryLfsError::NotRestored {
                    failure: Box::new(failure),
                    restore: Box::new(restore),
                },
            });
        }
        committed
    }

    /// Writes each file of the plan, then adds and commits the committed
    /// ones. It returns whether it made the commit.
    fn write_and_commit(
        &self,
        plan: &LfsConfigurePlan,
        names: &[&str],
        written: &[LfsWrittenFile<'_>],
        identity: Option<GitIdentity<'_>>,
    ) -> Result<bool, RepositoryLfsError> {
        for file in written {
            replace_bytes(&file.path, file.bytes).map_err(|source| RepositoryLfsError::File {
                path: file.path.clone(),
                source,
            })?;
        }
        if names.is_empty() {
            return Ok(false);
        }
        self.git.force_add(&self.folder, names)?;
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
    use super::*;
    use crate::errors::RefusalCode;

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
