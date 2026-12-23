//! Drives `gluono lfs clean`, `versions` and `restore` through the built
//! program, in a scratch clone of E8's history with a scratch directory
//! storage: the plan, the clean, the restore to the listing before, a no, a
//! failed fetch and a shallow clone.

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
use std::process::Output;

use fakes::{E8_IN_USE, LfsScratch, build_e8};

fn stdout_of(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

#[test]
fn a_dry_run_prints_the_plan_by_file_and_moves_nothing() {
    let Some(mut scratch) = LfsScratch::with_storage() else {
        return;
    };
    let history = build_e8(&mut scratch);
    let before = scratch.listing();
    let output = scratch.gluono(&history.work, &["lfs", "clean", "--dry-run"], "");
    let stdout = stdout_of(&output);
    assert!(output.status.success(), "{output:?}");
    for line in [
        "Fetching every remote of ",
        "acme/atlas: 2 obsolete objects, 24 B",
        "  model.bin: 1 versions, 12 B",
        "  old.bin: 1 versions, 12 B",
        "Total: 2 objects, 24 B",
        "Nothing was moved: --dry-run.",
    ] {
        assert!(stdout.contains(line), "{line} in {stdout}");
    }
    assert_eq!(scratch.listing(), before);
}

#[test]
fn a_clean_moves_the_old_obsolete_objects_and_a_restore_brings_back_the_listing() {
    let Some(mut scratch) = LfsScratch::with_storage() else {
        return;
    };
    let history = build_e8(&mut scratch);
    let before = scratch.listing();
    let cleaned = scratch.gluono(&history.work, &["lfs", "clean", "--yes"], "");
    assert!(cleaned.status.success(), "{cleaned:?}");
    assert!(
        stdout_of(&cleaned).contains("Moved 2 objects, 24 B, to the trash of lab-nas."),
        "{cleaned:?}"
    );
    assert_eq!(scratch.names_under("_trash/acme/atlas/"), ["A1", "D1"]);
    let mut kept: Vec<String> = E8_IN_USE.iter().map(|name| (*name).to_owned()).collect();
    kept.extend(["R1".to_owned(), "U1".to_owned()]);
    kept.sort();
    assert_eq!(scratch.names_under("acme/atlas/"), kept);
    assert_eq!(scratch.names_under("acme/other/"), ["A1"]);

    let again = scratch.gluono(&history.work, &["lfs", "clean", "--yes"], "");
    assert!(again.status.success(), "{again:?}");
    assert!(
        stdout_of(&again).contains("Nothing to clean in lab-nas"),
        "{again:?}"
    );

    let versions = scratch.gluono(&history.work, &["lfs", "versions", "model.bin"], "");
    assert!(versions.status.success(), "{versions:?}");
    let lines: Vec<String> = stdout_of(&versions).lines().map(str::to_owned).collect();
    let state_of = |name: &str| {
        let oid = scratch.oid(name);
        lines
            .iter()
            .find(|line| line.ends_with(&oid))
            .unwrap_or_else(|| panic!("no line of {name} in {lines:?}"))
            .clone()
    };
    assert_eq!(lines.len(), 5, "{lines:?}");
    assert!(
        state_of("A1").contains("  12 B  in the trash  "),
        "{lines:?}"
    );
    assert!(
        state_of("A1").starts_with(&history.commits["C1"][..10]),
        "{lines:?}"
    );
    for name in ["A2", "A3", "AD", "AF"] {
        assert!(state_of(name).contains("  in use  "), "{name}: {lines:?}");
    }
    assert!(lines[0].contains(&scratch.oid("A1")), "{lines:?}");

    let by_oid = scratch.gluono(&history.work, &["lfs", "restore", &scratch.oid("A1")], "");
    assert!(by_oid.status.success(), "{by_oid:?}");
    assert!(stdout_of(&by_oid).contains("Restored "), "{by_oid:?}");
    let folder = history.work.join("textures");
    let by_path = scratch.gluono(
        &folder,
        &["lfs", "restore", "../old.bin", &history.commits["C1"]],
        "",
    );
    assert!(by_path.status.success(), "{by_path:?}");
    assert_eq!(scratch.listing(), before);

    let in_place = scratch.gluono(&history.work, &["lfs", "restore", &scratch.oid("A1")], "");
    assert!(
        stdout_of(&in_place).contains("is in storage lab-nas already"),
        "{in_place:?}"
    );
    let missing = scratch.gluono(&history.work, &["lfs", "restore", &"0".repeat(64)], "");
    assert_eq!(missing.status.code(), Some(1), "{missing:?}");
    assert!(
        stderr_of(&missing).contains("The trash has no object"),
        "{missing:?}"
    );
    let not_lfs = scratch.gluono(
        &history.work,
        &["lfs", "restore", "notes.dat", &history.commits["C1"]],
        "",
    );
    assert!(
        stderr_of(&not_lfs).contains("is no LFS file"),
        "{not_lfs:?}"
    );
}

#[test]
fn a_no_to_the_question_moves_nothing() {
    let Some(mut scratch) = LfsScratch::with_storage() else {
        return;
    };
    let history = build_e8(&mut scratch);
    let before = scratch.listing();
    let output = scratch.gluono(&history.work, &["lfs", "clean"], "n\n");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stdout = stdout_of(&output);
    assert!(stdout.contains("[y/N]"), "{stdout}");
    assert!(stdout.contains("Nothing was changed."), "{stdout}");
    assert_eq!(scratch.listing(), before);
}

#[test]
fn a_failed_fetch_or_a_shallow_clone_cleans_nothing() {
    let Some(mut scratch) = LfsScratch::with_storage() else {
        return;
    };
    let history = build_e8(&mut scratch);
    let before = scratch.listing();
    scratch.git(
        scratch.path(),
        &[
            "clone",
            "-q",
            "--depth=1",
            "https://github.com/acme/atlas.git",
            "shallow",
        ],
    );
    let shallow = scratch.gluono(
        &scratch.path().join("shallow"),
        &["lfs", "clean", "--yes"],
        "",
    );
    assert_eq!(shallow.status.code(), Some(1), "{shallow:?}");
    assert!(
        stderr_of(&shallow).contains("is a shallow clone"),
        "{shallow:?}"
    );
    let remotes = scratch.path().join("remotes");
    fs::rename(&remotes, scratch.path().join("moved")).unwrap();
    let failed = scratch.gluono(&history.work, &["lfs", "clean", "--yes"], "");
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    assert!(
        stderr_of(&failed).contains("git fetch --all --tags failed"),
        "{failed:?}"
    );
    assert_eq!(scratch.listing(), before);
}

#[test]
fn a_folder_with_no_storage_of_gluono_s_is_refused() {
    let Some(scratch) = LfsScratch::with_storage() else {
        return;
    };
    let work = scratch.new_clone("plain", "acme/plain", "acme/plain");
    fs::remove_file(work.join(".lfsconfig")).unwrap();
    let output = scratch.gluono(&work, &["lfs", "clean"], "");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr_of(&output).contains("keeps its large files in no storage of Gluono's"),
        "{output:?}"
    );
}
