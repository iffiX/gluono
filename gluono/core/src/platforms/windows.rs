//! Windows: the roots under the account's application data, the
//! owner-only file as an access list that grants this account alone, the
//! console events that stop the service, and the service as a scheduled
//! task at the account's log on.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use tokio::signal::windows::{CtrlC, CtrlClose, ctrl_c, ctrl_close};

use crate::constants::{
    ENV_USERNAME, ENV_USERPROFILE, GLUONO_COMMAND, PLATFORM_CACHE_DIR_NAME,
    PLATFORM_STATE_DIR_NAME, PLATFORM_TITLE_DIR_NAME, SERVICE_TASK_FILE_NAME,
    SERVICE_TASK_NAME_PREFIX, SERVICE_WINDOWLESS_PROGRAM_NAME, SYSTEM_NETSTAT_PROGRAM,
    SYSTEM_SCHTASKS_PROGRAM, SYSTEM_TASKKILL_PROGRAM, SYSTEM_TASKLIST_PROGRAM,
    SYSTEM_WINDOWS_DETACHED_FLAGS, SYSTEM_WINDOWS_NO_WINDOW_FLAG,
};
use crate::errors::{ProgramRunError, Refusal, ServiceRegistrationError};
use crate::git_setup::replace_file;
use crate::platforms::{
    Platform, PlatformEnvironment, Roots, ServiceRegistration, ServiceUnitPlace,
    ServiceUnitRenderer,
};
use crate::system::program::spawn_detached;
use crate::system::{
    NetstatOperator, PackageManagerKind, SchtasksOperator, TaskkillOperator, TasklistOperator,
    is_task_disabled, restrict_to_account,
};

/// Returns a path's text with forward slashes and without the `\\?\` prefix,
/// or `None` when it is no Unicode text.
fn forward_slash_text(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    let text = text.strip_prefix(r"\\?\").unwrap_or(text);
    Some(text.replace('\\', "/"))
}

/// Returns a text as UTF-16 with its byte order mark, the encoding the
/// task's XML declares.
fn utf16_bytes(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

/// Starts a program with no console window and in a process group of its
/// own.
fn detach(command: &mut Command) {
    command.creation_flags(SYSTEM_WINDOWS_DETACHED_FLAGS);
}

/// Starts a console program with no console window. A program started by
/// `gluonow.exe`, which has no console, would otherwise open a window of
/// its own.
pub(crate) fn hide_console_window(command: &mut Command) {
    command.creation_flags(SYSTEM_WINDOWS_NO_WINDOW_FLAG);
}

/// Windows.
#[derive(Debug, Clone)]
pub struct WindowsPlatform {
    environment: PlatformEnvironment,
    schtasks: SchtasksOperator,
    netstat: NetstatOperator,
    tasklist: TasklistOperator,
    taskkill: TaskkillOperator,
}

impl WindowsPlatform {
    /// Returns Windows with the environment's values.
    pub fn new(environment: PlatformEnvironment) -> Self {
        Self {
            environment,
            schtasks: SchtasksOperator::new(SYSTEM_SCHTASKS_PROGRAM),
            netstat: NetstatOperator::new(SYSTEM_NETSTAT_PROGRAM),
            tasklist: TasklistOperator::new(SYSTEM_TASKLIST_PROGRAM),
            taskkill: TaskkillOperator::new(SYSTEM_TASKKILL_PROGRAM),
        }
    }

    /// Returns the scheduled task's name: `Gluono_<account's name>`, with
    /// each character a task's name cannot hold as `_`.
    fn task_name(&self) -> Result<String, Refusal> {
        let name = self
            .environment
            .user_name
            .as_ref()
            .ok_or_else(|| Refusal::account_unknown(ENV_USERNAME))?;
        let name: String = name
            .chars()
            .map(|character| match character {
                '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
                _ => character,
            })
            .collect();
        Ok(format!("{SERVICE_TASK_NAME_PREFIX}{name}"))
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

    fn service_unit_place(&self) -> Result<ServiceUnitPlace, Refusal> {
        Ok(ServiceUnitPlace::Task(self.task_name()?))
    }

    fn render_service_unit(&self, program: &Path) -> Result<String, Refusal> {
        let program = self.service_program(program);
        let text = program
            .to_str()
            .ok_or_else(|| Refusal::path_not_unicode(&program))?;
        let program = text.strip_prefix(r"\\?\").unwrap_or(text).to_owned();
        let account = self
            .account()
            .map_err(|_| Refusal::account_unknown(ENV_USERNAME))?;
        Ok(ServiceUnitRenderer::TaskScheduler { program, account }.render())
    }

    fn service_program(&self, program: &Path) -> PathBuf {
        program.with_file_name(format!(
            "{SERVICE_WINDOWLESS_PROGRAM_NAME}{}",
            std::env::consts::EXE_SUFFIX
        ))
    }

    fn service_registration(&self) -> Result<ServiceRegistration, ServiceRegistrationError> {
        Ok(match self.schtasks.query_xml(&self.task_name()?)? {
            Some(xml) => ServiceRegistration {
                is_registered: true,
                is_start_at_login: !is_task_disabled(&xml),
            },
            None => ServiceRegistration::absent(),
        })
    }

    fn register_service(&self, unit: &str) -> Result<(), ServiceRegistrationError> {
        let name = self.task_name()?;
        let path = self.roots()?.state_root.join(SERVICE_TASK_FILE_NAME);
        let file_error = |source| ServiceRegistrationError::File {
            path: path.clone(),
            source,
        };
        if let Some(directory) = path.parent() {
            fs::create_dir_all(directory).map_err(file_error)?;
        }
        replace_file(&path, &utf16_bytes(unit)).map_err(file_error)?;
        let created = self.schtasks.create(&name, &path);
        // The file was schtasks's input alone. The creation's result is the one returned.
        let _ = fs::remove_file(&path);
        created?;
        Ok(())
    }

    fn unregister_service(&self, service_port: u16) -> Result<(), ServiceRegistrationError> {
        let name = self.task_name()?;
        if self.schtasks.query_xml(&name)?.is_none() {
            return Ok(());
        }
        // A task with no running instance cannot be ended, and is deleted alike.
        let _ = self.schtasks.end(&name);
        // A service started apart from the task is no instance of it.
        let stopped = self.stop_service_process(service_port);
        self.schtasks.remove(&name)?;
        stopped.map_err(ServiceRegistrationError::Stop)
    }

    fn set_service_start_at_login(
        &self,
        is_start_at_login: bool,
    ) -> Result<(), ServiceRegistrationError> {
        self.schtasks
            .change_enabled(&self.task_name()?, is_start_at_login)?;
        Ok(())
    }

    fn start_service(&self) -> Result<bool, ServiceRegistrationError> {
        let name = self.task_name()?;
        match self.schtasks.query_xml(&name)? {
            Some(xml) if !is_task_disabled(&xml) => {
                self.schtasks.run_now(&name)?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn check_service_manager(&self) -> Result<(), ServiceRegistrationError> {
        Ok(())
    }

    fn stop_service_process(&self, port: u16) -> Result<(), ProgramRunError> {
        let images = [GLUONO_COMMAND, SERVICE_WINDOWLESS_PROGRAM_NAME]
            .map(|program| format!("{program}{}", std::env::consts::EXE_SUFFIX));
        let account = self.account().map_err(|source| ProgramRunError::Start {
            program: SYSTEM_TASKLIST_PROGRAM.to_owned(),
            source,
        })?;
        for process in self.netstat.listeners(port)? {
            let name = self.tasklist.image_name(process, &account)?;
            if name.is_some_and(|name| images.iter().any(|image| name.eq_ignore_ascii_case(image)))
            {
                self.taskkill.end(process)?;
            }
        }
        Ok(())
    }

    fn start_detached(
        &self,
        program: &Path,
        arguments: &[&OsStr],
        environment: &[(&str, &OsStr)],
    ) -> Result<Child, ProgramRunError> {
        spawn_detached(program, arguments, environment, detach)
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

    /// A fake netstat: the service's port 23245 and another port 23299
    /// listened on, and a connection to the service.
    const FAKE_NETSTAT: &str = "@echo off\r
echo netstat %*>>\"%~dp0calls\"\r
echo   Proto  Local Address          Foreign Address        State           PID\r
echo   TCP    127.0.0.1:23245        0.0.0.0:0              LISTENING       4242\r
echo   TCP    127.0.0.1:23245        127.0.0.1:50123        ESTABLISHED     4242\r
echo   TCP    127.0.0.1:23299        0.0.0.0:0              LISTENING       4343\r
exit /b 0\r
";

    /// A fake tasklist: every process is `gluono.exe`, or `other.exe` once
    /// a file `other` exists, or `gluonow.exe` once a file `windowless`
    /// exists, or of another account once a file `foreign` exists.
    const FAKE_TASKLIST: &str = "@echo off\r
echo tasklist %*>>\"%~dp0calls\"\r
if exist \"%~dp0foreign\" (echo INFO: No tasks are running which match the specified criteria.& exit /b 0)\r
if exist \"%~dp0other\" (echo \"other.exe\",\"4242\"& exit /b 0)\r
if exist \"%~dp0windowless\" (echo \"gluonow.exe\",\"4242\"& exit /b 0)\r
echo \"gluono.exe\",\"4242\"\r
exit /b 0\r
";

    /// A fake taskkill that fails once a file `kill_fails` exists.
    const FAKE_TASKKILL: &str = "@echo off\r
echo taskkill %*>>\"%~dp0calls\"\r
if exist \"%~dp0kill_fails\" exit /b 1\r
exit /b 0\r
";

    /// A fake schtasks with its state in files of its directory: `task.xml`
    /// the registered task, `disabled` and `running` its state, and `calls`
    /// every call.
    const FAKE_SCHTASKS: &str = "@echo off\r
set state=%~dp0\r
echo %*>>\"%state%calls\"\r
if /I \"%~1\"==\"/Create\" goto create\r
if /I \"%~1\"==\"/Query\" goto query\r
if /I \"%~1\"==\"/Change\" goto change\r
if /I \"%~1\"==\"/Run\" goto run\r
if /I \"%~1\"==\"/End\" goto end\r
if /I \"%~1\"==\"/Delete\" goto delete\r
exit /b 9\r
:create\r
copy /Y \"%~5\" \"%state%task.xml\" >nul\r
exit /b 0\r
:query\r
if not exist \"%state%task.xml\" exit /b 1\r
if exist \"%state%disabled\" goto query_disabled\r
echo ^<Task^>^<Settings^>^<Hidden^>false^</Hidden^>^</Settings^>^</Task^>\r
exit /b 0\r
:query_disabled\r
echo ^<Task^>^<Settings^>^<Enabled^>false^</Enabled^>^</Settings^>^</Task^>\r
exit /b 0\r
:change\r
if not exist \"%state%task.xml\" exit /b 1\r
if /I \"%~4\"==\"/DISABLE\" (type nul > \"%state%disabled\") else (if exist \"%state%disabled\" del \"%state%disabled\")\r
exit /b 0\r
:run\r
if not exist \"%state%task.xml\" exit /b 1\r
if exist \"%state%disabled\" exit /b 1\r
type nul > \"%state%running\"\r
exit /b 0\r
:end\r
if not exist \"%state%running\" exit /b 1\r
del \"%state%running\"\r
exit /b 0\r
:delete\r
if not exist \"%state%task.xml\" exit /b 1\r
del \"%state%task.xml\"\r
exit /b 0\r
";

    fn platform_with_fake(scratch: &Path) -> WindowsPlatform {
        let fake = scratch.join("fake");
        std::fs::create_dir_all(&fake).unwrap();
        let program = fake.join("schtasks.cmd");
        std::fs::write(&program, FAKE_SCHTASKS).unwrap();
        let netstat = fake.join("netstat.cmd");
        std::fs::write(&netstat, FAKE_NETSTAT).unwrap();
        let tasklist = fake.join("tasklist.cmd");
        std::fs::write(&tasklist, FAKE_TASKLIST).unwrap();
        let taskkill = fake.join("taskkill.cmd");
        std::fs::write(&taskkill, FAKE_TASKKILL).unwrap();
        WindowsPlatform {
            environment: PlatformEnvironment {
                app_data: Some(scratch.join("Roaming")),
                local_app_data: Some(scratch.join("Local")),
                user_name: Some("sample".to_owned()),
                user_domain: Some("SAMPLE-PC".to_owned()),
                ..PlatformEnvironment::default()
            },
            schtasks: SchtasksOperator::new(program.to_str().unwrap()),
            netstat: NetstatOperator::new(netstat.to_str().unwrap()),
            tasklist: TasklistOperator::new(tasklist.to_str().unwrap()),
            taskkill: TaskkillOperator::new(taskkill.to_str().unwrap()),
        }
    }

    fn calls(scratch: &Path) -> Vec<String> {
        std::fs::read_to_string(scratch.join("fake").join("calls"))
            .unwrap_or_default()
            .lines()
            .map(|line| line.trim_end().to_owned())
            .collect()
    }

    #[test]
    fn a_task_is_registered_turned_on_and_off_read_back_and_removed_twice() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = platform_with_fake(scratch.path());
        let fake = scratch.path().join("fake");
        assert_eq!(
            platform.service_unit_place().unwrap(),
            ServiceUnitPlace::Task("Gluono_sample".to_owned())
        );
        assert_eq!(
            platform.service_registration().unwrap(),
            ServiceRegistration::absent()
        );
        assert!(!platform.start_service().unwrap());
        let unit = platform
            .render_service_unit(Path::new(r"C:\Program Files\Gluono\gluono.exe"))
            .unwrap();
        assert!(unit.contains(r"<UserId>SAMPLE-PC\sample</UserId>"));
        assert!(
            unit.contains(r"<Command>&quot;C:\Program Files\Gluono\gluonow.exe&quot;</Command>"),
            "{unit}"
        );
        platform.register_service(&unit).unwrap();
        let task = std::fs::read(fake.join("task.xml")).unwrap();
        assert_eq!(task, utf16_bytes(&unit));
        let state_root = scratch.path().join(r"Local\Gluono\state");
        assert!(!state_root.join("service_task.xml").exists());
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
        platform.set_service_start_at_login(false).unwrap();
        assert!(!platform.service_registration().unwrap().is_start_at_login);
        assert!(!platform.start_service().unwrap());
        platform.unregister_service(23245).unwrap();
        assert!(!fake.join("task.xml").exists());
        assert!(!fake.join("running").exists());
        let before = calls(scratch.path()).len();
        platform.unregister_service(23245).unwrap();
        assert_eq!(calls(scratch.path()).len(), before + 1);
        let calls = calls(scratch.path());
        let create = format!(
            "/Create /TN Gluono_sample /XML {} /F",
            state_root.join("service_task.xml").display()
        );
        // A batch file's arguments arrive quoted where Rust quotes them.
        assert!(
            calls.iter().any(|call| call.replace('"', "") == create),
            "{calls:?}"
        );
        assert!(calls.contains(&"/Run /TN Gluono_sample".to_owned()));
        assert!(calls.contains(&"/Change /TN Gluono_sample /DISABLE".to_owned()));
        assert!(calls.contains(&"/End /TN Gluono_sample".to_owned()));
        assert!(calls.contains(&"netstat -ano -p TCP".to_owned()));
        assert!(
            calls.iter().any(|call| call.replace('"', "")
                == r"tasklist /FI PID eq 4242 /FI USERNAME eq SAMPLE-PC\sample /FO CSV /NH"),
            "{calls:?}"
        );
        assert!(calls.contains(&"taskkill /PID 4242 /F".to_owned()));
        assert!(!calls.iter().any(|call| call.contains("4343")), "{calls:?}");
        assert!(calls.contains(&"/Delete /TN Gluono_sample /F".to_owned()));
    }

    #[test]
    fn another_program_on_the_port_is_left_running() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = platform_with_fake(scratch.path());
        let fake = scratch.path().join("fake");
        let unit = platform
            .render_service_unit(Path::new(r"C:\Gluono\gluono.exe"))
            .unwrap();
        platform.register_service(&unit).unwrap();
        std::fs::write(fake.join("other"), "").unwrap();
        platform.unregister_service(23245).unwrap();
        assert!(!fake.join("task.xml").exists());
        let calls = calls(scratch.path());
        assert!(
            !calls.iter().any(|call| call.starts_with("taskkill")),
            "{calls:?}"
        );
    }

    #[test]
    fn a_gluono_of_another_account_on_the_port_is_left_running() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = platform_with_fake(scratch.path());
        std::fs::write(scratch.path().join("fake").join("foreign"), "").unwrap();
        platform.stop_service_process(23245).unwrap();
        let calls = calls(scratch.path());
        assert!(
            calls.iter().any(|call| call.starts_with("tasklist")),
            "{calls:?}"
        );
        assert!(
            !calls.iter().any(|call| call.starts_with("taskkill")),
            "{calls:?}"
        );
    }

    #[test]
    fn the_service_runs_the_windowless_program_beside_gluono() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = platform_with_fake(scratch.path());
        assert_eq!(
            platform.service_program(Path::new(r"C:\Program Files\Gluono\gluono.exe")),
            Path::new(r"C:\Program Files\Gluono\gluonow.exe")
        );
    }

    #[test]
    fn a_service_the_windowless_program_runs_is_stopped() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = platform_with_fake(scratch.path());
        std::fs::write(scratch.path().join("fake").join("windowless"), "").unwrap();
        platform.stop_service_process(23245).unwrap();
        assert!(calls(scratch.path()).contains(&"taskkill /PID 4242 /F".to_owned()));
    }

    #[test]
    fn a_service_that_cannot_be_stopped_still_loses_its_task() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = platform_with_fake(scratch.path());
        let fake = scratch.path().join("fake");
        let unit = platform
            .render_service_unit(Path::new(r"C:\Gluono\gluono.exe"))
            .unwrap();
        platform.register_service(&unit).unwrap();
        std::fs::write(fake.join("kill_fails"), "").unwrap();
        let error = platform.unregister_service(23245).unwrap_err();
        assert!(
            matches!(error, ServiceRegistrationError::Stop(_)),
            "{error:?}"
        );
        assert!(!fake.join("task.xml").exists());
        assert!(calls(scratch.path()).contains(&"/Delete /TN Gluono_sample /F".to_owned()));
    }

    #[test]
    fn a_task_without_the_account_s_name_is_refused() {
        let scratch = tempfile::tempdir().unwrap();
        let mut platform = platform_with_fake(scratch.path());
        platform.environment.user_name = None;
        let refusal = platform.service_unit_place().unwrap_err();
        assert_eq!(refusal.code(), RefusalCode::AccountUnknown);
    }

    #[test]
    fn a_task_name_has_no_character_a_task_cannot_hold() {
        let scratch = tempfile::tempdir().unwrap();
        let mut platform = platform_with_fake(scratch.path());
        platform.environment.user_name = Some("a/b:样例".to_owned());
        assert_eq!(platform.task_name().unwrap(), "Gluono_a_b_样例");
    }
}
