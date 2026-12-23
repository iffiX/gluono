//! The owner-only file of Linux and macOS, mode 600 from its creation, and
//! the signals that stop the service.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use tokio::signal::unix::{Signal, SignalKind, signal};

use crate::constants::PLATFORM_OWNER_ONLY_MODE;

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
}
