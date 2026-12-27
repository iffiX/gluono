//! The record of a clone whose download of LFS files has not ended: an
//! empty file in the clone's git directory, written before the download
//! and removed at its end. A download that fails, is cancelled, or whose
//! process ends leaves it, and the next download fetches what is missing.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use crate::constants::{LFS_CLONE_GIT_DIR_NAME, LFS_DOWNLOAD_RECORD_FILE_NAME};

/// Returns whether a clone's download of LFS files has not ended.
pub fn is_download_unfinished(folder: &Path) -> bool {
    record_path(folder).is_file()
}

/// Writes the record of a download that starts.
///
/// # Errors
///
/// Returns the [`io::Error`] of creating the file, with its path.
pub fn mark_download_unfinished(folder: &Path) -> Result<(), (PathBuf, io::Error)> {
    let path = record_path(folder);
    File::create(&path).map(drop).map_err(|error| (path, error))
}

/// Removes the record of a download that ended. A missing record is no
/// failure.
///
/// # Errors
///
/// Returns the [`io::Error`] of removing the file, with its path.
pub fn clear_download_unfinished(folder: &Path) -> Result<(), (PathBuf, io::Error)> {
    let path = record_path(folder);
    match fs::remove_file(&path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err((path, error)),
        _ => Ok(()),
    }
}

/// Returns the path of the record in a clone.
fn record_path(folder: &Path) -> PathBuf {
    folder
        .join(LFS_CLONE_GIT_DIR_NAME)
        .join(LFS_DOWNLOAD_RECORD_FILE_NAME)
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
    fn a_record_lasts_from_its_mark_to_its_clear() {
        let scratch = tempfile::tempdir().unwrap();
        let folder = scratch.path().join("atlas");
        fs::create_dir_all(folder.join(".git")).unwrap();
        assert!(!is_download_unfinished(&folder));
        mark_download_unfinished(&folder).unwrap();
        assert!(is_download_unfinished(&folder));
        mark_download_unfinished(&folder).unwrap();
        clear_download_unfinished(&folder).unwrap();
        assert!(!is_download_unfinished(&folder));
        clear_download_unfinished(&folder).unwrap();
        let gone = scratch.path().join("gone");
        assert!(!is_download_unfinished(&gone));
        assert!(mark_download_unfinished(&gone).is_err());
    }
}
