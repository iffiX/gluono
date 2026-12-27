//! Cloning a repository of a site into a folder under a parent the person
//! picks, over HTTPS with Gluono as git's credential helper, then the
//! download of its LFS files as a step of its own. The new folder becomes
//! the repository's local folder, and `config.json` keeps the parent for the
//! next clone.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::thread;

use crate::config::{ConfigLock, ConfigReader, ConfigWriter, MachineConfig};
use crate::constants::{SITES_CLONE_REMOVE_ATTEMPTS, SITES_CLONE_REMOVE_PAUSE};
use crate::errors::{Refusal, RepositoryCloneError};
use crate::lfs::LfsAttributeFiles;
use crate::platforms::Platform;
use crate::sites::local_folder::set_local_folder;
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
/// with the pointers of its LFS files, then downloads its LFS files when it
/// tracks patterns. It records the folder as the repository's local folder
/// and `parent` as the last parent, and returns the folder. It returns
/// `None` when `cancel` stopped the clone. A clone that fails or is
/// cancelled in either step leaves no folder.
///
/// # Arguments
///
/// * `platform` - Creates the secrets file owner-only when it is missing.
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
///   exists, or `repository_unknown` for a repository with no name.
/// * [`RepositoryCloneError::Git`] when git or git-lfs failed, with its
///   output.
/// * [`RepositoryCloneError::Remove`] when the folder of a failed or
///   cancelled clone could not be removed.
/// * [`RepositoryCloneError::Config`] or [`RepositoryCloneError::Lock`]
///   when `config.json` could not be written.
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
) -> Result<Option<PathBuf>, RepositoryCloneError> {
    if !parent.is_dir() {
        return Err(Refusal::folder_missing(parent).into());
    }
    let parent = std::path::absolute(parent).unwrap_or_else(|_| parent.to_path_buf());
    let name = repository
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty() && *name != "." && *name != "..")
        .ok_or_else(Refusal::repository_unknown)?;
    let folder = parent.join(name);
    if fs::symlink_metadata(&folder).is_ok() {
        return Err(Refusal::folder_exists(&folder).into());
    }
    on_event(RepositoryCloneEvent::Started(RepositoryCloneStep::Clone));
    let mut on_percent = |percent| on_event(RepositoryCloneEvent::Percent(percent));
    let cloned = git
        .clone_repository(address, &folder, &mut on_percent, cancel)
        .and_then(|is_cloned| {
            if !is_cloned || !has_tracked_patterns(git, &folder) {
                return Ok(is_cloned);
            }
            on_event(RepositoryCloneEvent::Started(RepositoryCloneStep::Download));
            git.lfs_pull(
                &folder,
                &mut |progress| on_event(RepositoryCloneEvent::Transfer(progress)),
                cancel,
            )
        });
    if !matches!(cloned, Ok(true)) {
        remove_folder(&folder)?;
    }
    if !cloned? {
        return Ok(None);
    }
    let lock = ConfigLock::acquire(config_root).map_err(RepositoryCloneError::Lock)?;
    let reader = ConfigReader::new(config_root);
    let writer = ConfigWriter::new(config_root, platform);
    let mut machine = MachineConfig::open_in_lock(&reader, &writer, &lock)?;
    set_local_folder(&mut machine.document, host, repository, folder.clone());
    machine.document.clone_parent = Some(parent);
    writer.write_document(&machine.document)?;
    Ok(Some(folder))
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
