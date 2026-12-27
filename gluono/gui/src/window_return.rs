//! The record of a window that an upgrade asked to quit while it was
//! hidden: the empty file `window_hidden` in the state root. The install
//! starts the window again with `--return`, which takes the record and
//! starts hidden.

use std::io;
use std::path::Path;

use crate::constants::WINDOW_HIDDEN_FILE_NAME;

/// Writes the record when the window is hidden, and removes it when the
/// window is shown.
///
/// # Errors
///
/// Returns the [`io::Error`] of the state root or the file.
pub fn record_hidden(state_root: &Path, is_hidden: bool) -> io::Result<()> {
    let path = state_root.join(WINDOW_HIDDEN_FILE_NAME);
    if is_hidden {
        std::fs::create_dir_all(state_root)?;
        std::fs::write(path, b"")
    } else {
        remove_record(&path).map(|_| ())
    }
}

/// Removes the record, and returns whether it was there.
///
/// # Errors
///
/// Returns the [`io::Error`] of a file that cannot be removed.
pub fn take_hidden(state_root: &Path) -> io::Result<bool> {
    remove_record(&state_root.join(WINDOW_HIDDEN_FILE_NAME))
}

/// Removes a file, and returns whether it was there.
fn remove_record(path: &Path) -> io::Result<bool> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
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

    #[test]
    fn a_hidden_window_is_taken_once() {
        let scratch = tempfile::tempdir().unwrap();
        let state_root = scratch.path().join("state");
        record_hidden(&state_root, true).unwrap();
        assert!(state_root.join(WINDOW_HIDDEN_FILE_NAME).is_file());
        assert!(take_hidden(&state_root).unwrap());
        assert!(!take_hidden(&state_root).unwrap());
    }

    #[test]
    fn a_shown_window_removes_the_record() {
        let scratch = tempfile::tempdir().unwrap();
        record_hidden(scratch.path(), true).unwrap();
        record_hidden(scratch.path(), false).unwrap();
        assert!(!take_hidden(scratch.path()).unwrap());
        record_hidden(&scratch.path().join("missing"), false).unwrap();
    }
}
