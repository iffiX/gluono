//! The files git-lfs writes a download into, in a clone's
//! `.git/lfs/incomplete`: `<oid>.part`, the bytes of a download that failed,
//! which the next download of the object continues from; and
//! `<oid><digits>`, a download in progress, which a killed git-lfs leaves
//! and no later run reads.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::backends::Oid;
use crate::constants::{LFS_CLONE_GIT_DIR_NAME, LFS_INCOMPLETE_DIR, LFS_OID_LENGTH};
use crate::platforms::Platform;

/// Returns the names in a clone's `.git/lfs/incomplete`, empty when the
/// folder is missing.
pub fn incomplete_names(folder: &Path) -> BTreeSet<OsString> {
    fs::read_dir(incomplete_dir(folder))
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.file_name())
                .collect()
        })
        .unwrap_or_default()
}

/// Removes the downloads in progress that a stopped run of git-lfs left in
/// a clone's `.git/lfs/incomplete`, and returns the files it removed. A
/// file is removed when its name is a download in progress, it was not
/// there before the run, it was last written before the run's programs
/// ended, and no running process holds it open: a git-lfs that runs at the
/// same moment holds its own file open while it writes it. A file that
/// cannot be removed stays.
///
/// # Arguments
///
/// * `platform` - Tells the files a running process holds open.
/// * `before` - The names [`incomplete_names`] returned before the run.
/// * `ended_at` - The moment the run's programs had all ended.
pub fn remove_left_downloads(
    platform: &dyn Platform,
    folder: &Path,
    before: &BTreeSet<OsString>,
    ended_at: SystemTime,
) -> Vec<PathBuf> {
    let directory = incomplete_dir(folder);
    let candidates: Vec<PathBuf> = incomplete_names(folder)
        .into_iter()
        .filter(|name| !before.contains(name) && is_download_in_progress(name))
        .filter_map(|name| fs::canonicalize(directory.join(name)).ok())
        .filter(|path| {
            fs::metadata(path)
                .and_then(|metadata| metadata.modified())
                .is_ok_and(|modified| modified <= ended_at)
        })
        .collect();
    let open = platform.open_files(&candidates);
    candidates
        .into_iter()
        .filter(|path| !open.contains(path) && fs::remove_file(path).is_ok())
        .collect()
}

/// Returns whether a name is git-lfs's name of a download in progress: an
/// object's oid followed by digits.
fn is_download_in_progress(name: &OsString) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    let (Some(oid), Some(digits)) = (name.get(..LFS_OID_LENGTH), name.get(LFS_OID_LENGTH..)) else {
        return false;
    };
    Oid::parse(oid).is_some()
        && !digits.is_empty()
        && digits.bytes().all(|byte| byte.is_ascii_digit())
}

/// Returns a clone's `.git/lfs/incomplete`.
fn incomplete_dir(folder: &Path) -> PathBuf {
    folder.join(LFS_CLONE_GIT_DIR_NAME).join(LFS_INCOMPLETE_DIR)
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
    use std::fs::File;
    use std::time::Duration;

    use super::*;
    use crate::platforms::{PlatformEnvironment, current};

    const OID: &str = "4d7a214614ab2935c943f9e0ff69d22eadbb8f32b1258daaa5e2ca24d17e2393";

    #[test]
    fn a_download_in_progress_is_an_oid_and_digits() {
        let names = [
            (format!("{OID}3528981310"), true),
            (format!("{OID}7"), true),
            (format!("{OID}.part"), false),
            (OID.to_owned(), false),
            (format!("{}3528981310", OID.to_uppercase()), false),
            ("tmp3528981310".to_owned(), false),
        ];
        for (name, expected) in names {
            assert_eq!(
                is_download_in_progress(&OsString::from(&name)),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn only_a_new_closed_download_in_progress_of_the_run_is_removed() {
        let scratch = tempfile::tempdir().unwrap();
        let folder = scratch.path();
        let directory = incomplete_dir(folder);
        fs::create_dir_all(&directory).unwrap();
        let older = format!("{OID}111");
        fs::write(directory.join(&older), b"older").unwrap();
        let before = incomplete_names(folder);
        let left = format!("{OID}222");
        let held = format!("{OID}333");
        let part = format!("{OID}.part");
        for name in [&left, &held, &part] {
            fs::write(directory.join(name), b"bytes").unwrap();
        }
        let _holder = File::open(directory.join(&held)).unwrap();
        let platform = current(PlatformEnvironment::default());
        let ended_at = SystemTime::now() + Duration::from_secs(1);
        let removed = remove_left_downloads(platform.as_ref(), folder, &before, ended_at);
        assert_eq!(removed, [fs::canonicalize(&directory).unwrap().join(&left)]);
        let kept = incomplete_names(folder);
        for name in [&older, &held, &part] {
            assert!(kept.contains(&OsString::from(name)), "{name}");
        }
        assert!(!kept.contains(&OsString::from(&left)));
    }

    #[test]
    fn a_download_written_after_the_run_ended_stays() {
        let scratch = tempfile::tempdir().unwrap();
        let folder = scratch.path();
        let directory = incomplete_dir(folder);
        fs::create_dir_all(&directory).unwrap();
        let name = format!("{OID}444");
        fs::write(directory.join(&name), b"bytes").unwrap();
        let platform = current(PlatformEnvironment::default());
        let ended_at = SystemTime::now() - Duration::from_secs(60);
        let removed = remove_left_downloads(platform.as_ref(), folder, &BTreeSet::new(), ended_at);
        assert!(removed.is_empty());
        assert!(directory.join(&name).is_file());
    }

    #[test]
    fn a_clone_with_no_incomplete_folder_has_nothing_to_remove() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = current(PlatformEnvironment::default());
        assert!(incomplete_names(scratch.path()).is_empty());
        let removed = remove_left_downloads(
            platform.as_ref(),
            scratch.path(),
            &BTreeSet::new(),
            SystemTime::now(),
        );
        assert!(removed.is_empty());
    }
}
