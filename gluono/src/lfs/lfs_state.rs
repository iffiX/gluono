//! The LFS state of a repository: no LFS, the site's own LFS, or a storage.
//! It follows from the repository's `.lfsconfig` and `.gitattributes`.

use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::constants::{LFS_ATTRIBUTES_FILE_NAME, LFS_CONFIG_FILE_NAME};
use crate::lfs::{LfsConfig, parse_tracked_patterns};

/// Returns a file's text, or `None` when it does not exist.
fn read_optional(path: &Path) -> io::Result<Option<String>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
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
        /// The tracked patterns, in the order of `.gitattributes`.
        tracked_patterns: Vec<String>,
    },
    /// A storage: `.lfsconfig` names it through the service.
    #[serde(rename = "storage")]
    Storage {
        /// The storage's name.
        storage: String,
        /// The repository's prefix in the storage.
        prefix: String,
        /// The tracked patterns, in the order of `.gitattributes`.
        tracked_patterns: Vec<String>,
    },
}

impl LfsState {
    /// Returns the state of a repository's two files.
    ///
    /// # Arguments
    ///
    /// * `lfs_config` - The text of `.lfsconfig`, or `None` without one.
    /// * `git_attributes` - The text of `.gitattributes`, or `None` without
    ///   one.
    /// * `service_port` - The service's port, 23246 under `--dev`.
    pub fn from_files(
        lfs_config: Option<&str>,
        git_attributes: Option<&str>,
        service_port: u16,
    ) -> Self {
        let tracked_patterns = git_attributes
            .map(parse_tracked_patterns)
            .unwrap_or_default();
        let address =
            lfs_config.and_then(|text| LfsConfig::parse(text).storage_address(service_port));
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

    /// Returns the state of a local clone, from the two files of its working
    /// tree.
    ///
    /// # Arguments
    ///
    /// * `service_port` - The service's port, 23246 under `--dev`.
    ///
    /// # Errors
    ///
    /// Returns the [`io::Error`] of a file that exists and cannot be read.
    pub fn read_folder(folder: &Path, service_port: u16) -> io::Result<Self> {
        let lfs_config = read_optional(&folder.join(LFS_CONFIG_FILE_NAME))?;
        let git_attributes = read_optional(&folder.join(LFS_ATTRIBUTES_FILE_NAME))?;
        Ok(Self::from_files(
            lfs_config.as_deref(),
            git_attributes.as_deref(),
            service_port,
        ))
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
    const GIT_ATTRIBUTES: &str = "*.blend filter=lfs diff=lfs merge=lfs -text\n";

    #[test]
    fn the_three_states_follow_from_the_two_files() {
        assert_eq!(LfsState::from_files(None, None, 23245), LfsState::NoLfs);
        assert_eq!(
            LfsState::from_files(None, Some("*.sh text\n"), 23245),
            LfsState::NoLfs
        );
        assert_eq!(
            LfsState::from_files(None, Some(GIT_ATTRIBUTES), 23245),
            LfsState::SiteLfs {
                tracked_patterns: vec!["*.blend".to_owned()]
            }
        );
        assert_eq!(
            LfsState::from_files(Some(LFS_CONFIG), Some(GIT_ATTRIBUTES), 23245),
            LfsState::Storage {
                storage: "r2-main".to_owned(),
                prefix: "acme/atlas".to_owned(),
                tracked_patterns: vec!["*.blend".to_owned()],
            }
        );
    }

    #[test]
    fn an_lfs_config_of_another_server_leaves_the_patterns_to_decide() {
        let other = "[lfs]\n\turl = https://lfs.example.com/acme/atlas\n";
        assert_eq!(
            LfsState::from_files(Some(other), Some(GIT_ATTRIBUTES), 23245),
            LfsState::SiteLfs {
                tracked_patterns: vec!["*.blend".to_owned()]
            }
        );
        assert_eq!(
            LfsState::from_files(Some(LFS_CONFIG), None, 23246),
            LfsState::NoLfs
        );
    }

    #[test]
    fn a_folder_is_read_from_its_working_tree() {
        let scratch = tempfile::tempdir().unwrap();
        let folder = scratch.path();
        assert_eq!(
            LfsState::read_folder(folder, 23245).unwrap(),
            LfsState::NoLfs
        );
        fs::write(folder.join(".gitattributes"), GIT_ATTRIBUTES).unwrap();
        assert!(matches!(
            LfsState::read_folder(folder, 23245).unwrap(),
            LfsState::SiteLfs { .. }
        ));
        fs::write(folder.join(".lfsconfig"), LFS_CONFIG).unwrap();
        assert!(matches!(
            LfsState::read_folder(folder, 23245).unwrap(),
            LfsState::Storage { .. }
        ));
    }

    #[test]
    fn the_state_serializes_as_the_page_names_it() {
        let state = LfsState::from_files(Some(LFS_CONFIG), Some(GIT_ATTRIBUTES), 23245);
        let json = serde_json::to_value(&state).unwrap();
        assert_eq!(json["lfs"], "storage");
        assert_eq!(json["storage"], "r2-main");
        assert_eq!(json["prefix"], "acme/atlas");
        assert_eq!(
            serde_json::to_value(LfsState::NoLfs).unwrap()["lfs"],
            "none"
        );
    }
}
