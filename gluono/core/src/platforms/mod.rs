//! What differs between Linux, macOS and Windows: the roots Gluono writes
//! under, a file only its owner reads, the signals that stop the service,
//! the end of a program with every program it started, the files a process
//! holds open, the requests to quit an install sends, and the service's
//! registration with the system's service manager. Each system's
//! implementation is compiled on that system alone.

mod environment;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod platform;
mod quit_request;
mod roots;
mod service_unit;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(test)]
use std::path::Path;
use std::process::Command;

#[cfg(any(target_os = "linux", target_os = "macos"))]
use crate::constants::SYSTEM_SHELL_PROGRAM;
#[cfg(target_os = "windows")]
use crate::constants::SYSTEM_TASKKILL_PROGRAM;
use crate::errors::ProgramRunError;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use crate::system::KillOperator;
#[cfg(target_os = "windows")]
use crate::system::TaskkillOperator;

pub use environment::PlatformEnvironment;
#[cfg(target_os = "linux")]
pub use linux::LinuxPlatform;
#[cfg(target_os = "macos")]
pub use macos::MacosPlatform;
pub use platform::Platform;
pub use quit_request::{QuitDelivery, QuitReason};
pub use roots::Roots;
pub use service_unit::{ServiceRegistration, ServiceUnitPlace, ServiceUnitRenderer};
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use unix::{QuitRequests, StopSignal};
#[cfg(target_os = "windows")]
pub use windows::WindowsPlatform;
#[cfg(target_os = "windows")]
pub use windows::{QuitRequests, StopSignal};

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
compile_error!("Gluono builds for Linux, macOS and Windows.");

/// Returns the platform of the system this program runs on.
#[cfg(target_os = "linux")]
pub fn current(environment: PlatformEnvironment) -> Box<dyn Platform> {
    Box::new(LinuxPlatform::new(environment))
}

/// Returns the platform of the system this program runs on.
#[cfg(target_os = "macos")]
pub fn current(environment: PlatformEnvironment) -> Box<dyn Platform> {
    Box::new(MacosPlatform::new(environment))
}

/// Returns the platform of the system this program runs on.
#[cfg(target_os = "windows")]
pub fn current(environment: PlatformEnvironment) -> Box<dyn Platform> {
    Box::new(WindowsPlatform::new(environment))
}

/// Starts a console program with no console window on Windows, and leaves
/// the command as it is on the other systems.
#[cfg(target_os = "windows")]
pub(crate) fn hide_console_window(command: &mut Command) {
    windows::hide_console_window(command);
}

/// Starts a console program with no console window on Windows, and leaves
/// the command as it is on the other systems.
#[cfg(not(target_os = "windows"))]
pub(crate) fn hide_console_window(_command: &mut Command) {}

/// Starts a program as the leader of a process group of its own on Linux
/// and macOS, so [`end_process_tree`] reaches every program it starts. On
/// Windows the command stays as it is: taskkill follows the processes a
/// process started.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn lead_own_process_group(command: &mut Command) {
    unix::lead_own_process_group(command);
}

/// Starts a program as the leader of a process group of its own on Linux
/// and macOS, so [`end_process_tree`] reaches every program it starts. On
/// Windows the command stays as it is: taskkill follows the processes a
/// process started.
#[cfg(target_os = "windows")]
pub(crate) fn lead_own_process_group(_command: &mut Command) {}

/// Ends a program started by [`lead_own_process_group`] and every program
/// it started, at once: `SIGKILL` to its process group on Linux and macOS,
/// and `taskkill /T /F` on Windows.
///
/// # Errors
///
/// Returns the [`ProgramRunError`] of a `kill` or a taskkill that failed.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn end_process_tree(process: u32) -> Result<(), ProgramRunError> {
    KillOperator::new(SYSTEM_SHELL_PROGRAM).kill_group(process)
}

/// Ends a program started by [`lead_own_process_group`] and every program
/// it started, at once: `SIGKILL` to its process group on Linux and macOS,
/// and `taskkill /T /F` on Windows.
///
/// # Errors
///
/// Returns the [`ProgramRunError`] of a `kill` or a taskkill that failed.
#[cfg(target_os = "windows")]
pub(crate) fn end_process_tree(process: u32) -> Result<(), ProgramRunError> {
    TaskkillOperator::new(SYSTEM_TASKKILL_PROGRAM).end_tree(process)
}

/// Returns whether only the file's owner reads and writes it.
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
pub(crate) fn is_owner_only(path: &Path) -> bool {
    unix::is_owner_only(path)
}

/// Returns whether only the file's owner reads and writes it.
#[cfg(all(test, target_os = "windows"))]
pub(crate) fn is_owner_only(path: &Path) -> bool {
    windows::is_owner_only(path)
}
