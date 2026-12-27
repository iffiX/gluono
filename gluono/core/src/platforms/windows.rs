//! Windows: the roots under the account's application data, the
//! owner-only file as an access list that grants this account alone, the
//! console events and the pipe that stop a program, and the service as a
//! value of the account's `Run` key, which Windows starts at its log on.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use tokio::io::AsyncReadExt;
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use tokio::signal::windows::{CtrlC, CtrlClose, ctrl_c, ctrl_close};

use crate::constants::{
    ENV_USERPROFILE, GLUONO_COMMAND, PLATFORM_CACHE_DIR_NAME, PLATFORM_QUIT_CONNECT_WAIT,
    PLATFORM_QUIT_MESSAGE, PLATFORM_QUIT_MESSAGE_MAX_BYTES, PLATFORM_QUIT_PIPE_PREFIX,
    PLATFORM_QUIT_READ_TIMEOUT, PLATFORM_STATE_DIR_NAME, PLATFORM_TITLE_DIR_NAME,
    PLATFORM_WINDOWS_PIPE_BUSY_ERROR, SERVICE_RUN_KEY, SERVICE_RUN_VALUE_NAME,
    SERVICE_STARTUP_APPROVED_KEY, SERVICE_STARTUP_DISABLED_DATA, SERVICE_STARTUP_ENABLED_DATA,
    SERVICE_SUBCOMMAND, SERVICE_WINDOWLESS_PROGRAM_NAME, SYSTEM_LAUNCHER_TIMEOUT,
    SYSTEM_NETSTAT_PROGRAM, SYSTEM_POWERSHELL_PROGRAM, SYSTEM_REG_PROGRAM, SYSTEM_TASKKILL_PROGRAM,
    SYSTEM_WHOAMI_PROGRAM, SYSTEM_WINDOWS_DETACHED_FLAGS, SYSTEM_WINDOWS_NO_WINDOW_FLAG,
};
use crate::errors::{ProgramRunError, Refusal, ServiceRegistrationError};
use crate::platforms::{
    Platform, PlatformEnvironment, QuitDelivery, QuitReason, Roots, ServiceRegistration,
    ServiceUnitPlace, ServiceUnitRenderer,
};
use crate::system::{
    NetstatOperator, PackageManagerKind, PowershellOperator, RegOperator, TaskkillOperator,
    WhoamiOperator, restrict_to_account, run_launcher,
};

/// Returns a path's text with forward slashes and without the `\\?\` prefix,
/// or `None` when it is no Unicode text.
fn forward_slash_text(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    let text = text.strip_prefix(r"\\?\").unwrap_or(text);
    Some(text.replace('\\', "/"))
}

/// Returns whether the data of a value under the `StartupApproved` key
/// turns its start at log on on: its first byte even, as Windows' Settings
/// and Task Manager write it.
fn is_startup_enabled(data: &str) -> bool {
    data.get(..2)
        .and_then(|byte| u8::from_str_radix(byte, 16).ok())
        .is_none_or(|byte| byte % 2 == 0)
}

/// Returns the program of a `Run` value's data: its first word, in quotes.
fn run_value_program(data: &str) -> Option<&str> {
    let (program, _) = data.strip_prefix('"')?.split_once('"')?;
    Some(program)
}

/// Returns a text in PowerShell's single quotes, each quote doubled.
fn powershell_text(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// Returns an argument as a Windows command line holds it: as it is, or in
/// double quotes when it is empty or holds a space, a tab or a double quote,
/// with each double quote and the backslashes before it escaped.
fn command_line_argument(argument: &str) -> String {
    if !argument.is_empty() && !argument.contains([' ', '\t', '"']) {
        return argument.to_owned();
    }
    let mut quoted = String::from("\"");
    let mut backslashes = 0;
    for character in argument.chars() {
        match character {
            '\\' => backslashes += 1,
            '"' => {
                quoted.push_str(&"\\".repeat(backslashes * 2 + 1));
                quoted.push('"');
                backslashes = 0;
            }
            _ => {
                quoted.push_str(&"\\".repeat(backslashes));
                quoted.push(character);
                backslashes = 0;
            }
        }
    }
    quoted.push_str(&"\\".repeat(backslashes * 2));
    quoted.push('"');
    quoted
}

/// Returns the PowerShell command that starts a program detached through
/// `Start-Process`, which fails on a program that cannot be started.
fn start_process_command(program: &str, arguments: &[&str]) -> String {
    let mut command = format!(
        "$ErrorActionPreference = 'Stop'; Start-Process -FilePath {}",
        powershell_text(program)
    );
    if !arguments.is_empty() {
        let line: Vec<String> = arguments
            .iter()
            .map(|argument| command_line_argument(argument))
            .collect();
        command.push_str(" -ArgumentList ");
        command.push_str(&powershell_text(&line.join(" ")));
    }
    command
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

/// Returns whether a running process holds a file open: an open of the file
/// that shares it with no other handle fails with a sharing violation. A
/// file that cannot be opened for another reason counts as open, and a file
/// that is gone as closed.
fn is_held_open(file: &Path) -> bool {
    match OpenOptions::new().read(true).share_mode(0).open(file) {
        Ok(_) => false,
        Err(error) => error.kind() != io::ErrorKind::NotFound,
    }
}

/// Windows.
#[derive(Debug, Clone)]
pub struct WindowsPlatform {
    environment: PlatformEnvironment,
    reg: RegOperator,
    netstat: NetstatOperator,
    powershell: PowershellOperator,
    taskkill: TaskkillOperator,
    whoami: WhoamiOperator,
}

impl WindowsPlatform {
    /// Returns Windows with the environment's values.
    pub fn new(environment: PlatformEnvironment) -> Self {
        Self {
            environment,
            reg: RegOperator::new(SYSTEM_REG_PROGRAM),
            netstat: NetstatOperator::new(SYSTEM_NETSTAT_PROGRAM),
            powershell: PowershellOperator::new(SYSTEM_POWERSHELL_PROGRAM),
            taskkill: TaskkillOperator::new(SYSTEM_TASKKILL_PROGRAM),
            whoami: WhoamiOperator::new(SYSTEM_WHOAMI_PROGRAM),
        }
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

    /// Returns whether the start at log on of the service's `Run` value is
    /// on: no data under the `StartupApproved` key, or data that turns it on.
    fn is_start_approved(&self) -> Result<bool, ProgramRunError> {
        Ok(self
            .reg
            .query(SERVICE_STARTUP_APPROVED_KEY, SERVICE_RUN_VALUE_NAME)?
            .is_none_or(|data| is_startup_enabled(&data)))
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
        let account_sid = self.whoami.account_sid().map_err(io::Error::other)?;
        let file = File::create_new(path)?;
        if let Err(error) = restrict_to_account(path, &account_sid) {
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
        Ok(ServiceUnitPlace::RunValue(format!(
            "{SERVICE_RUN_KEY}\\{SERVICE_RUN_VALUE_NAME}"
        )))
    }

    fn render_service_unit(&self, program: &Path) -> Result<String, Refusal> {
        let program = self.service_program(program);
        let text = program
            .to_str()
            .ok_or_else(|| Refusal::path_not_unicode(&program))?;
        let program = text.strip_prefix(r"\\?\").unwrap_or(text).to_owned();
        Ok(ServiceUnitRenderer::RunValue { program }.render())
    }

    fn service_program(&self, program: &Path) -> PathBuf {
        program.with_file_name(format!(
            "{SERVICE_WINDOWLESS_PROGRAM_NAME}{}",
            std::env::consts::EXE_SUFFIX
        ))
    }

    fn console_program(&self, program: &Path) -> PathBuf {
        program.with_file_name(format!("{GLUONO_COMMAND}{}", std::env::consts::EXE_SUFFIX))
    }

    fn service_unit_text(&self) -> Result<Option<String>, ServiceRegistrationError> {
        Ok(self.reg.query(SERVICE_RUN_KEY, SERVICE_RUN_VALUE_NAME)?)
    }

    fn start_at_login_place(&self) -> Result<String, ServiceRegistrationError> {
        Ok(format!(
            "{SERVICE_STARTUP_APPROVED_KEY}\\{SERVICE_RUN_VALUE_NAME}"
        ))
    }

    fn service_registration(&self) -> Result<ServiceRegistration, ServiceRegistrationError> {
        if self
            .reg
            .query(SERVICE_RUN_KEY, SERVICE_RUN_VALUE_NAME)?
            .is_none()
        {
            return Ok(ServiceRegistration::absent());
        }
        Ok(ServiceRegistration {
            is_registered: true,
            is_start_at_login: self.is_start_approved()?,
        })
    }

    fn register_service(&self, unit: &str) -> Result<(), ServiceRegistrationError> {
        self.reg
            .set(SERVICE_RUN_KEY, SERVICE_RUN_VALUE_NAME, "REG_SZ", unit)?;
        Ok(())
    }

    fn unregister_service(&self, service_port: u16) -> Result<(), ServiceRegistrationError> {
        if self
            .reg
            .query(SERVICE_RUN_KEY, SERVICE_RUN_VALUE_NAME)?
            .is_none()
        {
            return Ok(());
        }
        let stopped = self.stop_service_process(service_port);
        self.reg.remove(SERVICE_RUN_KEY, SERVICE_RUN_VALUE_NAME)?;
        self.reg
            .remove(SERVICE_STARTUP_APPROVED_KEY, SERVICE_RUN_VALUE_NAME)?;
        stopped.map_err(ServiceRegistrationError::Stop)
    }

    fn set_service_start_at_login(
        &self,
        is_start_at_login: bool,
    ) -> Result<(), ServiceRegistrationError> {
        let data = if is_start_at_login {
            SERVICE_STARTUP_ENABLED_DATA
        } else {
            SERVICE_STARTUP_DISABLED_DATA
        };
        self.reg.set(
            SERVICE_STARTUP_APPROVED_KEY,
            SERVICE_RUN_VALUE_NAME,
            "REG_BINARY",
            data,
        )?;
        Ok(())
    }

    fn start_service(&self) -> Result<bool, ServiceRegistrationError> {
        let Some(unit) = self.reg.query(SERVICE_RUN_KEY, SERVICE_RUN_VALUE_NAME)? else {
            return Ok(false);
        };
        let Some(program) = run_value_program(&unit) else {
            return Ok(false);
        };
        if !self.is_start_approved()? {
            return Ok(false);
        }
        self.start_detached(Path::new(program), &[OsStr::new(SERVICE_SUBCOMMAND)], &[])?;
        Ok(true)
    }

    fn check_service_manager(&self) -> Result<(), ServiceRegistrationError> {
        Ok(())
    }

    fn stop_service_process(&self, port: u16) -> Result<(), ProgramRunError> {
        let images = [GLUONO_COMMAND, SERVICE_WINDOWLESS_PROGRAM_NAME]
            .map(|program| format!("{program}{}", std::env::consts::EXE_SUFFIX));
        let listeners = self.netstat.listeners(port)?;
        if listeners.is_empty() {
            return Ok(());
        }
        let account_sid = self.whoami.account_sid()?;
        for process in listeners {
            let Some(found) = self.powershell.process(process)? else {
                continue;
            };
            let is_own = found.owner_sid.as_deref() == Some(account_sid.as_str());
            if is_own
                && images
                    .iter()
                    .any(|image| found.image_name.eq_ignore_ascii_case(image))
            {
                self.taskkill.end(process)?;
            }
        }
        Ok(())
    }

    fn request_quit(&self, process: u32) -> QuitDelivery {
        send_quit_message(
            &format!("{PLATFORM_QUIT_PIPE_PREFIX}{process}"),
            PLATFORM_QUIT_MESSAGE.as_bytes(),
        )
    }

    fn open_files(&self, files: &[PathBuf]) -> BTreeSet<PathBuf> {
        files
            .iter()
            .filter(|file| is_held_open(file))
            .cloned()
            .collect()
    }

    fn start_detached(
        &self,
        program: &Path,
        arguments: &[&OsStr],
        environment: &[(&str, &OsStr)],
    ) -> Result<Child, ProgramRunError> {
        let name = program.display().to_string();
        if !program.is_file() {
            return Err(ProgramRunError::NotInstalled { program: name });
        }
        let not_unicode = || ProgramRunError::Start {
            program: name.clone(),
            source: io::Error::new(
                io::ErrorKind::InvalidInput,
                "the program's path or an argument is no Unicode text",
            ),
        };
        let path = program.to_str().ok_or_else(not_unicode)?;
        let path = path.strip_prefix(r"\\?\").unwrap_or(path);
        let arguments = arguments
            .iter()
            .map(|argument| argument.to_str().ok_or_else(not_unicode))
            .collect::<Result<Vec<_>, _>>()?;
        // A program this process starts holds a copy of each of its
        // inheritable handles, its standard output among them, and a reader
        // of that output would wait for the program's end. The shell's start
        // hands it none.
        let command = start_process_command(path, &arguments);
        run_launcher(
            SYSTEM_POWERSHELL_PROGRAM,
            &[
                OsStr::new("-NoProfile"),
                OsStr::new("-NonInteractive"),
                OsStr::new("-Command"),
                OsStr::new(&command),
            ],
            environment,
            detach,
            SYSTEM_LAUNCHER_TIMEOUT,
        )
    }
}

/// What stops the service on Windows: Ctrl+C, the console's closing, and a
/// request to quit on the program's pipe.
#[derive(Debug)]
pub struct StopSignal {
    interrupt: CtrlC,
    close: CtrlClose,
    quit: QuitRequests,
}

impl StopSignal {
    /// Installs the handlers of both events and creates the pipe. It runs
    /// inside the async runtime.
    ///
    /// # Errors
    ///
    /// Returns the [`io::Error`] of a handler the system rejects.
    pub fn install() -> io::Result<Self> {
        Ok(Self {
            interrupt: ctrl_c()?,
            close: ctrl_close()?,
            quit: QuitRequests::install()?,
        })
    }

    /// Waits for the first of the two events or a request to quit.
    pub async fn received(mut self) {
        tokio::select! {
            _ = self.interrupt.recv() => {}
            _ = self.close.recv() => {}
            _ = self.quit.next() => {}
        }
    }
}

/// The requests to quit that a Gluono program takes on Windows: a message
/// on the pipe `\\.\pipe\gluono_quit_<process id>`. The pipe's default
/// access list lets the system, the administrators and the program's own
/// account write to it, and every other account read alone.
#[derive(Debug)]
pub struct QuitRequests {
    name: String,
    server: Option<NamedPipeServer>,
}

impl QuitRequests {
    /// Creates the pipe. It runs inside the async runtime. A pipe that
    /// cannot be created, as when another program holds its name, leaves a
    /// program that waits for no request.
    ///
    /// # Errors
    ///
    /// Returns no error on Windows. The signature is the one of Linux and
    /// macOS.
    pub fn install() -> io::Result<Self> {
        let name = format!("{PLATFORM_QUIT_PIPE_PREFIX}{}", std::process::id());
        let server = quit_pipe(&name, true).ok();
        Ok(Self { name, server })
    }

    /// Waits for the next request, and returns its reason. A connection
    /// that sends no request within its time is closed, and the pipe waits
    /// for the next one.
    pub async fn next(&mut self) -> QuitReason {
        loop {
            let Some(server) = self.server.as_mut() else {
                return std::future::pending().await;
            };
            let is_connected = server.connect().await.is_ok();
            let next = quit_pipe(&self.name, false).ok();
            let Some(mut connection) = std::mem::replace(&mut self.server, next) else {
                continue;
            };
            if !is_connected {
                continue;
            }
            let message = tokio::time::timeout(
                PLATFORM_QUIT_READ_TIMEOUT,
                read_quit_message(&mut connection),
            )
            .await
            .unwrap_or_default();
            if let Some(reason) = QuitReason::from_message(&message) {
                return reason;
            }
        }
    }
}

/// Writes a message into a request pipe. A pipe whose instance is busy
/// with another request is tried again for a moment.
fn send_quit_message(name: &str, message: &[u8]) -> QuitDelivery {
    let deadline = std::time::Instant::now() + PLATFORM_QUIT_CONNECT_WAIT;
    loop {
        match OpenOptions::new().write(true).open(name) {
            Ok(mut pipe) => {
                return match pipe.write_all(message) {
                    Ok(()) => QuitDelivery::Asked,
                    Err(_) => QuitDelivery::Unreachable,
                };
            }
            Err(error)
                if error.raw_os_error() == Some(PLATFORM_WINDOWS_PIPE_BUSY_ERROR)
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(error) => return open_failure_delivery(&error),
        }
    }
}

/// Returns what a pipe that cannot be opened makes of a request: the pipe
/// of another account's program refuses this account, and no pipe is a
/// program that takes no request.
fn open_failure_delivery(error: &io::Error) -> QuitDelivery {
    if error.kind() == io::ErrorKind::PermissionDenied {
        QuitDelivery::NotMine
    } else {
        QuitDelivery::Unreachable
    }
}

/// Creates an instance of a request pipe that the server reads alone.
fn quit_pipe(name: &str, is_first: bool) -> io::Result<NamedPipeServer> {
    ServerOptions::new()
        .first_pipe_instance(is_first)
        .access_outbound(false)
        .reject_remote_clients(true)
        .create(name)
}

/// Reads a connection's bytes until it closes or sends the most a message
/// holds.
async fn read_quit_message(connection: &mut NamedPipeServer) -> Vec<u8> {
    let mut message = Vec::new();
    let mut chunk = [0_u8; 16];
    while (message.len() as u64) < PLATFORM_QUIT_MESSAGE_MAX_BYTES {
        match connection.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(read) => message.extend(chunk.iter().take(read)),
        }
    }
    message
}

/// Returns whether the file's access list has one entry, not inherited.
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

    /// A fake PowerShell's process query: every process is `gluono.exe` of
    /// the account of the fake whoami, or `other.exe` once a file `other`
    /// exists, or `gluonow.exe` once a file `windowless` exists, or of
    /// another account once a file `foreign` exists.
    const FAKE_POWERSHELL: &str = "@echo off\r
echo powershell %*>>\"%~dp0calls\"\r
if exist \"%~dp0foreign\" (echo gluono.exe^|S-1-5-21-1-2-3-1002& exit /b 0)\r
if exist \"%~dp0other\" (echo other.exe^|S-1-5-21-1-2-3-1001& exit /b 0)\r
if exist \"%~dp0windowless\" (echo gluonow.exe^|S-1-5-21-1-2-3-1001& exit /b 0)\r
echo gluono.exe^|S-1-5-21-1-2-3-1001\r
exit /b 0\r
";

    /// A fake whoami of the account `S-1-5-21-1-2-3-1001`.
    const FAKE_WHOAMI: &str = "@echo off\r
echo whoami %*>>\"%~dp0calls\"\r
echo \"sample-pc\\sample\",\"S-1-5-21-1-2-3-1001\"\r
exit /b 0\r
";

    /// A fake taskkill that fails once a file `kill_fails` exists.
    const FAKE_TASKKILL: &str = "@echo off\r
echo taskkill %*>>\"%~dp0calls\"\r
if exist \"%~dp0kill_fails\" exit /b 1\r
exit /b 0\r
";

    /// A fake reg with its state in files of its directory: `run` the
    /// `Run` value's data, `approved` the `StartupApproved` value's data,
    /// and `calls` every call.
    const FAKE_REG: &str = "@echo off\r
set state=%~dp0\r
echo %*>>\"%state%calls\"\r
set file=run\r
echo %2| findstr /C:StartupApproved >nul && set file=approved\r
if /I \"%~1\"==\"query\" goto query\r
if /I \"%~1\"==\"add\" goto add\r
if /I \"%~1\"==\"delete\" goto delete\r
exit /b 9\r
:query\r
if not exist \"%state%%file%\" exit /b 1\r
set /p data=<\"%state%%file%\"\r
echo     Gluono    REG_SZ    %data%\r
exit /b 0\r
:add\r
>\"%state%%file%\" echo %8\r
exit /b 0\r
:delete\r
if not exist \"%state%%file%\" exit /b 1\r
del \"%state%%file%\"\r
exit /b 0\r
";

    fn platform_with_fake(scratch: &Path) -> WindowsPlatform {
        let fake = scratch.join("fake");
        std::fs::create_dir_all(&fake).unwrap();
        let reg = fake.join("reg.cmd");
        std::fs::write(&reg, FAKE_REG).unwrap();
        let netstat = fake.join("netstat.cmd");
        std::fs::write(&netstat, FAKE_NETSTAT).unwrap();
        let powershell = fake.join("powershell.cmd");
        std::fs::write(&powershell, FAKE_POWERSHELL).unwrap();
        let taskkill = fake.join("taskkill.cmd");
        std::fs::write(&taskkill, FAKE_TASKKILL).unwrap();
        let whoami = fake.join("whoami.cmd");
        std::fs::write(&whoami, FAKE_WHOAMI).unwrap();
        WindowsPlatform {
            environment: PlatformEnvironment {
                app_data: Some(scratch.join("Roaming")),
                local_app_data: Some(scratch.join("Local")),
                ..PlatformEnvironment::default()
            },
            reg: RegOperator::new(reg.to_str().unwrap()),
            netstat: NetstatOperator::new(netstat.to_str().unwrap()),
            powershell: PowershellOperator::new(powershell.to_str().unwrap()),
            taskkill: TaskkillOperator::new(taskkill.to_str().unwrap()),
            whoami: WhoamiOperator::new(whoami.to_str().unwrap()),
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
    fn a_run_value_is_registered_turned_on_and_off_read_back_and_removed_twice() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = platform_with_fake(scratch.path());
        let fake = scratch.path().join("fake");
        assert_eq!(
            platform.service_unit_place().unwrap(),
            ServiceUnitPlace::RunValue(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Gluono".to_owned()
            )
        );
        assert_eq!(
            platform.service_registration().unwrap(),
            ServiceRegistration::absent()
        );
        assert!(!platform.start_service().unwrap());
        let unit = platform
            .render_service_unit(Path::new(r"C:\Program Files\Gluono\gluono.exe"))
            .unwrap();
        assert_eq!(unit, r#""C:\Program Files\Gluono\gluonow.exe" serve"#);
        platform.register_service(&unit).unwrap();
        assert!(fake.join("run").exists());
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
        platform.set_service_start_at_login(true).unwrap();
        assert!(platform.service_registration().unwrap().is_start_at_login);
        platform.unregister_service(23245).unwrap();
        assert!(!fake.join("run").exists());
        assert!(!fake.join("approved").exists());
        let before = calls(scratch.path()).len();
        platform.unregister_service(23245).unwrap();
        assert_eq!(calls(scratch.path()).len(), before + 1);
        let calls = calls(scratch.path());
        let run_key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        let approved_key =
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
        assert!(
            calls
                .iter()
                .any(|call| call.starts_with(&format!("add {run_key} /v Gluono /t REG_SZ /d "))),
            "{calls:?}"
        );
        assert!(calls.contains(&format!(
            "add {approved_key} /v Gluono /t REG_BINARY /d 030000000000000000000000 /f"
        )));
        assert!(calls.contains(&format!(
            "add {approved_key} /v Gluono /t REG_BINARY /d 020000000000000000000000 /f"
        )));
        assert!(calls.contains(&"netstat -ano -p TCP".to_owned()));
        assert!(calls.contains(&"whoami /user /fo csv /nh".to_owned()));
        assert!(
            calls.iter().any(|call| call.starts_with("powershell")
                && call.contains("ProcessId = 4242")
                && call.contains("GetOwnerSid")),
            "{calls:?}"
        );
        assert!(calls.contains(&"taskkill /PID 4242 /F".to_owned()));
        assert!(!calls.iter().any(|call| call.contains("4343")), "{calls:?}");
        assert!(calls.contains(&format!("delete {run_key} /v Gluono /f")));
        assert!(calls.contains(&format!("delete {approved_key} /v Gluono /f")));
    }

    #[test]
    fn a_detached_start_is_a_start_process_of_the_program_and_its_arguments() {
        assert_eq!(
            start_process_command(r"C:\Program Files\Gluono\gluonow.exe", &["serve"]),
            r"$ErrorActionPreference = 'Stop'; Start-Process -FilePath 'C:\Program Files\Gluono\gluonow.exe' -ArgumentList 'serve'"
        );
        assert_eq!(
            start_process_command(r"C:\O'Brien\gluono_gui.exe", &[]),
            r"$ErrorActionPreference = 'Stop'; Start-Process -FilePath 'C:\O''Brien\gluono_gui.exe'"
        );
        assert_eq!(
            start_process_command(r"C:\g.exe", &["--dev", "a b", r#"say "hi""#, r"end\"]),
            r#"$ErrorActionPreference = 'Stop'; Start-Process -FilePath 'C:\g.exe' -ArgumentList '--dev "a b" "say \"hi\"" end\'"#
        );
        assert_eq!(command_line_argument(""), r#""""#);
        assert_eq!(command_line_argument(r"C:\a b\"), r#""C:\a b\\""#);
    }

    #[test]
    fn the_startup_data_of_windows_settings_is_read() {
        assert!(is_startup_enabled("020000000000000000000000"));
        assert!(is_startup_enabled("06000000a1b2c3d4e5f60708"));
        assert!(!is_startup_enabled("030000000000000000000000"));
        assert!(is_startup_enabled(""));
        assert_eq!(
            run_value_program(r#""C:\样例\gluonow.exe" serve"#),
            Some(r"C:\样例\gluonow.exe")
        );
        assert_eq!(run_value_program("gluonow.exe serve"), None);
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
        assert!(!fake.join("run").exists());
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
            calls.iter().any(|call| call.starts_with("powershell")),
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
    fn a_service_that_cannot_be_stopped_still_loses_its_run_value() {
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
        assert!(!fake.join("run").exists());
    }

    #[tokio::test]
    async fn a_request_to_quit_is_written_into_its_pipe() {
        let name = format!("{PLATFORM_QUIT_PIPE_PREFIX}{}_delivery", std::process::id());
        let mut server = quit_pipe(&name, true).unwrap();
        let sender = tokio::task::spawn_blocking({
            let name = name.clone();
            move || send_quit_message(&name, PLATFORM_QUIT_MESSAGE.as_bytes())
        });
        tokio::time::timeout(std::time::Duration::from_secs(10), server.connect())
            .await
            .unwrap()
            .unwrap();
        let message = read_quit_message(&mut server).await;
        assert_eq!(QuitReason::from_message(&message), Some(QuitReason::Quit));
        assert_eq!(sender.await.unwrap(), QuitDelivery::Asked);
    }

    #[test]
    fn a_process_with_no_pipe_is_unreachable_and_a_refused_pipe_not_mine() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = WindowsPlatform::new(environment_of(scratch.path()));
        assert_eq!(platform.request_quit(u32::MAX), QuitDelivery::Unreachable);
        let refused = io::Error::from(io::ErrorKind::PermissionDenied);
        assert_eq!(open_failure_delivery(&refused), QuitDelivery::NotMine);
        let absent = io::Error::from(io::ErrorKind::NotFound);
        assert_eq!(open_failure_delivery(&absent), QuitDelivery::Unreachable);
    }

    #[tokio::test]
    async fn a_word_on_the_pipe_is_a_request_to_quit() {
        use tokio::io::AsyncWriteExt;
        use tokio::net::windows::named_pipe::ClientOptions;

        let mut requests = QuitRequests::install().unwrap();
        let name = format!("{PLATFORM_QUIT_PIPE_PREFIX}{}", std::process::id());
        let sender = tokio::spawn(async move {
            for message in [&b"hello"[..], b"upgrade"] {
                let mut client = loop {
                    match ClientOptions::new().read(false).write(true).open(&name) {
                        Ok(client) => break client,
                        Err(_) => tokio::time::sleep(std::time::Duration::from_millis(50)).await,
                    }
                };
                client.write_all(message).await.unwrap();
            }
        });
        let reason = tokio::time::timeout(std::time::Duration::from_secs(10), requests.next())
            .await
            .unwrap();
        assert_eq!(reason, QuitReason::Upgrade);
        sender.await.unwrap();
    }
}
