//! The LFS versions of files in every ref's history of a local clone:
//! each object a file's pointer names, once, with the oldest commit that
//! brought it. `gluono repo lfs versions` prints them, and the lists of a
//! clean and of a trash name each version by that commit.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::constants::{
    LFS_POINTER_SIZE_MAX, SYSTEM_GIT_PATHSPEC_BYTES_MAX, SYSTEM_GIT_PATHSPEC_PATHS_MAX,
};
use crate::errors::ProgramRunError;
use crate::lfs::LfsPointer;
use crate::system::{GitOperator, GitPathCommit};

/// Returns each LFS version of each file, oldest first: the versions its
/// commits' pointers name, each one with the first commit in the history's
/// order that names it. A commit whose file is no pointer names none, and a
/// file no commit changes has none. Git walks the history once for all the
/// files, named on its command line when they are few, and only the changes
/// of the files are kept from its output.
///
/// # Arguments
///
/// * `paths` - The files' paths from the top folder.
///
/// # Errors
///
/// Returns the [`ProgramRunError`] of a git that failed to run.
pub fn read_file_versions(
    git: &GitOperator,
    folder: &Path,
    paths: &BTreeSet<&str>,
) -> Result<BTreeMap<String, Vec<LfsFileVersion>>, ProgramRunError> {
    if paths.is_empty() {
        return Ok(BTreeMap::new());
    }
    let bytes: usize = paths.iter().map(|path| path.len() + 1).sum();
    let is_named =
        paths.len() <= SYSTEM_GIT_PATHSPEC_PATHS_MAX && bytes <= SYSTEM_GIT_PATHSPEC_BYTES_MAX;
    let named: Vec<&str> = if is_named {
        paths.iter().copied().collect()
    } else {
        Vec::new()
    };
    let mut changes: BTreeMap<String, Vec<(GitPathCommit, Option<String>)>> = BTreeMap::new();
    git.history_changes(folder, &named, &mut |commit| {
        for file in commit.files {
            if paths.contains(file.path.as_str()) {
                changes
                    .entry(file.path)
                    .or_default()
                    .push((commit.commit.clone(), file.blob));
            }
        }
    })?;
    let blobs: BTreeSet<&str> = changes
        .values()
        .flatten()
        .filter_map(|(_, blob)| blob.as_deref())
        .collect();
    let blobs: Vec<String> = blobs.into_iter().map(str::to_owned).collect();
    let small: Vec<String> = git
        .object_headers(folder, &blobs)?
        .into_iter()
        .flatten()
        .filter(|header| header.kind == "blob" && header.size < LFS_POINTER_SIZE_MAX)
        .map(|header| header.oid)
        .collect();
    let contents: BTreeMap<String, Vec<u8>> = small
        .iter()
        .cloned()
        .zip(git.blob_contents(folder, &small)?)
        .filter_map(|(blob, bytes)| Some((blob, bytes?)))
        .collect();
    Ok(paths
        .iter()
        .map(|path| {
            let (commits, bytes): (Vec<GitPathCommit>, Vec<Option<Vec<u8>>>) = changes
                .remove(*path)
                .unwrap_or_default()
                .into_iter()
                .map(|(commit, blob)| (commit, blob.and_then(|blob| contents.get(&blob).cloned())))
                .unzip();
            ((*path).to_owned(), file_versions(commits, bytes))
        })
        .collect())
}

/// Returns the versions of a file from its commits, each before its
/// parents, and the bytes of the file in each.
fn file_versions(
    commits: Vec<GitPathCommit>,
    contents: Vec<Option<Vec<u8>>>,
) -> Vec<LfsFileVersion> {
    let mut versions: Vec<LfsFileVersion> = Vec::new();
    for (commit, bytes) in commits.into_iter().zip(contents).rev() {
        let Some(pointer) = bytes.as_deref().and_then(LfsPointer::parse) else {
            continue;
        };
        if !versions.iter().any(|seen| seen.pointer.oid == pointer.oid) {
            versions.push(LfsFileVersion { commit, pointer });
        }
    }
    versions
}

/// An LFS version of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsFileVersion {
    /// The oldest commit that names it.
    pub commit: GitPathCommit,
    /// The file's pointer in that commit.
    pub pointer: LfsPointer,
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
    use crate::backends::Oid;

    fn commit(id: &str, committed_at: u64) -> GitPathCommit {
        GitPathCommit {
            commit: id.to_owned(),
            committed_at,
            time: String::new(),
        }
    }

    fn pointer_text(n: u8, size: u64) -> Vec<u8> {
        format!("version https://git-lfs.github.com/spec/v1\noid sha256:{n:064x}\nsize {size}\n")
            .into_bytes()
    }

    #[test]
    fn each_version_is_named_once_by_the_oldest_commit_with_it() {
        // Newest first, as git log lists them: c4 brings 2 back after c3
        // changed it to 3, c2 is no pointer, and c1 brought 2 first.
        let commits = vec![
            commit("c4", 40),
            commit("c3", 30),
            commit("c2", 20),
            commit("c1", 10),
            commit("c0", 5),
        ];
        let contents = vec![
            Some(pointer_text(2, 200)),
            Some(pointer_text(3, 300)),
            Some(b"plain text".to_vec()),
            Some(pointer_text(2, 200)),
            None,
        ];
        let versions = file_versions(commits, contents);
        let named: Vec<(&str, Oid)> = versions
            .iter()
            .map(|version| (version.commit.commit.as_str(), version.pointer.oid.clone()))
            .collect();
        assert_eq!(
            named,
            [
                ("c1", Oid::parse(&format!("{:064x}", 2)).unwrap()),
                ("c3", Oid::parse(&format!("{:064x}", 3)).unwrap()),
            ]
        );
        assert_eq!(versions[1].pointer.size, 300);
    }
}
