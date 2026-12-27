//! Drives `gluono repo lfs` through the built program. `set` and `show` run on
//! scratch repositories with the system's git and git-lfs, where git reads a
//! scratch global file with Gluono's lines and a scratch identity. `clean`,
//! `versions` and `restore` run in a scratch clone of E8's history with a
//! scratch directory storage: the plan, the clean, the restore to the
//! listing before, a no, a failed fetch and a shallow clone.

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

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use fakes::{
    E8_IN_USE, FAKE_ACCOUNT, FakeGithub, LfsScratch, build_e8, build_two_files, git, gluono_at,
    local_command, write_signed_in,
};

/// The identity of the scratch global file.
const IDENTITY: &str = "[user]\n\tname = Lab\n\temail = lab@lab.invalid\n";

/// The author and committer of a configure's commits with no identity.
const GLUONO_IDENTITY: &str = "Gluono <gluono@noreply.invalid>|Gluono <gluono@noreply.invalid>\n";

/// The bytes of the large file committed before LFS tracks it.
const BIG_SIZE: usize = 64 * 1024;

/// A scratch machine: a `--dev` root signed in to the fake's account, with
/// Gluono's git lines written and the directory storage `lab-nas`. The
/// fake GitHub answers the site's API and its LFS.
struct Lab {
    directory: tempfile::TempDir,
    fake: FakeGithub,
}

impl Lab {
    /// Returns a set-up scratch machine, or `None` when git or git-lfs is
    /// not installed.
    fn new() -> Option<Self> {
        Self::with_global(IDENTITY)
    }

    /// Returns a set-up scratch machine whose global file starts with a text
    /// of the test's own, or `None` when git or git-lfs is not installed. The
    /// file names the branch `main`, and `https://github.com/<account>/`
    /// reaches the bare remotes of `remotes/`.
    fn with_global(global: &str) -> Option<Self> {
        let has_programs = local_command(Path::new("git"))
            .args(["lfs", "version"])
            .output()
            .is_ok_and(|output| output.status.success());
        if !has_programs {
            return None;
        }
        let lab = Self {
            directory: tempfile::tempdir().unwrap(),
            fake: FakeGithub::start(),
        };
        lab.fake
            .state()
            .access_tokens
            .insert("fake-access-token".to_owned());
        let dev = lab.path().join("dev");
        write_signed_in(&dev, "fake-access-token", None, None);
        let remotes = lab.path().join("remotes");
        fs::create_dir_all(&remotes).unwrap();
        let global = format!(
            "{global}[init]\n\tdefaultBranch = main\n[url \"{}/\"]\n\t\
             insteadOf = https://github.com/{FAKE_ACCOUNT}/\n[protocol \"file\"]\n\tallow = always\n",
            file_address(&remotes)
        );
        fs::write(dev.join("gitconfig"), global).unwrap();
        let after_init = gluono_at(lab.path(), lab.fake.address())
            .args(["--dev", "init", "--yes"])
            .output()
            .unwrap();
        assert!(after_init.status.success(), "{after_init:?}");
        let nas = lab.path().join("nas");
        fs::create_dir_all(&nas).unwrap();
        let added = gluono_at(lab.path(), lab.fake.address())
            .args([
                "--dev",
                "storage",
                "add",
                "--yes",
                "--kind",
                "directory",
                "--name",
                "lab-nas",
            ])
            .arg("--path")
            .arg(&nas)
            .output()
            .unwrap();
        assert!(added.status.success(), "{added:?}");
        Some(lab)
    }

    fn path(&self) -> &Path {
        self.directory.path()
    }

    fn global_config(&self) -> PathBuf {
        self.path().join("dev").join("gitconfig")
    }

    /// Runs git in a repository and returns its standard output.
    fn git(&self, repository: &Path, arguments: &[&str]) -> String {
        let output = self.git_output(repository, arguments);
        assert!(output.status.success(), "git {arguments:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn git_output(&self, repository: &Path, arguments: &[&str]) -> Output {
        git(self.path(), &self.global_config())
            .arg("-C")
            .arg(repository)
            .args(arguments)
            .output()
            .unwrap()
    }

    /// Runs `gluono --dev` in a folder.
    fn gluono(&self, folder: &Path, arguments: &[&str]) -> Output {
        gluono_at(self.path(), self.fake.address())
            .current_dir(folder)
            .arg("--dev")
            .args(arguments)
            .output()
            .unwrap()
    }

    /// Makes a repository of the fake's account with `a.txt`, `b.txt`,
    /// `c.txt` and the large file `big.bin` committed.
    fn repository(&self, name: &str) -> PathBuf {
        let folder = self.path().join(name);
        fs::create_dir_all(&folder).unwrap();
        self.git(&folder, &["init", "-q"]);
        for file in ["a.txt", "b.txt", "c.txt"] {
            fs::write(folder.join(file), format!("{file}\n")).unwrap();
        }
        let big: Vec<u8> = (0..BIG_SIZE).map(|n| (n * 7 % 251) as u8).collect();
        fs::write(folder.join("big.bin"), big).unwrap();
        self.git(&folder, &["add", "-A"]);
        self.commit_as_the_person(&folder, "Start.");
        let remote = format!("https://github.com/{FAKE_ACCOUNT}/{name}.git");
        self.git(&folder, &["remote", "add", "origin", &remote]);
        folder
    }

    /// Commits the index with an identity given on git's command line alone.
    fn commit_as_the_person(&self, repository: &Path, message: &str) {
        self.git(
            repository,
            &[
                "-c",
                "user.name=Lab",
                "-c",
                "user.email=lab@lab.invalid",
                "commit",
                "-q",
                "-m",
                message,
            ],
        );
    }

    /// Makes an empty bare remote, `remotes/<name>.git`, that
    /// `https://github.com/<account>/<name>.git` reaches.
    fn remote(&self, name: &str) -> PathBuf {
        let remote = self.path().join("remotes").join(format!("{name}.git"));
        let created = git(self.path(), &self.global_config())
            .args(["init", "-q", "--bare"])
            .arg(&remote)
            .output()
            .unwrap();
        assert!(created.status.success(), "{created:?}");
        remote
    }

    /// Returns the commit a bare remote's `main` names, or the empty text.
    fn remote_main(&self, remote: &Path) -> String {
        let output = self.git_output(remote, &["rev-parse", "--verify", "-q", "main"]);
        String::from_utf8(output.stdout).unwrap()
    }

    /// Returns the author and the committer of each commit of a range, as
    /// `name <email>|name <email>` lines.
    fn identities(&self, repository: &Path, range: &str) -> String {
        self.git(repository, &["log", "--format=%an <%ae>|%cn <%ce>", range])
    }

    /// Returns every file of the working tree with its bytes,
    /// `.git/info/attributes` among them, and HEAD, the index's entries and
    /// `git status`. The index file's own bytes are left out: git rewrites
    /// its cached file sizes on every write.
    fn snapshot(&self, repository: &Path) -> Snapshot {
        let mut files = BTreeMap::new();
        let mut folders = vec![repository.to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(&folder).unwrap() {
                let path = entry.unwrap().path();
                let name = path.strip_prefix(repository).unwrap().to_path_buf();
                if path.is_dir() {
                    if name != Path::new(".git") {
                        folders.push(path);
                    }
                } else {
                    files.insert(name, fs::read(&path).unwrap());
                }
            }
        }
        if let Ok(bytes) = fs::read(repository.join(".git/info/attributes")) {
            files.insert(PathBuf::from(".git/info/attributes"), bytes);
        }
        let head = self.git_output(repository, &["rev-parse", "--verify", "-q", "HEAD"]);
        Snapshot {
            files,
            head: String::from_utf8(head.stdout).unwrap(),
            entries: self.git(repository, &["ls-files", "--stage"]),
            status: self.status(repository),
        }
    }

    /// Stages a change to `c.txt` and leaves one to `b.txt` unstaged.
    fn change_as_the_person(&self, repository: &Path) {
        fs::write(repository.join("c.txt"), "c.txt\nstaged\n").unwrap();
        self.git(repository, &["add", "c.txt"]);
        fs::write(repository.join("b.txt"), "b.txt\nunstaged\n").unwrap();
    }

    /// Returns the paths a commit holds, sorted.
    fn commit_paths(&self, repository: &Path, commit: &str) -> Vec<String> {
        let mut paths: Vec<String> = self
            .git(repository, &["show", "--name-only", "--format=", commit])
            .lines()
            .map(str::to_owned)
            .collect();
        paths.sort();
        paths
    }

    fn status(&self, repository: &Path) -> String {
        self.git(repository, &["status", "--porcelain=v1"])
    }

    fn head(&self, repository: &Path) -> String {
        self.git(repository, &["rev-parse", "HEAD"])
    }

    /// Writes a hook. It copies a sample hook first, so it keeps the
    /// sample's executable mode.
    fn write_hook(&self, repository: &Path, name: &str, script: &str) {
        let hooks = repository.join(".git").join("hooks");
        let hook = hooks.join(name);
        let sample = fs::read_dir(&hooks)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "sample")
            })
            .expect("git's templates have no sample hook");
        fs::copy(sample, &hook).unwrap();
        fs::write(&hook, script).unwrap();
    }
}

/// A repository's working tree, index and HEAD at a moment.
#[derive(Debug, PartialEq, Eq)]
struct Snapshot {
    files: BTreeMap<PathBuf, Vec<u8>>,
    head: String,
    entries: String,
    status: String,
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

/// Returns the address git reaches a folder's repository at.
fn file_address(folder: &Path) -> String {
    let path = folder.display().to_string().replace('\\', "/");
    format!("file:///{}", path.trim_start_matches('/'))
}

/// A configure on site LFS with a push. No service runs in a test, and
/// git-lfs pushes site LFS objects to a `file://` remote itself.
const SET_SITE_PUSH: &[&str] = &[
    "repo",
    "lfs",
    "set",
    "--site-lfs",
    "--track",
    "*.bin",
    "--push",
    "--yes",
];

const SET_ON_NAS: &[&str] = &[
    "repo",
    "lfs",
    "set",
    "--storage",
    "lab-nas",
    "--track",
    "*.bin",
    "--yes",
];

#[test]
fn set_commits_the_two_files_then_the_converted_files_and_leaves_the_rest() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("atlas");
    lab.change_as_the_person(&repository);
    let before = lab.status(&repository);
    assert_eq!(before, " M b.txt\nM  c.txt\n");
    let output = lab.gluono(&repository, SET_ON_NAS);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        lab.commit_paths(&repository, "HEAD~1"),
        [".gitattributes", ".lfsconfig"]
    );
    assert_eq!(lab.commit_paths(&repository, "HEAD"), ["big.bin"]);
    assert_eq!(lab.status(&repository), before);
    assert_eq!(
        lab.git(&repository, &["log", "-2", "--format=%s"]),
        "LFS: convert the committed files of *.bin\nLFS: track *.bin in lab-nas\n"
    );
    assert_eq!(
        lab.git(&repository, &["show", "HEAD~1:.lfsconfig"]),
        format!("[lfs]\n\turl = http://127.0.0.1:23246/s/lab-nas/{FAKE_ACCOUNT}/atlas\n")
    );
    assert_eq!(
        lab.git(&repository, &["show", "HEAD~1:.gitattributes"]),
        "*.bin filter=lfs diff=lfs merge=lfs -text\n"
    );
    let pointer = lab.git(&repository, &["cat-file", "-p", "HEAD:big.bin"]);
    assert!(pointer.starts_with("version https://git-lfs"), "{pointer}");
    assert!(pointer.contains(&format!("size {BIG_SIZE}")), "{pointer}");
    assert_eq!(lab.git(&repository, &["show", ":c.txt"]), "c.txt\nstaged\n");
    assert_eq!(
        fs::read_to_string(repository.join("b.txt")).unwrap(),
        "b.txt\nunstaged\n"
    );
    assert_eq!(
        lab.git(&repository, &["log", "-1", "--format=%an <%ae>"]),
        "Lab <lab@lab.invalid>\n"
    );
    let config = fs::read_to_string(lab.path().join("dev").join("config.json")).unwrap();
    assert!(
        config.contains(&format!("\"{FAKE_ACCOUNT}/atlas\"")),
        "{config}"
    );
    let git_dir = repository.join(".git");
    let left: Vec<String> = fs::read_dir(&git_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("gluono-"))
        .collect();
    assert_eq!(left, ["gluono-configure.lock"]);
    assert_eq!(
        fs::read(git_dir.join("gluono-configure.lock")).unwrap(),
        b""
    );
    let again = lab.gluono(&repository, SET_ON_NAS);
    assert!(again.status.success(), "{again:?}");
    assert!(
        stdout_of(&again).contains("Nothing to change."),
        "{again:?}"
    );
}

#[test]
fn a_committed_gitattributes_keeps_its_lines_and_is_committed_with_lfsconfig() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("tide");
    let attributes = "# The person's own\r\n*.sh text eol=lf\r\n*.psd filter=lfs\r\n";
    fs::write(repository.join(".gitattributes"), attributes).unwrap();
    lab.git(&repository, &["add", ".gitattributes"]);
    lab.git(&repository, &["commit", "-q", "-m", "Attributes."]);
    lab.change_as_the_person(&repository);
    let output = lab.gluono(
        &repository,
        &[
            "repo",
            "lfs",
            "set",
            "--site-lfs",
            "--track",
            "*.bin",
            "--no-convert",
            "--yes",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(lab.commit_paths(&repository, "HEAD"), [".gitattributes"]);
    assert_eq!(
        lab.git(&repository, &["show", "HEAD:.gitattributes"]),
        format!("{attributes}*.bin filter=lfs diff=lfs merge=lfs -text\r\n")
    );
    assert!(!repository.join(".lfsconfig").exists());
    assert_eq!(
        lab.git(&repository, &["log", "-1", "--format=%s"]),
        "LFS: track *.bin in site LFS\n"
    );
    let output = lab.gluono(
        &repository,
        &["repo", "lfs", "set", "--untrack", "*.psd", "--yes"],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        lab.git(&repository, &["show", "HEAD:.gitattributes"]),
        "# The person's own\r\n*.sh text eol=lf\r\n*.bin filter=lfs diff=lfs merge=lfs -text\r\n"
    );
    let refused = lab.gluono(
        &repository,
        &[
            "repo",
            "lfs",
            "set",
            "--storage",
            "lab-nas",
            "--track",
            "*.bin",
            "--yes",
        ],
    );
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    assert_eq!(stderr_of(&refused), "github.com cannot be reached.\n");
    assert!(!repository.join(".lfsconfig").exists());
}

#[test]
fn uncommitted_changes_to_gitattributes_are_refused_before_any_write() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("fox");
    fs::write(repository.join(".gitattributes"), "*.sh text\n").unwrap();
    lab.git(&repository, &["add", ".gitattributes"]);
    lab.git(&repository, &["commit", "-q", "-m", "Attributes."]);
    fs::write(
        repository.join(".gitattributes"),
        "*.sh text\n*.wav filter=lfs\n",
    )
    .unwrap();
    lab.change_as_the_person(&repository);
    let before = lab.status(&repository);
    let head = lab.head(&repository);
    let output = lab.gluono(&repository, SET_ON_NAS);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr_of(&output).contains(".gitattributes has changes nobody committed"),
        "{output:?}"
    );
    assert_eq!(lab.status(&repository), before);
    assert_eq!(lab.head(&repository), head);
    assert!(!repository.join(".lfsconfig").exists());
    assert_eq!(
        fs::read_to_string(repository.join(".gitattributes")).unwrap(),
        "*.sh text\n*.wav filter=lfs\n"
    );
}

#[test]
fn hooks_see_the_two_files_then_the_converted_files_alone() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("press");
    lab.write_hook(
        &repository,
        "pre-commit",
        "#!/bin/sh\necho \"pre-commit: $(git diff --cached --name-only | tr '\\n' ' ')\" >> \"$(git rev-parse --git-dir)/hooks.log\"\n",
    );
    lab.write_hook(
        &repository,
        "commit-msg",
        "#!/bin/sh\necho \"commit-msg: $(head -n 1 \"$1\")\" >> \"$(git rev-parse --git-dir)/hooks.log\"\n",
    );
    lab.change_as_the_person(&repository);
    let output = lab.gluono(&repository, SET_ON_NAS);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        fs::read_to_string(repository.join(".git").join("hooks.log")).unwrap(),
        "pre-commit: .gitattributes .lfsconfig \n\
         commit-msg: LFS: track *.bin in lab-nas\n\
         pre-commit: big.bin \n\
         commit-msg: LFS: convert the committed files of *.bin\n"
    );
}

#[test]
fn a_failing_pre_commit_hook_leaves_the_repository_as_before_and_another_choice_then_commits() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("gate");
    lab.write_hook(
        &repository,
        "pre-commit",
        "#!/bin/sh\necho 'lint: big.bin is too large' >&2\nexit 1\n",
    );
    lab.change_as_the_person(&repository);
    let status = lab.status(&repository);
    let before = lab.snapshot(&repository);
    let output = lab.gluono(&repository, SET_ON_NAS);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = stderr_of(&output);
    assert!(
        stderr.contains("git commit failed with status 1"),
        "{stderr}"
    );
    assert!(stderr.contains("lint: big.bin is too large"), "{stderr}");
    assert!(
        stderr.contains("The files and the index are as before."),
        "{stderr}"
    );
    assert_eq!(lab.snapshot(&repository), before);
    fs::remove_file(repository.join(".git").join("hooks").join("pre-commit")).unwrap();
    let again = lab.gluono(
        &repository,
        &[
            "repo",
            "lfs",
            "set",
            "--storage",
            "lab-nas",
            "--track",
            "*.psd",
            "--track",
            "*.bin",
            "--yes",
        ],
    );
    assert!(again.status.success(), "{again:?}");
    assert_eq!(
        lab.git(&repository, &["show", "HEAD~1:.gitattributes"]),
        "*.psd filter=lfs diff=lfs merge=lfs -text\n*.bin filter=lfs diff=lfs merge=lfs -text\n"
    );
    assert_eq!(lab.commit_paths(&repository, "HEAD"), ["big.bin"]);
    assert_eq!(lab.status(&repository), status);
}

#[test]
fn a_failing_hook_in_a_repository_with_no_commit_leaves_it_as_before() {
    let Some(lab) = Lab::with_global("") else {
        return;
    };
    let repository = lab.path().join("fresh");
    lab.git(
        lab.path(),
        &["clone", "-q", &file_address(&lab.remote("fresh")), "fresh"],
    );
    lab.git(
        &repository,
        &[
            "remote",
            "set-url",
            "origin",
            &format!("https://github.com/{FAKE_ACCOUNT}/fresh.git"),
        ],
    );
    fs::write(repository.join("notes.txt"), "staged by the person\n").unwrap();
    lab.git(&repository, &["add", "notes.txt"]);
    fs::write(repository.join("draft.txt"), "untracked\n").unwrap();
    lab.write_hook(&repository, "pre-commit", "#!/bin/sh\nexit 1\n");
    let before = lab.snapshot(&repository);
    let output = lab.gluono(&repository, SET_ON_NAS);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(lab.snapshot(&repository), before);
    fs::remove_file(repository.join(".git").join("hooks").join("pre-commit")).unwrap();
    let again = lab.gluono(
        &repository,
        &[
            "repo",
            "lfs",
            "set",
            "--storage",
            "lab-nas",
            "--track",
            "*.psd",
            "--yes",
        ],
    );
    assert!(again.status.success(), "{again:?}");
    assert_eq!(
        lab.commit_paths(&repository, "HEAD"),
        [".gitattributes", ".lfsconfig"]
    );
    assert_eq!(lab.identities(&repository, "HEAD"), GLUONO_IDENTITY);
    assert_eq!(lab.status(&repository), "A  notes.txt\n?? draft.txt\n");
}

#[test]
fn a_gitignore_that_names_the_files_still_lets_a_configure_commit_them() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("hidden");
    fs::write(
        repository.join(".gitignore"),
        ".gitattributes\n.lfsconfig\n*.bin\nsecret.txt\n",
    )
    .unwrap();
    lab.git(&repository, &["add", ".gitignore"]);
    lab.commit_as_the_person(&repository, "Ignore.");
    fs::write(repository.join("secret.txt"), "the person's\n").unwrap();
    lab.write_hook(&repository, "pre-commit", "#!/bin/sh\nexit 1\n");
    let before = lab.snapshot(&repository);
    let failed = lab.gluono(&repository, SET_ON_NAS);
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    assert_eq!(lab.snapshot(&repository), before);
    fs::remove_file(repository.join(".git").join("hooks").join("pre-commit")).unwrap();
    let output = lab.gluono(&repository, SET_ON_NAS);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        lab.commit_paths(&repository, "HEAD~1"),
        [".gitattributes", ".lfsconfig"]
    );
    assert_eq!(lab.commit_paths(&repository, "HEAD"), ["big.bin"]);
    assert_eq!(lab.git(&repository, &["ls-files", "secret.txt"]), "");
    let untrack = lab.gluono(
        &repository,
        &["repo", "lfs", "set", "--untrack", "*.bin", "--yes"],
    );
    assert!(untrack.status.success(), "{untrack:?}");
    assert_eq!(lab.commit_paths(&repository, "HEAD"), [".gitattributes"]);
    assert_eq!(lab.git(&repository, &["show", "HEAD:.gitattributes"]), "");
    assert_eq!(lab.git(&repository, &["ls-files", "secret.txt"]), "");
}

#[test]
fn a_gitignore_of_everything_in_a_repository_with_no_commit_keeps_the_person_s_files_out() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.path().join("star");
    fs::create_dir_all(&repository).unwrap();
    lab.git(&repository, &["init", "-q"]);
    lab.git(
        &repository,
        &[
            "remote",
            "add",
            "origin",
            &format!("https://github.com/{FAKE_ACCOUNT}/star.git"),
        ],
    );
    fs::write(repository.join(".gitignore"), "*\n").unwrap();
    fs::write(repository.join("notes.txt"), "the person's\n").unwrap();
    let output = lab.gluono(&repository, SET_ON_NAS);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        lab.commit_paths(&repository, "HEAD"),
        [".gitattributes", ".lfsconfig"]
    );
    assert_eq!(
        lab.git(&repository, &["ls-files"]),
        ".gitattributes\n.lfsconfig\n"
    );
}

#[test]
fn an_ignored_lfsconfig_of_the_person_s_is_refused_and_untouched() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("theirs");
    fs::write(repository.join(".gitignore"), ".lfsconfig\n").unwrap();
    lab.git(&repository, &["add", ".gitignore"]);
    lab.commit_as_the_person(&repository, "Ignore.");
    fs::write(
        repository.join(".lfsconfig"),
        "[lfs]\n\turl = https://lfs.example.invalid\n",
    )
    .unwrap();
    let before = lab.snapshot(&repository);
    let output = lab.gluono(&repository, SET_ON_NAS);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr_of(&output).contains(".lfsconfig has changes nobody committed"),
        "{output:?}"
    );
    assert_eq!(lab.snapshot(&repository), before);
}

#[test]
fn no_identity_gives_both_commits_gluono_s_author_and_committer() {
    let Some(lab) = Lab::with_global("") else {
        return;
    };
    let repository = lab.repository("plain");
    let dry_run = lab.gluono(&repository, &[SET_ON_NAS, &["--dry-run"]].concat());
    assert!(
        stdout_of(&dry_run).contains(
            "git has no name and email set. The commits use Gluono <gluono@noreply.invalid>.\n"
        ),
        "{dry_run:?}"
    );
    let output = lab.gluono(&repository, SET_ON_NAS);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(lab.commit_paths(&repository, "HEAD"), ["big.bin"]);
    assert_eq!(
        lab.identities(&repository, "HEAD~2..HEAD"),
        GLUONO_IDENTITY.repeat(2)
    );
    let local = lab.git_output(&repository, &["config", "--get-regexp", "^user\\."]);
    assert!(local.stdout.is_empty(), "{local:?}");
    let global = fs::read_to_string(lab.global_config()).unwrap();
    assert!(!global.contains("[user]"), "{global}");
}

#[test]
fn a_configured_identity_gives_the_person_s_author_and_committer() {
    let Some(lab) = Lab::with_global(
        "[author]\n\tname = Ann\n\temail = ann@lab.invalid\n\
         [committer]\n\tname = Cid\n\temail = cid@lab.invalid\n",
    ) else {
        return;
    };
    let repository = lab.repository("own");
    let output = lab.gluono(&repository, SET_ON_NAS);
    assert!(output.status.success(), "{output:?}");
    assert!(
        !stdout_of(&output).contains("git has no name"),
        "{output:?}"
    );
    assert_eq!(
        lab.identities(&repository, "HEAD~2..HEAD"),
        "Ann <ann@lab.invalid>|Cid <cid@lab.invalid>\n".repeat(2)
    );
}

#[test]
fn a_clone_of_an_empty_repository_with_no_identity_commits_as_gluono_and_pushes() {
    let Some(lab) = Lab::with_global("") else {
        return;
    };
    let remote = lab.remote("empty");
    let address = format!("https://github.com/{FAKE_ACCOUNT}/empty.git");
    lab.git(lab.path(), &["clone", "-q", &address, "empty"]);
    let repository = lab.path().join("empty");
    let push = [SET_ON_NAS, &["--push"]].concat();
    let output = lab.gluono(&repository, &push);
    assert!(output.status.success(), "{output:?}");
    assert!(
        stdout_of(&output).contains("Pushed the current branch."),
        "{output:?}"
    );
    assert_eq!(lab.identities(&repository, "HEAD"), GLUONO_IDENTITY);
    assert_eq!(lab.remote_main(&remote), lab.head(&repository));
    let again = lab.gluono(
        &repository,
        &[
            "repo", "lfs", "set", "--track", "*.bin", "--track", "*.psd", "--push", "--yes",
        ],
    );
    assert!(again.status.success(), "{again:?}");
    assert_eq!(lab.identities(&repository, "HEAD~1..HEAD"), GLUONO_IDENTITY);
    assert_eq!(lab.remote_main(&remote), lab.head(&repository));
}

#[test]
fn a_branch_with_no_upstream_is_pushed_to_the_site_s_remote_and_gets_one() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let remote = lab.remote("upstream");
    let other = lab.remote("elsewhere");
    let repository = lab.repository("upstream");
    lab.git(&repository, &["remote", "rename", "origin", "site"]);
    lab.git(
        &repository,
        &["remote", "add", "aaa", &file_address(&other)],
    );
    let output = lab.gluono(&repository, SET_SITE_PUSH);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(lab.remote_main(&remote), lab.head(&repository));
    assert_eq!(lab.remote_main(&other), "");
    assert_eq!(
        lab.git(
            &repository,
            &["rev-parse", "--abbrev-ref", "main@{upstream}"]
        ),
        "site/main\n"
    );
}

#[test]
fn a_run_with_nothing_to_commit_pushes_an_earlier_run_s_commits() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let remote = lab.remote("later");
    let repository = lab.repository("later");
    lab.git(&repository, &["push", "-q", "-u", "origin", "main"]);
    let away = lab.path().join("remotes").join("away.git");
    fs::rename(&remote, &away).unwrap();
    let failed = lab.gluono(&repository, SET_SITE_PUSH);
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    let stderr = stderr_of(&failed);
    assert!(stderr.contains("git push failed"), "{stderr}");
    assert!(stderr.contains("The commits are made."), "{stderr}");
    assert_eq!(lab.commit_paths(&repository, "HEAD"), ["big.bin"]);
    fs::rename(&away, &remote).unwrap();
    let pushed = lab.gluono(&repository, &[SET_SITE_PUSH, &["--no-convert"]].concat());
    assert!(pushed.status.success(), "{pushed:?}");
    let stdout = stdout_of(&pushed);
    assert!(stdout.contains("Pushed the current branch."), "{stdout}");
    assert!(!stdout.contains("Committed"), "{stdout}");
    assert_eq!(lab.remote_main(&remote), lab.head(&repository));
    let head = lab.head(&repository);
    let again = lab.gluono(&repository, SET_SITE_PUSH);
    assert!(again.status.success(), "{again:?}");
    let stdout = stdout_of(&again);
    assert!(stdout.contains("Nothing to change."), "{stdout}");
    assert!(!stdout.contains("Pushed"), "{stdout}");
    assert_eq!(lab.head(&repository), head);
}

#[test]
fn a_remote_ahead_of_the_local_branch_returns_git_s_refusal_and_changes_nothing() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let remote = lab.remote("ahead");
    let repository = lab.repository("ahead");
    lab.git(&repository, &["push", "-q", "-u", "origin", "main"]);
    let other = lab.path().join("other");
    lab.git(
        lab.path(),
        &["clone", "-q", &file_address(&remote), "other"],
    );
    fs::write(other.join("theirs.txt"), "theirs\n").unwrap();
    lab.git(&other, &["add", "theirs.txt"]);
    lab.commit_as_the_person(&other, "Theirs.");
    lab.git(&other, &["push", "-q", "origin", "main"]);
    let theirs = lab.remote_main(&remote);
    let output = lab.gluono(&repository, SET_SITE_PUSH);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = stderr_of(&output);
    assert!(stderr.contains("git push failed"), "{stderr}");
    assert!(stderr.contains("rejected"), "{stderr}");
    assert_eq!(lab.remote_main(&remote), theirs);
    assert_eq!(lab.commit_paths(&repository, "HEAD"), ["big.bin"]);
    let fetched = lab.git_output(&repository, &["cat-file", "-e", theirs.trim()]);
    assert!(!fetched.status.success(), "{fetched:?}");
    assert!(!repository.join("theirs.txt").exists());
}

#[test]
fn github_s_refusal_of_a_workflow_file_names_the_file_and_the_sign_in() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let remote = lab.remote("workflow");
    let hooks = remote.join("hooks");
    let sample = fs::read_dir(&hooks)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            path.extension()
                .is_some_and(|extension| extension == "sample")
        })
        .expect("git's templates have no sample hook");
    let hook = hooks.join("pre-receive");
    fs::copy(sample, &hook).unwrap();
    fs::write(
        &hook,
        "#!/bin/sh\necho 'refusing to allow an OAuth App to create or update workflow \
         `.github/workflows/demo.yml` without `workflow` scope' >&2\nexit 1\n",
    )
    .unwrap();
    let repository = lab.repository("workflow");
    let output = lab.gluono(&repository, SET_SITE_PUSH);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        stderr_of(&output),
        "github.com refused the push of .github/workflows/demo.yml, since the sign-in lacks \
         the workflow scope. Sign in again with gluono repo site add github.\n\
         The commits are made. Correct the cause, then run gluono repo lfs set --push again, \
         or git push.\n"
    );
    assert_eq!(lab.remote_main(&remote), "");
}

#[test]
fn a_failed_conversion_keeps_the_first_commit_and_a_second_run_converts() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("convert");
    lab.write_hook(
        &repository,
        "commit-msg",
        "#!/bin/sh\nif grep -q '^LFS: convert' \"$1\"; then echo 'no conversion today' >&2; exit 1; fi\n",
    );
    lab.change_as_the_person(&repository);
    let output = lab.gluono(&repository, SET_ON_NAS);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr_of(&output).contains("no conversion today"),
        "{output:?}"
    );
    assert!(
        stderr_of(&output).contains("The conversion changed nothing"),
        "{output:?}"
    );
    assert_eq!(
        lab.commit_paths(&repository, "HEAD"),
        [".gitattributes", ".lfsconfig"]
    );
    assert_eq!(
        lab.git(&repository, &["diff", "--cached", "--name-only"]),
        "c.txt\n"
    );
    fs::remove_file(repository.join(".git").join("hooks").join("commit-msg")).unwrap();
    let again = lab.gluono(&repository, SET_ON_NAS);
    assert!(again.status.success(), "{again:?}");
    assert!(
        stdout_of(&again).contains("Converted 1 committed file"),
        "{again:?}"
    );
    assert_eq!(lab.commit_paths(&repository, "HEAD"), ["big.bin"]);
    assert_eq!(lab.status(&repository), " M b.txt\nM  c.txt\n");
}

#[test]
fn a_large_file_the_person_changed_is_left_out_of_the_conversion() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("edit");
    fs::write(repository.join("second.bin"), vec![7_u8; 4096]).unwrap();
    lab.git(&repository, &["add", "second.bin"]);
    lab.git(&repository, &["commit", "-q", "-m", "Second."]);
    fs::write(repository.join("big.bin"), b"edited by the person").unwrap();
    let output = lab.gluono(&repository, SET_ON_NAS);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(lab.commit_paths(&repository, "HEAD"), ["second.bin"]);
    assert_eq!(
        fs::read(repository.join("big.bin")).unwrap(),
        b"edited by the person"
    );
    let raw = lab.git(&repository, &["cat-file", "-s", "HEAD:big.bin"]);
    assert_eq!(raw.trim(), BIG_SIZE.to_string());
}

#[test]
fn signed_commits_are_signed_with_the_person_s_key() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let key = lab.path().join("signing_key");
    let made = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "lab", "-f"])
        .arg(&key)
        .output();
    if !made.is_ok_and(|made| made.status.success()) {
        return;
    }
    let public = fs::read_to_string(lab.path().join("signing_key.pub")).unwrap();
    let signers = lab.path().join("allowed_signers");
    fs::write(&signers, format!("lab@lab.invalid {public}")).unwrap();
    let repository = lab.repository("signed");
    let path_text = |path: &Path| path.display().to_string().replace('\\', "/");
    for (key_name, value) in [
        ("gpg.format", "ssh".to_owned()),
        (
            "user.signingkey",
            path_text(&lab.path().join("signing_key.pub")),
        ),
        ("commit.gpgsign", "true".to_owned()),
        ("gpg.ssh.allowedSignersFile", path_text(&signers)),
    ] {
        lab.git(&repository, &["config", key_name, &value]);
    }
    let probe = lab.git_output(
        &repository,
        &["commit", "-q", "--allow-empty", "-m", "Probe."],
    );
    if !probe.status.success() {
        return;
    }
    lab.change_as_the_person(&repository);
    let output = lab.gluono(&repository, SET_ON_NAS);
    assert!(output.status.success(), "{output:?}");
    for commit in ["HEAD~1", "HEAD"] {
        let verified = lab.git_output(&repository, &["verify-commit", commit]);
        assert!(verified.status.success(), "{commit}: {verified:?}");
    }
}

#[test]
fn dry_run_prints_the_suggestion_and_the_plan_and_changes_nothing() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("dry");
    let movie = fs::File::create(repository.join("clip.mov")).unwrap();
    movie.set_len(11_000_000).unwrap();
    drop(movie);
    lab.change_as_the_person(&repository);
    let before = lab.status(&repository);
    let head = lab.head(&repository);
    let output = lab.gluono(
        &repository,
        &["repo", "lfs", "set", "--storage", "lab-nas", "--dry-run"],
    );
    assert!(output.status.success(), "{output:?}");
    let stdout = stdout_of(&output);
    assert!(
        stdout.contains("Files over 10 MB that LFS does not track"),
        "{stdout}"
    );
    assert!(stdout.contains("*.mov  1 file  10.5 MB"), "{stdout}");
    assert!(stdout.contains("Tracked patterns: *.mov"), "{stdout}");
    assert!(stdout.contains("Writes .lfsconfig:"), "{stdout}");
    assert!(
        stdout.contains("+ *.mov filter=lfs diff=lfs merge=lfs -text"),
        "{stdout}"
    );
    assert!(
        stdout.contains("Commits .lfsconfig, .gitattributes alone: LFS: track *.mov in lab-nas"),
        "{stdout}"
    );
    assert_eq!(lab.status(&repository), before);
    assert_eq!(lab.head(&repository), head);
    assert!(!repository.join(".lfsconfig").exists());
}

#[test]
fn show_prints_the_storage_and_what_each_pattern_matches() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("show");
    let output = lab.gluono(&repository, &["repo", "lfs", "show"]);
    assert!(output.status.success(), "{output:?}");
    let stdout = stdout_of(&output);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 4, "{stdout}");
    assert_eq!(
        lines[0],
        format!("Repository: {FAKE_ACCOUNT}/show on github.com")
    );
    assert!(lines[1].starts_with("Folder: "), "{stdout}");
    assert!(lines[1].ends_with("show"), "{stdout}");
    assert_eq!(lines[2..], ["LFS: no LFS", "Tracked patterns: none"]);
    let set = lab.gluono(
        &repository,
        &[
            "repo",
            "lfs",
            "set",
            "--storage",
            "lab-nas",
            "--track",
            "*.bin",
            "--track",
            "*.psd",
            "--yes",
        ],
    );
    assert!(set.status.success(), "{set:?}");
    let output = lab.gluono(&repository, &["repo", "lfs", "show"]);
    assert!(output.status.success(), "{output:?}");
    let stdout = stdout_of(&output);
    assert!(stdout.contains("LFS: storage lab-nas"), "{stdout}");
    assert!(stdout.contains("  *.bin  1 file   64 KB"), "{stdout}");
    assert!(stdout.contains("  *.psd  0 files  0"), "{stdout}");
}

/// Returns the value git gives a path's `filter` attribute, as
/// `lfs`, `unset` or `unspecified`.
fn filter_of(lab: &Lab, repository: &Path, path: &str) -> String {
    let line = lab.git(repository, &["check-attr", "filter", "--", path]);
    line.trim_end().rsplit(": ").next().unwrap().to_owned()
}

/// Writes files of a repository and commits them.
fn commit_files(lab: &Lab, repository: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let file = repository.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    lab.git(repository, &["add", "-A"]);
    lab.git(repository, &["commit", "-q", "-m", "Attributes."]);
}

const UNTRACK: &[&str] = &["repo", "lfs", "set", "--no-convert", "--yes", "--untrack"];

#[test]
fn a_sub_folder_s_pattern_is_removed_from_its_file_in_the_configure_s_commit() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("nested");
    commit_files(
        &lab,
        &repository,
        &[
            (
                "assets/.gitattributes",
                "# Assets.\n*.bin filter=lfs diff=lfs merge=lfs -text\n*.txt text\n",
            ),
            ("assets/tex.bin", "texture\n"),
        ],
    );
    let output = lab.gluono(&repository, &["repo", "lfs", "show"]);
    let stdout = stdout_of(&output);
    assert!(stdout.contains("LFS: no LFS\n"), "{stdout}");
    assert!(stdout.contains("  *.bin (assets/)  1 file  "), "{stdout}");
    assert_eq!(filter_of(&lab, &repository, "assets/tex.bin"), "lfs");
    let before = lab.head(&repository);

    let unknown = lab.gluono(&repository, &[UNTRACK, &["*.bin"]].concat());
    assert_eq!(unknown.status.code(), Some(1), "{unknown:?}");
    assert_eq!(
        stderr_of(&unknown),
        "*.bin names no tracked pattern. gluono repo lfs show prints them.\n"
    );
    assert_eq!(stdout_of(&unknown), "");
    assert_eq!(lab.head(&repository), before);
    assert_eq!(lab.status(&repository), "");

    fs::write(
        repository.join("assets/.gitattributes"),
        "# Mine.\n*.bin filter=lfs diff=lfs merge=lfs -text\n",
    )
    .unwrap();
    let refused = lab.gluono(&repository, &[UNTRACK, &["*.bin (assets/)"]].concat());
    assert!(!refused.status.success(), "{refused:?}");
    assert!(
        stderr_of(&refused).contains("assets/.gitattributes has changes nobody committed."),
        "{refused:?}"
    );
    lab.git(&repository, &["checkout", "--", "assets/.gitattributes"]);

    let untrack = lab.gluono(&repository, &[UNTRACK, &["*.bin (assets/)"]].concat());
    assert!(untrack.status.success(), "{untrack:?}");
    let stdout = stdout_of(&untrack);
    assert!(
        stdout.contains("Writes assets/.gitattributes:\n  - *.bin\n"),
        "{stdout}"
    );
    assert_eq!(lab.git(&repository, &["rev-parse", "HEAD~1"]), before);
    assert_eq!(
        lab.commit_paths(&repository, "HEAD"),
        ["assets/.gitattributes"]
    );
    assert_eq!(
        lab.git(&repository, &["log", "-1", "--format=%s"]),
        "LFS: untrack *.bin (assets/)\n"
    );
    assert_eq!(
        fs::read_to_string(repository.join("assets/.gitattributes")).unwrap(),
        "# Assets.\n*.txt text\n"
    );
    assert_eq!(
        filter_of(&lab, &repository, "assets/tex.bin"),
        "unspecified"
    );
    let status = lab.status(&repository);
    assert!(!status.contains(".gitattributes"), "{status}");
    let output = lab.gluono(&repository, &["repo", "lfs", "show"]);
    assert!(stdout_of(&output).contains("LFS: no LFS\n"), "{output:?}");
}

#[test]
fn a_top_and_a_sub_folder_pattern_go_in_one_commit_that_empties_both_files() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("both");
    commit_files(
        &lab,
        &repository,
        &[
            (
                ".gitattributes",
                "*.psd filter=lfs diff=lfs merge=lfs -text\n",
            ),
            (
                "de[s]ign y/.gitattributes",
                "*.ai filter=lfs diff=lfs merge=lfs -text\n",
            ),
        ],
    );
    lab.change_as_the_person(&repository);
    let before = lab.head(&repository);
    let untrack = lab.gluono(
        &repository,
        &[UNTRACK, &["*.psd", "--untrack", "*.ai (de[s]ign y/)"]].concat(),
    );
    assert!(untrack.status.success(), "{untrack:?}");
    assert_eq!(lab.git(&repository, &["rev-parse", "HEAD~1"]), before);
    assert_eq!(
        lab.commit_paths(&repository, "HEAD"),
        [".gitattributes", "de[s]ign y/.gitattributes"]
    );
    assert_eq!(
        lab.git(&repository, &["log", "-1", "--format=%s"]),
        "LFS: untrack *.psd, *.ai (de[s]ign y/)\n"
    );
    for file in [".gitattributes", "de[s]ign y/.gitattributes"] {
        assert_eq!(fs::read(repository.join(file)).unwrap(), b"", "{file}");
    }
    assert_eq!(filter_of(&lab, &repository, "a.psd"), "unspecified");
    assert_eq!(
        filter_of(&lab, &repository, "de[s]ign y/x.ai"),
        "unspecified"
    );
    assert_eq!(lab.status(&repository), " M b.txt\nM  c.txt\n");
}

#[test]
fn a_pattern_of_info_attributes_is_written_and_no_commit_holds_it() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("info");
    let info = repository.join(".git/info/attributes");
    fs::write(
        &info,
        "# Local.\n*.dat filter=lfs diff=lfs merge=lfs -text\n",
    )
    .unwrap();
    let output = lab.gluono(&repository, &["repo", "lfs", "show"]);
    let stdout = stdout_of(&output);
    assert!(stdout.contains("LFS: no LFS\n"), "{stdout}");
    assert!(
        stdout.contains("  *.dat (.git/info/attributes)  "),
        "{stdout}"
    );
    assert_eq!(filter_of(&lab, &repository, "x.dat"), "lfs");
    let before = lab.head(&repository);
    let untrack = lab.gluono(
        &repository,
        &[UNTRACK, &["*.dat (.git/info/attributes)"]].concat(),
    );
    assert!(untrack.status.success(), "{untrack:?}");
    let stdout = stdout_of(&untrack);
    assert!(
        stdout.contains("Writes .git/info/attributes:\n  - *.dat\n"),
        "{stdout}"
    );
    assert!(!stdout.contains("Commits"), "{stdout}");
    assert!(!stdout.contains("Nothing to change"), "{stdout}");
    assert_eq!(lab.head(&repository), before);
    assert_eq!(fs::read_to_string(&info).unwrap(), "# Local.\n");
    assert_eq!(filter_of(&lab, &repository, "x.dat"), "unspecified");
    assert_eq!(lab.status(&repository), "");
}

#[test]
fn a_macro_line_of_a_sub_folder_goes_and_the_top_definition_stays() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("macro");
    let top = "[attr]big filter=lfs diff=lfs merge=lfs -text\n";
    commit_files(
        &lab,
        &repository,
        &[
            (".gitattributes", top),
            ("models/.gitattributes", "*.ckpt big\n*.txt text\n"),
        ],
    );
    let output = lab.gluono(&repository, &["repo", "lfs", "show"]);
    assert!(
        stdout_of(&output).contains("  *.ckpt (models/)  "),
        "{output:?}"
    );
    assert_eq!(filter_of(&lab, &repository, "models/m.ckpt"), "lfs");
    let untrack = lab.gluono(&repository, &[UNTRACK, &["*.ckpt (models/)"]].concat());
    assert!(untrack.status.success(), "{untrack:?}");
    assert_eq!(
        lab.commit_paths(&repository, "HEAD"),
        ["models/.gitattributes"]
    );
    assert_eq!(
        fs::read_to_string(repository.join("models/.gitattributes")).unwrap(),
        "*.txt text\n"
    );
    assert_eq!(
        fs::read_to_string(repository.join(".gitattributes")).unwrap(),
        top
    );
    assert_eq!(filter_of(&lab, &repository, "models/m.ckpt"), "unspecified");
}

#[test]
fn a_sub_folder_line_that_unsets_a_parent_s_pattern_stays_when_the_parent_s_goes() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("unset");
    commit_files(
        &lab,
        &repository,
        &[
            (
                ".gitattributes",
                "*.bin filter=lfs diff=lfs merge=lfs -text\n",
            ),
            ("assets/.gitattributes", "*.bin -filter\n"),
        ],
    );
    assert_eq!(filter_of(&lab, &repository, "x.bin"), "lfs");
    assert_eq!(filter_of(&lab, &repository, "assets/y.bin"), "unset");
    let output = lab.gluono(&repository, &["repo", "lfs", "show"]);
    let stdout = stdout_of(&output);
    assert!(stdout.contains("  *.bin  "), "{stdout}");
    assert!(!stdout.contains("(assets/)"), "{stdout}");
    let untrack = lab.gluono(&repository, &[UNTRACK, &["*.bin"]].concat());
    assert!(untrack.status.success(), "{untrack:?}");
    assert_eq!(lab.commit_paths(&repository, "HEAD"), [".gitattributes"]);
    assert_eq!(
        fs::read_to_string(repository.join("assets/.gitattributes")).unwrap(),
        "*.bin -filter\n"
    );
    assert_eq!(filter_of(&lab, &repository, "x.bin"), "unspecified");
    assert_eq!(filter_of(&lab, &repository, "assets/y.bin"), "unset");
}

#[test]
fn a_failed_commit_puts_a_sub_folder_file_back_and_a_second_run_commits_it() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("again");
    commit_files(
        &lab,
        &repository,
        &[(
            "assets/.gitattributes",
            "*.bin filter=lfs diff=lfs merge=lfs -text\n",
        )],
    );
    let before = lab.head(&repository);
    lab.write_hook(&repository, "pre-commit", "#!/bin/sh\nexit 1\n");
    let failed = lab.gluono(&repository, &[UNTRACK, &["*.bin (assets/)"]].concat());
    assert!(!failed.status.success(), "{failed:?}");
    assert_eq!(lab.head(&repository), before);
    assert_eq!(lab.status(&repository), "");
    assert_eq!(
        fs::read_to_string(repository.join("assets/.gitattributes")).unwrap(),
        "*.bin filter=lfs diff=lfs merge=lfs -text\n"
    );
    fs::remove_file(repository.join(".git/hooks/pre-commit")).unwrap();
    let again = lab.gluono(&repository, &[UNTRACK, &["*.bin (assets/)"]].concat());
    assert!(again.status.success(), "{again:?}");
    assert_eq!(
        lab.commit_paths(&repository, "HEAD"),
        ["assets/.gitattributes"]
    );
    assert_eq!(lab.status(&repository), "");
}

#[test]
fn git_s_variables_of_another_repository_leave_the_folder_s_answer() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let own = lab.repository("own");
    let other = lab.repository("other");
    for (repository, pattern) in [(&own, "*.bin"), (&other, "*.psd")] {
        let set = lab.gluono(
            repository,
            &[
                "repo",
                "lfs",
                "set",
                "--storage",
                "lab-nas",
                "--track",
                pattern,
                "--yes",
            ],
        );
        assert!(set.status.success(), "{set:?}");
    }
    let output = gluono_at(lab.path(), lab.fake.address())
        .current_dir(&own)
        .env("GIT_DIR", other.join(".git"))
        .env("GIT_WORK_TREE", &other)
        .args(["--dev", "repo", "lfs", "show"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = stdout_of(&output);
    assert!(
        stdout.starts_with(&format!("Repository: {FAKE_ACCOUNT}/own on github.com")),
        "{stdout}"
    );
    assert!(stdout.contains("  *.bin  1 file  64 KB"), "{stdout}");
    assert!(!stdout.contains("*.psd"), "{stdout}");
}

#[test]
fn site_lfs_pushes_the_current_branch_and_a_branch_with_no_upstream_fails() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let remote = lab.path().join("remote.git");
    let created = git(lab.path(), &lab.global_config())
        .args(["init", "-q", "--bare"])
        .arg(&remote)
        .output()
        .unwrap();
    assert!(created.status.success(), "{created:?}");
    let repository = lab.repository("pushed");
    lab.git(
        &repository,
        &["remote", "set-url", "origin", &file_address(&remote)],
    );
    lab.git(&repository, &["push", "-q", "-u", "origin", "main"]);
    let output = lab.gluono(
        &repository,
        &[
            "repo",
            "lfs",
            "set",
            "--site-lfs",
            "--track",
            "*.bin",
            "--push",
            "--yes",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert!(
        stdout_of(&output).contains("Pushed the current branch."),
        "{output:?}"
    );
    assert_eq!(stderr_of(&output), "", "git's progress off a terminal");
    let pushed = git(lab.path(), &lab.global_config())
        .arg("-C")
        .arg(&remote)
        .args(["rev-parse", "main"])
        .output()
        .unwrap();
    assert_eq!(stdout_of(&pushed), lab.head(&repository));
    lab.git(&repository, &["checkout", "-q", "-b", "lonely"]);
    let output = lab.gluono(
        &repository,
        &["repo", "lfs", "set", "--track", "*.iso", "--push", "--yes"],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = stderr_of(&output);
    assert!(stderr.contains("git push failed"), "{stderr}");
    assert!(stderr.contains("no upstream branch"), "{stderr}");
    assert!(stderr.contains("The commits are made."), "{stderr}");
    assert_eq!(
        lab.git(&repository, &["log", "-1", "--format=%s"]),
        "LFS: track *.iso in site LFS\n"
    );
}

#[test]
fn a_folder_that_is_not_the_top_or_no_choice_is_refused() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("inside");
    let inside = repository.join("assets");
    fs::create_dir_all(&inside).unwrap();
    let output = lab.gluono(&inside, SET_ON_NAS);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr_of(&output).contains("is not the top folder of a git repository"),
        "{output:?}"
    );
    let output = lab.gluono(
        &repository,
        &["repo", "lfs", "set", "--track", "*.bin", "--yes"],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(stderr_of(&output).contains("--site-lfs"), "{output:?}");
    let set = lab.gluono(&repository, SET_ON_NAS);
    assert!(set.status.success(), "{set:?}");
    let output = lab.gluono(
        &repository,
        &[
            "repo",
            "lfs",
            "set",
            "--storage",
            "other",
            "--track",
            "*.bin",
            "--yes",
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr_of(&output).contains("in storage lab-nas. Its storage cannot change."),
        "{output:?}"
    );
}

#[test]
fn set_refuses_site_lfs_to_a_storage_and_a_bad_pattern_and_replaces_another_lfs_server() {
    let Some(lab) = Lab::new() else {
        return;
    };
    lab.remote("site");
    let site = lab.repository("site");
    let set = lab.gluono(&site, SET_SITE_PUSH);
    assert!(set.status.success(), "{set:?}");
    let pointer = lab.git(&site, &["show", "HEAD:big.bin"]);
    let oid = pointer
        .lines()
        .find_map(|line| line.strip_prefix("oid sha256:"))
        .unwrap()
        .to_owned();
    lab.fake
        .state()
        .lfs_held
        .insert((format!("{FAKE_ACCOUNT}/site"), oid));
    let output = lab.gluono(
        &site,
        &["repo", "lfs", "set", "--storage", "lab-nas", "--yes"],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        stderr_of(&output),
        "The repository keeps its large files in its site's LFS. Its storage cannot change.\n"
    );
    let output = lab.gluono(&site, &["repo", "lfs", "set", "--track", "#notes", "--yes"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        stderr_of(&output),
        "#notes cannot be a tracked pattern. Name files, as *.psd or assets/**.\n"
    );
    let other = lab.repository("other");
    fs::write(
        other.join(".lfsconfig"),
        "[lfs]\n\turl = https://lfs.example.com/other\n",
    )
    .unwrap();
    lab.git(&other, &["add", ".lfsconfig"]);
    lab.git(&other, &["commit", "-q", "-m", "Other LFS."]);
    let output = lab.gluono(&other, SET_ON_NAS);
    assert!(output.status.success(), "{output:?}");
    assert!(
        stdout_of(&output)
            .contains("Replaces the LFS server https://lfs.example.com/other in .lfsconfig.\n"),
        "{output:?}"
    );
    assert_eq!(
        lab.git(&other, &["show", "HEAD:.lfsconfig"]),
        format!("[lfs]\n\turl = http://127.0.0.1:23246/s/lab-nas/{FAKE_ACCOUNT}/other\n")
    );
}

#[test]
fn set_answered_no_commits_nothing() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("asked");
    let head = lab.head(&repository);
    let output = gluono_at(lab.path(), lab.fake.address())
        .current_dir(&repository)
        .args([
            "--dev",
            "repo",
            "lfs",
            "set",
            "--storage",
            "lab-nas",
            "--track",
            "*.bin",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stdout_of(&output).ends_with("Make these commits? [y/N] Nothing was changed.\n"),
        "{output:?}"
    );
    assert_eq!(lab.head(&repository), head);
    assert!(!repository.join(".lfsconfig").exists());
}

#[test]
fn a_dry_run_prints_the_plan_by_file_and_moves_nothing() {
    let Some(mut scratch) = LfsScratch::with_storage() else {
        return;
    };
    let history = build_e8(&mut scratch);
    let before = scratch.listing();
    let output = scratch.gluono(&history.work, &["repo", "lfs", "clean", "--dry-run"], "");
    let stdout = stdout_of(&output);
    assert!(output.status.success(), "{output:?}");
    for line in [
        "Fetching every remote of ",
        "acme/atlas: 3 obsolete objects, 36 B",
        "  model.bin: 1 version, 12 B",
        "  old.bin: 1 version, 12 B",
        "  only.bin: 1 version, 12 B",
        "Total: 3 objects, 36 B",
        "Nothing was moved: --dry-run.",
    ] {
        assert!(stdout.contains(line), "{line} in {stdout}");
    }
    let lines: Vec<&str> = stdout.lines().collect();
    let model = lines
        .iter()
        .position(|line| *line == "  model.bin: 1 version, 12 B")
        .unwrap();
    let version = lines[model + 1];
    let commit = &history.commits["C1"][..10];
    assert!(
        version.starts_with(&format!("    {commit}  ")) && version.ends_with("  12 B"),
        "{version}"
    );
    let time = version.trim_start().split("  ").nth(1).unwrap();
    assert_eq!(time.len(), 16, "{version}");
    assert_eq!(&time[4..5], "-", "{version}");
    assert_eq!(scratch.listing(), before);
}

#[test]
fn an_obsolete_object_stored_a_second_ago_moves_at_once() {
    let Some(mut scratch) = LfsScratch::with_storage() else {
        return;
    };
    let tide = build_two_files(&mut scratch, "acme/tide");
    scratch.store("acme/tide", "W1", Duration::from_secs(1));
    let output = scratch.gluono(&tide, &["repo", "lfs", "clean", "--yes"], "");
    assert!(output.status.success(), "{output:?}");
    assert!(
        stdout_of(&output).contains("Moved 1 object, 12 B, to the trash of lab-nas."),
        "{output:?}"
    );
    assert_eq!(scratch.names_under("_gluono/trash/acme/tide/"), ["W1"]);
    let again = scratch.gluono(&tide, &["repo", "lfs", "clean", "--yes"], "");
    assert!(
        stdout_of(&again).contains("Nothing to clean in lab-nas: no obsolete object."),
        "{again:?}"
    );
}

#[test]
fn a_clean_moves_the_old_obsolete_objects_and_a_restore_brings_back_the_listing() {
    let Some(mut scratch) = LfsScratch::with_storage() else {
        return;
    };
    let history = build_e8(&mut scratch);
    let before = scratch.listing();
    let cleaned = scratch.gluono(&history.work, &["repo", "lfs", "clean", "--yes"], "");
    assert!(cleaned.status.success(), "{cleaned:?}");
    assert!(
        stdout_of(&cleaned).contains("Moved 3 objects, 36 B, to the trash of lab-nas."),
        "{cleaned:?}"
    );
    assert_eq!(
        scratch.names_under("_gluono/trash/acme/atlas/"),
        ["A1", "D1", "R1"]
    );
    let mut kept: Vec<String> = E8_IN_USE.iter().map(|name| (*name).to_owned()).collect();
    kept.push("U1".to_owned());
    kept.sort();
    assert_eq!(scratch.names_under("acme/atlas/"), kept);
    assert_eq!(scratch.names_under("acme/other/"), ["A1"]);

    let again = scratch.gluono(&history.work, &["repo", "lfs", "clean", "--yes"], "");
    assert!(again.status.success(), "{again:?}");
    assert!(
        stdout_of(&again).contains("Nothing to clean in lab-nas"),
        "{again:?}"
    );

    let versions = scratch.gluono(&history.work, &["repo", "lfs", "versions", "model.bin"], "");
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

    let by_oid = scratch.gluono(
        &history.work,
        &["repo", "lfs", "restore", "--yes", &scratch.oid("A1")],
        "",
    );
    assert!(by_oid.status.success(), "{by_oid:?}");
    assert!(stdout_of(&by_oid).contains("Restored "), "{by_oid:?}");
    let folder = history.work.join("textures");
    let by_path = scratch.gluono(
        &folder,
        &[
            "repo",
            "lfs",
            "restore",
            "--yes",
            "../old.bin",
            &history.commits["C1"],
        ],
        "",
    );
    assert!(by_path.status.success(), "{by_path:?}");
    let only = scratch.gluono(
        &history.work,
        &["repo", "lfs", "restore", "--yes", &scratch.oid("R1")],
        "",
    );
    assert!(only.status.success(), "{only:?}");
    assert_eq!(scratch.listing(), before);

    let in_place = scratch.gluono(
        &history.work,
        &["repo", "lfs", "restore", "--yes", &scratch.oid("A1")],
        "",
    );
    assert!(
        stdout_of(&in_place).contains("is in storage lab-nas already"),
        "{in_place:?}"
    );
    let missing = scratch.gluono(
        &history.work,
        &["repo", "lfs", "restore", "--yes", &"0".repeat(64)],
        "",
    );
    assert_eq!(missing.status.code(), Some(1), "{missing:?}");
    assert!(
        stderr_of(&missing).contains("The trash has no object"),
        "{missing:?}"
    );
    let not_lfs = scratch.gluono(
        &history.work,
        &[
            "repo",
            "lfs",
            "restore",
            "--yes",
            "notes.dat",
            &history.commits["C1"],
        ],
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
    let output = scratch.gluono(&history.work, &["repo", "lfs", "clean"], "n\n");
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
        &["repo", "lfs", "clean", "--yes"],
        "",
    );
    assert_eq!(shallow.status.code(), Some(1), "{shallow:?}");
    assert!(
        stderr_of(&shallow).contains("is a shallow clone"),
        "{shallow:?}"
    );
    let remotes = scratch.path().join("remotes");
    fs::rename(&remotes, scratch.path().join("moved")).unwrap();
    let failed = scratch.gluono(&history.work, &["repo", "lfs", "clean", "--yes"], "");
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    assert!(
        stderr_of(&failed).contains("git fetch --all --tags failed"),
        "{failed:?}"
    );
    assert_eq!(scratch.listing(), before);
}

#[test]
fn a_clone_whose_history_other_clones_do_not_share_cleans_nothing() {
    let Some(mut scratch) = LfsScratch::with_storage() else {
        return;
    };
    let history = build_e8(&mut scratch);
    let before = scratch.listing();
    let work = history.work.as_path();
    // git names the top folder through its links. The test compares the
    // text around it.
    let cases: [(&[&str], &[&str], [&str; 2]); 4] = [
        (
            &["config", "extensions.partialClone", "origin"],
            &["config", "--unset", "extensions.partialClone"],
            ["", " is a partial clone. Clean from a full clone."],
        ),
        (
            &["update-ref", "refs/replace/sample", "HEAD"],
            &["update-ref", "-d", "refs/replace/sample"],
            [
                "Grafts or replace refs change the history of ",
                ". Clean from a clone without them.",
            ],
        ),
        (
            &[
                "config",
                "remote.origin.fetch",
                "+refs/heads/main:refs/remotes/origin/main",
            ],
            &[
                "config",
                "remote.origin.fetch",
                "+refs/heads/*:refs/remotes/origin/*",
            ],
            [
                "git fetch --all leaves branches of remote origin out of ",
                ". Fetch every branch with +refs/heads/*:refs/remotes/origin/*.",
            ],
        ),
        (
            &[
                "remote",
                "set-url",
                "origin",
                "https://github.com/acme/other.git",
            ],
            &[
                "remote",
                "set-url",
                "origin",
                "https://github.com/acme/atlas.git",
            ],
            [
                "No remote of ",
                " is acme/atlas, the repository its .lfsconfig names. Clean from a clone of \
                 acme/atlas.",
            ],
        ),
    ];
    for (change, undo, [before_folder, after_folder]) in cases {
        scratch.git(work, change);
        let output = scratch.gluono(work, &["repo", "lfs", "clean", "--yes"], "");
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let stderr = stderr_of(&output);
        assert!(
            stderr.starts_with(before_folder) && stderr.ends_with(&format!("{after_folder}\n")),
            "{stderr}"
        );
        assert_eq!(stderr.lines().count(), 1, "{stderr}");
        scratch.git(work, undo);
    }
    assert_eq!(scratch.listing(), before);
}

#[test]
fn a_folder_with_no_storage_of_gluono_s_is_refused() {
    let Some(scratch) = LfsScratch::with_storage() else {
        return;
    };
    let work = scratch.new_clone("plain", "acme/plain", "acme/plain");
    fs::remove_file(work.join(".lfsconfig")).unwrap();
    let output = scratch.gluono(&work, &["repo", "lfs", "clean"], "");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr_of(&output).contains("keeps its large files in no storage of Gluono's"),
        "{output:?}"
    );
}

#[test]
fn restore_and_versions_refuse_what_names_no_object() {
    let Some(mut scratch) = LfsScratch::with_storage() else {
        return;
    };
    let history = build_e8(&mut scratch);
    let output = scratch.gluono(
        &history.work,
        &["repo", "lfs", "restore", "--yes", "ABC"],
        "",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        stderr_of(&output),
        "ABC is no LFS object id. An id is 64 lowercase hex digits.\n"
    );
    let outside = scratch.gluono(
        &history.work,
        &["repo", "lfs", "versions", "../elsewhere.bin"],
        "",
    );
    assert_eq!(outside.status.code(), Some(1), "{outside:?}");
    assert_eq!(
        stderr_of(&outside),
        "../elsewhere.bin is outside the working tree of this clone.\n"
    );
    let before = scratch.listing();
    let oid = scratch.oid("A1");
    let cleaned = scratch.gluono(&history.work, &["repo", "lfs", "clean", "--yes"], "");
    assert!(cleaned.status.success(), "{cleaned:?}");
    let declined = scratch.gluono(&history.work, &["repo", "lfs", "restore", &oid], "n\n");
    assert_eq!(declined.status.code(), Some(1), "{declined:?}");
    assert_eq!(
        stdout_of(&declined),
        format!("Restore {oid} to storage lab-nas? [y/N] Nothing was changed.\n")
    );
    assert_ne!(scratch.listing(), before);
}

#[test]
fn show_prints_what_the_repository_holds_in_its_storage() {
    let Some(mut scratch) = LfsScratch::with_storage() else {
        return;
    };
    let tide = build_two_files(&mut scratch, "acme/tide");
    let not_recorded = scratch.gluono(&tide, &["repo", "lfs", "show"], "");
    assert!(not_recorded.status.success(), "{not_recorded:?}");
    assert!(
        stdout_of(&not_recorded).contains("LFS: storage lab-nas\nTotal: 36 B\nTrash: 0\nTracked"),
        "{not_recorded:?}"
    );
    scratch.record_folders(&[("acme/tide", &tide)]);
    let recorded = scratch.gluono(&tide, &["repo", "lfs", "show"], "");
    assert!(recorded.status.success(), "{recorded:?}");
    assert!(
        stdout_of(&recorded)
            .contains("LFS: storage lab-nas\nIn use: 24 B\nObsolete: 12 B\nTrash: 0\nTracked"),
        "{recorded:?}"
    );
    let storage = scratch.storage.clone();
    fs::rename(&storage, storage.with_extension("gone")).unwrap();
    let unreachable = scratch.gluono(&tide, &["repo", "lfs", "show"], "");
    assert!(unreachable.status.success(), "{unreachable:?}");
    let stdout = stdout_of(&unreachable);
    assert!(
        stdout.contains("LFS: storage lab-nas\nUsage: cannot be read. "),
        "{stdout}"
    );
    fs::rename(storage.with_extension("gone"), &storage).unwrap();
    fs::remove_file(tide.join(".lfsconfig")).unwrap();
    let site_lfs = scratch.gluono(&tide, &["repo", "lfs", "show"], "");
    assert!(site_lfs.status.success(), "{site_lfs:?}");
    let stdout = stdout_of(&site_lfs);
    assert!(stdout.contains("LFS: LFS state unknown\n"), "{stdout}");
    assert!(
        !stdout.contains("In use") && !stdout.contains("Total"),
        "{stdout}"
    );
}

#[test]
fn every_repository_command_of_a_site_whose_sign_in_expired_is_refused() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("signed-out");
    let named = format!("{FAKE_ACCOUNT}/signed-out");
    let recorded = lab.gluono(
        lab.path(),
        &[
            "repo",
            "folder",
            &named,
            repository.to_str().unwrap(),
            "--yes",
        ],
    );
    assert!(recorded.status.success(), "{recorded:?}");
    let secrets = lab.path().join("dev").join("secrets.json");
    let mut document: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&secrets).unwrap()).unwrap();
    document["sites"] = serde_json::json!([]);
    fs::write(&secrets, document.to_string()).unwrap();
    let config = lab.path().join("dev").join("config.json");
    let config_before = fs::read(&config).unwrap();
    let oid = "0".repeat(64);
    let in_folder: [&[&str]; 9] = [
        &[
            "repo",
            "lfs",
            "set",
            "--site-lfs",
            "--track",
            "*.bin",
            "--push",
            "--yes",
        ],
        &[
            "repo",
            "lfs",
            "set",
            "--site-lfs",
            "--track",
            "*.iso",
            "--yes",
        ],
        &["repo", "lfs", "set", "--site-lfs", "--dry-run"],
        &["repo", "lfs", "show"],
        &["repo", "lfs", "clean", "--yes"],
        &["repo", "lfs", "clean", "--dry-run"],
        &["repo", "lfs", "versions", "big.bin"],
        &["repo", "lfs", "restore", &oid, "--yes"],
        &["repo", "lfs", "restore", "big.bin", "HEAD", "--yes"],
    ];
    let elsewhere: [&[&str]; 5] = [
        &["repo", "lfs", "show", &named],
        &["repo", "lfs", "set", &named, "--site-lfs", "--yes"],
        &["repo", "lfs", "clean", &named, "--dry-run"],
        &[
            "repo",
            "folder",
            &named,
            repository.to_str().unwrap(),
            "--yes",
        ],
        &["repo", "clone", &named, "--yes"],
    ];
    let runs = in_folder
        .iter()
        .map(|arguments| (repository.as_path(), *arguments))
        .chain(elsewhere.iter().map(|arguments| (lab.path(), *arguments)));
    for (folder, arguments) in runs {
        let output = lab.gluono(folder, arguments);
        assert_eq!(output.status.code(), Some(1), "{arguments:?}: {output:?}");
        assert_eq!(
            stderr_of(&output),
            "The sign-in to github.com expired. Sign in again with gluono repo site add github.\n",
            "{arguments:?}"
        );
        assert_eq!(stdout_of(&output), "", "{arguments:?}");
    }
    assert_eq!(
        lab.git(&repository, &["log", "-1", "--format=%s"]),
        "Start.\n"
    );
    assert_eq!(lab.status(&repository), "");
    assert_eq!(fs::read(&config).unwrap(), config_before);
    for arguments in [
        &["repo", "site", "list"][..],
        &["storage", "list"],
        &["settings", "show"],
    ] {
        let output = lab.gluono(&repository, arguments);
        assert!(output.status.success(), "{arguments:?}: {output:?}");
    }
}

#[test]
fn a_named_repository_is_read_and_configured_in_its_recorded_folder() {
    let Some(lab) = Lab::new() else {
        return;
    };
    let repository = lab.repository("named");
    let named = format!("{FAKE_ACCOUNT}/named");
    let unrecorded = lab.gluono(lab.path(), &["repo", "lfs", "show", &named]);
    assert_eq!(unrecorded.status.code(), Some(1), "{unrecorded:?}");
    assert_eq!(
        stderr_of(&unrecorded),
        "This folder is no clone of a repository of a site on this machine. \
         Sign in to its site with gluono repo site add github.\n"
    );
    let recorded = lab.gluono(
        lab.path(),
        &[
            "repo",
            "folder",
            &named,
            repository.to_str().unwrap(),
            "--yes",
        ],
    );
    assert!(recorded.status.success(), "{recorded:?}");
    let set = lab.gluono(
        lab.path(),
        &[
            "repo",
            "lfs",
            "set",
            &named,
            "--storage",
            "lab-nas",
            "--track",
            "*.bin",
            "--no-convert",
            "--yes",
        ],
    );
    assert!(set.status.success(), "{set:?}");
    assert_eq!(
        lab.git(&repository, &["log", "-1", "--format=%s"]),
        "LFS: track *.bin in lab-nas\n"
    );
    let shown = lab.gluono(lab.path(), &["repo", "lfs", "show", &named]);
    assert!(shown.status.success(), "{shown:?}");
    let stdout = stdout_of(&shown);
    assert!(
        stdout.starts_with(&format!(
            "Repository: {named} on github.com\nFolder: {}\nLFS: storage lab-nas\n",
            repository.display()
        )),
        "{stdout}"
    );
    let cleaned = lab.gluono(lab.path(), &["repo", "lfs", "clean", &named, "--dry-run"]);
    let stdout = stdout_of(&cleaned);
    assert!(
        stdout.starts_with("Fetching every remote of ") && stdout.ends_with("named.\n"),
        "{cleaned:?}"
    );
}
