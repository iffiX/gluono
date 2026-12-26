//! The LFS state of a repository: no LFS, the site's own LFS, or a storage.
//! It follows from the repository's `.lfsconfig`, the tracked patterns of
//! its attributes files and whether the site's LFS holds its objects.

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
    /// No storage, and either no tracked pattern or a site's LFS that holds
    /// none of the repository's objects.
    #[serde(rename = "none")]
    NoLfs {
        /// The tracked patterns, in git's order of the attributes files.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tracked_patterns: Vec<TrackedPattern>,
    },
    /// The site's own LFS: tracked patterns, no `.lfsconfig` address of the
    /// service, and a site's LFS that holds an object of the repository.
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
    /// patterns, before the site's LFS is asked: tracked patterns with no
    /// address of the service give site LFS.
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
            None if tracked_patterns.is_empty() => Self::NoLfs {
                tracked_patterns: Vec::new(),
            },
            None => Self::SiteLfs { tracked_patterns },
        }
    }

    /// Returns whether the state depends on the site's LFS: tracked
    /// patterns with no address of the service.
    pub fn is_site_lfs_read(&self) -> bool {
        matches!(self, Self::SiteLfs { .. })
    }

    /// Returns the state once the site's LFS is known, or `None` for the
    /// state unknown. A state that does not depend on the site's LFS stays.
    ///
    /// # Arguments
    ///
    /// * `is_held` - Whether the site's LFS holds an object of the
    ///   repository, or `None` when that is not known.
    pub fn with_site_objects(self, is_held: Option<bool>) -> Option<Self> {
        match (self, is_held) {
            (Self::SiteLfs { tracked_patterns }, Some(false)) => {
                Some(Self::NoLfs { tracked_patterns })
            }
            (Self::SiteLfs { .. }, None) => None,
            (state, _) => Some(state),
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

    /// Returns the tracked patterns.
    pub fn tracked_patterns(&self) -> &[TrackedPattern] {
        match self {
            Self::NoLfs { tracked_patterns }
            | Self::SiteLfs { tracked_patterns }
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

    fn none() -> LfsState {
        LfsState::NoLfs {
            tracked_patterns: Vec::new(),
        }
    }

    #[test]
    fn patterns_with_nothing_on_the_site_are_no_lfs_and_keep_their_patterns() {
        let read = LfsState::new(None, blend(), 23245);
        assert!(read.is_site_lfs_read());
        assert_eq!(
            read.clone().with_site_objects(Some(true)),
            Some(read.clone())
        );
        let none_held = read.clone().with_site_objects(Some(false)).unwrap();
        assert_eq!(
            none_held,
            LfsState::NoLfs {
                tracked_patterns: blend()
            }
        );
        assert_eq!(none_held.tracked_patterns(), blend());
        assert_eq!(read.with_site_objects(None), None);
        let stored = LfsState::new(Some(LFS_CONFIG), blend(), 23245);
        assert!(!stored.is_site_lfs_read());
        assert_eq!(stored.clone().with_site_objects(None), Some(stored));
        assert_eq!(none().with_site_objects(None), Some(none()));
        let json = serde_json::to_value(&none_held).unwrap();
        assert_eq!(json["lfs"], "none");
        assert_eq!(json["tracked_patterns"][0]["pattern"], "*.blend");
        let read_back: LfsState = serde_json::from_str(r#"{"lfs":"none"}"#).unwrap();
        assert_eq!(read_back, none());
    }

    #[test]
    fn the_three_states_follow_from_the_lfs_config_and_the_patterns() {
        assert_eq!(LfsState::new(None, Vec::new(), 23245), none());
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
        assert!(none().tracked_patterns().is_empty());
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
        assert_eq!(LfsState::new(Some(LFS_CONFIG), Vec::new(), 23246), none());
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
        assert_eq!(serde_json::to_value(none()).unwrap()["lfs"], "none");
    }
}
