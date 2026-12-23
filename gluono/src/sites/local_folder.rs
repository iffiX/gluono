//! Choosing a repository's local folder: the top folder of a git clone
//! whose remote is the repository, in its SSH or its HTTPS form. The choice
//! is recorded in `config.json`.

use std::fs;
use std::path::Path;

use crate::config::{ConfigLock, ConfigReader, ConfigWriter, MachineConfig, Repository};
use crate::errors::{LocalFolderError, Refusal};
use crate::platforms::Platform;
use crate::system::GitOperator;

/// Returns whether a remote's address is a repository of a host. The
/// HTTPS, SSH and `git@host:` forms all count, with or without `.git`.
///
/// # Arguments
///
/// * `address` - The remote's address, as `git@github.com:owner/name.git`.
/// * `host` - The site's host, as `github.com`.
/// * `repository` - The repository, as `owner/name`.
pub fn is_remote_of(address: &str, host: &str, repository: &str) -> bool {
    let Some((remote_host, path)) = split_remote(address.trim()) else {
        return false;
    };
    let path = path.trim_matches('/');
    let path = path
        .strip_suffix(".git")
        .unwrap_or(path)
        .trim_end_matches('/');
    remote_host.eq_ignore_ascii_case(host) && path.eq_ignore_ascii_case(repository)
}

/// Returns the repository a remote's address names on its host, as
/// `owner/name` without `.git`, or `None` for a local path. The HTTPS, SSH
/// and `git@host:` forms all count.
pub fn remote_repository_of(address: &str) -> Option<String> {
    let (_, path) = split_remote(address.trim())?;
    let path = path.trim_matches('/');
    let path = path
        .strip_suffix(".git")
        .unwrap_or(path)
        .trim_end_matches('/');
    (!path.is_empty()).then(|| path.to_owned())
}

/// Checks that a folder is a clone of a repository, and records it as the
/// repository's local folder in `config.json`. A folder recorded before for
/// the repository is replaced.
///
/// # Arguments
///
/// * `platform` - Creates the secrets file owner-only when it is missing.
/// * `git` - The git that reads the folder's repository.
/// * `host` - The repository's site's host.
/// * `repository` - The repository, as `owner/name`.
/// * `folder` - The folder the person chose.
///
/// # Errors
///
/// * [`LocalFolderError::Refused`] with the code `folder_missing`,
///   `folder_not_repository` or `folder_remote_mismatch`, for the check that
///   failed.
/// * [`LocalFolderError::Git`] when git failed to run.
/// * [`LocalFolderError::Config`] or [`LocalFolderError::Lock`] when
///   `config.json` cannot be written.
pub fn choose_local_folder(
    config_root: &Path,
    platform: &dyn Platform,
    git: &GitOperator,
    host: &str,
    repository: &str,
    folder: &Path,
) -> Result<(), LocalFolderError> {
    let canonical = fs::canonicalize(folder)
        .ok()
        .filter(|canonical| canonical.is_dir())
        .ok_or_else(|| Refusal::folder_missing(folder))?;
    let top_level = git
        .top_level(&canonical)?
        .and_then(|top_level| fs::canonicalize(top_level).ok());
    if top_level.as_ref() != Some(&canonical) {
        return Err(Refusal::folder_not_repository(folder).into());
    }
    let is_clone = git
        .remote_addresses(&canonical)?
        .iter()
        .any(|address| is_remote_of(address, host, repository));
    if !is_clone {
        return Err(Refusal::folder_remote_mismatch(folder, repository).into());
    }
    let recorded = std::path::absolute(folder).unwrap_or(canonical);
    let lock = ConfigLock::acquire(config_root).map_err(LocalFolderError::Lock)?;
    let reader = ConfigReader::new(config_root);
    let writer = ConfigWriter::new(config_root, platform);
    let mut machine = MachineConfig::open_in_lock(&reader, &writer, &lock)?;
    machine
        .document
        .repositories
        .retain(|record| !(record.host == host && record.name.eq_ignore_ascii_case(repository)));
    machine.document.repositories.push(Repository {
        host: host.to_owned(),
        name: repository.to_owned(),
        folder: recorded,
    });
    writer.write_document(&machine.document)?;
    Ok(())
}

/// Returns the host and the path of a remote's address, or `None` for a
/// local path.
fn split_remote(address: &str) -> Option<(&str, &str)> {
    let (authority, path) = match address.split_once("://") {
        Some((_, rest)) => rest.split_once('/')?,
        None => {
            let (authority, path) = address.split_once(':')?;
            if authority.contains('/') || authority.contains('\\') {
                return None;
            }
            (authority, path)
        }
    };
    let host_and_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = host_and_port.split(':').next()?;
    (!host.is_empty()).then_some((host, path))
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

    #[test]
    fn the_https_and_ssh_forms_of_a_repository_count() {
        for address in [
            "https://github.com/acme/atlas.git",
            "https://github.com/acme/atlas",
            "https://github.com/acme/atlas/",
            "https://someone@github.com/Acme/Atlas.git",
            "http://github.com:443/acme/atlas.git",
            "git@github.com:acme/atlas.git",
            "git@github.com:/acme/atlas",
            "github.com:acme/atlas.git",
            "ssh://git@github.com/acme/atlas.git",
            "ssh://git@github.com:22/acme/atlas",
            "git://GitHub.com/acme/atlas.git",
        ] {
            assert!(
                is_remote_of(address, "github.com", "acme/atlas"),
                "{address}"
            );
        }
    }

    #[test]
    fn the_repository_of_a_remote_is_read_from_each_form() {
        for address in [
            "https://github.com/acme/atlas.git",
            "git@github.com:acme/atlas",
            "ssh://git@cnb.cool:22/acme/atlas.git/",
        ] {
            assert_eq!(
                remote_repository_of(address).as_deref(),
                Some("acme/atlas"),
                "{address}"
            );
        }
        for address in ["/srv/git/acme/atlas.git", "file:///srv/acme/atlas.git", ""] {
            assert_eq!(remote_repository_of(address), None, "{address}");
        }
    }

    #[test]
    fn another_repository_host_or_a_local_path_does_not_count() {
        for address in [
            "https://github.com/acme/atlas-assets.git",
            "https://github.com/other/atlas.git",
            "https://gitlab.com/acme/atlas.git",
            "git@gitlab.com:acme/atlas.git",
            "https://github.com/acme/atlas/tree/main",
            "/srv/git/acme/atlas.git",
            "./acme:atlas",
            "C:\\repos\\atlas",
            "file:///srv/acme/atlas.git",
            "",
        ] {
            assert!(
                !is_remote_of(address, "github.com", "acme/atlas"),
                "{address}"
            );
        }
    }
}
