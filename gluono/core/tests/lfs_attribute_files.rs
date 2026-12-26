//! Drives `lfs/attribute_files.rs` and `lfs/pattern_matches.rs` through the
//! public API on scratch clones: the state, the tracked patterns and what
//! each pattern matches, with patterns at the top, in a sub-folder, in both,
//! through a macro, unset under a sub-folder and in `.git/info/attributes`.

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
use std::path::{Path, PathBuf};

use fakes::LfsScratch;
use gluono::lfs::{LfsAttributeFiles, LfsState, count_pattern_matches, patterns_of_paths};
use gluono::system::GitOperator;

fn operator(scratch: &LfsScratch) -> GitOperator {
    GitOperator::new(Some(scratch.path().join("gitconfig")))
}

/// Returns a new clone with files at paths from its top folder, all
/// committed.
fn clone_with(scratch: &LfsScratch, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let folder = scratch.path().join(name);
    fs::create_dir_all(&folder).unwrap();
    scratch.git(&folder, &["init", "-q"]);
    for (path, text) in files {
        let file = folder.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    scratch.git(&folder, &["add", "-A"]);
    scratch.git(&folder, &["commit", "-q", "--allow-empty", "-m", "files"]);
    folder
}

/// Returns the state's word and its patterns as the window shows them.
fn state_of(git: &GitOperator, folder: &Path) -> (&'static str, Vec<String>) {
    let state = LfsState::read_folder(git, folder, 23246).unwrap();
    let word = match &state {
        LfsState::NoLfs { .. } => "none",
        LfsState::SiteLfs { .. } => "site",
        LfsState::Storage { .. } => "storage",
    };
    let labels = state.tracked_patterns().iter().map(|p| p.label()).collect();
    (word, labels)
}

/// Returns each pattern's label with the number of files it matches.
fn matches_of(git: &GitOperator, folder: &Path) -> Vec<(String, u64)> {
    let files = LfsAttributeFiles::read(git, folder).unwrap();
    count_pattern_matches(git, folder, &files)
        .unwrap()
        .into_iter()
        .map(|found| (found.pattern, found.files))
        .collect()
}

fn pairs(list: &[(&str, u64)]) -> Vec<(String, u64)> {
    list.iter()
        .map(|(label, count)| ((*label).to_owned(), *count))
        .collect()
}

#[test]
fn patterns_at_the_top_alone_are_shown_as_they_are() {
    let Some(scratch) = LfsScratch::new() else {
        return;
    };
    let git = operator(&scratch);
    let folder = clone_with(
        &scratch,
        "top",
        &[
            (
                ".gitattributes",
                "*.bin filter=lfs diff=lfs merge=lfs -text\n",
            ),
            ("a.bin", "a"),
            ("deep/b.bin", "bb"),
            ("c.txt", "c"),
        ],
    );
    assert_eq!(state_of(&git, &folder), ("site", vec!["*.bin".to_owned()]));
    assert_eq!(matches_of(&git, &folder), pairs(&[("*.bin", 2)]));
}

#[test]
fn a_pattern_of_a_sub_folder_alone_makes_site_lfs_with_its_folder() {
    let Some(scratch) = LfsScratch::new() else {
        return;
    };
    let git = operator(&scratch);
    let folder = clone_with(
        &scratch,
        "sub",
        &[
            ("assets/.gitattributes", "*.bin filter=lfs\n"),
            ("assets/a.bin", "a"),
            ("assets/deep/b.bin", "b"),
            ("c.bin", "c"),
        ],
    );
    assert_eq!(
        state_of(&git, &folder),
        ("site", vec!["*.bin (assets/)".to_owned()])
    );
    assert_eq!(matches_of(&git, &folder), pairs(&[("*.bin (assets/)", 2)]));
    let storage = clone_with(
        &scratch,
        "sub-storage",
        &[
            (
                ".lfsconfig",
                "[lfs]\n\turl = http://127.0.0.1:23246/s/nas/acme/sub\n",
            ),
            ("assets/.gitattributes", "*.bin filter=lfs\n"),
        ],
    );
    assert_eq!(state_of(&git, &storage).0, "storage");
}

#[test]
fn two_files_with_one_pattern_are_two_lines_and_each_file_counts_under_the_deeper_one() {
    let Some(scratch) = LfsScratch::new() else {
        return;
    };
    let git = operator(&scratch);
    let folder = clone_with(
        &scratch,
        "both",
        &[
            (".gitattributes", "*.bin filter=lfs\n"),
            ("assets/.gitattributes", "*.bin filter=lfs\n"),
            ("a.bin", "a"),
            ("other/b.bin", "b"),
            ("assets/c.bin", "c"),
        ],
    );
    assert_eq!(
        state_of(&git, &folder),
        (
            "site",
            vec!["*.bin".to_owned(), "*.bin (assets/)".to_owned()]
        )
    );
    assert_eq!(
        matches_of(&git, &folder),
        pairs(&[("*.bin", 2), ("*.bin (assets/)", 1)])
    );
}

#[test]
fn a_top_macro_tracks_a_sub_folder_s_line_and_a_sub_folder_s_definition_does_not() {
    let Some(scratch) = LfsScratch::new() else {
        return;
    };
    let git = operator(&scratch);
    let folder = clone_with(
        &scratch,
        "macro",
        &[
            (
                ".gitattributes",
                "[attr]big filter=lfs diff=lfs merge=lfs -text\n*.ckpt big\n",
            ),
            (
                "models/.gitattributes",
                "[attr]small filter=lfs\n*.npz big\n*.pt small\n",
            ),
            ("a.ckpt", "a"),
            ("models/b.npz", "b"),
            ("models/c.pt", "c"),
        ],
    );
    assert_eq!(
        state_of(&git, &folder),
        (
            "site",
            vec!["*.ckpt".to_owned(), "*.npz (models/)".to_owned()]
        )
    );
    assert_eq!(
        matches_of(&git, &folder),
        pairs(&[("*.ckpt", 1), ("*.npz (models/)", 1)])
    );
}

#[test]
fn a_line_that_unsets_a_parent_s_pattern_takes_its_folder_s_files_out() {
    let Some(scratch) = LfsScratch::new() else {
        return;
    };
    let git = operator(&scratch);
    let folder = clone_with(
        &scratch,
        "unset",
        &[
            (".gitattributes", "*.bin filter=lfs\n"),
            ("raw/.gitattributes", "*.bin -filter\n"),
            ("a.bin", "a"),
            ("raw/b.bin", "b"),
            ("raw/deep/c.bin", "c"),
        ],
    );
    assert_eq!(state_of(&git, &folder), ("site", vec!["*.bin".to_owned()]));
    assert_eq!(matches_of(&git, &folder), pairs(&[("*.bin", 1)]));
    let only_unset = clone_with(
        &scratch,
        "only-unset",
        &[("raw/.gitattributes", "*.bin -filter\n")],
    );
    assert_eq!(state_of(&git, &only_unset), ("none", Vec::new()));
}

#[test]
fn a_pattern_of_info_attributes_is_shown_with_its_file_and_wins_over_the_tree() {
    let Some(scratch) = LfsScratch::new() else {
        return;
    };
    let git = operator(&scratch);
    let folder = clone_with(
        &scratch,
        "info",
        &[
            ("assets/.gitattributes", "*.psd filter=lfs\n"),
            ("a.dat", "a"),
            ("assets/b.psd", "b"),
            ("assets/c.psd", "c"),
        ],
    );
    let info = folder.join(".git/info/attributes");
    fs::create_dir_all(info.parent().unwrap()).unwrap();
    fs::write(&info, "*.dat filter=lfs\nassets/c.psd -filter\n").unwrap();
    assert_eq!(
        state_of(&git, &folder),
        (
            "site",
            vec![
                "*.psd (assets/)".to_owned(),
                "*.dat (.git/info/attributes)".to_owned()
            ]
        )
    );
    assert_eq!(
        matches_of(&git, &folder),
        pairs(&[("*.psd (assets/)", 1), ("*.dat (.git/info/attributes)", 1)])
    );
}

#[test]
fn an_untracked_attributes_file_counts_and_a_folder_name_with_special_characters_is_escaped() {
    let Some(scratch) = LfsScratch::new() else {
        return;
    };
    let git = operator(&scratch);
    let folder = clone_with(&scratch, "special", &[("a b/[x]/k.bin", "k")]);
    fs::write(folder.join("a b/[x]/.gitattributes"), "*.bin filter=lfs\n").unwrap();
    fs::write(folder.join("a b/[x]/l.bin"), "l").unwrap();
    assert_eq!(
        state_of(&git, &folder),
        ("site", vec!["*.bin (a b/[x]/)".to_owned()])
    );
    assert_eq!(matches_of(&git, &folder), pairs(&[("*.bin (a b/[x]/)", 1)]));
    let files = LfsAttributeFiles::read(&git, &folder).unwrap();
    let paths = [
        "a b/[x]/gone.bin".to_owned(),
        "a b/x/gone.bin".to_owned(),
        "gone.bin".to_owned(),
    ];
    let found = patterns_of_paths(&git, &folder, &files, &paths).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found["a b/[x]/gone.bin"].file, "a b/[x]/.gitattributes");
}

#[test]
fn a_clone_with_no_pattern_has_no_lfs_and_no_matches() {
    let Some(scratch) = LfsScratch::new() else {
        return;
    };
    let git = operator(&scratch);
    let folder = clone_with(&scratch, "plain", &[("a.bin", "a")]);
    assert_eq!(state_of(&git, &folder), ("none", Vec::new()));
    assert!(matches_of(&git, &folder).is_empty());
}
