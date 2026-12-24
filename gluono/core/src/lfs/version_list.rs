//! What a clean moves or a storage's trash holds, by repository, by file
//! and by version: the one list the window's dialogs and the command line
//! show. A version is named by the commit `gluono repo lfs versions` gives
//! for it. A repository with no local folder here has the count and the
//! bytes of its objects alone.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::backends::{Oid, RepositoryPrefix};
use crate::lfs::{
    LfsCleanupPlan, LfsFileVersion, LfsTrashEntry, LfsTrashListing, LfsUsage, read_file_versions,
};
use crate::system::{GitOperator, GitPathCommit};

/// Returns the list of what a clean's plan moves. The versions of a
/// repository are named from the first local clone of its prefix.
///
/// # Arguments
///
/// * `clones` - Each local clone's top folder and its prefix.
pub fn list_clean(
    git: &GitOperator,
    clones: &[(PathBuf, RepositoryPrefix)],
    plan: &LfsCleanupPlan,
) -> LfsVersionList {
    let repositories = plan
        .repositories()
        .iter()
        .map(|cleanup| {
            let objects: Vec<(Oid, u64, String)> = cleanup
                .objects()
                .iter()
                .map(|object| {
                    let path = object
                        .paths
                        .first()
                        .cloned()
                        .unwrap_or_else(|| object.oid.as_str().to_owned());
                    (object.oid.clone(), object.size, path)
                })
                .collect();
            let commits = folder_of(clones, cleanup.prefix())
                .map(|folder| read_versions(git, folder, &objects))
                .unwrap_or_default();
            LfsListedRepository::with_files(cleanup.prefix().clone(), objects, &commits)
        })
        .collect();
    LfsVersionList { repositories }
}

/// Returns the list of what a storage's trash holds, in prefix order. A
/// prefix with a local clone here that git reads has its files, each object
/// under the first path the clone's history lists it at, or its oid when
/// the history has none.
///
/// # Arguments
///
/// * `clones` - Each local clone's top folder and its prefix.
pub fn list_trash(
    git: &GitOperator,
    clones: &[(PathBuf, RepositoryPrefix)],
    listing: &LfsTrashListing,
) -> LfsVersionList {
    let mut by_prefix: BTreeMap<&str, Vec<&LfsTrashEntry>> = BTreeMap::new();
    for entry in listing.entries() {
        by_prefix
            .entry(entry.prefix.as_str())
            .or_default()
            .push(entry);
    }
    let repositories = by_prefix
        .into_values()
        .filter_map(|entries| {
            let prefix = &entries.first()?.prefix;
            let objects: Vec<(Oid, u64)> = entries
                .iter()
                .map(|entry| (entry.oid.clone(), entry.size))
                .collect();
            let usage = folder_of(clones, prefix)
                .and_then(|folder| Some((folder, LfsUsage::read(git, folder).ok()?)));
            let Some((folder, usage)) = usage else {
                return Some(LfsListedRepository {
                    prefix: prefix.clone(),
                    objects: objects.len(),
                    bytes: objects.iter().map(|(_, size)| size).sum(),
                    files: None,
                });
            };
            let objects: Vec<(Oid, u64, String)> = objects
                .into_iter()
                .map(|(oid, size)| {
                    let path = usage
                        .object(&oid)
                        .and_then(|(used, _)| used.paths.first().cloned())
                        .unwrap_or_else(|| oid.as_str().to_owned());
                    (oid, size, path)
                })
                .collect();
            let commits = read_versions(git, folder, &objects);
            Some(LfsListedRepository::with_files(
                prefix.clone(),
                objects,
                &commits,
            ))
        })
        .collect();
    LfsVersionList { repositories }
}

/// Returns the first local clone of a prefix.
fn folder_of<'a>(
    clones: &'a [(PathBuf, RepositoryPrefix)],
    prefix: &RepositoryPrefix,
) -> Option<&'a Path> {
    clones
        .iter()
        .find(|(_, of)| of == prefix)
        .map(|(folder, _)| folder.as_path())
}

/// Reads the versions of each path of the objects, by path. A path git
/// fails to read has none, and its versions are named by no commit.
fn read_versions(
    git: &GitOperator,
    folder: &Path,
    objects: &[(Oid, u64, String)],
) -> BTreeMap<String, Vec<LfsFileVersion>> {
    let paths: BTreeSet<&str> = objects.iter().map(|(_, _, path)| path.as_str()).collect();
    paths
        .into_iter()
        .filter_map(|path| Some((path.to_owned(), read_file_versions(git, folder, path).ok()?)))
        .collect()
}

/// Orders two versions newest commit first, a version of no known commit
/// last, then by oid.
fn newest_first(a: &LfsListedVersion, b: &LfsListedVersion) -> Ordering {
    let time = |version: &LfsListedVersion| version.commit.as_ref().map(|c| c.committed_at);
    match (time(a), time(b)) {
        (Some(a_time), Some(b_time)) => b_time.cmp(&a_time),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
    .then_with(|| a.oid.cmp(&b.oid))
}

/// What a clean moves or a trash holds, by repository in prefix order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LfsVersionList {
    /// Each repository with an object, in prefix order.
    pub repositories: Vec<LfsListedRepository>,
}

impl LfsVersionList {
    /// Returns the bytes of every object of the list.
    pub fn bytes(&self) -> u64 {
        self.repositories
            .iter()
            .map(|repository| repository.bytes)
            .sum()
    }

    /// Returns the number of objects of the list.
    pub fn object_count(&self) -> usize {
        self.repositories
            .iter()
            .map(|repository| repository.objects)
            .sum()
    }
}

/// A repository of a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsListedRepository {
    /// The repository's prefix.
    pub prefix: RepositoryPrefix,
    /// The number of its objects.
    pub objects: usize,
    /// Their bytes.
    pub bytes: u64,
    /// Its files, largest first then by path, or `None` without a local
    /// folder here.
    pub files: Option<Vec<LfsListedFile>>,
}

impl LfsListedRepository {
    /// Returns a repository of objects grouped by file. Each object comes
    /// with its oid, its size and its path, and each path's versions name
    /// the commit of each object.
    fn with_files(
        prefix: RepositoryPrefix,
        objects: Vec<(Oid, u64, String)>,
        commits: &BTreeMap<String, Vec<LfsFileVersion>>,
    ) -> Self {
        let count = objects.len();
        let mut by_path: BTreeMap<String, Vec<LfsListedVersion>> = BTreeMap::new();
        for (oid, size, path) in objects {
            let commit = commits
                .get(&path)
                .and_then(|versions| versions.iter().find(|version| version.pointer.oid == oid))
                .map(|version| version.commit.clone());
            by_path
                .entry(path)
                .or_default()
                .push(LfsListedVersion { oid, size, commit });
        }
        let mut files: Vec<LfsListedFile> = by_path
            .into_iter()
            .map(|(path, mut versions)| {
                versions.sort_by(newest_first);
                LfsListedFile {
                    bytes: versions.iter().map(|version| version.size).sum(),
                    path,
                    versions,
                }
            })
            .collect();
        files.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.path.cmp(&b.path)));
        Self {
            prefix,
            objects: count,
            bytes: files.iter().map(|file| file.bytes).sum(),
            files: Some(files),
        }
    }
}

/// A file of a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsListedFile {
    /// The path from the top folder, or the oid of an object no path names.
    pub path: String,
    /// The bytes of its versions.
    pub bytes: u64,
    /// Its versions, newest commit first.
    pub versions: Vec<LfsListedVersion>,
}

/// A version of a file of a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsListedVersion {
    /// The object's oid.
    pub oid: Oid,
    /// Its size in the storage.
    pub size: u64,
    /// The commit `gluono repo lfs versions` names it by, or `None` when
    /// the history names it at no commit of its path.
    pub commit: Option<GitPathCommit>,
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
    use crate::lfs::LfsPointer;

    fn oid(n: u8) -> Oid {
        Oid::parse(&format!("{n:064x}")).unwrap()
    }

    fn version(n: u8, commit: &str, committed_at: u64) -> LfsFileVersion {
        LfsFileVersion {
            commit: GitPathCommit {
                commit: commit.to_owned(),
                committed_at,
                time: String::new(),
            },
            pointer: LfsPointer {
                oid: oid(n),
                size: 1,
            },
        }
    }

    #[test]
    fn files_go_largest_first_and_versions_newest_commit_first() {
        let prefix = RepositoryPrefix::new("acme", "atlas").unwrap();
        let objects = vec![
            (oid(1), 10, "a.bin".to_owned()),
            (oid(2), 30, "a.bin".to_owned()),
            (oid(3), 25, "a.bin".to_owned()),
            (oid(4), 100, "b.bin".to_owned()),
            (oid(5), 7, oid(5).as_str().to_owned()),
        ];
        let commits = BTreeMap::from([(
            "a.bin".to_owned(),
            vec![
                version(1, "c1", 100),
                version(2, "c2", 300),
                version(3, "c3", 200),
            ],
        )]);
        let repository = LfsListedRepository::with_files(prefix, objects, &commits);
        assert_eq!(repository.objects, 5);
        assert_eq!(repository.bytes, 172);
        let files = repository.files.unwrap();
        let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(paths, ["b.bin", "a.bin", oid(5).as_str()]);
        let a = &files[1];
        assert_eq!(a.bytes, 65);
        let named: Vec<(&str, u64)> = a
            .versions
            .iter()
            .map(|version| {
                let commit = version.commit.as_ref().unwrap();
                (commit.commit.as_str(), version.size)
            })
            .collect();
        assert_eq!(named, [("c2", 30), ("c3", 25), ("c1", 10)]);
        assert_eq!(files[0].versions[0].commit, None);
    }

    #[test]
    fn a_version_of_no_known_commit_goes_last() {
        let a = LfsListedVersion {
            oid: oid(1),
            size: 1,
            commit: None,
        };
        let b = LfsListedVersion {
            oid: oid(2),
            size: 1,
            commit: Some(version(2, "c", 1).commit),
        };
        assert_eq!(newest_first(&a, &b), Ordering::Greater);
        assert_eq!(newest_first(&b, &a), Ordering::Less);
        assert_eq!(newest_first(&a, &a), Ordering::Equal);
    }
}
