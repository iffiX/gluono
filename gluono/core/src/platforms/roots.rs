//! The directories Gluono writes about itself under.

use std::path::{Path, PathBuf};

use crate::constants::{PLATFORM_CACHE_DIR_NAME, PLATFORM_STATE_DIR_NAME};

/// The directories Gluono writes about itself under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Roots {
    /// The configuration root: `config.json` and `secrets.json`.
    pub config_root: PathBuf,
    /// The state root: the logs and the running service's lock.
    pub state_root: PathBuf,
    /// The cache root: what Gluono fetches again when it is lost.
    pub cache_root: PathBuf,
}

impl Roots {
    /// Returns the roots under `--dev`, all inside one directory.
    ///
    /// # Arguments
    ///
    /// * `dev_root` - The directory: `gluono_dev_root/` of the checkout, or
    ///   `GLUONO_DEV_ROOT`.
    pub fn dev(dev_root: &Path) -> Self {
        Self {
            config_root: dev_root.to_path_buf(),
            state_root: dev_root.join(PLATFORM_STATE_DIR_NAME),
            cache_root: dev_root.join(PLATFORM_CACHE_DIR_NAME),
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

    #[test]
    fn every_dev_root_is_inside_the_dev_directory() {
        let scratch = tempfile::tempdir().unwrap();
        let dev_root = scratch.path().join("gluono_dev_root");
        let roots = Roots::dev(&dev_root);
        assert_eq!(roots.config_root, dev_root);
        assert_eq!(roots.state_root, dev_root.join("state"));
        assert_eq!(roots.cache_root, dev_root.join("cache"));
    }
}
