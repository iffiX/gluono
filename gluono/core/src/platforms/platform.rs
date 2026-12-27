//! The interface each system's platform implements.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Child;

use crate::errors::{ProgramRunError, Refusal, ServiceRegistrationError};
use crate::platforms::{QuitDelivery, Roots, ServiceRegistration, ServiceUnitPlace};
use crate::system::PackageManagerKind;

/// What differs between Linux, macOS and Windows.
pub trait Platform: Send + Sync {
    /// Returns the roots of an installed Gluono on this system.
    ///
    /// # Errors
    ///
    /// Returns a [`Refusal`] with the code `home_unknown` when the environment
    /// places no home directory.
    fn roots(&self) -> Result<Roots, Refusal>;

    /// Creates a new file that only this account reads and writes. The
    /// restriction is in place before the first byte is written.
    ///
    /// # Errors
    ///
    /// Returns the [`io::Error`] of the creation, with the kind
    /// `AlreadyExists` when the path exists, or of the restriction.
    fn create_owner_only(&self, path: &Path) -> io::Result<File>;

    /// Returns the package managers that install git and git-lfs on this
    /// system, in the order they are looked for.
    fn package_managers(&self) -> &'static [PackageManagerKind];

    /// Returns whether a package manager runs under sudo: on Linux, for an
    /// account other than root.
    fn is_sudo_needed(&self) -> bool;

    /// Returns a path as git's configuration names it, with forward slashes on
    /// Windows, or `None` when the path is no Unicode text.
    fn git_path_text(&self, path: &Path) -> Option<String>;

    /// Returns where the service's registration is on this system.
    ///
    /// # Errors
    ///
    /// Returns a [`Refusal`] with the code `home_unknown` when the
    /// environment places no home directory.
    fn service_unit_place(&self) -> Result<ServiceUnitPlace, Refusal>;

    /// Returns the text of the service's registration on this system.
    ///
    /// # Arguments
    ///
    /// * `program` - The absolute path of the program `gluono`. The
    ///   registration starts [`Platform::service_program`] of it.
    ///
    /// # Errors
    ///
    /// Returns a [`Refusal`] with the code `path_not_unicode` when the path
    /// is no Unicode text.
    fn render_service_unit(&self, program: &Path) -> Result<String, Refusal>;

    /// Returns the program that runs the service: `program` itself, and on
    /// Windows `gluonow.exe` beside it, which opens no console.
    ///
    /// # Arguments
    ///
    /// * `program` - The absolute path of the program `gluono`.
    fn service_program(&self, program: &Path) -> PathBuf {
        program.to_path_buf()
    }

    /// Returns the program git runs as its credential helper and a terminal
    /// runs: `program` itself, and on Windows `gluono.exe` beside the
    /// `gluonow.exe` that runs the service.
    ///
    /// # Arguments
    ///
    /// * `program` - The absolute path of this program.
    fn console_program(&self, program: &Path) -> PathBuf {
        program.to_path_buf()
    }

    /// Returns the text of the service's registration as it is now, or
    /// `None` when there is none.
    ///
    /// # Errors
    ///
    /// * [`ServiceRegistrationError::Refused`] with the code `home_unknown`
    ///   when the environment places no home directory.
    /// * [`ServiceRegistrationError::File`] when its file cannot be read.
    /// * [`ServiceRegistrationError::Program`] when `reg` failed.
    fn service_unit_text(&self) -> Result<Option<String>, ServiceRegistrationError>;

    /// Returns the name of the service's start at log in as a plan shows
    /// it: the link `systemctl --user enable` makes, the service as
    /// `launchctl enable` names it, or the `StartupApproved` value.
    ///
    /// # Errors
    ///
    /// * [`ServiceRegistrationError::Refused`] with the code `home_unknown`
    ///   when the environment places no home directory.
    /// * [`ServiceRegistrationError::Program`] when `id` failed on macOS.
    fn start_at_login_place(&self) -> Result<String, ServiceRegistrationError>;

    /// Returns whether the service is registered and starts at log in.
    ///
    /// # Errors
    ///
    /// * [`ServiceRegistrationError::Refused`] with the code
    ///   `service_manager_missing` when the account has no session of the
    ///   service manager, and its registration exists.
    /// * [`ServiceRegistrationError::Program`] when the service manager
    ///   failed.
    fn service_registration(&self) -> Result<ServiceRegistration, ServiceRegistrationError>;

    /// Writes the service's registration, or replaces it. Its start at log
    /// in is set apart.
    ///
    /// # Arguments
    ///
    /// * `unit` - The text [`Platform::render_service_unit`] returned.
    ///
    /// # Errors
    ///
    /// * [`ServiceRegistrationError::Refused`] with the code
    ///   `service_manager_missing` when the account has no session of the
    ///   service manager. Nothing is written then.
    /// * [`ServiceRegistrationError::File`] when the registration's file
    ///   could not be written.
    /// * [`ServiceRegistrationError::Program`] when the service manager
    ///   failed.
    fn register_service(&self, unit: &str) -> Result<(), ServiceRegistrationError>;

    /// Stops the service and removes its registration. A service that is not
    /// registered is left as it is.
    ///
    /// # Arguments
    ///
    /// * `service_port` - The port this account's service listens on.
    ///
    /// # Errors
    ///
    /// The errors of [`Platform::register_service`], the file's being one
    /// that could not be removed.
    fn unregister_service(&self, service_port: u16) -> Result<(), ServiceRegistrationError>;

    /// Turns the registered service's start at log in on or off.
    ///
    /// # Errors
    ///
    /// The errors of [`Platform::register_service`].
    fn set_service_start_at_login(
        &self,
        is_start_at_login: bool,
    ) -> Result<(), ServiceRegistrationError>;

    /// Starts the registered service through the service manager, as a log
    /// in starts it, and returns whether it did. It does not on Windows and
    /// macOS while the start at log in is off, nor for a service that is not
    /// registered.
    ///
    /// # Errors
    ///
    /// The errors of [`Platform::register_service`].
    fn start_service(&self) -> Result<bool, ServiceRegistrationError>;

    /// Checks that the account has a session of its service manager.
    ///
    /// # Errors
    ///
    /// * [`ServiceRegistrationError::Refused`] with the code
    ///   `service_manager_missing` when it has none.
    /// * [`ServiceRegistrationError::Program`] when the service manager
    ///   failed.
    fn check_service_manager(&self) -> Result<(), ServiceRegistrationError>;

    /// Ends each `gluono` process of this account that listens on a port of
    /// `127.0.0.1`, `gluonow` among them on Windows. A process of another
    /// program or of another account there is left alone.
    ///
    /// # Arguments
    ///
    /// * `port` - The port this account's service listens on.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a program that lists the listeners,
    /// names a process or ends it, and failed.
    fn stop_service_process(&self, port: u16) -> Result<(), ProgramRunError>;

    /// Sends a process the request to quit a removal sends: `SIGTERM` on
    /// Linux and macOS, the word `quit` on its pipe on Windows. The pipe of
    /// another account's process refuses this account, which is
    /// [`QuitDelivery::NotMine`]. On Linux and macOS a signal that cannot
    /// be sent is [`QuitDelivery::Unreachable`].
    fn request_quit(&self, process: u32) -> QuitDelivery;

    /// Returns each of the files that a running process holds open. A file
    /// whose state cannot be learned counts as open.
    fn open_files(&self, files: &[PathBuf]) -> BTreeSet<PathBuf>;

    /// Starts a program that outlives this process, with no window and no
    /// standard input or output. It returns the process it started: the
    /// program on Linux and macOS, and on Windows the launcher that started
    /// the program and has exited.
    ///
    /// # Arguments
    ///
    /// * `program` - The program's path.
    /// * `environment` - Variables set for the program on top of this
    ///   process's.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when the program does not exist.
    /// * [`ProgramRunError::Start`] when it could not be started.
    /// * On Windows, the errors of [`crate::system::run_launcher`].
    fn start_detached(
        &self,
        program: &Path,
        arguments: &[&OsStr],
        environment: &[(&str, &OsStr)],
    ) -> Result<Child, ProgramRunError>;
}
