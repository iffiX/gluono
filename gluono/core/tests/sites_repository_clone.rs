//! Drives `sites/repository_clone.rs` with the system's git: a clone of a
//! local bare repository with its progress, the folder and the parent it
//! records, and each refusal, failure and cancel.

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
use std::sync::atomic::AtomicBool;

use gluono::config::ConfigReader;
use gluono::errors::{ProgramRunError, RefusalCode, RepositoryCloneError};
use gluono::platforms::{self, Platform, PlatformEnvironment};
use gluono::sites::{
    RepositoryCloneEvent, RepositoryCloneStep, clone_repository, https_clone_address,
};
use gluono::system::GitOperator;

/// A scratch directory with its own git configuration and a bare
/// repository with one commit.
struct Scratch {
    directory: tempfile::TempDir,
}

impl Scratch {
    /// Returns a scratch directory, or `None` when git is not installed.
    fn new() -> Option<Self> {
        let scratch = Self {
            directory: tempfile::tempdir().unwrap(),
        };
        if matches!(
            scratch.git().version(),
            Err(ProgramRunError::NotInstalled { .. })
        ) {
            return None;
        }
        fs::write(
            scratch.path().join("gitconfig"),
            "[user]\n\tname = Lab\n\temail = lab@lab.invalid\n[init]\n\tdefaultBranch = main\n",
        )
        .unwrap();
        let work = scratch.path().join("work");
        fs::create_dir_all(&work).unwrap();
        scratch.run_git(&work, &["init", "-q"]);
        for n in 0..40 {
            fs::write(
                work.join(format!("file{n}.txt")),
                format!("{n}\n").repeat(500),
            )
            .unwrap();
        }
        scratch.run_git(&work, &["add", "-A"]);
        scratch.run_git(&work, &["commit", "-q", "-m", "Start."]);
        scratch.run_git(
            scratch.path(),
            &["clone", "-q", "--bare", "work", "atlas.git"],
        );
        fs::create_dir_all(scratch.parent()).unwrap();
        Some(scratch)
    }

    fn path(&self) -> &Path {
        self.directory.path()
    }

    fn config_root(&self) -> PathBuf {
        self.path().join("config")
    }

    fn parent(&self) -> PathBuf {
        self.path().join("clones")
    }

    fn git(&self) -> GitOperator {
        GitOperator::new(Some(self.path().join("gitconfig")))
    }

    /// Returns the address of the bare repository, as git reaches a remote.
    fn address(&self) -> String {
        let path = self.path().join("atlas.git").display().to_string();
        format!(
            "file:///{}",
            path.replace('\\', "/").trim_start_matches('/')
        )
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

    fn clone(
        &self,
        address: &str,
        parent: &Path,
        percents: &mut Vec<u8>,
        is_cancelled: bool,
    ) -> Result<Option<PathBuf>, RepositoryCloneError> {
        let mut events = Vec::new();
        let cloned = self.clone_with_events(address, parent, &mut events, is_cancelled);
        percents.extend(events.iter().filter_map(|event| match event {
            RepositoryCloneEvent::Percent(percent) => Some(*percent),
            _ => None,
        }));
        cloned
    }

    fn clone_with_events(
        &self,
        address: &str,
        parent: &Path,
        events: &mut Vec<RepositoryCloneEvent>,
        is_cancelled: bool,
    ) -> Result<Option<PathBuf>, RepositoryCloneError> {
        clone_repository(
            &self.config_root(),
            platform().as_ref(),
            &self.git(),
            "github.com",
            "acme/atlas",
            address,
            parent,
            &mut |event| events.push(event),
            &AtomicBool::new(is_cancelled),
        )
    }

    /// Makes the bare repository `lfs.git`: `*.bin` tracked, 30 LFS files
    /// and their objects in the repository's own LFS storage, which git-lfs
    /// reaches at a `file://` address. Returns its address.
    fn lfs_remote(&self) -> String {
        let work = self.path().join("lfs-work");
        fs::create_dir_all(&work).unwrap();
        self.run_git(&work, &["init", "-q"]);
        fs::write(work.join(".gitattributes"), TRACK_BIN).unwrap();
        for n in 0..30 {
            fs::write(work.join(format!("model{n}.bin")), lfs_contents(n)).unwrap();
        }
        self.run_git(&work, &["add", "-A"]);
        self.run_git(&work, &["commit", "-q", "-m", "Models."]);
        self.run_git(self.path(), &["init", "-q", "--bare", "lfs.git"]);
        let address = self.address().replace("atlas.git", "lfs.git");
        self.run_git(&work, &["remote", "add", "origin", &address]);
        self.run_git(&work, &["push", "-q", "--no-verify", "origin", "main"]);
        self.run_git(&work, &["lfs", "push", "--all", "origin"]);
        address
    }
}

/// The tracking line of `*.bin`, and git-lfs's filter in a git file.
const TRACK_BIN: &str = "*.bin filter=lfs diff=lfs merge=lfs -text\n";
const LFS_FILTER: &str = "[filter \"lfs\"]\n\tclean = git-lfs clean -- %f\n\
    \tsmudge = git-lfs smudge -- %f\n\tprocess = git-lfs filter-process\n\trequired = true\n";

/// Returns the contents of the LFS file of a number.
fn lfs_contents(n: usize) -> String {
    format!("model {n}\n").repeat(200)
}

/// Returns whether git-lfs runs, and fails on CI without it.
fn has_git_lfs(scratch: &Scratch) -> bool {
    let is_installed = fakes::git(scratch.path(), &scratch.path().join("gitconfig"))
        .args(["lfs", "version"])
        .output()
        .is_ok_and(|output| output.status.success());
    // Each runner of CI has git-lfs.
    assert!(
        is_installed || std::env::var_os("CI").is_none(),
        "git-lfs is missing"
    );
    is_installed
}

fn platform() -> Box<dyn Platform> {
    platforms::current(PlatformEnvironment {
        user_name: std::env::var("USERNAME").ok(),
        user_domain: std::env::var("USERDOMAIN").ok(),
        ..PlatformEnvironment::default()
    })
}

fn refusal_code(error: RepositoryCloneError) -> RefusalCode {
    match error {
        RepositoryCloneError::Refused(refusal) => refusal.code(),
        other => panic!("not a refusal: {other:?}"),
    }
}

#[test]
fn a_clone_reports_its_progress_and_records_its_folder_and_parent() {
    let Some(scratch) = Scratch::new() else {
        return;
    };
    let mut percents = Vec::new();
    let folder = scratch
        .clone(&scratch.address(), &scratch.parent(), &mut percents, false)
        .unwrap()
        .unwrap();
    assert_eq!(folder, scratch.parent().join("atlas"));
    assert!(folder.join("file7.txt").is_file());
    assert_eq!(percents.last(), Some(&100));
    assert!(
        percents.windows(2).all(|pair| pair[0] < pair[1]),
        "{percents:?}"
    );
    let document = ConfigReader::new(&scratch.config_root())
        .read_document()
        .unwrap()
        .unwrap();
    assert_eq!(document.repositories.len(), 1);
    assert_eq!(document.repositories[0].name, "acme/atlas");
    assert_eq!(document.repositories[0].host, "github.com");
    assert_eq!(document.repositories[0].folder, folder);
    assert_eq!(document.clone_parent, Some(scratch.parent()));
    let text = fs::read_to_string(scratch.config_root().join("config.json")).unwrap();
    assert!(text.contains("\"clone_parent\""), "{text}");
}

#[test]
fn an_existing_folder_or_a_missing_parent_is_refused() {
    let Some(scratch) = Scratch::new() else {
        return;
    };
    fs::create_dir_all(scratch.parent().join("atlas")).unwrap();
    let error = scratch
        .clone(
            &scratch.address(),
            &scratch.parent(),
            &mut Vec::new(),
            false,
        )
        .unwrap_err();
    assert_eq!(refusal_code(error), RefusalCode::FolderExists);
    let missing = scratch.path().join("missing");
    let error = scratch
        .clone(&scratch.address(), &missing, &mut Vec::new(), false)
        .unwrap_err();
    assert_eq!(refusal_code(error), RefusalCode::FolderMissing);
    assert!(!scratch.config_root().join("config.json").exists());
}

#[test]
fn a_failed_or_cancelled_clone_leaves_no_folder_and_records_nothing() {
    let Some(scratch) = Scratch::new() else {
        return;
    };
    let missing = format!("{}-missing", scratch.address());
    let error = scratch
        .clone(&missing, &scratch.parent(), &mut Vec::new(), false)
        .unwrap_err();
    match error {
        RepositoryCloneError::Git(gluono::errors::GitCommandError::Failed {
            command,
            output,
            ..
        }) => {
            assert_eq!(command, "clone");
            assert!(!output.is_empty());
        }
        other => panic!("not a failed clone: {other:?}"),
    }
    assert!(!scratch.parent().join("atlas").exists());
    let cancelled = scratch
        .clone(&scratch.address(), &scratch.parent(), &mut Vec::new(), true)
        .unwrap();
    assert_eq!(cancelled, None);
    assert!(!scratch.parent().join("atlas").exists());
    assert!(!scratch.config_root().join("config.json").exists());
}

#[test]
fn a_clone_downloads_its_lfs_files_as_a_step_of_its_own() {
    let Some(scratch) = Scratch::new() else {
        return;
    };
    if !has_git_lfs(&scratch) {
        return;
    }
    let config = scratch.path().join("gitconfig");
    let text = fs::read_to_string(&config).unwrap();
    fs::write(&config, format!("{text}{LFS_FILTER}")).unwrap();
    let address = scratch.lfs_remote();
    let mut events = Vec::new();
    let folder = scratch
        .clone_with_events(&address, &scratch.parent(), &mut events, false)
        .unwrap()
        .unwrap();
    for n in 0..30 {
        let path = folder.join(format!("model{n}.bin"));
        assert_eq!(fs::read_to_string(path).unwrap(), lfs_contents(n));
    }
    let download = events
        .iter()
        .position(|event| *event == RepositoryCloneEvent::Started(RepositoryCloneStep::Download))
        .unwrap();
    assert_eq!(
        events.first(),
        Some(&RepositoryCloneEvent::Started(RepositoryCloneStep::Clone))
    );
    assert!(
        events[..download].contains(&RepositoryCloneEvent::Percent(100)),
        "{events:?}"
    );
    let transfers: Vec<_> = events[download..]
        .iter()
        .filter_map(|event| match event {
            RepositoryCloneEvent::Transfer(progress) => Some(*progress),
            _ => None,
        })
        .collect();
    let last = transfers.last().unwrap();
    assert_eq!(
        (last.objects, last.objects_total),
        (30, 30),
        "{transfers:?}"
    );

    let objects = scratch.path().join("lfs.git").join("lfs");
    fs::remove_dir_all(objects).unwrap();
    let other = scratch.path().join("other");
    fs::create_dir_all(&other).unwrap();
    let error = scratch
        .clone(&address, &other, &mut Vec::new(), false)
        .unwrap_err();
    match error {
        RepositoryCloneError::Git(gluono::errors::GitCommandError::Failed { command, .. }) => {
            assert_eq!(command, "lfs pull");
        }
        other => panic!("not a failed download: {other:?}"),
    }
    assert!(!other.join("atlas").exists());
    let document = ConfigReader::new(&scratch.config_root())
        .read_document()
        .unwrap()
        .unwrap();
    assert_eq!(document.clone_parent, Some(scratch.parent()));
}

#[test]
fn a_clone_with_no_tracked_pattern_has_no_download_step() {
    let Some(scratch) = Scratch::new() else {
        return;
    };
    let mut events = Vec::new();
    scratch
        .clone_with_events(&scratch.address(), &scratch.parent(), &mut events, false)
        .unwrap()
        .unwrap();
    assert!(
        !events.contains(&RepositoryCloneEvent::Started(
            RepositoryCloneStep::Download
        )),
        "{events:?}"
    );
}

#[test]
fn the_https_address_names_the_repository_on_its_host() {
    assert_eq!(
        https_clone_address("github.com", "acme/atlas"),
        "https://github.com/acme/atlas.git"
    );
}
