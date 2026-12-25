//! Drives `lfs/file_versions.rs` through the public API on a scratch
//! repository with branches, merges, a delete, a rename and a version that
//! comes back: the one walk of the history names each version by the same
//! commit as `git log` of the file's own path, with the paths on git's
//! command line and without them.

// A test fails by panicking.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]

mod fakes;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use fakes::LfsScratch;
use gluono::lfs::read_file_versions;
use gluono::system::GitOperator;

const PATHS: [&str; 8] = [
    "a.bin",
    "b.bin",
    "c.bin",
    "keep.bin",
    "k/keep.bin",
    "old.bin",
    "notes.bin",
    "nothing.bin",
];

/// Returns each version of a file as `git log` of its path names it: the
/// commit and the oid, oldest first, each oid once with the first commit
/// in the reversed order of the log that names it.
fn versions_by_path_log(scratch: &LfsScratch, work: &Path, path: &str) -> Vec<(String, String)> {
    let log = scratch.git(
        work,
        &[
            "--literal-pathspecs",
            "log",
            "--all",
            "--full-history",
            "--topo-order",
            "--format=%H",
            "--",
            path,
        ],
    );
    let mut versions: Vec<(String, String)> = Vec::new();
    for commit in log.lines().rev() {
        let names = scratch.git(work, &["ls-tree", commit, "--", path]);
        let Some(blob) = names.split_whitespace().nth(2) else {
            continue;
        };
        let text = scratch.git(work, &["cat-file", "blob", blob]);
        let Some(oid) = text
            .lines()
            .find_map(|line| line.strip_prefix("oid sha256:"))
            .filter(|_| text.starts_with("version https://git-lfs.github.com/spec/v1"))
        else {
            continue;
        };
        if !versions.iter().any(|(_, seen)| seen == oid) {
            versions.push((commit.to_owned(), oid.to_owned()));
        }
    }
    versions
}

#[test]
fn one_walk_names_each_version_by_the_commit_of_its_path_s_own_log() {
    let Some(mut scratch) = LfsScratch::new() else {
        return;
    };
    let work = scratch.new_clone("work", "acme/atlas", "acme/atlas");
    scratch.put_file(&work, "a.bin", "A1");
    scratch.put_file(&work, "b.bin", "B1");
    scratch.put_file(&work, "keep.bin", "K1");
    scratch.put_file(&work, "old.bin", "O1");
    fs::write(work.join("notes.bin"), "plain text\n").unwrap();
    scratch.commit(&work, "C1");
    let first = scratch.git(&work, &["rev-parse", "HEAD"]).trim().to_owned();
    scratch.git(&work, &["checkout", "-q", "-b", "side"]);
    scratch.put_file(&work, "a.bin", "A2");
    scratch.commit(&work, "S1");
    scratch.put_file(&work, "b.bin", "B2");
    scratch.commit(&work, "S2");
    scratch.put_file(&work, "c.bin", "X1");
    scratch.commit(&work, "S3");
    scratch.git(&work, &["checkout", "-q", "main"]);
    scratch.put_file(&work, "a.bin", "A3");
    scratch.put_file(&work, "b.bin", "B2");
    fs::remove_file(work.join("old.bin")).unwrap();
    scratch.put_file(&work, "notes.bin", "N1");
    scratch.commit(&work, "M1");
    scratch.git(&work, &["merge", "-q", "--no-commit", "-X", "ours", "side"]);
    scratch.put_file(&work, "a.bin", "A4");
    scratch.commit(&work, "Merge of side.");
    scratch.put_file(&work, "a.bin", "A2");
    scratch.put_file(&work, "old.bin", "O1");
    fs::create_dir_all(work.join("k")).unwrap();
    scratch.git(&work, &["mv", "keep.bin", "k/keep.bin"]);
    scratch.commit(&work, "M2");
    scratch.git(&work, &["checkout", "-q", "-b", "other", &first]);
    scratch.put_file(&work, "b.bin", "B3");
    scratch.put_file(&work, "a.bin", "A2");
    scratch.commit(&work, "T1");
    scratch.git(&work, &["tag", "t1"]);
    scratch.git(&work, &["checkout", "-q", "main"]);
    scratch.git(&work, &["merge", "-q", "-s", "ours", "--no-edit", "other"]);
    scratch.git(&work, &["branch", "-q", "-D", "other"]);
    let git = GitOperator::new(Some(scratch.path().join("gitconfig")));
    let paths: BTreeSet<&str> = PATHS.into_iter().collect();
    let read = read_file_versions(&git, &work, &paths).unwrap();
    assert_eq!(
        read.keys().map(String::as_str).collect::<BTreeSet<_>>(),
        paths
    );
    // Past 16 paths git walks every file, and the versions stay.
    let filler: Vec<String> = (0..20).map(|n| format!("zz/{n:04}.bin")).collect();
    let mut many = paths.clone();
    many.extend(filler.iter().map(String::as_str));
    let wide = read_file_versions(&git, &work, &many).unwrap();
    for path in PATHS {
        assert_eq!(wide[path], read[path], "{path}");
    }
    assert!(wide[filler[0].as_str()].is_empty());
    for path in PATHS {
        let walked: Vec<(String, String)> = read[path]
            .iter()
            .map(|version| {
                (
                    version.commit.commit.clone(),
                    version.pointer.oid.as_str().to_owned(),
                )
            })
            .collect();
        assert_eq!(
            walked,
            versions_by_path_log(&scratch, &work, path),
            "{path}"
        );
    }
    let named = |path: &str| -> BTreeSet<String> {
        read[path]
            .iter()
            .map(|version| scratch.names[version.pointer.oid.as_str()].clone())
            .collect()
    };
    assert_eq!(
        named("a.bin"),
        BTreeSet::from(["A1", "A2", "A3", "A4"].map(String::from))
    );
    assert_eq!(named("old.bin"), BTreeSet::from(["O1".to_owned()]));
    assert_eq!(named("notes.bin"), BTreeSet::from(["N1".to_owned()]));
    assert!(read["nothing.bin"].is_empty());
    for version in read.values().flatten() {
        assert_eq!(version.commit.time.len(), 16, "{version:?}");
    }
}
