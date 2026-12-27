//! Choosing a repository's local folder: the top folder of a git clone
//! whose remote is the repository, in its SSH or its HTTPS form. The choice
//! is recorded in `config.json`.

use std::fs;
use std::path::{Path, PathBuf};

use crate::config::{
    ConfigDocument, ConfigLock, ConfigReader, ConfigWriter, MachineConfig, Repository,
};
use crate::errors::{LocalFolderError, ProgramRunError, Refusal};
use crate::platforms::Platform;
use crate::sites::{site_kind_of_host, site_kind_takes_path};
use crate::system::GitOperator;

/// Returns the one form of a local folder's path that every spelling of the
/// folder shares: its canonical path, through every symbolic link and with
/// Windows's long names. A path that cannot be made canonical, as of a
/// folder that no longer exists, is returned as it is written.
pub fn canonical_folder(folder: &Path) -> PathBuf {
    fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf())
}

/// Returns whether a remote's address is a repository of a host. The
/// HTTPS, SSH and `git@host:` forms all count, with or without `.git`.
///
/// # Arguments
///
/// * `address` - The remote's address, as `git@github.com:owner/name.git`.
/// * `host` - The site's host, as `github.com`.
/// * `repository` - The repository, as its path on the site.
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

/// Returns the repository, as its path, that a remote's address names on a
/// site's host, or `None` for an address of another host, of no repository,
/// or of a path the host's kind does not take.
///
/// # Arguments
///
/// * `address` - The remote's address, as `git@github.com:owner/name.git`.
/// * `host` - The site's host, as `github.com`.
pub fn repository_of_remote(address: &str, host: &str) -> Option<String> {
    let (remote_host, _) = split_remote(address.trim())?;
    if !remote_host.eq_ignore_ascii_case(host) {
        return None;
    }
    let kind = site_kind_of_host(host)?;
    let path = remote_repository_of(address)?;
    let parts: Vec<&str> = path.split('/').collect();
    let is_path = parts.iter().all(|part| !part.is_empty());
    (is_path && site_kind_takes_path(kind, parts.len())).then_some(path)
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
/// * `repository` - The repository, as its path on the site.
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
    set_local_folder(&mut machine.document, host, repository, recorded);
    writer.write_document(&machine.document)?;
    Ok(())
}

/// Returns the repository of a site a folder is the local clone of: the
/// repository whose recorded local folder it is, else the first remote that
/// names a repository on a site's host. It returns `None` for neither.
///
/// # Arguments
///
/// * `document` - The configuration document, with the sites and the
///   recorded folders.
/// * `git` - The git that reads the folder's remotes.
/// * `folder` - The top folder of a working tree.
///
/// # Errors
///
/// Returns a [`ProgramRunError`] when git failed to read the remotes.
pub fn repository_of_folder(
    document: &ConfigDocument,
    git: &GitOperator,
    folder: &Path,
) -> Result<Option<FolderRepository>, ProgramRunError> {
    let canonical = canonical_folder(folder);
    let recorded = document
        .repositories
        .iter()
        .find(|record| record.folder == folder || canonical_folder(&record.folder) == canonical);
    if let Some(record) = recorded {
        return Ok(Some(FolderRepository {
            host: record.host.clone(),
            name: record.name.clone(),
            is_recorded: true,
        }));
    }
    for address in git.remote_addresses(folder)? {
        for site in &document.sites {
            if let Some(name) = repository_of_remote(&address, &site.host) {
                return Ok(Some(FolderRepository {
                    host: site.host.clone(),
                    name,
                    is_recorded: false,
                }));
            }
        }
    }
    Ok(None)
}

/// Sets a repository's local folder in a document, in place of a folder
/// recorded before for it.
///
/// # Arguments
///
/// * `repository` - The repository, as its path on the site.
pub(crate) fn set_local_folder(
    document: &mut ConfigDocument,
    host: &str,
    repository: &str,
    folder: PathBuf,
) {
    document
        .repositories
        .retain(|record| !(record.host == host && record.name.eq_ignore_ascii_case(repository)));
    document.repositories.push(Repository {
        host: host.to_owned(),
        name: repository.to_owned(),
        folder,
    });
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

/// The repository of a site a local folder is a clone of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderRepository {
    /// The site's host.
    pub host: String,
    /// The repository, as its path on the site.
    pub name: String,
    /// Whether `config.json` records the folder as its local folder.
    pub is_recorded: bool,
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
    fn a_folder_s_spellings_share_one_canonical_form() {
        let scratch = tempfile::tempdir().unwrap();
        let folder = scratch.path().join("atlas");
        fs::create_dir_all(&folder).unwrap();
        let canonical = fs::canonicalize(&folder).unwrap();
        assert_eq!(canonical_folder(&folder), canonical);
        assert_eq!(canonical_folder(&canonical), canonical);
        assert_eq!(
            canonical_folder(&folder.join("..").join("atlas")),
            canonical
        );
        #[cfg(unix)]
        {
            let link = scratch.path().join("link");
            std::os::unix::fs::symlink(scratch.path(), &link).unwrap();
            assert_eq!(canonical_folder(&link.join("atlas")), canonical);
        }
        let gone = scratch.path().join("gone");
        assert_eq!(canonical_folder(&gone), gone);
    }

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

    #[test]
    fn a_remote_names_its_repository_on_its_host() {
        for address in [
            "https://github.com/acme/atlas.git",
            "git@github.com:acme/atlas",
            "ssh://git@GitHub.com:22/acme/atlas.git/",
        ] {
            assert_eq!(
                repository_of_remote(address, "github.com").as_deref(),
                Some("acme/atlas"),
                "{address}"
            );
        }
        for address in [
            "https://gitlab.com/acme/atlas.git",
            "https://github.com/acme",
            "https://github.com/acme/atlas/tree/main",
            "/srv/git/acme/atlas.git",
        ] {
            assert_eq!(
                repository_of_remote(address, "github.com"),
                None,
                "{address}"
            );
        }
    }

    #[test]
    fn a_gitlab_remote_names_a_path_of_two_parts_or_more() {
        for (address, path) in [
            ("https://gitlab.com/group/project.git", "group/project"),
            ("git@gitlab.com:group/sub/project.git", "group/sub/project"),
            (
                "ssh://git@gitlab.com/a/b/c/d/e/project",
                "a/b/c/d/e/project",
            ),
        ] {
            assert_eq!(
                repository_of_remote(address, "gitlab.com").as_deref(),
                Some(path),
                "{address}"
            );
            assert!(is_remote_of(address, "gitlab.com", path), "{address}");
        }
        let deep = format!("https://gitlab.com/{}.git", ["part"; 22].join("/"));
        assert_eq!(repository_of_remote(&deep, "gitlab.com"), None);
        assert_eq!(
            repository_of_remote("https://github.com/group/sub/project.git", "github.com"),
            None
        );
        assert_eq!(
            repository_of_remote("https://gitlab.com/group//project.git", "gitlab.com"),
            None
        );
    }
}
