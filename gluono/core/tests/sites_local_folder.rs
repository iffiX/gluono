//! Drives `sites/local_folder.rs` with the system's git on clones in a
//! scratch directory: a folder that is a clone of the repository is
//! recorded, and each check that fails is refused with its code.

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

use gluono::config::ConfigReader;
use gluono::errors::{LocalFolderError, ProgramRunError, RefusalCode};
use gluono::platforms::{self, Platform, PlatformEnvironment};
use gluono::sites::choose_local_folder;
use gluono::system::GitOperator;

/// A scratch directory with its own git configuration.
struct Scratch {
    directory: tempfile::TempDir,
}

impl Scratch {
    /// Returns a scratch directory, or `None` when git is not installed.
    fn new() -> Option<Self> {
        let scratch = Self {
            directory: tempfile::tempdir().unwrap(),
        };
        match scratch.git().version() {
            Err(ProgramRunError::NotInstalled { .. }) => None,
            _ => Some(scratch),
        }
    }

    fn path(&self) -> &Path {
        self.directory.path()
    }

    fn config_root(&self) -> PathBuf {
        self.path().join("config")
    }

    fn git(&self) -> GitOperator {
        GitOperator::new(Some(self.path().join("gitconfig")))
    }

    /// Makes a git repository with the remotes, by name and address.
    fn repository(&self, name: &str, remotes: &[(&str, &str)]) -> PathBuf {
        let folder = self.path().join(name);
        fs::create_dir_all(&folder).unwrap();
        self.run_git(&folder, &["init", "-q"]);
        for (remote, address) in remotes {
            self.run_git(&folder, &["remote", "add", remote, address]);
        }
        folder
    }

    fn run_git(&self, folder: &Path, arguments: &[&str]) {
        let status = fakes::git(self.path(), &self.path().join("gitconfig"))
            .arg("-C")
            .arg(folder)
            .args(arguments)
            .status()
            .unwrap();
        assert!(status.success(), "git {arguments:?}");
    }

    fn choose(&self, folder: &Path) -> Result<(), LocalFolderError> {
        choose_local_folder(
            &self.config_root(),
            platform().as_ref(),
            &self.git(),
            "github.com",
            "acme/atlas",
            folder,
        )
    }

    fn recorded(&self) -> Vec<(String, PathBuf)> {
        ConfigReader::new(&self.config_root())
            .read_document()
            .unwrap()
            .map(|document| {
                document
                    .repositories
                    .into_iter()
                    .map(|record| (record.name, record.folder))
                    .collect()
            })
            .unwrap_or_default()
    }
}

fn platform() -> Box<dyn Platform> {
    platforms::current(PlatformEnvironment {
        user_name: std::env::var("USERNAME").ok(),
        user_domain: std::env::var("USERDOMAIN").ok(),
        ..PlatformEnvironment::default()
    })
}

fn refusal_of(error: LocalFolderError) -> (RefusalCode, Vec<(&'static str, String)>) {
    match error {
        LocalFolderError::Refused(refusal) => (refusal.code(), refusal.parameters().to_vec()),
        other => panic!("not a refusal: {other:?}"),
    }
}

#[test]
fn a_clone_whose_remote_is_the_repository_is_recorded() {
    let Some(scratch) = Scratch::new() else {
        return;
    };
    let https = scratch.repository(
        "https",
        &[
            ("upstream", "https://github.com/other/atlas.git"),
            ("origin", "https://github.com/acme/atlas.git"),
        ],
    );
    scratch.choose(&https).unwrap();
    assert_eq!(
        scratch.recorded(),
        [("acme/atlas".to_owned(), https.clone())]
    );
    let ssh = scratch.repository("ssh", &[("origin", "git@github.com:acme/atlas.git")]);
    scratch.choose(&ssh).unwrap();
    assert_eq!(scratch.recorded(), [("acme/atlas".to_owned(), ssh)]);
}

#[test]
fn a_missing_folder_is_refused() {
    let Some(scratch) = Scratch::new() else {
        return;
    };
    let missing = scratch.path().join("missing");
    let (code, parameters) = refusal_of(scratch.choose(&missing).unwrap_err());
    assert_eq!(code, RefusalCode::FolderMissing);
    assert_eq!(parameters, [("folder", missing.display().to_string())]);
    let file = scratch.path().join("file");
    fs::write(&file, "").unwrap();
    let (code, _) = refusal_of(scratch.choose(&file).unwrap_err());
    assert_eq!(code, RefusalCode::FolderMissing);
    assert!(scratch.recorded().is_empty());
}

#[test]
fn a_folder_that_is_no_clone_or_inside_one_is_refused() {
    let Some(scratch) = Scratch::new() else {
        return;
    };
    let plain = scratch.path().join("plain");
    fs::create_dir_all(&plain).unwrap();
    let (code, parameters) = refusal_of(scratch.choose(&plain).unwrap_err());
    assert_eq!(code, RefusalCode::FolderNotRepository);
    assert_eq!(parameters, [("folder", plain.display().to_string())]);
    let clone = scratch.repository("clone", &[("origin", "https://github.com/acme/atlas")]);
    let inside = clone.join("assets");
    fs::create_dir_all(&inside).unwrap();
    let (code, _) = refusal_of(scratch.choose(&inside).unwrap_err());
    assert_eq!(code, RefusalCode::FolderNotRepository);
    assert!(scratch.recorded().is_empty());
}

#[test]
fn a_clone_of_another_repository_or_with_no_remote_is_refused() {
    let Some(scratch) = Scratch::new() else {
        return;
    };
    let other = scratch.repository(
        "other",
        &[
            ("origin", "https://github.com/acme/atlas-assets.git"),
            ("mirror", "https://gitlab.com/acme/atlas.git"),
        ],
    );
    let (code, parameters) = refusal_of(scratch.choose(&other).unwrap_err());
    assert_eq!(code, RefusalCode::FolderRemoteMismatch);
    assert_eq!(
        parameters,
        [
            ("folder", other.display().to_string()),
            ("repository", "acme/atlas".to_owned())
        ]
    );
    let lonely = scratch.repository("lonely", &[]);
    let (code, _) = refusal_of(scratch.choose(&lonely).unwrap_err());
    assert_eq!(code, RefusalCode::FolderRemoteMismatch);
    assert!(scratch.recorded().is_empty());
}
