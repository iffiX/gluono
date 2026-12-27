//! Cloning a repository of a site into a folder under a parent the person
//! picks, over HTTPS with Gluono as git's credential helper, then the
//! download of its LFS files as a step of its own, which a later run
//! continues when it did not end. The new folder becomes the repository's
//! local folder, and `config.json` keeps the parent for the next clone.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::SystemTime;

use crate::config::{ConfigLock, ConfigReader, ConfigWriter, MachineConfig};
use crate::constants::{SITES_CLONE_REMOVE_ATTEMPTS, SITES_CLONE_REMOVE_PAUSE};
use crate::errors::{GitCommandError, Refusal, RepositoryCloneError};
use crate::lfs::{
    LfsAttributeFiles, clear_download_unfinished, incomplete_names, is_download_unfinished,
    mark_download_unfinished, remove_left_downloads,
};
use crate::platforms::Platform;
use crate::sites::local_folder::{canonical_folder, set_local_folder};
use crate::sites::local_folder_of;
use crate::system::{GitLfsProgress, GitOperator};

/// Returns the HTTPS address git clones a repository of a host from.
///
/// # Arguments
///
/// * `repository` - The repository, as `owner/name`.
pub fn https_clone_address(host: &str, repository: &str) -> String {
    format!("https://{host}/{repository}.git")
}

/// Clones a repository into a new folder named after it under `parent`,
/// with the pointers of its LFS files, records the folder as the
/// repository's local folder and `parent` as the last parent, then
/// downloads its LFS files when it tracks patterns. A failed or cancelled
/// clone leaves no folder. A download that fails or is cancelled keeps the
/// folder, with the record that it has not ended: the folder is a whole
/// clone with pointers checked out, and git-lfs keeps every object it
/// fetched. A clone into the recorded local folder of the same repository
/// whose download has not ended continues that download, as
/// [`continue_clone`].
///
/// # Arguments
///
/// * `platform` - Creates the secrets file owner-only when it is missing,
///   and tells the files a running process holds open.
/// * `git` - The git that clones.
/// * `host` - The repository's site's host.
/// * `repository` - The repository, as `owner/name`.
/// * `address` - The address git clones from, as [`https_clone_address`]
///   returns it.
/// * `parent` - The folder the clone's folder goes into.
/// * `on_event` - Called with each step's start, the percentage of git's
///   clone each time it grows, and each progress line of the download.
/// * `cancel` - Stops the clone when it is set.
///
/// # Errors
///
/// * [`RepositoryCloneError::Refused`] with the code `folder_missing` for a
///   parent that is no folder, `folder_exists` when the clone's folder
///   exists and is no clone to continue, or `repository_unknown` for a
///   repository with no name.
/// * [`RepositoryCloneError::Git`] when git failed, with its output.
/// * [`RepositoryCloneError::Remove`] when the folder of a failed or
///   cancelled clone could not be removed.
/// * [`RepositoryCloneError::Record`] when the record of the download
///   could not be written or removed.
/// * [`RepositoryCloneError::Config`] or [`RepositoryCloneError::Lock`]
///   when `config.json` could not be read or written.
#[allow(clippy::too_many_arguments)] // Each value is one fact of the clone the caller holds.
pub fn clone_repository(
    config_root: &Path,
    platform: &dyn Platform,
    git: &GitOperator,
    host: &str,
    repository: &str,
    address: &str,
    parent: &Path,
    on_event: &mut dyn FnMut(RepositoryCloneEvent),
    cancel: &AtomicBool,
) -> Result<RepositoryCloned, RepositoryCloneError> {
    if !parent.is_dir() {
        return Err(Refusal::folder_missing(parent).into());
    }
    let parent = std::path::absolute(parent).unwrap_or_else(|_| parent.to_path_buf());
    let folder = clone_folder(&parent, repository)?;
    if fs::symlink_metadata(&folder).is_ok() {
        if is_clone_to_continue(config_root, host, repository, &folder)? {
            return continue_clone(platform, git, &folder, on_event, cancel);
        }
        return Err(Refusal::folder_exists(&folder).into());
    }
    on_event(RepositoryCloneEvent::Started(RepositoryCloneStep::Clone));
    let mut on_percent = |percent| on_event(RepositoryCloneEvent::Percent(percent));
    let cloned = git.clone_repository(address, &folder, &mut on_percent, cancel);
    if !matches!(cloned, Ok(true)) {
        remove_folder(&folder)?;
    }
    if !cloned? {
        return Ok(RepositoryCloned::Cancelled);
    }
    let has_download = has_tracked_patterns(git, &folder);
    if has_download {
        mark_download_unfinished(&folder)
            .map_err(|(path, source)| RepositoryCloneError::Record { path, source })?;
    }
    let lock = ConfigLock::acquire(config_root).map_err(RepositoryCloneError::Lock)?;
    let reader = ConfigReader::new(config_root);
    let writer = ConfigWriter::new(config_root, platform);
    let mut machine = MachineConfig::open_in_lock(&reader, &writer, &lock)?;
    set_local_folder(&mut machine.document, host, repository, folder.clone());
    machine.document.clone_parent = Some(parent);
    writer.write_document(&machine.document)?;
    drop(lock);
    if !has_download {
        return Ok(RepositoryCloned::Done(folder));
    }
    download(platform, git, &folder, on_event, cancel)
}

/// Continues the download of a clone's LFS files that has not ended: git-lfs
/// fetches the objects the clone lacks and checks them out, and the record
/// is removed at the end. A failure or a cancel keeps the record.
///
/// # Arguments
///
/// * `platform` - Tells the files a running process holds open.
/// * `git` - The git whose git-lfs downloads.
/// * `folder` - The clone's folder.
/// * `on_event` - Called with the download's start and each progress line.
/// * `cancel` - Stops the download when it is set.
///
/// # Errors
///
/// * [`RepositoryCloneError::Refused`] with the code `folder_missing` for a
///   folder that is gone.
/// * [`RepositoryCloneError::Record`] when the record could not be removed.
pub fn continue_clone(
    platform: &dyn Platform,
    git: &GitOperator,
    folder: &Path,
    on_event: &mut dyn FnMut(RepositoryCloneEvent),
    cancel: &AtomicBool,
) -> Result<RepositoryCloned, RepositoryCloneError> {
    if !folder.is_dir() {
        return Err(Refusal::folder_missing(folder).into());
    }
    download(platform, git, folder, on_event, cancel)
}

/// Returns the folder a clone of a repository goes into under a parent: the
/// repository's name.
///
/// # Errors
///
/// Returns a [`Refusal`] with the code `repository_unknown` for a
/// repository with no name.
pub fn clone_folder(parent: &Path, repository: &str) -> Result<PathBuf, Refusal> {
    repository
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty() && *name != "." && *name != "..")
        .map(|name| parent.join(name))
        .ok_or_else(Refusal::repository_unknown)
}

/// Returns whether a folder is the recorded local folder of a repository
/// whose download of LFS files has not ended.
fn is_clone_to_continue(
    config_root: &Path,
    host: &str,
    repository: &str,
    folder: &Path,
) -> Result<bool, RepositoryCloneError> {
    if !is_download_unfinished(folder) {
        return Ok(false);
    }
    let document = ConfigReader::new(config_root)
        .read_document()?
        .unwrap_or_default();
    Ok(
        local_folder_of(&document.repositories, host, repository).is_some_and(|recorded| {
            recorded == folder || canonical_folder(recorded) == canonical_folder(folder)
        }),
    )
}

/// Downloads a clone's LFS files, brings the index's record of the files
/// git-lfs wrote up to date however the download ended, and removes the
/// record that the download has not ended when it ends. A download that
/// stopped has the downloads in progress its git-lfs left removed.
fn download(
    platform: &dyn Platform,
    git: &GitOperator,
    folder: &Path,
    on_event: &mut dyn FnMut(RepositoryCloneEvent),
    cancel: &AtomicBool,
) -> Result<RepositoryCloned, RepositoryCloneError> {
    let before = incomplete_names(folder);
    on_event(RepositoryCloneEvent::Started(RepositoryCloneStep::Download));
    let pulled = git.lfs_pull(
        folder,
        &mut |progress| on_event(RepositoryCloneEvent::Transfer(progress)),
        cancel,
    );
    if !matches!(pulled, Ok(true)) {
        remove_left_downloads(platform, folder, &before, SystemTime::now());
    }
    // git-lfs brings the index up to date at its end alone. A failed refresh
    // leaves git status naming files whose bytes are right.
    let _ = git.refresh_index(folder);
    let folder = folder.to_path_buf();
    match pulled {
        Ok(true) => {
            clear_download_unfinished(&folder)
                .map_err(|(path, source)| RepositoryCloneError::Record { path, source })?;
            Ok(RepositoryCloned::Done(folder))
        }
        Ok(false) => Ok(RepositoryCloned::DownloadStopped {
            folder,
            failure: None,
        }),
        Err(error) => Ok(RepositoryCloned::DownloadStopped {
            folder,
            failure: Some(error),
        }),
    }
}

/// Returns whether a clone's attributes files track a pattern. A clone whose
/// files cannot be read counts as one that does.
fn has_tracked_patterns(git: &GitOperator, folder: &Path) -> bool {
    LfsAttributeFiles::read(git, folder).map_or(true, |files| !files.tracked_patterns().is_empty())
}

/// Removes the folder of a clone that did not finish, when it exists. A
/// removal that fails is tried again after a pause, up to a count.
fn remove_folder(folder: &Path) -> Result<(), RepositoryCloneError> {
    let mut attempt = 1;
    loop {
        match fs::remove_dir_all(folder) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                if attempt >= SITES_CLONE_REMOVE_ATTEMPTS {
                    return Err(RepositoryCloneError::Remove {
                        path: folder.to_path_buf(),
                        source: error,
                    });
                }
                attempt += 1;
                thread::sleep(SITES_CLONE_REMOVE_PAUSE);
            }
            _ => return Ok(()),
        }
    }
}

/// A step of a clone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RepositoryCloneStep {
    /// git's clone, with the pointers of the LFS files.
    Clone,
    /// The download of the LFS files, as `git lfs pull`.
    Download,
}

impl RepositoryCloneStep {
    /// Returns the step's name, as the state document writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Clone => "clone",
            Self::Download => "download",
        }
    }
}

/// How a clone, or the continue of its download, ended.
#[derive(Debug)]
pub enum RepositoryCloned {
    /// The clone and the download of its LFS files ended, in this folder.
    Done(PathBuf),
    /// The cancel stopped git's clone, and no folder is left.
    Cancelled,
    /// The download of the LFS files failed, or the cancel stopped it. The
    /// folder is the repository's local folder, with the record that its
    /// download has not ended.
    DownloadStopped {
        /// The clone's folder.
        folder: PathBuf,
        /// The failure of git-lfs, or `None` for a cancel.
        failure: Option<GitCommandError>,
    },
}

/// An event of a clone, passed to the caller as it happens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepositoryCloneEvent {
    /// A step started.
    Started(RepositoryCloneStep),
    /// The percentage git's clone is at, from 0 to 100, each time it grows.
    Percent(u8),
    /// A progress line of the download.
    Transfer(GitLfsProgress),
}
