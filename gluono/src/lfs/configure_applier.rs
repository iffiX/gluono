//! Applies the plan of configuring a repository's LFS: writes the files,
//! commits them alone, converts the files already committed in a second
//! commit, and pushes. Each commit is `git commit`, with the person's
//! identity, signing and hooks.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::constants::{
    LFS_ATTRIBUTES_FILE_NAME, LFS_CONFIG_FILE_NAME, LFS_CONVERT_INDEX_FILE_NAME,
};
use crate::errors::{GitCommandError, Refusal, RepositoryLfsError};
use crate::lfs::{LfsAttributeFiles, LfsCommittedFiles, LfsConfigurePlan, LfsPlannedFile};
use crate::system::GitOperator;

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
    /// the tracked patterns of every other attributes file git applies.
    ///
    /// # Errors
    ///
    /// * [`RepositoryLfsError::Git`] when git failed.
    /// * [`RepositoryLfsError::File`] when an attributes file that exists
    ///   cannot be read.
    pub fn committed_files(&self) -> Result<LfsCommittedFiles, RepositoryLfsError> {
        let other_patterns = LfsAttributeFiles::read(self.git, &self.folder)?
            .tracked_patterns()
            .into_iter()
            .filter(|pattern| !pattern.is_top())
            .collect();
        Ok(LfsCommittedFiles {
            other_patterns,
            lfs_config: self
                .git
                .committed_file(&self.folder, LFS_CONFIG_FILE_NAME)?,
            git_attributes: self
                .git
                .committed_file(&self.folder, LFS_ATTRIBUTES_FILE_NAME)?,
        })
    }

    /// Writes the plan's files, adds them to the index and commits them
    /// alone with the plan's message. It returns `false` and changes nothing
    /// when the plan has no file.
    ///
    /// A file of the plan with changes the commit at HEAD lacks is refused,
    /// before anything is written. The changes a failed earlier run left,
    /// the plan's bytes in the working tree and in the index or none in the
    /// index, are no such changes. A failed commit leaves the files written
    /// and their index entries added, and the other entries untouched.
    ///
    /// # Errors
    ///
    /// * [`RepositoryLfsError::Refused`] with the code
    ///   `lfs_file_uncommitted`. Nothing is written then.
    /// * [`RepositoryLfsError::File`] when a file could not be written.
    /// * [`RepositoryLfsError::Git`] when `git add` or `git commit` failed,
    ///   with git's and the hooks' output.
    pub fn commit_files(&self, plan: &LfsConfigurePlan) -> Result<bool, RepositoryLfsError> {
        if plan.files.is_empty() {
            return Ok(false);
        }
        let names: Vec<&str> = plan.files.iter().map(|file| file.name).collect();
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
        for file in &plan.files {
            let path = self.folder.join(file.name);
            replace_bytes(&path, &file.bytes)
                .map_err(|source| RepositoryLfsError::File { path, source })?;
        }
        self.git.add(&self.folder, &names)?;
        self.git.commit_only(&self.folder, &plan.message, &names)?;
        Ok(true)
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
    /// entries of the converted files alone.
    ///
    /// # Errors
    ///
    /// * [`RepositoryLfsError::Git`] when git failed, with git's and the
    ///   hooks' output. A failed commit leaves HEAD, the index and the
    ///   working tree as they were.
    /// * [`RepositoryLfsError::File`] when the temporary index could not be
    ///   removed before it was filled.
    pub fn convert(&self, plan: &LfsConfigurePlan) -> Result<Vec<String>, RepositoryLfsError> {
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
        let converted = self.commit_conversion(index_for_git, &candidates, &plan.convert_message);
        // A temporary index left behind holds nothing the repository reads.
        let _ = fs::remove_file(&index);
        let converted = converted?;
        if !converted.is_empty() {
            self.git.reset_paths(&self.folder, &converted)?;
        }
        Ok(converted)
    }

    /// Pushes the current branch as `git push` does, and passes each piece of
    /// git's progress to a callback.
    ///
    /// # Errors
    ///
    /// Returns [`RepositoryLfsError::Git`] with git's output when the push
    /// failed.
    pub fn push(&self, on_progress: &mut dyn FnMut(&str)) -> Result<(), RepositoryLfsError> {
        Ok(self.git.push(&self.folder, on_progress)?)
    }

    /// Returns whether a file's changes are the plan's bytes a failed earlier
    /// run left: in the working tree, and in the index or not added.
    fn is_left_by_earlier_run(&self, file: &LfsPlannedFile) -> Result<bool, RepositoryLfsError> {
        let path = self.folder.join(file.name);
        if fs::read(&path).ok().as_deref() != Some(file.bytes.as_slice()) {
            return Ok(false);
        }
        if self.git.is_staged_as_committed(&self.folder, file.name)? {
            return Ok(true);
        }
        let staged = self.git.staged_file(&self.folder, file.name)?;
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
    ) -> Result<Vec<String>, RepositoryLfsError> {
        self.git.read_head_into(&self.folder, index)?;
        self.git.renormalize_into(&self.folder, index, candidates)?;
        let converted = self.git.staged_paths_in(&self.folder, index)?;
        if !converted.is_empty() {
            self.git.commit_index(&self.folder, index, message)?;
        }
        Ok(converted)
    }
}
