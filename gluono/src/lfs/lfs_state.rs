//! The LFS state of a repository: no LFS, the site's own LFS, or a storage.
//! It follows from the repository's `.lfsconfig` and the tracked patterns of
//! its attributes files.

use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::constants::LFS_CONFIG_FILE_NAME;
use crate::errors::RepositoryLfsError;
use crate::lfs::{LfsAttributeFiles, LfsConfig, LfsStorageAddress, TrackedPattern};
use crate::system::GitOperator;

/// Returns a file's text, or `None` when it does not exist.
fn read_optional(path: &Path) -> io::Result<Option<String>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Returns the storage a local clone's `.lfsconfig` names through the
/// service, or `None` when it names none. It starts no git.
///
/// # Arguments
///
/// * `folder` - The clone's top folder.
/// * `named_port` - The port repositories name, 23246 under `--dev`.
///
/// # Errors
///
/// Returns the [`io::Error`] of a `.lfsconfig` that exists and cannot be
/// read.
pub fn read_folder_storage(
    folder: &Path,
    named_port: u16,
) -> io::Result<Option<LfsStorageAddress>> {
    let lfs_config = read_optional(&folder.join(LFS_CONFIG_FILE_NAME))?;
    Ok(lfs_config.and_then(|text| LfsConfig::parse(&text).storage_address(named_port)))
}

/// The LFS state of a repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "lfs", deny_unknown_fields)]
pub enum LfsState {
    /// No tracked pattern, and no storage.
    #[serde(rename = "none")]
    NoLfs,
    /// The site's own LFS: tracked patterns, and no `.lfsconfig` address of
    /// the service.
    #[serde(rename = "site")]
    SiteLfs {
        /// The tracked patterns, in git's order of the attributes files.
        tracked_patterns: Vec<TrackedPattern>,
    },
    /// A storage: `.lfsconfig` names it through the service.
    #[serde(rename = "storage")]
    Storage {
        /// The storage's name.
        storage: String,
        /// The repository's prefix in the storage.
        prefix: String,
        /// The tracked patterns, in git's order of the attributes files.
        tracked_patterns: Vec<TrackedPattern>,
    },
}

impl LfsState {
    /// Returns the state of a repository's `.lfsconfig` and tracked
    /// patterns.
    ///
    /// # Arguments
    ///
    /// * `lfs_config` - The text of `.lfsconfig`, or `None` without one.
    /// * `tracked_patterns` - The tracked patterns of every attributes file.
    /// * `named_port` - The port repositories name, 23246 under `--dev`.
    pub fn new(
        lfs_config: Option<&str>,
        tracked_patterns: Vec<TrackedPattern>,
        named_port: u16,
    ) -> Self {
        let address =
            lfs_config.and_then(|text| LfsConfig::parse(text).storage_address(named_port));
        match address {
            Some(address) => Self::Storage {
                storage: address.storage,
                prefix: address.prefix,
                tracked_patterns,
            },
            None if tracked_patterns.is_empty() => Self::NoLfs,
            None => Self::SiteLfs { tracked_patterns },
        }
    }

    /// Returns the state of a local clone: its working tree's `.lfsconfig`,
    /// and the tracked patterns of the attributes files git applies to it.
    ///
    /// # Arguments
    ///
    /// * `folder` - The clone's top folder.
    /// * `named_port` - The port repositories name, 23246 under `--dev`.
    ///
    /// # Errors
    ///
    /// * [`RepositoryLfsError::Git`] when git failed.
    /// * [`RepositoryLfsError::File`] when a file that exists cannot be read.
    pub fn read_folder(
        git: &GitOperator,
        folder: &Path,
        named_port: u16,
    ) -> Result<Self, RepositoryLfsError> {
        let path = folder.join(LFS_CONFIG_FILE_NAME);
        let lfs_config =
            read_optional(&path).map_err(|source| RepositoryLfsError::File { path, source })?;
        let tracked_patterns = LfsAttributeFiles::read(git, folder)?.tracked_patterns();
        Ok(Self::new(
            lfs_config.as_deref(),
            tracked_patterns,
            named_port,
        ))
    }

    /// Returns the tracked patterns, none for no LFS.
    pub fn tracked_patterns(&self) -> &[TrackedPattern] {
        match self {
            Self::NoLfs => &[],
            Self::SiteLfs { tracked_patterns }
            | Self::Storage {
                tracked_patterns, ..
            } => tracked_patterns,
        }
    }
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

    const LFS_CONFIG: &str = "[lfs]\n\turl = http://127.0.0.1:23245/s/r2-main/acme/atlas\n";

    fn blend() -> Vec<TrackedPattern> {
        vec![TrackedPattern::top("*.blend")]
    }

    #[test]
    fn the_three_states_follow_from_the_lfs_config_and_the_patterns() {
        assert_eq!(LfsState::new(None, Vec::new(), 23245), LfsState::NoLfs);
        assert_eq!(
            LfsState::new(None, blend(), 23245),
            LfsState::SiteLfs {
                tracked_patterns: blend()
            }
        );
        let state = LfsState::new(Some(LFS_CONFIG), blend(), 23245);
        assert_eq!(
            state,
            LfsState::Storage {
                storage: "r2-main".to_owned(),
                prefix: "acme/atlas".to_owned(),
                tracked_patterns: blend(),
            }
        );
        assert_eq!(state.tracked_patterns(), blend());
        assert!(LfsState::NoLfs.tracked_patterns().is_empty());
    }

    #[test]
    fn an_lfs_config_of_another_server_leaves_the_patterns_to_decide() {
        let other = "[lfs]\n\turl = https://lfs.example.com/acme/atlas\n";
        assert_eq!(
            LfsState::new(Some(other), blend(), 23245),
            LfsState::SiteLfs {
                tracked_patterns: blend()
            }
        );
        assert_eq!(
            LfsState::new(Some(LFS_CONFIG), Vec::new(), 23246),
            LfsState::NoLfs
        );
    }

    #[test]
    fn a_folder_s_storage_is_read_from_its_lfs_config_alone() {
        let scratch = tempfile::tempdir().unwrap();
        let folder = scratch.path();
        assert_eq!(read_folder_storage(folder, 23245).unwrap(), None);
        fs::write(folder.join(".lfsconfig"), LFS_CONFIG).unwrap();
        let address = read_folder_storage(folder, 23245).unwrap().unwrap();
        assert_eq!(
            (address.storage.as_str(), address.prefix.as_str()),
            ("r2-main", "acme/atlas")
        );
        assert_eq!(read_folder_storage(folder, 23246).unwrap(), None);
    }

    #[test]
    fn the_state_serializes_as_the_page_names_it() {
        let state = LfsState::new(Some(LFS_CONFIG), blend(), 23245);
        let json = serde_json::to_value(&state).unwrap();
        assert_eq!(json["lfs"], "storage");
        assert_eq!(json["storage"], "r2-main");
        assert_eq!(json["prefix"], "acme/atlas");
        assert_eq!(json["tracked_patterns"][0]["file"], ".gitattributes");
        assert_eq!(
            serde_json::to_value(LfsState::NoLfs).unwrap()["lfs"],
            "none"
        );
    }
}
