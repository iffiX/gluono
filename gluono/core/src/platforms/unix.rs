//! The owner-only file of Linux and macOS, mode 600 from its creation, the
//! signals that stop the service and ask the window to quit, and the file
//! and the process of the service's registration.

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command};

use tokio::signal::unix::{Signal, SignalKind, signal};

use crate::constants::PLATFORM_OWNER_ONLY_MODE;
use crate::errors::{ProgramRunError, Refusal, ServiceRegistrationError};
use crate::git_setup::replace_file;
use crate::platforms::{QuitDelivery, QuitReason};
use crate::system::KillOperator;
use crate::system::program::spawn_detached;

/// Sends a process `SIGTERM`, the request to quit a removal sends.
pub fn request_quit(kill: &KillOperator, process: u32) -> QuitDelivery {
    match kill.terminate(process) {
        Ok(()) => QuitDelivery::Asked,
        Err(_) => QuitDelivery::Unreachable,
    }
}

/// Creates a new file of mode 600.
///
/// # Errors
///
/// Returns the [`io::Error`] of the creation, with the kind `AlreadyExists`
/// when the path exists.
pub(super) fn create_owner_only(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(PLATFORM_OWNER_ONLY_MODE)
        .open(path)
}

/// Returns a path's text, or `None` when it is no Unicode text.
pub(super) fn git_path_text(path: &Path) -> Option<String> {
    path.to_str().map(str::to_owned)
}

/// Returns the text of the program a registration runs.
///
/// # Errors
///
/// Returns a [`Refusal`] with the code `path_not_unicode` when the path is
/// no Unicode text.
pub(super) fn program_text(program: &Path) -> Result<String, Refusal> {
    git_path_text(program).ok_or_else(|| Refusal::path_not_unicode(program))
}

/// Writes a registration's file whole, or replaces it.
///
/// # Errors
///
/// Returns [`ServiceRegistrationError::File`] when it could not be written.
pub(super) fn write_unit(path: &Path, text: &str) -> Result<(), ServiceRegistrationError> {
    replace_file(path, text.as_bytes()).map_err(|source| ServiceRegistrationError::File {
        path: path.to_path_buf(),
        source,
    })
}

/// Returns the text of a registration's file, or `None` when it does not
/// exist. Bytes that are no UTF-8 are replaced.
///
/// # Errors
///
/// Returns [`ServiceRegistrationError::File`] when it could not be read.
pub(super) fn read_unit(path: &Path) -> Result<Option<String>, ServiceRegistrationError> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(ServiceRegistrationError::File {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Removes a registration's file. A missing file is no failure.
///
/// # Errors
///
/// Returns [`ServiceRegistrationError::File`] when it could not be removed.
pub(super) fn remove_unit(path: &Path) -> Result<(), ServiceRegistrationError> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(ServiceRegistrationError::File {
                path: path.to_path_buf(),
                source: error,
            })
        }
        _ => Ok(()),
    }
}

/// Starts a program in a process group of its own. A signal to this
/// process's group then misses it.
///
/// # Errors
///
/// The errors of [`spawn_detached`].
pub(super) fn start_detached(
    program: &Path,
    arguments: &[&OsStr],
    environment: &[(&str, &OsStr)],
) -> Result<Child, ProgramRunError> {
    spawn_detached(program, arguments, environment, lead_own_process_group)
}

/// Starts a program as the leader of a process group of its own.
pub(super) fn lead_own_process_group(command: &mut Command) {
    command.process_group(0);
}

/// The signals that stop the service on Linux and macOS: SIGTERM and
/// SIGINT.
#[derive(Debug)]
pub struct StopSignal {
    terminate: Signal,
    interrupt: Signal,
}

impl StopSignal {
    /// Installs the handlers of both signals. It runs inside the async
    /// runtime.
    ///
    /// # Errors
    ///
    /// Returns the [`io::Error`] of a handler the system rejects.
    pub fn install() -> io::Result<Self> {
        Ok(Self {
            terminate: signal(SignalKind::terminate())?,
            interrupt: signal(SignalKind::interrupt())?,
        })
    }

    /// Waits for the first of the two signals.
    pub async fn received(mut self) {
        tokio::select! {
            _ = self.terminate.recv() => {}
            _ = self.interrupt.recv() => {}
        }
    }
}

/// The requests to quit that the window program takes on Linux and macOS:
/// SIGTERM, and SIGUSR2 for an upgrade. Only root and the program's own
/// account can send them.
#[derive(Debug)]
pub struct QuitRequests {
    terminate: Signal,
    upgrade: Signal,
}

impl QuitRequests {
    /// Installs the handlers of both signals. It runs inside the async
    /// runtime.
    ///
    /// # Errors
    ///
    /// Returns the [`io::Error`] of a handler the system rejects.
    pub fn install() -> io::Result<Self> {
        Ok(Self {
            terminate: signal(SignalKind::terminate())?,
            upgrade: signal(SignalKind::user_defined2())?,
        })
    }

    /// Waits for the next request, and returns its reason.
    pub async fn next(&mut self) -> QuitReason {
        tokio::select! {
            _ = self.terminate.recv() => QuitReason::Quit,
            _ = self.upgrade.recv() => QuitReason::Upgrade,
        }
    }
}

/// Returns whether the file's mode is 600.
#[cfg(test)]
pub(super) fn is_owner_only(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;

    std::fs::metadata(path)
        .map(|metadata| metadata.permissions().mode() & 0o777 == PLATFORM_OWNER_ONLY_MODE)
        .unwrap_or(false)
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
    fn a_new_file_is_mode_600() {
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("secrets.json");
        create_owner_only(&path).unwrap();
        assert!(crate::platforms::is_owner_only(&path));
    }

    #[test]
    fn an_existing_file_is_refused() {
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("secrets.json");
        std::fs::write(&path, b"{}").unwrap();
        let error = create_owner_only(&path).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    }

    #[tokio::test]
    async fn sigusr2_is_a_request_to_quit_for_an_upgrade() {
        use crate::constants::SYSTEM_PROGRAM_TIMEOUT;
        use crate::system::program::run_program;

        let mut requests = QuitRequests::install().unwrap();
        let process = std::process::id().to_string();
        let arguments = [
            OsStr::new("-c"),
            OsStr::new("kill -USR2 \"$0\""),
            OsStr::new(&process),
        ];
        run_program("sh", &arguments, &[], SYSTEM_PROGRAM_TIMEOUT)
            .unwrap()
            .into_success("sh")
            .unwrap();
        let reason = tokio::time::timeout(std::time::Duration::from_secs(10), requests.next())
            .await
            .unwrap();
        assert_eq!(reason, QuitReason::Upgrade);
    }
}
