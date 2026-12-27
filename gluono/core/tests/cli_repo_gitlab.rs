//! Drives `gluono repo` on a GitLab site through the built program: the
//! sign-in, the list beside a GitHub site, a project of three parts or more
//! chosen as a local folder, configured with its LFS turned off on GitLab
//! and pushed, its objects under the prefix that starts with the host, a
//! clean that keeps a GitHub repository of the same path apart, the
//! credential helper's user name, the refresh and a sign-in that ended.
//! Real git and git-lfs push to bare remotes that stand for the sites, the
//! fakes answer the sites' APIs and LFS, and `gluono serve` relays the
//! storage's objects into a directory storage.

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
use std::process::{Output, Stdio};

use fakes::gitlab::{
    FAKE_GITLAB_ACCOUNT, FAKE_GITLAB_USER_CODE, FakeGitlab, FakeProject, write_signed_in_gitlab,
};
use fakes::{
    DeviceAnswer, FAKE_ACCOUNT, FakeGithub, ServeProcess, git, gluono, has_git, local_command,
    run_with_input, unused_port, write_signed_in,
};

/// The project of three parts the fake lists.
const SUBGROUP: &str = "gluono-test-group/gluono-test-sub/field-notes";

/// The tracking line of `*.bin`.
const TRACK_BIN: &str = "*.bin filter=lfs diff=lfs merge=lfs -text\n";

/// A scratch machine signed in to the fake GitLab, and to the fake GitHub
/// when asked, with Gluono's git lines written, the directory storage
/// `lab-nas` and the service running on a port of its own.
struct Lab {
    directory: tempfile::TempDir,
    gitlab: FakeGitlab,
    github: FakeGithub,
    port: u16,
    service: Option<ServeProcess>,
}

impl Lab {
    /// Returns a set-up scratch machine signed in to GitLab, or `None` when
    /// git or git-lfs is not installed.
    fn new(is_github_too: bool) -> Option<Self> {
        Self::signed_in(is_github_too, true)
    }

    /// Returns a set-up scratch machine signed in to the sites asked.
    fn signed_in(is_github_too: bool, is_gitlab: bool) -> Option<Self> {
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
            gitlab: FakeGitlab::start(),
            github: FakeGithub::start(),
            port: unused_port(),
            service: None,
        };
        let dev = lab.path().join("dev");
        if is_github_too {
            lab.github
                .state()
                .access_tokens
                .insert("fake-access-token".to_owned());
            write_signed_in(&dev, "fake-access-token", None, None);
        }
        if is_gitlab {
            let (access, refresh) = lab.gitlab.state().grant();
            write_signed_in_gitlab(&dev, &access, &refresh, 7200);
        }
        for side in ["github", "gitlab"] {
            fs::create_dir_all(lab.path().join("remotes").join(side)).unwrap();
        }
        fs::create_dir_all(lab.nas()).unwrap();
        let global = format!(
            "[user]\n\tname = Lab\n\temail = lab@lab.invalid\n[init]\n\tdefaultBranch = main\n\
             [url \"{}/\"]\n\tinsteadOf = https://github.com/\n\
             [url \"{}/\"]\n\tinsteadOf = https://gitlab.com/\n\
             [protocol \"file\"]\n\tallow = always\n",
            file_address(&lab.path().join("remotes").join("github")),
            file_address(&lab.path().join("remotes").join("gitlab")),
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

    /// Returns the variables that point the program at the fakes.
    fn site_variables(&self) -> Vec<(String, String)> {
        vec![
            (
                "GLUONO_DEV_GITHUB_API_ADDRESS".to_owned(),
                self.github.address().to_owned(),
            ),
            (
                "GLUONO_DEV_GITHUB_WEB_ADDRESS".to_owned(),
                self.github.address().to_owned(),
            ),
            (
                "GLUONO_DEV_GITLAB_API_ADDRESS".to_owned(),
                self.gitlab.api_address(),
            ),
            (
                "GLUONO_DEV_GITLAB_WEB_ADDRESS".to_owned(),
                self.gitlab.address().to_owned(),
            ),
        ]
    }

    /// Runs `gluono --dev` in a folder with a text on its standard input.
    fn gluono_with_input(&self, folder: &Path, arguments: &[&str], input: &str) -> Output {
        let mut command = gluono(self.path());
        command
            .envs(self.site_variables())
            .env("GLUONO_DEV_SERVICE_PORT", self.port.to_string())
            .current_dir(folder)
            .arg("--dev")
            .args(arguments);
        run_with_input(&mut command, input)
    }

    /// Runs `gluono --dev` in a folder with no standard input.
    fn gluono(&self, folder: &Path, arguments: &[&str]) -> Output {
        gluono(self.path())
            .envs(self.site_variables())
            .env("GLUONO_DEV_SERVICE_PORT", self.port.to_string())
            .current_dir(folder)
            .arg("--dev")
            .args(arguments)
            .stdin(Stdio::null())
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

    /// Makes the bare remote that stands for a site's repository.
    fn remote(&self, side: &str, path: &str) {
        let remote = self
            .path()
            .join("remotes")
            .join(side)
            .join(format!("{path}.git"));
        fs::create_dir_all(&remote).unwrap();
        self.git(&remote, &["init", "-q", "--bare"]);
    }

    /// Makes a clone of a site's repository with one large file committed
    /// before LFS tracks it, the site as `origin`, and the folder recorded
    /// as the repository's local folder under the name given.
    fn repository(&self, folder: &str, address: &str, named: &str, contents: &str) -> PathBuf {
        let folder = self.path().join(folder);
        fs::create_dir_all(&folder).unwrap();
        self.git(&folder, &["init", "-q"]);
        fs::write(folder.join("model.bin"), contents).unwrap();
        fs::write(folder.join("notes.txt"), "notes\n").unwrap();
        self.git(&folder, &["add", "-A"]);
        self.git(&folder, &["commit", "-q", "-m", "Start."]);
        self.git(&folder, &["remote", "add", "origin", address]);
        let folder_text = folder.to_str().unwrap().to_owned();
        self.run_gluono(
            self.path(),
            &["repo", "folder", named, &folder_text, "--yes"],
        );
        folder
    }

    /// Commits a new version of a file and pushes it.
    fn push_version(&self, folder: &Path, path: &str, contents: &str) {
        fs::write(folder.join(path), contents).unwrap();
        self.git(folder, &["add", path]);
        self.git(folder, &["commit", "-q", "-m", "Next."]);
        self.git(folder, &["push", "-q", "origin", "main"]);
    }

    /// Returns every key of the storage under a key prefix, sorted.
    fn keys_under(&self, prefix: &str) -> Vec<String> {
        let mut keys = Vec::new();
        let mut folders = vec![self.nas()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(&folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let key = path
                        .strip_prefix(self.nas())
                        .unwrap()
                        .to_str()
                        .unwrap()
                        .replace('\\', "/");
                    if key.starts_with(prefix) {
                        keys.push(key);
                    }
                }
            }
        }
        keys.sort();
        keys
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

/// Returns the oid of a file's contents.
fn oid_of(contents: &str) -> String {
    fakes::lfs_oid(contents)
}

/// Returns an object's key under a prefix.
fn object_key(prefix: &str, oid: &str) -> String {
    format!("{prefix}/{}/{}/{oid}", &oid[0..2], &oid[2..4])
}

/// A configure on the directory storage that tracks `*.bin` and pushes.
const SET_ON_NAS_PUSH: &[&str] = &[
    "repo",
    "lfs",
    "set",
    "--storage",
    "lab-nas",
    "--track",
    "*.bin",
    "--push",
    "--yes",
];

#[test]
fn a_sign_in_to_gitlab_stores_a_pair_of_two_hours_and_the_list_shows_both_sites() {
    let Some(lab) = Lab::signed_in(true, false) else {
        return;
    };
    lab.gitlab.state().polls.push_back(DeviceAnswer::Grant);
    let added = lab.run_gluono(lab.path(), &["repo", "site", "add", "gitlab"]);
    assert_eq!(
        stdout_of(&added).lines().collect::<Vec<_>>(),
        [
            format!(
                "Open {}/oauth/device and enter the code {FAKE_GITLAB_USER_CODE}.",
                lab.gitlab.address()
            )
            .as_str(),
            "Waiting for authorization.",
            &format!("Signed in to gitlab.com as {FAKE_GITLAB_ACCOUNT}."),
        ]
    );
    let config: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(lab.path().join("dev/config.json")).unwrap())
            .unwrap();
    let sites = config["sites"].as_array().unwrap();
    assert_eq!(sites.len(), 2, "{config}");
    assert_eq!(sites[1]["kind"], "gitlab");
    assert_eq!(
        sites[1]["scopes"],
        serde_json::json!(["api", "read_user", "read_repository", "write_repository"])
    );
    let secrets: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(lab.path().join("dev/secrets.json")).unwrap())
            .unwrap();
    let stored = secrets["sites"]
        .as_array()
        .unwrap()
        .iter()
        .find(|site| site["host"] == "gitlab.com")
        .unwrap();
    assert!(stored["refresh_token"].is_string());
    let ends_in = stored["expires_at"].as_u64().unwrap() - fakes::unix_now();
    assert!((7000..=7200).contains(&ends_in), "{ends_in}");

    let listed = stdout_of(&lab.run_gluono(lab.path(), &["repo", "list"]));
    let lines: Vec<String> = listed
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    let at = |start: &str| {
        lines
            .iter()
            .position(|line| line.starts_with(start))
            .unwrap()
    };
    assert!(at("github.com · fake-account") < at(&format!("{FAKE_ACCOUNT}/atlas")));
    assert!(at("gitlab.com · fake-gitlab-account") < at(SUBGROUP));
    for path in [
        format!("{FAKE_GITLAB_ACCOUNT}/atlas"),
        "gluono-test-group/press-kit public".to_owned(),
        format!("{SUBGROUP} private"),
        "gluono-test-group/a/b/c/deep-lantern private".to_owned(),
    ] {
        assert!(
            lines.iter().any(|line| line.starts_with(&path)),
            "{path}\n{listed}"
        );
    }
    let site_list = stdout_of(&lab.run_gluono(lab.path(), &["repo", "site", "list"]));
    assert!(
        site_list.contains("gitlab.com · fake-gitlab-account · signed in\n"),
        "{site_list}"
    );
    assert!(!site_list.contains("workflow"), "{site_list}");
}

#[test]
fn a_project_of_three_parts_is_configured_turned_off_on_gitlab_pushed_and_cloned() {
    let Some(lab) = Lab::new(false) else {
        return;
    };
    lab.remote("gitlab", SUBGROUP);
    let contents = "field notes, version one\n".repeat(300);
    let address = format!("https://gitlab.com/{SUBGROUP}.git");
    let folder = lab.repository("field-notes", &address, SUBGROUP, &contents);

    let output = lab.gluono(&folder, SET_ON_NAS_PUSH);
    assert!(output.status.success(), "{output:?}");
    let printed = stdout_of(&output);
    assert!(
        printed.contains(&format!(
            "First turns off the LFS of {SUBGROUP} on gitlab.com.\n"
        )),
        "{printed}"
    );
    assert!(printed.contains("Pushed"), "{printed}");
    {
        let state = lab.gitlab.state();
        assert!(!state.project(SUBGROUP).unwrap().is_lfs_enabled);
        let put = format!("PUT /api/v4/projects/{}", SUBGROUP.replace('/', "%2F"));
        assert_eq!(state.count_of(&put), 1);
    }
    let prefix = format!("gitlab.com/{SUBGROUP}");
    assert_eq!(
        fs::read_to_string(folder.join(".lfsconfig")).unwrap(),
        format!(
            "[lfs]\n\turl = http://127.0.0.1:{}/s/lab-nas/{prefix}\n",
            lab.port
        )
    );
    let oid = oid_of(&contents);
    assert_eq!(lab.keys_under(""), [object_key(&prefix, &oid)]);

    let copy = lab.path().join("copy");
    lab.git(
        lab.path(),
        &["clone", "-q", &address, copy.to_str().unwrap()],
    );
    assert_eq!(
        fs::read_to_string(copy.join("model.bin")).unwrap(),
        contents
    );
    let shown = stdout_of(&lab.run_gluono(&folder, &["repo", "lfs", "show"]));
    assert!(shown.contains("LFS: storage lab-nas"), "{shown}");
    assert!(
        shown.contains(&format!("Repository: {SUBGROUP} on gitlab.com")),
        "{shown}"
    );

    let again = lab.gluono(
        &folder,
        &["repo", "lfs", "set", "--track", "*.psd", "--yes"],
    );
    assert!(again.status.success(), "{again:?}");
    assert!(!stdout_of(&again).contains("turns off"), "{again:?}");
}

#[test]
fn a_project_whose_lfs_the_account_may_not_turn_off_is_refused_before_any_commit() {
    let Some(lab) = Lab::new(false) else {
        return;
    };
    lab.remote("gitlab", SUBGROUP);
    let address = format!("https://gitlab.com/{SUBGROUP}.git");
    let folder = lab.repository("field-notes", &address, SUBGROUP, "model\n");
    lab.gitlab.state().projects[2].may_change = false;
    let head = lab.git(&folder, &["rev-parse", "HEAD"]);
    let output = lab.gluono(&folder, SET_ON_NAS_PUSH);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr_of(&output).contains(&format!(
            "gitlab.com refused to turn off the LFS of {SUBGROUP}."
        )),
        "{output:?}"
    );
    assert_eq!(lab.git(&folder, &["rev-parse", "HEAD"]), head);
    assert!(!folder.join(".lfsconfig").exists());
    assert!(lab.gitlab.state().project(SUBGROUP).unwrap().is_lfs_enabled);
}

#[test]
fn a_project_whose_gitlab_lfs_holds_an_object_is_site_lfs_and_refused_a_storage() {
    let Some(lab) = Lab::new(false) else {
        return;
    };
    lab.remote("gitlab", SUBGROUP);
    let address = format!("https://gitlab.com/{SUBGROUP}.git");
    let folder = lab.repository("field-notes", &address, SUBGROUP, "plain\n");
    fs::write(folder.join(".gitattributes"), TRACK_BIN).unwrap();
    let contents = "held by gitlab\n";
    fs::write(folder.join("model.bin"), fakes::lfs_pointer(contents)).unwrap();
    lab.git(&folder, &["add", "-A"]);
    lab.git(&folder, &["commit", "-q", "-m", "Pointer."]);
    lab.git(
        &folder,
        &[
            "-c",
            "core.hooksPath=/dev/null",
            "push",
            "-q",
            "origin",
            "main",
        ],
    );
    lab.gitlab
        .state()
        .lfs_held
        .insert((SUBGROUP.to_owned(), oid_of(contents)));
    let output = lab.gluono(
        &folder,
        &["repo", "lfs", "set", "--storage", "lab-nas", "--yes"],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        stderr_of(&output),
        "The repository keeps its large files in its site's LFS. Its storage cannot change.\n"
    );
    let users = lab.gitlab.state().lfs_users.clone();
    assert!(
        !users.is_empty() && users.iter().all(|user| user == "oauth2"),
        "{users:?}"
    );
    assert!(lab.gitlab.state().project(SUBGROUP).unwrap().is_lfs_enabled);
}

#[test]
fn a_github_repository_and_a_gitlab_project_of_one_path_keep_two_places_in_a_clean() {
    let Some(lab) = Lab::new(true) else {
        return;
    };
    let path = format!("{FAKE_ACCOUNT}/atlas");
    lab.gitlab.state().projects.push(FakeProject {
        id: 2000,
        path: path.clone(),
        visibility: "private".to_owned(),
        is_lfs_enabled: true,
        may_change: true,
        head: format!("{:040x}", 99),
    });
    lab.remote("github", &path);
    lab.remote("gitlab", &path);
    let first = "atlas, version one\n".repeat(100);
    let github = lab.repository(
        "github-atlas",
        &format!("https://github.com/{path}.git"),
        &path,
        &first,
    );
    let gitlab = lab.repository(
        "gitlab-atlas",
        &format!("https://gitlab.com/{path}.git"),
        &format!("gitlab.com/{path}"),
        &first,
    );
    for folder in [&github, &gitlab] {
        let output = lab.gluono(folder, SET_ON_NAS_PUSH);
        assert!(output.status.success(), "{output:?}");
    }
    let gitlab_prefix = format!("gitlab.com/{path}");
    assert_eq!(lab.keys_under(&path).len(), 1);
    assert_eq!(lab.keys_under(&gitlab_prefix).len(), 1);
    lab.push_version(&github, "model.bin", &"atlas, version two\n".repeat(100));
    lab.push_version(&gitlab, "model.bin", &"atlas, version two\n".repeat(100));
    let github_before = lab.keys_under(&path);
    assert_eq!(github_before.len(), 2);

    let cleaned = lab.gluono(&gitlab, &["repo", "lfs", "clean", "--yes"]);
    assert!(cleaned.status.success(), "{cleaned:?}");
    assert!(
        stdout_of(&cleaned).contains(&format!("{gitlab_prefix}: 1 obsolete object,")),
        "{cleaned:?}"
    );
    assert_eq!(lab.keys_under(&path), github_before);
    assert_eq!(
        lab.keys_under("_gluono/trash/"),
        [format!("_gluono/trash/{gitlab_prefix}/{}", oid_of(&first))]
    );
    let figures = stdout_of(&lab.run_gluono(lab.path(), &["storage", "show", "lab-nas"]));
    assert!(
        figures.contains(&path) && figures.contains(&gitlab_prefix),
        "{figures}"
    );

    let cleaned = lab.gluono(&github, &["repo", "lfs", "clean", "--yes"]);
    assert!(cleaned.status.success(), "{cleaned:?}");
    assert_eq!(lab.keys_under(&gitlab_prefix).len(), 1);
    assert_eq!(lab.keys_under("_gluono/trash/").len(), 2);
}

#[test]
fn the_helper_names_oauth2_and_refreshes_a_token_near_its_end() {
    let Some(lab) = Lab::new(false) else {
        return;
    };
    let dev = lab.path().join("dev");
    let (access, refresh) = lab.gitlab.state().grant();
    let text = fs::read_to_string(dev.join("secrets.json")).unwrap();
    let mut secrets: serde_json::Value = serde_json::from_str(&text).unwrap();
    secrets["sites"][0]["token"] = access.clone().into();
    secrets["sites"][0]["refresh_token"] = refresh.into();
    secrets["sites"][0]["expires_at"] = (fakes::unix_now() + 60).into();
    fs::write(dev.join("secrets.json"), secrets.to_string()).unwrap();

    let helper = lab.gluono_with_input(
        lab.path(),
        &["credential", "get"],
        "protocol=https\nhost=gitlab.com\n\n",
    );
    let printed = stdout_of(&helper);
    assert!(
        printed.starts_with("username=oauth2\npassword="),
        "{helper:?}"
    );
    assert!(!printed.contains(&access));
    assert_eq!(lab.gitlab.state().refreshes, 1);
    let current = lab
        .gitlab
        .state()
        .access_tokens
        .iter()
        .next()
        .unwrap()
        .clone();
    assert_eq!(printed, format!("username=oauth2\npassword={current}\n"));

    lab.gitlab.state().is_refresh_refused = true;
    let mut secrets: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(dev.join("secrets.json")).unwrap()).unwrap();
    secrets["sites"][0]["expires_at"] = (fakes::unix_now() + 60).into();
    fs::write(dev.join("secrets.json"), secrets.to_string()).unwrap();
    let ended = lab.gluono_with_input(
        lab.path(),
        &["credential", "get"],
        "protocol=https\nhost=gitlab.com\n\n",
    );
    assert_eq!(stdout_of(&ended), "");
    let site_list = stdout_of(&lab.gluono(lab.path(), &["repo", "site", "list"]));
    assert!(
        site_list.contains("gitlab.com · fake-gitlab-account · sign-in expired"),
        "{site_list}"
    );
    let refused = lab.gluono(lab.path(), &["repo", "clone", SUBGROUP, "--yes"]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(
        stderr_of(&refused).contains("The sign-in to gitlab.com expired"),
        "{refused:?}"
    );
}

#[test]
fn a_clone_of_a_project_five_parts_deep_records_its_folder() {
    let Some(lab) = Lab::new(true) else {
        return;
    };
    let path = "gluono-test-group/a/b/c/deep-lantern";
    lab.remote("gitlab", path);
    let seed = lab.path().join("seed");
    fs::create_dir_all(&seed).unwrap();
    lab.git(&seed, &["init", "-q"]);
    fs::write(seed.join("readme.txt"), "deep\n").unwrap();
    lab.git(&seed, &["add", "-A"]);
    lab.git(&seed, &["commit", "-q", "-m", "Start."]);
    let address = format!("https://gitlab.com/{path}.git");
    lab.git(&seed, &["push", "-q", &address, "main"]);
    let parent = lab.path().join("clones");
    fs::create_dir_all(&parent).unwrap();
    let output = lab.gluono(
        lab.path(),
        &[
            "repo",
            "clone",
            path,
            "--into",
            parent.to_str().unwrap(),
            "--yes",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let folder = parent.join("deep-lantern");
    assert_eq!(
        fs::read_to_string(folder.join("readme.txt")).unwrap(),
        "deep\n"
    );
    let config: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(lab.path().join("dev/config.json")).unwrap())
            .unwrap();
    let recorded = &config["repositories"][0];
    assert_eq!(recorded["host"], "gitlab.com");
    assert_eq!(recorded["name"], path);
    let named = lab.gluono(
        lab.path(),
        &["repo", "lfs", "show", &format!("gitlab.com/{path}")],
    );
    assert!(named.status.success(), "{named:?}");
    let wrong = lab.gluono(
        lab.path(),
        &["repo", "folder", "a/b/c/d/e/f/g", "/nowhere", "--yes"],
    );
    assert_eq!(wrong.status.code(), Some(1));
}

#[test]
fn a_refresh_of_twenty_projects_costs_what_sites_md_counts() {
    let Some(lab) = Lab::new(false) else {
        return;
    };
    {
        let mut state = lab.gitlab.state();
        state.page_size = 100;
        state.projects = (0..20)
            .map(|index| FakeProject {
                id: 5000 + index,
                path: format!("gluono-test-group/project-{index:03}"),
                visibility: "private".to_owned(),
                is_lfs_enabled: true,
                may_change: true,
                head: format!("{:040x}", 5000 + index),
            })
            .collect();
    }
    for index in 0..20 {
        let project = format!("gluono-test-group/project-{index:03}");
        lab.gitlab.add_file(&project, ".gitattributes", TRACK_BIN);
        lab.gitlab.add_file(&project, "readme.txt", "readme\n");
        if index < 2 {
            lab.gitlab.add_file(
                &project,
                ".lfsconfig",
                "[lfs]\n\turl = https://lfs.example.invalid\n",
            );
        } else {
            lab.gitlab
                .add_pointer(&project, "model.bin", &format!("model {index}\n"), false);
        }
    }
    let requests = |lab: &Lab| {
        lab.gitlab
            .state()
            .requests
            .iter()
            .filter(|line| !line.starts_with("GRAPHQL ") && !line.starts_with("POST /oauth/"))
            .count()
    };
    lab.run_gluono(lab.path(), &["repo", "list"]);
    let first = requests(&lab);
    lab.run_gluono(lab.path(), &["repo", "list"]);
    let second = requests(&lab) - first;
    assert_eq!((first, second), (80, 2));
}
