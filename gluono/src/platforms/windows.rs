//! Windows: the roots under the account's application data, the
//! owner-only file as an access list that grants this account alone, and
//! the console events that stop the service.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use tokio::signal::windows::{CtrlC, CtrlClose, ctrl_c, ctrl_close};

use crate::constants::{
    ENV_USERNAME, ENV_USERPROFILE, PLATFORM_CACHE_DIR_NAME, PLATFORM_STATE_DIR_NAME,
    PLATFORM_TITLE_DIR_NAME,
};
use crate::errors::Refusal;
use crate::platforms::{Platform, PlatformEnvironment, Roots};
use crate::system::{PackageManagerKind, restrict_to_account};

/// Returns a path's text with forward slashes and without the `\\?\` prefix,
/// or `None` when it is no Unicode text.
fn forward_slash_text(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    let text = text.strip_prefix(r"\\?\").unwrap_or(text);
    Some(text.replace('\\', "/"))
}

/// Windows.
#[derive(Debug, Clone)]
pub struct WindowsPlatform {
    environment: PlatformEnvironment,
}

impl WindowsPlatform {
    /// Returns Windows with the environment's values.
    pub fn new(environment: PlatformEnvironment) -> Self {
        Self { environment }
    }

    /// Returns the application data directory, or its default under the
    /// home directory.
    fn app_data_root(&self, app_data: Option<&PathBuf>, default: &str) -> Result<PathBuf, Refusal> {
        match app_data {
            Some(path) => Ok(path.clone()),
            None => self
                .environment
                .user_profile
                .as_ref()
                .map(|home| home.join("AppData").join(default))
                .ok_or_else(|| Refusal::home_unknown(ENV_USERPROFILE)),
        }
    }

    /// Returns the account as `icacls` names it: `DOMAIN\name`, or `name`.
    fn account(&self) -> io::Result<String> {
        let name = self.environment.user_name.as_ref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("{ENV_USERNAME} is not set"),
            )
        })?;
        Ok(match &self.environment.user_domain {
            Some(domain) => format!("{domain}\\{name}"),
            None => name.clone(),
        })
    }
}

impl Platform for WindowsPlatform {
    fn roots(&self) -> Result<Roots, Refusal> {
        let roaming = self.app_data_root(self.environment.app_data.as_ref(), "Roaming")?;
        let local = self
            .app_data_root(self.environment.local_app_data.as_ref(), "Local")?
            .join(PLATFORM_TITLE_DIR_NAME);
        Ok(Roots {
            config_root: roaming.join(PLATFORM_TITLE_DIR_NAME),
            state_root: local.join(PLATFORM_STATE_DIR_NAME),
            cache_root: local.join(PLATFORM_CACHE_DIR_NAME),
        })
    }

    fn create_owner_only(&self, path: &Path) -> io::Result<File> {
        let account = self.account()?;
        let file = File::create_new(path)?;
        if let Err(error) = restrict_to_account(path, &account) {
            drop(file);
            // The empty file is removed. The restriction's error is the one returned.
            let _ = std::fs::remove_file(path);
            return Err(io::Error::other(error));
        }
        Ok(file)
    }

    fn package_managers(&self) -> &'static [PackageManagerKind] {
        &[PackageManagerKind::Winget]
    }

    fn is_sudo_needed(&self) -> bool {
        false
    }

    fn git_path_text(&self, path: &Path) -> Option<String> {
        forward_slash_text(path)
    }
}

/// Returns whether the file's access list has one entry, not inherited.
/// The console events that stop the service on Windows: Ctrl+C and the
/// console's closing.
#[derive(Debug)]
pub struct StopSignal {
    interrupt: CtrlC,
    close: CtrlClose,
}

impl StopSignal {
    /// Installs the handlers of both events. It runs inside the async
    /// runtime.
    ///
    /// # Errors
    ///
    /// Returns the [`io::Error`] of a handler the system rejects.
    pub fn install() -> io::Result<Self> {
        Ok(Self {
            interrupt: ctrl_c()?,
            close: ctrl_close()?,
        })
    }

    /// Waits for the first of the two events.
    pub async fn received(mut self) {
        tokio::select! {
            _ = self.interrupt.recv() => {}
            _ = self.close.recv() => {}
        }
    }
}

#[cfg(test)]
pub(super) fn is_owner_only(path: &Path) -> bool {
    use crate::constants::{SYSTEM_ICACLS_PROGRAM, SYSTEM_PROGRAM_TIMEOUT};
    use crate::system::program::run_program;

    let output = match run_program(
        SYSTEM_ICACLS_PROGRAM,
        &[path.as_os_str()],
        &[],
        SYSTEM_PROGRAM_TIMEOUT,
    ) {
        Ok(output) => output,
        Err(error) => {
            eprintln!("icacls failed on {}: {error:?}", path.display());
            return false;
        }
    };
    let entries: Vec<&str> = output
        .stdout
        .lines()
        .filter(|line| line.contains(":("))
        .collect();
    let is_owner_only = entries.len() == 1 && entries.iter().all(|entry| !entry.contains("(I)"));
    if !is_owner_only {
        eprintln!(
            "icacls status {:?}, access list of {}:\n{}",
            output.status,
            path.display(),
            output.stdout
        );
    }
    is_owner_only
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

    fn environment_of(scratch: &Path) -> PlatformEnvironment {
        PlatformEnvironment {
            user_profile: Some(scratch.join("profile")),
            user_name: std::env::var("USERNAME").ok(),
            user_domain: std::env::var("USERDOMAIN").ok(),
            ..PlatformEnvironment::default()
        }
    }

    #[test]
    fn the_roots_follow_the_application_data_directories() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = WindowsPlatform::new(PlatformEnvironment {
            app_data: Some(scratch.path().join("Roaming")),
            local_app_data: Some(scratch.path().join("Local")),
            ..environment_of(scratch.path())
        });
        let roots = platform.roots().unwrap();
        let local = scratch.path().join("Local").join("Gluono");
        assert_eq!(
            roots.config_root,
            scratch.path().join("Roaming").join("Gluono")
        );
        assert_eq!(roots.state_root, local.join("state"));
        assert_eq!(roots.cache_root, local.join("cache"));
    }

    #[test]
    fn the_roots_default_under_the_profile() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = WindowsPlatform::new(environment_of(scratch.path()));
        let roots = platform.roots().unwrap();
        let app_data = scratch.path().join("profile").join("AppData");
        assert_eq!(roots.config_root, app_data.join("Roaming").join("Gluono"));
        assert_eq!(
            roots.state_root,
            app_data.join("Local").join("Gluono").join("state")
        );
    }

    #[test]
    fn no_profile_is_refused() {
        let platform = WindowsPlatform::new(PlatformEnvironment::default());
        let refusal = platform.roots().unwrap_err();
        assert_eq!(refusal.code(), RefusalCode::HomeUnknown);
        assert_eq!(
            refusal.parameters(),
            &[("variable", "USERPROFILE".to_owned())]
        );
    }

    #[test]
    fn a_git_path_has_forward_slashes() {
        assert_eq!(
            forward_slash_text(Path::new(r"C:\Program Files\Gluono\gluono.exe")).unwrap(),
            "C:/Program Files/Gluono/gluono.exe"
        );
        assert_eq!(
            forward_slash_text(Path::new(r"\\?\C:\Users\样例\gluono.exe")).unwrap(),
            "C:/Users/样例/gluono.exe"
        );
    }

    #[test]
    fn a_new_file_grants_this_account_alone() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = WindowsPlatform::new(environment_of(scratch.path()));
        let path = scratch.path().join("secrets.json");
        platform.create_owner_only(&path).unwrap();
        assert!(crate::platforms::is_owner_only(&path));
    }
}
