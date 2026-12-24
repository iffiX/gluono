//! What differs between Linux, macOS and Windows: the roots Gluono writes
//! under, a file only its owner reads, the signals that stop the service,
//! and the service's registration with the system's service manager. Each
//! system's implementation is compiled on that system alone.

mod environment;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod platform;
mod roots;
mod service_unit;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(test)]
use std::path::Path;
use std::process::Command;

pub use environment::PlatformEnvironment;
#[cfg(target_os = "linux")]
pub use linux::LinuxPlatform;
#[cfg(target_os = "macos")]
pub use macos::MacosPlatform;
pub use platform::Platform;
pub use roots::Roots;
pub use service_unit::{ServiceRegistration, ServiceUnitPlace, ServiceUnitRenderer};
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use unix::StopSignal;
#[cfg(target_os = "windows")]
pub use windows::StopSignal;
#[cfg(target_os = "windows")]
pub use windows::WindowsPlatform;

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
