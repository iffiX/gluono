//! macOS: the roots under `~/Library`.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use crate::constants::{ENV_HOME, PLATFORM_TITLE_DIR_NAME};
use crate::errors::Refusal;
use crate::platforms::{Platform, PlatformEnvironment, Roots, unix};
use crate::system::PackageManagerKind;

/// macOS.
#[derive(Debug, Clone)]
pub struct MacosPlatform {
    environment: PlatformEnvironment,
}

impl MacosPlatform {
    /// Returns macOS with the environment's values.
    pub fn new(environment: PlatformEnvironment) -> Self {
        Self { environment }
    }

    /// Returns `~/Library/<parts>/Gluono`.
    fn library_root(home: &Path, parts: &[&str]) -> PathBuf {
        parts
            .iter()
            .fold(home.join("Library"), |path, part| path.join(part))
            .join(PLATFORM_TITLE_DIR_NAME)
    }
}

impl Platform for MacosPlatform {
    fn roots(&self) -> Result<Roots, Refusal> {
        let home = self
            .environment
            .home
            .as_ref()
            .ok_or_else(|| Refusal::home_unknown(ENV_HOME))?;
        Ok(Roots {
            config_root: Self::library_root(home, &["Application Support"]),
            state_root: Self::library_root(home, &["Logs"]),
            cache_root: Self::library_root(home, &["Caches"]),
        })
    }

    fn create_owner_only(&self, path: &Path) -> io::Result<File> {
        unix::create_owner_only(path)
    }

    fn package_managers(&self) -> &'static [PackageManagerKind] {
        &[PackageManagerKind::Homebrew]
    }

    fn is_sudo_needed(&self) -> bool {
        false
    }

    fn git_path_text(&self, path: &Path) -> Option<String> {
        unix::git_path_text(path)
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
        let platform = MacosPlatform::new(PlatformEnvironment {
            home: Some(home.clone()),
            ..PlatformEnvironment::default()
        });
        let roots = platform.roots().unwrap();
        assert_eq!(
            roots.config_root,
            home.join("Library/Application Support/Gluono")
        );
        assert_eq!(roots.state_root, home.join("Library/Logs/Gluono"));
        assert_eq!(roots.cache_root, home.join("Library/Caches/Gluono"));
    }

    #[test]
    fn no_home_is_refused() {
        let platform = MacosPlatform::new(PlatformEnvironment::default());
        let refusal = platform.roots().unwrap_err();
        assert_eq!(refusal.code(), RefusalCode::HomeUnknown);
        assert_eq!(refusal.parameters(), &[("variable", "HOME".to_owned())]);
    }
}
