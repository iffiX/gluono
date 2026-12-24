//! What each tracked pattern matches in the working tree: the files of the
//! index and their total size. git decides which files LFS takes and which
//! pattern's line sets that, and a file left as an LFS pointer counts at its
//! object's size.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;

use serde::Serialize;

use crate::constants::{
    LFS_PATTERN_ATTRIBUTE, LFS_PATTERN_ATTRIBUTES_FILE_NAME, LFS_POINTER_SIZE_MAX,
};
use crate::errors::{GitCommandError, RepositoryLfsError};
use crate::lfs::{LfsAttributeFiles, LfsPointer, TrackedPattern};
use crate::system::GitOperator;

/// Returns what each tracked pattern of a clone matches among the files of
/// its index, in the order of [`LfsAttributeFiles::tracked_patterns`].
///
/// # Errors
///
/// * [`RepositoryLfsError::Git`] when git failed.
/// * [`RepositoryLfsError::File`] when the temporary attributes file could
///   not be written.
pub fn count_pattern_matches(
    git: &GitOperator,
    folder: &Path,
    files: &LfsAttributeFiles,
) -> Result<Vec<LfsPatternMatch>, RepositoryLfsError> {
    let tracked = files.tracked_patterns();
    let mut matches: Vec<(TrackedPattern, LfsPatternMatch)> = tracked
        .iter()
        .map(|pattern| {
            let found = LfsPatternMatch {
                pattern: pattern.label(),
                files: 0,
                size: 0,
            };
            (pattern.clone(), found)
        })
        .collect();
    if tracked.is_empty() {
        return Ok(Vec::new());
    }
    let paths = git.files(folder, false)?;
    for (path, pattern) in patterns_of_paths(git, folder, files, &paths)? {
        let Some((_, found)) = matches.iter_mut().find(|(tracked, _)| *tracked == pattern) else {
            continue;
        };
        if let Ok(size) = file_size(&folder.join(&path)) {
            found.files += 1;
            found.size += size;
        }
    }
    Ok(matches.into_iter().map(|(_, found)| found).collect())
}

/// Returns the tracked pattern of each path whose filter git says is LFS,
/// the pattern whose line sets that. A path of no tracked pattern, as one an
/// attributes file outside the repository sets, is absent. git matches the
/// paths against a temporary attributes file in the git directory that
/// numbers the patterns.
///
/// # Arguments
///
/// * `paths` - Paths from the top folder. A path needs no file.
///
/// # Errors
///
/// * [`RepositoryLfsError::Git`] when git failed.
/// * [`RepositoryLfsError::File`] when the temporary attributes file could
///   not be written.
pub fn patterns_of_paths(
    git: &GitOperator,
    folder: &Path,
    files: &LfsAttributeFiles,
    paths: &[String],
) -> Result<BTreeMap<String, TrackedPattern>, RepositoryLfsError> {
    let tracked = files.tracked_patterns();
    if tracked.is_empty() || paths.is_empty() {
        return Ok(BTreeMap::new());
    }
    let lfs_paths: BTreeSet<String> = git
        .attribute_values(folder, "filter", paths, None)?
        .into_iter()
        .filter(|(_, value)| value == "lfs")
        .map(|(path, _)| path)
        .collect();
    let lfs_paths: Vec<String> = lfs_paths.into_iter().collect();
    if lfs_paths.is_empty() {
        return Ok(BTreeMap::new());
    }
    let file_name = format!("{LFS_PATTERN_ATTRIBUTES_FILE_NAME}{}", std::process::id());
    let attributes_file = git
        .git_path(folder, &file_name)
        .map_err(GitCommandError::from)?;
    let text = files.numbered_lines(&tracked, LFS_PATTERN_ATTRIBUTE);
    fs::write(&attributes_file, text).map_err(|source| RepositoryLfsError::File {
        path: attributes_file.clone(),
        source,
    })?;
    // The path from the top folder, since git cannot open a verbatim Windows
    // path, as `\\?\C:\...`.
    let file_for_git = attributes_file
        .strip_prefix(folder)
        .unwrap_or(&attributes_file);
    let values = git.attribute_values(
        folder,
        LFS_PATTERN_ATTRIBUTE,
        &lfs_paths,
        Some(file_for_git),
    );
    // A file left behind numbers patterns nobody reads.
    let _ = fs::remove_file(&attributes_file);
    Ok(values?
        .into_iter()
        .filter_map(|(path, value)| {
            let pattern = tracked.get(value.parse::<usize>().ok()?)?;
            Some((path, pattern.clone()))
        })
        .collect())
}

/// Returns a file's size, or its object's size when it is an LFS pointer.
fn file_size(path: &Path) -> io::Result<u64> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    if metadata.len() >= LFS_POINTER_SIZE_MAX {
        return Ok(metadata.len());
    }
    let bytes = fs::read(path)?;
    Ok(LfsPointer::parse(&bytes).map_or(metadata.len(), |pointer| pointer.size))
}

/// What a tracked pattern matches in the working tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LfsPatternMatch {
    /// The pattern as [`TrackedPattern::label`] shows it, as `*.blend`.
    pub pattern: String,
    /// The number of files it matches.
    pub files: u64,
    /// The files' total size in bytes.
    pub size: u64,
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
    fn a_small_file_that_is_no_pointer_counts_at_its_own_size() {
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("small.bin");
        fs::write(&path, b"twelve bytes").unwrap();
        assert_eq!(file_size(&path).unwrap(), 12);
        fs::write(
            &path,
            "version https://git-lfs.github.com/spec/v1\noid sha256:4d7a214614ab2935c943f9e0ff69d22eadbb8f32b1258daaa5e2ca24d17e2393\nsize 900000000\n",
        )
        .unwrap();
        assert_eq!(file_size(&path).unwrap(), 900_000_000);
        assert!(file_size(&scratch.path().join("missing")).is_err());
        assert!(file_size(scratch.path()).is_err());
    }
}
