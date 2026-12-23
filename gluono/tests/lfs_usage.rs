//! Drives `lfs/usage.rs` through the public API on scratch repositories:
//! the two sets of E8's history against the count by hand, and each
//! history that is not trusted for a clean.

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

use std::fs;
use std::path::Path;

use fakes::{E8_IN_USE, E8_OBSOLETE, LfsScratch, build_e8};
use gluono::backends::{Oid, RepositoryPrefix};
use gluono::errors::UsageReadError;
use gluono::lfs::LfsUsage;
use gluono::system::GitOperator;

fn atlas() -> RepositoryPrefix {
    RepositoryPrefix::new("acme", "atlas").unwrap()
}

fn operator(scratch: &LfsScratch) -> GitOperator {
    GitOperator::new(Some(scratch.path().join("gitconfig")))
}

/// Returns the names of a set's objects, in name order.
fn names<'a>(scratch: &LfsScratch, oids: impl Iterator<Item = &'a Oid>) -> Vec<String> {
    let mut names: Vec<String> = oids
        .map(|oid| {
            scratch
                .names
                .get(oid.as_str())
                .cloned()
                .unwrap_or_else(|| oid.as_str().to_owned())
        })
        .collect();
    names.sort();
    names
}

/// Returns the code of the refusal a clean of a clone gets.
fn refusal_code(scratch: &LfsScratch, work: &Path, prefix: &RepositoryPrefix) -> String {
    match LfsUsage::read_for_clean(&operator(scratch), work, prefix) {
        Err(UsageReadError::Refused(refusal)) => refusal.code().as_str().to_owned(),
        other => panic!("no refusal: {other:?}"),
    }
}

#[test]
fn the_sets_of_e8_s_history_match_the_count_by_hand() {
    let Some(mut scratch) = LfsScratch::new() else {
        return;
    };
    let history = build_e8(&mut scratch);
    let before = LfsUsage::read(&operator(&scratch), &history.work).unwrap();
    assert!(!names(&scratch, before.in_use.keys()).contains(&"R2".to_owned()));
    let usage = LfsUsage::read_for_clean(&operator(&scratch), &history.work, &atlas()).unwrap();
    assert_eq!(names(&scratch, usage.in_use.keys()), E8_IN_USE);
    assert_eq!(names(&scratch, usage.obsolete.keys()), E8_OBSOLETE);
    assert_eq!(
        names(&scratch, usage.tag_reached.iter()),
        ["A2", "AF", "F1", "T1"]
    );
    let path_of = |name: &str| {
        let oid = Oid::parse(&scratch.oid(name)).unwrap();
        let object = usage.object(&oid).unwrap().0;
        (
            object.paths.iter().cloned().collect::<Vec<_>>(),
            object.size,
        )
    };
    assert_eq!(path_of("A1"), (vec!["model.bin".to_owned()], 12));
    assert_eq!(path_of("D1").0, ["old.bin"]);
    assert_eq!(path_of("R1").0, ["only.bin"]);
    assert_eq!(path_of("N1").0, ["notes.dat"]);
    assert!(path_of("T1").0.contains(&"textures/tex.bin".to_owned()));
}

#[test]
fn a_detached_worktree_s_commit_is_in_use_and_a_stash_s_object_obsolete() {
    let Some(mut scratch) = LfsScratch::new() else {
        return;
    };
    let history = build_e8(&mut scratch);
    let worktree = scratch.path().join("worktree");
    scratch.git(
        &history.work,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            worktree.to_str().unwrap(),
            &history.commits["C1"],
        ],
    );
    scratch.put_file(&history.work, "model.bin", "S1");
    scratch.git(&history.work, &["stash", "-q"]);
    let usage = LfsUsage::read_for_clean(&operator(&scratch), &history.work, &atlas()).unwrap();
    let in_use = names(&scratch, usage.in_use.keys());
    assert!(in_use.contains(&"A1".to_owned()), "{in_use:?}");
    assert!(in_use.contains(&"D1".to_owned()), "{in_use:?}");
    assert_eq!(names(&scratch, usage.obsolete.keys()), ["R1", "S1"]);
}

#[test]
fn a_failed_fetch_means_no_clean() {
    let Some(mut scratch) = LfsScratch::new() else {
        return;
    };
    let history = build_e8(&mut scratch);
    let remote = scratch.path().join("remotes").join("acme");
    fs::rename(&remote, scratch.path().join("moved")).unwrap();
    assert_eq!(
        refusal_code(&scratch, &history.work, &atlas()),
        "clean_fetch_failed"
    );
}

#[test]
fn a_shallow_or_a_partial_or_a_single_branch_clone_means_no_clean() {
    let Some(mut scratch) = LfsScratch::new() else {
        return;
    };
    build_e8(&mut scratch);
    let remote = scratch
        .path()
        .join("remotes")
        .join("acme")
        .join("atlas.git");
    scratch.git(&remote, &["config", "uploadpack.allowFilter", "true"]);
    for (folder, option, code) in [
        ("shallow", "--depth=1", "clean_shallow"),
        ("partial", "--filter=blob:none", "clean_partial_clone"),
        ("single", "--single-branch", "clean_remote_incomplete"),
    ] {
        scratch.git(
            scratch.path(),
            &[
                "clone",
                "-q",
                option,
                "https://github.com/acme/atlas.git",
                folder,
            ],
        );
        let clone = scratch.path().join(folder);
        assert_eq!(refusal_code(&scratch, &clone, &atlas()), code, "{folder}");
    }
}

#[test]
fn replace_refs_or_another_repository_s_prefix_mean_no_clean() {
    let Some(mut scratch) = LfsScratch::new() else {
        return;
    };
    let history = build_e8(&mut scratch);
    let other = RepositoryPrefix::new("acme", "other").unwrap();
    assert_eq!(
        refusal_code(&scratch, &history.work, &other),
        "clean_remote_missing"
    );
    scratch.git(
        &history.work,
        &["replace", &history.commits["C3"], &history.commits["C2"]],
    );
    assert_eq!(
        refusal_code(&scratch, &history.work, &atlas()),
        "clean_history_replaced"
    );
}
