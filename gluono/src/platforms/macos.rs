//! macOS: the roots under `~/Library`, and the service as a LaunchAgent of
//! the account's GUI domain.

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Child;

use crate::constants::{
    ENV_HOME, PLATFORM_TITLE_DIR_NAME, SERVICE_LAUNCHD_FILE_NAME, SERVICE_LAUNCHD_LABEL,
    SERVICE_MANAGER_LAUNCHD, SYSTEM_ID_PROGRAM, SYSTEM_LAUNCHCTL_PROGRAM,
};
use crate::errors::{ProgramRunError, Refusal, ServiceRegistrationError};
use crate::platforms::{
    Platform, PlatformEnvironment, Roots, ServiceRegistration, ServiceUnitPlace,
    ServiceUnitRenderer, unix,
};
use crate::system::{LaunchctlOperator, PackageManagerKind};

/// macOS.
#[derive(Debug, Clone)]
pub struct MacosPlatform {
    environment: PlatformEnvironment,
    launchctl: LaunchctlOperator,
}

impl MacosPlatform {
    /// Returns macOS with the environment's values.
    pub fn new(environment: PlatformEnvironment) -> Self {
        Self {
            environment,
            launchctl: LaunchctlOperator::new(SYSTEM_LAUNCHCTL_PROGRAM, SYSTEM_ID_PROGRAM),
        }
    }

    /// Returns `~/Library/<parts>/Gluono`.
    fn library_root(home: &Path, parts: &[&str]) -> PathBuf {
        parts
            .iter()
            .fold(home.join("Library"), |path, part| path.join(part))
            .join(PLATFORM_TITLE_DIR_NAME)
    }

    /// Returns the home directory.
    fn home(&self) -> Result<&PathBuf, Refusal> {
        self.environment
            .home
            .as_ref()
            .ok_or_else(|| Refusal::home_unknown(ENV_HOME))
    }

    /// Returns the path of the LaunchAgent's file.
    fn plist_path(&self) -> Result<PathBuf, Refusal> {
        Ok(self
            .home()?
            .join("Library")
            .join("LaunchAgents")
            .join(SERVICE_LAUNCHD_FILE_NAME))
    }

    /// Returns the account's GUI domain, or refuses when launchd has none,
    /// as for an account reached by ssh alone.
    fn gui_domain(&self) -> Result<String, ServiceRegistrationError> {
        let domain = self.launchctl.gui_domain()?;
        if self.launchctl.has(&domain)? {
            Ok(domain)
        } else {
            Err(Refusal::service_manager_missing(SERVICE_MANAGER_LAUNCHD).into())
        }
    }
}

/// Returns the service as launchctl names it, `gui/<uid>/<label>`.
fn service_target(domain: &str) -> String {
    format!("{domain}/{SERVICE_LAUNCHD_LABEL}")
}

impl Platform for MacosPlatform {
    fn roots(&self) -> Result<Roots, Refusal> {
        let home = self.home()?;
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

    fn service_unit_place(&self) -> Result<ServiceUnitPlace, Refusal> {
        Ok(ServiceUnitPlace::File(self.plist_path()?))
    }

    fn render_service_unit(&self, program: &Path) -> Result<String, Refusal> {
        let program = unix::program_text(program)?;
        Ok(ServiceUnitRenderer::Launchd { program }.render())
    }

    fn service_registration(&self) -> Result<ServiceRegistration, ServiceRegistrationError> {
        if !self.plist_path()?.is_file() {
            return Ok(ServiceRegistration::absent());
        }
        let domain = self.gui_domain()?;
        Ok(ServiceRegistration {
            is_registered: true,
            is_start_at_login: !self.launchctl.is_disabled(&domain, SERVICE_LAUNCHD_LABEL)?,
        })
    }

    fn register_service(&self, unit: &str) -> Result<(), ServiceRegistrationError> {
        let path = self.plist_path()?;
        let domain = self.gui_domain()?;
        let target = service_target(&domain);
        if self.launchctl.has(&target)? {
            self.launchctl.bootout(&target)?;
        }
        unix::write_unit(&path, unit)?;
        Ok(())
    }

    fn unregister_service(&self) -> Result<(), ServiceRegistrationError> {
        let path = self.plist_path()?;
        if !path.is_file() {
            return Ok(());
        }
        let target = service_target(&self.gui_domain()?);
        let stopped = if self.launchctl.has(&target)? {
            self.launchctl.bootout(&target)
        } else {
            Ok(())
        };
        unix::remove_unit(&path)?;
        stopped.map_err(ServiceRegistrationError::Stop)
    }

    fn set_service_start_at_login(
        &self,
        is_start_at_login: bool,
    ) -> Result<(), ServiceRegistrationError> {
        let target = service_target(&self.gui_domain()?);
        if is_start_at_login {
            self.launchctl.enable(&target)?;
        } else {
            self.launchctl.disable(&target)?;
        }
        Ok(())
    }

    fn start_service(&self) -> Result<bool, ServiceRegistrationError> {
        let path = self.plist_path()?;
        if !path.is_file() {
            return Ok(false);
        }
        let domain = self.gui_domain()?;
        if self.launchctl.is_disabled(&domain, SERVICE_LAUNCHD_LABEL)? {
            return Ok(false);
        }
        let target = service_target(&domain);
        if self.launchctl.has(&target)? {
            self.launchctl.kickstart(&target)?;
        } else {
            self.launchctl.bootstrap(&domain, &path)?;
        }
        Ok(true)
    }

    fn start_detached(
        &self,
        program: &Path,
        arguments: &[&OsStr],
        environment: &[(&str, &OsStr)],
    ) -> Result<Child, ProgramRunError> {
        unix::start_detached(program, arguments, environment)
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
    use std::fs;

    use super::*;
    use crate::errors::RefusalCode;

    /// A fake launchctl with its state in files of a directory. `no_session`
    /// makes the GUI domain missing, `loaded`, `running` and `disabled` are
    /// the service's state, and `calls` lists every call.
    const FAKE_LAUNCHCTL: &str = r#"#!/bin/sh
state="$(dirname "$0")"
echo "$*" >> "$state/calls"
label=com.gluono.service
case "$1" in
  print)
    [ -e "$state/no_session" ] && exit 113
    case "$2" in
      gui/501) echo "gui/501 = {" ;;
      gui/501/$label) [ -e "$state/loaded" ] || exit 113 ;;
      *) exit 113 ;;
    esac ;;
  print-disabled)
    [ -e "$state/no_session" ] && exit 113
    echo "disabled services = {"
    if [ -e "$state/disabled" ]; then echo "	\"$label\" => disabled"; fi
    echo "	\"com.example.other\" => enabled"
    echo "}" ;;
  bootstrap)
    [ -e "$state/disabled" ] && exit 119
    [ -e "$state/loaded" ] && exit 5
    touch "$state/loaded" "$state/running" ;;
  bootout) [ -e "$state/loaded" ] || exit 113; rm -f "$state/loaded" "$state/running" ;;
  kickstart) [ -e "$state/loaded" ] || exit 113; touch "$state/running" ;;
  enable) rm -f "$state/disabled" ;;
  disable) touch "$state/disabled" ;;
  *) exit 64 ;;
esac
"#;

    /// A fake id that prints the user id 501.
    const FAKE_ID: &str = "#!/bin/sh\necho 501\n";

    /// A macOS platform whose home is in the scratch directory and whose
    /// launchctl and id are the fakes, in `<scratch>/fake`.
    fn platform_of(scratch: &Path) -> MacosPlatform {
        let fake = scratch.join("fake");
        fs::create_dir_all(&fake).unwrap();
        let launchctl = fake.join("launchctl");
        let id = fake.join("id");
        write_program(&launchctl, FAKE_LAUNCHCTL);
        write_program(&id, FAKE_ID);
        MacosPlatform {
            environment: PlatformEnvironment {
                home: Some(scratch.join("home")),
                ..PlatformEnvironment::default()
            },
            launchctl: LaunchctlOperator::new(launchctl.to_str().unwrap(), id.to_str().unwrap()),
        }
    }

    fn write_program(path: &Path, text: &str) {
        use std::os::unix::fs::PermissionsExt;
        fs::write(path, text).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn calls(scratch: &Path) -> Vec<String> {
        fs::read_to_string(scratch.join("fake").join("calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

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
        assert_eq!(
            platform.service_unit_place().unwrap(),
            ServiceUnitPlace::File(home.join("Library/LaunchAgents/com.gluono.service.plist"))
        );
    }

    #[test]
    fn no_home_is_refused() {
        let platform = MacosPlatform::new(PlatformEnvironment::default());
        let refusal = platform.roots().unwrap_err();
        assert_eq!(refusal.code(), RefusalCode::HomeUnknown);
        assert_eq!(refusal.parameters(), &[("variable", "HOME".to_owned())]);
    }

    #[test]
    fn an_agent_is_registered_turned_on_and_off_read_back_and_removed_twice() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = platform_of(scratch.path());
        let fake = scratch.path().join("fake");
        let plist = scratch
            .path()
            .join("home/Library/LaunchAgents/com.gluono.service.plist");
        assert_eq!(
            platform.service_registration().unwrap(),
            ServiceRegistration::absent()
        );
        assert!(!platform.start_service().unwrap());
        let unit = platform
            .render_service_unit(Path::new("/Applications/Gluono.app/gluono"))
            .unwrap();
        platform.register_service(&unit).unwrap();
        assert_eq!(fs::read_to_string(&plist).unwrap(), unit);
        platform.set_service_start_at_login(true).unwrap();
        assert!(platform.start_service().unwrap());
        assert!(fake.join("running").exists());
        assert_eq!(
            platform.service_registration().unwrap(),
            ServiceRegistration {
                is_registered: true,
                is_start_at_login: true,
            }
        );
        platform.register_service(&unit).unwrap();
        assert!(!fake.join("loaded").exists());
        assert!(platform.start_service().unwrap());
        assert!(platform.start_service().unwrap());
        platform.set_service_start_at_login(false).unwrap();
        assert!(!platform.service_registration().unwrap().is_start_at_login);
        assert!(!platform.start_service().unwrap());
        platform.unregister_service().unwrap();
        assert!(!plist.exists());
        assert!(!fake.join("loaded").exists());
        let before = calls(scratch.path()).len();
        platform.unregister_service().unwrap();
        assert_eq!(calls(scratch.path()).len(), before);
        let calls = calls(scratch.path());
        assert!(
            calls.contains(&format!("bootstrap gui/501 {}", plist.display())),
            "{calls:?}"
        );
        assert!(calls.contains(&"kickstart gui/501/com.gluono.service".to_owned()));
        assert_eq!(
            calls
                .iter()
                .filter(|call| call.starts_with("bootout"))
                .count(),
            2,
            "{calls:?}"
        );
    }

    #[test]
    fn no_gui_domain_is_refused_and_writes_nothing() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = platform_of(scratch.path());
        fs::write(scratch.path().join("fake/no_session"), "").unwrap();
        let unit = platform
            .render_service_unit(Path::new("/usr/local/bin/gluono"))
            .unwrap();
        let error = platform.register_service(&unit).unwrap_err();
        let ServiceRegistrationError::Refused(refusal) = error else {
            panic!("{error:?}");
        };
        assert_eq!(refusal.code(), RefusalCode::ServiceManagerMissing);
        assert_eq!(refusal.parameters(), &[("manager", "launchd".to_owned())]);
        assert!(!scratch.path().join("home/Library").exists());
    }
}
