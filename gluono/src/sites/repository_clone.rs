//! Cloning a repository of a site into a folder under a parent the person
//! picks, over HTTPS with Gluono as git's credential helper. The new folder
//! becomes the repository's local folder, and `config.json` keeps the parent
//! for the next clone.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::thread;

use crate::config::{ConfigLock, ConfigReader, ConfigWriter, MachineConfig};
use crate::constants::{SITES_CLONE_REMOVE_ATTEMPTS, SITES_CLONE_REMOVE_PAUSE};
use crate::errors::{Refusal, RepositoryCloneError};
use crate::platforms::Platform;
use crate::sites::local_folder::set_local_folder;
use crate::system::GitOperator;

/// Returns the HTTPS address git clones a repository of a host from.
///
/// # Arguments
///
/// * `repository` - The repository, as `owner/name`.
pub fn https_clone_address(host: &str, repository: &str) -> String {
    format!("https://{host}/{repository}.git")
}

/// Clones a repository into a new folder named after it under `parent`,
/// records the folder as the repository's local folder and `parent` as the
/// last parent, and returns the folder. It returns `None` when `cancel`
/// stopped the clone. A clone that fails or is cancelled leaves no folder.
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
/// * `on_percent` - Called with the percentage done, from 0 to 100, each
///   time it grows.
/// * `cancel` - Stops the clone when it is set.
///
/// # Errors
///
/// * [`RepositoryCloneError::Refused`] with the code `folder_missing` for a
///   parent that is no folder, `folder_exists` when the clone's folder
///   exists, or `repository_unknown` for a repository with no name.
/// * [`RepositoryCloneError::Git`] when git failed, with its output.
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
    on_percent: &mut dyn FnMut(u8),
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
    let cloned = git.clone_repository(address, &folder, on_percent, cancel);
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
