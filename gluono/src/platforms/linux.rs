//! Linux: the roots under the XDG base directories.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use crate::constants::{ENV_HOME, PLATFORM_LINUX_DIR_NAME};
use crate::errors::Refusal;
use crate::platforms::{Platform, PlatformEnvironment, Roots, unix};

/// Linux.
#[derive(Debug, Clone)]
pub struct LinuxPlatform {
    environment: PlatformEnvironment,
}

impl LinuxPlatform {
    /// Returns Linux with the environment's values.
    pub fn new(environment: PlatformEnvironment) -> Self {
        Self { environment }
    }

    /// Returns `<base>/gluono`, the base being an absolute XDG directory or
    /// the home directory's default for it.
    fn xdg_root(&self, xdg_home: Option<&PathBuf>, default: &[&str]) -> Result<PathBuf, Refusal> {
        let base = match xdg_home.filter(|path| path.is_absolute()) {
            Some(path) => path.clone(),
            None => {
                let home = self
                    .environment
                    .home
                    .as_ref()
                    .ok_or_else(|| Refusal::home_unknown(ENV_HOME))?;
                default
                    .iter()
                    .fold(home.clone(), |path, part| path.join(part))
            }
        };
        Ok(base.join(PLATFORM_LINUX_DIR_NAME))
    }
}

impl Platform for LinuxPlatform {
    fn roots(&self) -> Result<Roots, Refusal> {
        let environment = &self.environment;
        Ok(Roots {
            config_root: self.xdg_root(environment.xdg_config_home.as_ref(), &[".config"])?,
            state_root: self.xdg_root(environment.xdg_state_home.as_ref(), &[".local", "state"])?,
            cache_root: self.xdg_root(environment.xdg_cache_home.as_ref(), &[".cache"])?,
        })
    }

    fn create_owner_only(&self, path: &Path) -> io::Result<File> {
        unix::create_owner_only(path)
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
    use crate::errors::RefusalCode;

    #[test]
    fn the_roots_follow_the_home_directory() {
        let scratch = tempfile::tempdir().unwrap();
        let home = scratch.path().join("home");
        let platform = LinuxPlatform::new(PlatformEnvironment {
            home: Some(home.clone()),
            ..PlatformEnvironment::default()
        });
        let roots = platform.roots().unwrap();
        assert_eq!(roots.config_root, home.join(".config/gluono"));
        assert_eq!(roots.state_root, home.join(".local/state/gluono"));
        assert_eq!(roots.cache_root, home.join(".cache/gluono"));
    }

    #[test]
    fn the_roots_follow_absolute_xdg_directories() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = LinuxPlatform::new(PlatformEnvironment {
            home: Some(scratch.path().join("home")),
            xdg_config_home: Some(scratch.path().join("config")),
            xdg_state_home: Some(scratch.path().join("state")),
            xdg_cache_home: Some(PathBuf::from("relative/cache")),
            ..PlatformEnvironment::default()
        });
        let roots = platform.roots().unwrap();
        assert_eq!(roots.config_root, scratch.path().join("config/gluono"));
        assert_eq!(roots.state_root, scratch.path().join("state/gluono"));
        assert_eq!(roots.cache_root, scratch.path().join("home/.cache/gluono"));
    }

    #[test]
    fn no_home_is_refused() {
        let platform = LinuxPlatform::new(PlatformEnvironment::default());
        let refusal = platform.roots().unwrap_err();
        assert_eq!(refusal.code(), RefusalCode::HomeUnknown);
        assert_eq!(refusal.parameters(), &[("variable", "HOME".to_owned())]);
    }
}
