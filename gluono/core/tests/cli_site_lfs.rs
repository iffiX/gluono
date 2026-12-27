//! Drives the site LFS rule through the built program: a repository with
//! tracked patterns is site LFS only when the site's LFS holds one of its
//! objects. Real git and git-lfs push to bare remotes that stand for the
//! site, the fake GitHub answers the site's API and its LFS, and
//! `gluono serve` relays a storage's objects into a directory storage.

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
use std::process::Output;

use fakes::{
    FAKE_ACCOUNT, FakeGithub, ServeProcess, git, gluono_at, has_git, lfs_oid, local_command,
    unused_port, write_signed_in,
};

/// The dead address a repository named in `.git/config`.
const DEAD_LFS_URL: &str = "http://127.0.0.1:9/no-lfs-storage-until-gluono";

/// The tracking line of `*.bin`.
const TRACK_BIN: &str = "*.bin filter=lfs diff=lfs merge=lfs -text\n";

/// A scratch machine signed in to the fake's account, with Gluono's git
/// lines written, the directory storage `lab-nas` and the service
/// running on a port of its own.
struct Lab {
    directory: tempfile::TempDir,
    fake: FakeGithub,
    port: u16,
    service: Option<ServeProcess>,
}

impl Lab {
    /// Returns a set-up scratch machine, or `None` when git or git-lfs is
    /// not installed.
    fn new() -> Option<Self> {
        let has_programs = has_git()
            && local_command(Path::new("git"))
                .args(["lfs", "version"])
                .output()
                .is_ok_and(|output| output.status.success());
        if !has_programs {
            // Each runner of CI has git-lfs, and the cases run on each system.
            assert!(std::env::var_os("CI").is_none(), "git-lfs is missing");
            return None;
        }
        let mut lab = Self {
            directory: tempfile::tempdir().unwrap(),
            fake: FakeGithub::start(),
            port: unused_port(),
            service: None,
        };
        lab.fake
            .state()
            .access_tokens
            .insert("fake-access-token".to_owned());
        let dev = lab.path().join("dev");
        write_signed_in(&dev, "fake-access-token", None, None);
        let remotes = lab.path().join("remotes");
        fs::create_dir_all(&remotes).unwrap();
        fs::create_dir_all(lab.nas()).unwrap();
        let global = format!(
            "[user]\n\tname = Lab\n\temail = lab@lab.invalid\n[init]\n\tdefaultBranch = main\n\
             [url \"{}/\"]\n\tinsteadOf = https://github.com/{FAKE_ACCOUNT}/\n\
             [protocol \"file\"]\n\tallow = always\n",
            file_address(&remotes)
        );
        fs::write(dev.join("gitconfig"), global).unwrap();
        lab.run_gluono(lab.path(), &["init", "--yes"]);
        let nas = lab.nas().to_str().unwrap().to_owned();
        lab.run_gluono(
            lab.path(),
            &[
                "storage",
                "add",
                "--yes",
                "--kind",
                "directory",
                "--name",
                "lab-nas",
                "--path",
                &nas,
            ],
        );
        lab.service = Some(ServeProcess::start_on(lab.path(), lab.port, &[]));
        Some(lab)
    }

    fn path(&self) -> &Path {
        self.directory.path()
    }

    fn nas(&self) -> PathBuf {
        self.path().join("nas")
    }

    /// Runs `gluono --dev` in a folder against the fake and the port.
    fn gluono(&self, folder: &Path, arguments: &[&str]) -> Output {
        gluono_at(self.path(), self.fake.address())
            .env("GLUONO_DEV_SERVICE_PORT", self.port.to_string())
            .current_dir(folder)
            .arg("--dev")
            .args(arguments)
            .output()
            .unwrap()
    }

    /// Runs `gluono --dev` and checks it succeeded.
    fn run_gluono(&self, folder: &Path, arguments: &[&str]) -> Output {
        let output = self.gluono(folder, arguments);
        assert!(output.status.success(), "gluono {arguments:?}: {output:?}");
        output
    }

    /// Runs git in a folder, reading the scratch machine's git files.
    fn git_output(&self, folder: &Path, arguments: &[&str]) -> Output {
        git(self.path(), &self.path().join("dev").join("gitconfig"))
            .env("GLUONO_DEV_SERVICE_PORT", self.port.to_string())
            .current_dir(folder)
            .args(arguments)
            .output()
            .unwrap()
    }

    /// Runs git in a folder, checks it succeeded and returns its output.
    fn git(&self, folder: &Path, arguments: &[&str]) -> String {
        let output = self.git_output(folder, arguments);
        assert!(output.status.success(), "git {arguments:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    /// Makes the bare remote that stands for the site's repository.
    fn remote(&self, name: &str) {
        let remote = self.path().join("remotes").join(format!("{name}.git"));
        fs::create_dir_all(&remote).unwrap();
        self.git(&remote, &["init", "-q", "--bare"]);
    }

    /// Makes a clone of the fake's repository: `*.bin` tracked from its
    /// first commit, one LFS file, the site as `origin`, and the folder
    /// recorded as the repository's local folder.
    fn repository(&self, name: &str, contents: &str) -> PathBuf {
        let folder = self.path().join(name);
        fs::create_dir_all(&folder).unwrap();
        self.git(&folder, &["init", "-q"]);
        fs::write(folder.join(".gitattributes"), TRACK_BIN).unwrap();
        fs::write(folder.join("model.bin"), contents).unwrap();
        fs::write(folder.join("notes.txt"), "notes\n").unwrap();
        self.git(&folder, &["add", "-A"]);
        self.git(&folder, &["commit", "-q", "-m", "Start."]);
        let address = format!("https://github.com/{FAKE_ACCOUNT}/{name}.git");
        self.git(&folder, &["remote", "add", "origin", &address]);
        let repository = format!("{FAKE_ACCOUNT}/{name}");
        let folder_text = folder.to_str().unwrap().to_owned();
        self.run_gluono(
            self.path(),
            &["repo", "folder", &repository, &folder_text, "--yes"],
        );
        folder
    }

    /// Commits one more LFS file.
    fn commit_file(&self, folder: &Path, path: &str, contents: &str) {
        fs::write(folder.join(path), contents).unwrap();
        self.git(folder, &["add", path]);
        self.git(folder, &["commit", "-q", "-m", "More."]);
    }

    /// Returns the path of an object in the storage.
    fn stored(&self, name: &str, oid: &str) -> PathBuf {
        self.nas()
            .join(FAKE_ACCOUNT)
            .join(name)
            .join(&oid[0..2])
            .join(&oid[2..4])
            .join(oid)
    }

    /// Returns the requests the fake's LFS got.
    fn lfs_requests(&self) -> usize {
        self.fake
            .state()
            .requests
            .iter()
            .filter(|line| line.starts_with("POST ") && line.ends_with("/info/lfs/objects/batch"))
            .count()
    }

    /// Returns the words of a repository's line of `gluono repo list`.
    fn listed(&self, name: &str) -> String {
        let output = self.run_gluono(self.path(), &["repo", "list"]);
        let repository = format!("{FAKE_ACCOUNT}/{name} ");
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .find(|line| line.trim_start().starts_with(&repository))
            .map(|line| {
                format!(
                    " {} ",
                    line.split_whitespace().collect::<Vec<_>>().join(" ")
                )
            })
            .unwrap_or_default()
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        if let Some(service) = self.service.take() {
            service.stop();
        }
    }
}

/// Returns the address git reaches a folder's repository at.
fn file_address(folder: &Path) -> String {
    let path = folder.display().to_string().replace('\\', "/");
    format!("file:///{}", path.trim_start_matches('/'))
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

/// A configure on the directory storage with a push.
const SET_ON_NAS_PUSH: &[&str] = &[
    "repo",
    "lfs",
    "set",
    "--storage",
    "lab-nas",
    "--push",
    "--yes",
];

#[test]
fn patterns_never_pushed_are_no_lfs_and_take_a_storage_with_their_objects() {
    let Some(lab) = Lab::new() else {
        return;
    };
    lab.remote("atlas");
    let contents = "atlas model, version one\n".repeat(400);
    let folder = lab.repository("atlas", &contents);
    lab.git(&folder, &["config", "lfs.url", DEAD_LFS_URL]);
    let listed = lab.listed("atlas");
    assert!(listed.contains(" no LFS "), "{listed}");
    let shown = lab.run_gluono(&folder, &["repo", "lfs", "show"]);
    let shown = stdout_of(&shown);
    assert!(shown.contains("LFS: no LFS\n"), "{shown}");
    assert!(shown.contains("*.bin  1 file"), "{shown}");
    let set = lab.run_gluono(&folder, SET_ON_NAS_PUSH);
    let stdout = stdout_of(&set);
    assert!(
        stdout.contains(&format!(
            "Removes lfs.url = {DEAD_LFS_URL} from the clone's git configuration.\n"
        )),
        "{stdout}"
    );
    assert!(
        stdout.contains("Removed lfs.url from the clone's git configuration.\n"),
        "{stdout}"
    );
    assert!(stdout.contains("Pushed the current branch.\n"), "{stdout}");
    assert_eq!(lab.lfs_requests(), 0);
    let unset = lab.git_output(&folder, &["config", "--local", "--get", "lfs.url"]);
    assert!(!unset.status.success(), "{unset:?}");
    let environment = lab.git(&folder, &["lfs", "env"]);
    let endpoint = format!(
        "Endpoint=http://127.0.0.1:{}/s/lab-nas/{FAKE_ACCOUNT}/atlas",
        lab.port
    );
    assert!(environment.contains(&endpoint), "{environment}");
    let oid = lfs_oid(&contents);
    assert_eq!(
        fs::read_to_string(lab.stored("atlas", &oid)).unwrap(),
        contents
    );
    let fresh = lab.path().join("fresh");
    let address = format!("https://github.com/{FAKE_ACCOUNT}/atlas.git");
    lab.git(
        lab.path(),
        &["clone", "-q", &address, fresh.to_str().unwrap()],
    );
    assert_eq!(
        lfs_oid(&fs::read_to_string(fresh.join("model.bin")).unwrap()),
        oid
    );
    assert!(lab.listed("atlas").contains(" storage lab-nas "));
}

#[test]
fn a_repository_whose_site_holds_an_object_is_site_lfs_and_keeps_it() {
    let Some(lab) = Lab::new() else {
        return;
    };
    lab.remote("press-kit");
    let contents = "press-kit cover\n".repeat(300);
    let folder = lab.repository("press-kit", &contents);
    lab.git(&folder, &["push", "-q", "-u", "origin", "main"]);
    assert!(lab.listed("press-kit").contains(" no LFS "));
    assert_eq!(lab.lfs_requests(), 1);
    assert!(lab.listed("press-kit").contains(" no LFS "));
    assert_eq!(lab.lfs_requests(), 1);
    let back = "press-kit back cover\n".repeat(300);
    lab.commit_file(&folder, "back.bin", &back);
    lab.git(&folder, &["push", "-q"]);
    lab.fake
        .state()
        .lfs_held
        .insert((format!("{FAKE_ACCOUNT}/press-kit"), lfs_oid(&back)));
    assert!(lab.listed("press-kit").contains(" site LFS "));
    assert_eq!(lab.lfs_requests(), 2);
    assert!(lab.listed("press-kit").contains(" site LFS "));
    assert_eq!(lab.lfs_requests(), 2);
    let head = lab.git(&folder, &["rev-parse", "HEAD"]);
    let refused = lab.gluono(&folder, SET_ON_NAS_PUSH);
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    assert_eq!(
        stderr_of(&refused),
        "The repository keeps its large files in its site's LFS. Its storage cannot change.\n"
    );
    assert_eq!(lab.lfs_requests(), 3);
    assert_eq!(lab.git(&folder, &["rev-parse", "HEAD"]), head);
    assert!(!folder.join(".lfsconfig").exists());
    lab.commit_file(&folder, "second.bin", "a second file\n");
    lab.git(&folder, &["push", "-q"]);
    let shown = stdout_of(&lab.run_gluono(&folder, &["repo", "lfs", "show"]));
    assert!(shown.contains("LFS: site LFS\n"), "{shown}");
    assert!(lab.listed("press-kit").contains(" site LFS "));
    assert_eq!(lab.lfs_requests(), 3);
}

#[test]
fn objects_the_site_s_branch_uses_and_no_place_holds_go_up_with_the_configure() {
    let Some(lab) = Lab::new() else {
        return;
    };
    lab.remote("field-notes");
    let contents = "field notes, pushed without LFS\n".repeat(200);
    let folder = lab.repository("field-notes", &contents);
    let lost = "an object nobody kept\n".repeat(50);
    lab.commit_file(&folder, "lost.bin", &lost);
    lab.git(
        &folder,
        &["push", "-q", "--no-verify", "-u", "origin", "main"],
    );
    let lost_oid = lfs_oid(&lost);
    let objects = folder.join(".git").join("lfs").join("objects");
    fs::remove_file(
        objects
            .join(&lost_oid[0..2])
            .join(&lost_oid[2..4])
            .join(&lost_oid),
    )
    .unwrap();
    let pointer = lab.git(&folder, &["cat-file", "blob", "HEAD:lost.bin"]);
    fs::write(folder.join("lost.bin"), pointer).unwrap();
    lab.git(&folder, &["add", "lost.bin"]);
    assert_eq!(lab.git(&folder, &["status", "--porcelain"]), "");
    assert!(lab.listed("field-notes").contains(" no LFS "));
    assert_eq!(lab.lfs_requests(), 1);
    let set = lab.gluono(&folder, SET_ON_NAS_PUSH);
    assert!(set.status.success(), "{set:?}");
    assert!(
        stdout_of(&set).contains(
            "Before the push, uploads the LFS objects of the site's branches that this clone has.\n"
        ),
        "{set:?}"
    );
    assert_eq!(
        stderr_of(&set),
        format!(
            "1 LFS objects of the site's branches are on no LFS server and missing from this \
             clone: {lost_oid}.\n"
        )
    );
    assert_eq!(lab.lfs_requests(), 2);
    let oid = lfs_oid(&contents);
    assert_eq!(
        fs::read_to_string(lab.stored("field-notes", &oid)).unwrap(),
        contents
    );
    assert!(!lab.stored("field-notes", &lost_oid).exists());
}

#[test]
fn a_site_that_cannot_be_asked_refuses_a_storage_and_nothing_is_written() {
    let Some(lab) = Lab::new() else {
        return;
    };
    lab.remote("lantern");
    let folder = lab.repository("lantern", &"lantern\n".repeat(100));
    lab.git(
        &folder,
        &["push", "-q", "--no-verify", "-u", "origin", "main"],
    );
    lab.git(&folder, &["config", "lfs.url", DEAD_LFS_URL]);
    lab.fake.state().is_lfs_failing = true;
    assert!(lab.listed("lantern").contains(" LFS state unknown "));
    let head = lab.git(&folder, &["rev-parse", "HEAD"]);
    let refused = lab.gluono(&folder, SET_ON_NAS_PUSH);
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    assert_eq!(stderr_of(&refused), "github.com cannot be reached.\n");
    assert_eq!(lab.git(&folder, &["rev-parse", "HEAD"]), head);
    assert!(!folder.join(".lfsconfig").exists());
    assert_eq!(
        lab.git(&folder, &["config", "--local", "--get", "lfs.url"]),
        format!("{DEAD_LFS_URL}\n")
    );
    {
        let mut state = lab.fake.state();
        state.is_lfs_failing = false;
        state.is_lfs_unauthorized = true;
    }
    let refused = lab.gluono(&folder, SET_ON_NAS_PUSH);
    assert_eq!(stderr_of(&refused), "github.com cannot be reached.\n");
    let secrets = fs::read_to_string(lab.path().join("dev").join("secrets.json")).unwrap();
    assert!(secrets.contains("fake-access-token"));
    lab.fake.state().is_lfs_unauthorized = false;
    let gone = lab.repository("tide-gen", &"tide\n".repeat(100));
    let refused = lab.gluono(&gone, SET_ON_NAS_PUSH);
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    assert_eq!(stderr_of(&refused), "github.com cannot be reached.\n");
    assert!(!gone.join(".lfsconfig").exists());
}

#[test]
fn site_lfs_whose_object_no_branch_reaches_is_asked_again() {
    let Some(lab) = Lab::new() else {
        return;
    };
    lab.remote("tide-gen");
    let folder = lab.repository("tide-gen", &"tide model\n".repeat(200));
    lab.git(&folder, &["rm", "-q", "model.bin"]);
    lab.git(&folder, &["commit", "-q", "-m", "No model on main."]);
    lab.git(
        &folder,
        &["push", "-q", "--no-verify", "-u", "origin", "main"],
    );
    lab.git(&folder, &["checkout", "-q", "-b", "assets"]);
    let asset = "tide asset, on a branch alone\n".repeat(100);
    lab.commit_file(&folder, "asset.bin", &asset);
    lab.git(&folder, &["push", "-q", "--no-verify", "origin", "assets"]);
    let repository = format!("{FAKE_ACCOUNT}/tide-gen");
    lab.fake
        .state()
        .lfs_held
        .insert((repository.clone(), lfs_oid(&asset)));
    assert!(lab.listed("tide-gen").contains(" site LFS "));
    assert_eq!(lab.lfs_requests(), 1);
    let cache = lab.path().join("dev").join("cache").join("site_lfs.json");
    let cache: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(cache).unwrap()).unwrap();
    assert_eq!(cache["gluono"], env!("CARGO_PKG_VERSION"));
    assert_eq!(cache["answers"][0]["held_object"], lfs_oid(&asset));

    let second = "tide asset, a second file\n".repeat(100);
    lab.commit_file(&folder, "second.bin", &second);
    lab.git(&folder, &["push", "-q", "--no-verify", "origin", "assets"]);
    assert!(lab.listed("tide-gen").contains(" site LFS "));
    assert_eq!(lab.lfs_requests(), 1);

    lab.git(&folder, &["checkout", "-q", "main"]);
    lab.git(&folder, &["push", "-q", "origin", "--delete", "assets"]);
    lab.git(&folder, &["branch", "-q", "-D", "assets"]);
    assert!(lab.listed("tide-gen").contains(" no LFS "));
    assert_eq!(lab.lfs_requests(), 1);

    lab.git(&folder, &["checkout", "-q", "-b", "assets"]);
    lab.commit_file(&folder, "asset.bin", &asset);
    lab.git(&folder, &["push", "-q", "--no-verify", "origin", "assets"]);
    assert!(lab.listed("tide-gen").contains(" site LFS "));
    assert_eq!(lab.lfs_requests(), 2);
    let replaced = "tide asset, a new version\n".repeat(100);
    lab.commit_file(&folder, "asset.bin", &replaced);
    lab.git(&folder, &["push", "-q", "--no-verify", "origin", "assets"]);
    assert!(lab.listed("tide-gen").contains(" no LFS "));
    assert_eq!(lab.lfs_requests(), 3);
}

/// Returns another spelling of a folder: its path through a symbolic link
/// to its parent on Linux and macOS, and its short name on Windows.
#[cfg(unix)]
fn other_spelling(folder: &Path) -> PathBuf {
    let parent = folder.parent().unwrap();
    let link = parent.with_file_name(format!(
        "{}-link",
        parent.file_name().unwrap().to_str().unwrap()
    ));
    std::os::unix::fs::symlink(parent, &link).unwrap();
    link.join(folder.file_name().unwrap())
}

/// Returns another spelling of a folder: its path through a symbolic link
/// to its parent on Linux and macOS, and its short name on Windows.
#[cfg(windows)]
fn other_spelling(folder: &Path) -> PathBuf {
    let script = format!(
        "(New-Object -ComObject Scripting.FileSystemObject).GetFolder('{}').ShortPath",
        folder.display()
    );
    let output = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let short = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
    if std::env::var_os("CI").is_some() {
        // Each runner of CI keeps short names, and its temporary folder has one.
        assert!(short.to_str().unwrap().contains('~'), "{short:?}");
    }
    short
}

#[test]
fn a_folder_recorded_in_another_spelling_finds_its_site_lfs_answer() {
    let Some(lab) = Lab::new() else {
        return;
    };
    lab.remote("atlas");
    let contents = "atlas map\n".repeat(300);
    let folder = lab.repository("atlas", &contents);
    lab.git(&folder, &["push", "-q", "-u", "origin", "main"]);
    let spelled = other_spelling(&folder);
    let repository = format!("{FAKE_ACCOUNT}/atlas");
    lab.run_gluono(
        lab.path(),
        &[
            "repo",
            "folder",
            &repository,
            spelled.to_str().unwrap(),
            "--yes",
        ],
    );
    let document: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(lab.path().join("dev").join("config.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        document["repositories"][0]["folder"],
        spelled.to_str().unwrap()
    );
    lab.fake
        .state()
        .lfs_held
        .insert((repository.clone(), lfs_oid(&contents)));
    let listed = lab.listed("atlas");
    assert!(listed.contains(" site LFS "), "{listed}");
    assert_eq!(lab.lfs_requests(), 1);
    for current in [&folder, &spelled] {
        let shown = stdout_of(&lab.run_gluono(current, &["repo", "lfs", "show"]));
        assert!(
            shown.contains(&format!("Repository: {repository} on github.com\n")),
            "{shown}"
        );
        assert!(shown.contains("LFS: site LFS\n"), "{shown}");
    }
    assert_eq!(lab.lfs_requests(), 1);
}
