//! Drives `gluono repo list`, `clone` and `folder` through the built
//! program, against a scratch root and the fake GitHub: the LFS state from
//! the site and from a local folder, the cache, the refresh across
//! processes, an expired sign-in and its list with no request, an
//! unreachable site that stays signed in, the rate limit, no token in
//! anything the program wrote, a clone through `insteadOf` remotes, a local
//! folder, and each refusal of the two.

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
use std::process::{Child, Output, Stdio};
use std::time::Duration;

use fakes::{
    DeviceAnswer, FakeGithub, FakeRepository, LfsScratch, RateLimit, files_except_secrets, git,
    gluono_at, stored_token, write_signed_in,
};

const STORAGE_R2: &str = "[lfs]\n\turl = http://127.0.0.1:23246/s/r2-main/fake-account/atlas\n";
const STORAGE_NAS: &str =
    "[lfs]\n\turl = http://127.0.0.1:23246/s/lab-nas/fake-account/field-notes\n";
const TRACKED: &str = "*.blend filter=lfs diff=lfs merge=lfs -text\n";

fn run(scratch: &Path, fake_address: &str, arguments: &[&str]) -> Output {
    gluono_at(scratch, fake_address)
        .arg("--dev")
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

/// Returns the words of the line of a repository.
fn row_of(output: &Output, repository: &str) -> Vec<String> {
    let text = stdout_of(output);
    let line = text
        .lines()
        .find(|line| line.trim_start().starts_with(&format!("{repository} ")))
        .unwrap_or_else(|| panic!("no line of {repository} in {text}"));
    line.split_whitespace().map(str::to_owned).collect()
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_owned).collect()
}

/// Signs the scratch root in to the fake, with a token that ends in a
/// number of seconds.
fn sign_in(scratch: &Path, fake: &FakeGithub, ends_in: i64) -> PathBuf {
    let dev_root = scratch.join("dev");
    let (access, refresh) = fake.state().grant();
    write_signed_in(&dev_root, &access, refresh.as_deref(), Some(ends_in));
    dev_root
}

/// Records local folders in `config.json`, by repository.
fn record_folders(dev_root: &Path, folders: &[(&str, &Path)]) {
    let path = dev_root.join("config.json");
    let mut config: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    config["repositories"] = folders
        .iter()
        .map(|(name, folder)| {
            serde_json::json!({ "host": "github.com", "name": name, "folder": folder })
        })
        .collect();
    fs::write(&path, config.to_string()).unwrap();
}

/// Returns a new git repository under the scratch directory, with files
/// at paths from its top folder.
fn folder_with(scratch: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let folder = scratch.join("work").join(name);
    fs::create_dir_all(&folder).unwrap();
    let global_config = scratch.join("work").join("gitconfig");
    fs::write(&global_config, "").unwrap();
    let status = git(scratch, &global_config)
        .args(["init", "-q"])
        .current_dir(&folder)
        .status()
        .unwrap();
    assert!(status.success());
    for (file, text) in files {
        let path = folder.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    folder
}

fn add_site_files(fake: &FakeGithub) {
    fake.add_file("fake-account/atlas", ".lfsconfig", STORAGE_R2);
    fake.add_file("fake-account/atlas", ".gitattributes", TRACKED);
    fake.add_file("fake-account/press-kit", ".gitattributes", TRACKED);
    fake.add_pointer(
        "fake-account/press-kit",
        "cover.psd",
        "press-kit cover",
        true,
    );
}

#[test]
fn each_repository_is_listed_with_its_lfs_state_from_the_site() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    add_site_files(&fake);
    fake.add_file("fake-account/field-notes", ".gitattributes", TRACKED);
    fake.add_pointer(
        "fake-account/field-notes",
        "notes.psd",
        "never on the site",
        false,
    );
    fake.add_file("fake-account/lantern", ".gitattributes", TRACKED);
    sign_in(scratch.path(), &fake, 8 * 3600);
    let output = run(scratch.path(), fake.address(), &["repo", "list"]);
    assert!(output.status.success(), "{output:?}");
    let text = stdout_of(&output);
    assert_eq!(text.lines().next(), Some("github.com · fake-account"));
    assert_eq!(text.lines().count(), 6, "{text}");
    assert_eq!(
        row_of(&output, "fake-account/atlas"),
        words("fake-account/atlas private storage r2-main no local folder")
    );
    assert_eq!(
        row_of(&output, "fake-account/press-kit"),
        words("fake-account/press-kit public site LFS no local folder")
    );
    assert_eq!(
        row_of(&output, "fake-account/field-notes"),
        words("fake-account/field-notes private no LFS no local folder")
    );
    assert_eq!(
        row_of(&output, "fake-account/lantern"),
        words("fake-account/lantern public no LFS no local folder")
    );
    assert_eq!(fake.state().count_of("GET /repos/"), 12);
    assert_eq!(
        fake.state().count_of("POST /fake-account/press-kit.git/"),
        1
    );
    assert_eq!(
        fake.state().count_of("POST /fake-account/field-notes.git/"),
        1
    );
    assert_eq!(fake.state().count_of("POST /"), 2);
    assert!(
        scratch
            .path()
            .join("dev/cache/sites/github.com.json")
            .is_file()
    );
}

#[test]
fn every_attributes_file_of_the_tree_counts_and_an_unchanged_repository_is_read_once() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    fake.add_file(
        "fake-account/atlas",
        "assets/.gitattributes",
        "*.bin filter=lfs\n",
    );
    fake.add_pointer(
        "fake-account/atlas",
        "assets/model.bin",
        "atlas model",
        true,
    );
    fake.add_pointer("fake-account/press-kit", "a/art.psd", "press-kit art", true);
    fake.add_file(
        "fake-account/press-kit",
        "a/.gitattributes",
        "*.psd filter=lfs\n",
    );
    fake.add_file(
        "fake-account/press-kit",
        "a/b/.gitattributes",
        "*.psd -filter\n",
    );
    fake.state()
        .truncated
        .insert("fake-account/field-notes".to_owned());
    fake.state().empty.insert("fake-account/lantern".to_owned());
    for index in 0..21 {
        fake.add_file(
            "fake-account/tide-gen",
            &format!("f{index}/.gitattributes"),
            "*.bin filter=lfs\n",
        );
    }
    sign_in(scratch.path(), &fake, 8 * 3600);
    let output = run(scratch.path(), fake.address(), &["repo", "list"]);
    assert!(output.status.success(), "{output:?}");
    for (repository, state) in [
        ("atlas", "private site LFS"),
        ("press-kit", "public site LFS"),
        ("field-notes", "private LFS state unknown"),
        ("lantern", "public no LFS"),
        ("tide-gen", "private LFS state unknown"),
    ] {
        assert_eq!(
            row_of(&output, &format!("fake-account/{repository}")),
            words(&format!(
                "fake-account/{repository} {state} no local folder"
            ))
        );
    }
    {
        let state = fake.state();
        assert_eq!(state.count_of("GET /repos/fake-account/atlas/"), 3);
        assert_eq!(state.count_of("GET /repos/fake-account/press-kit/"), 4);
        assert_eq!(state.count_of("GET /repos/fake-account/field-notes/"), 1);
        assert_eq!(state.count_of("GET /repos/fake-account/lantern/"), 1);
        assert_eq!(state.count_of("GET /repos/fake-account/tide-gen/"), 1);
        assert_eq!(state.count_of("GET /repos/"), 10);
        assert_eq!(state.count_of("POST /"), 2);
    }
    let again = run(scratch.path(), fake.address(), &["repo", "list"]);
    assert_eq!(stdout_of(&again), stdout_of(&output));
    assert_eq!(fake.state().count_of("GET /repos/"), 10);
    assert_eq!(fake.state().count_of("POST /"), 2);
    fake.add_file("fake-account/atlas", ".lfsconfig", STORAGE_R2);
    let changed = run(scratch.path(), fake.address(), &["repo", "list"]);
    assert_eq!(
        row_of(&changed, "fake-account/atlas"),
        words("fake-account/atlas private storage r2-main no local folder")
    );
    let state = fake.state();
    assert_eq!(state.count_of("GET /repos/fake-account/atlas/"), 6);
    assert_eq!(state.count_of("GET /repos/"), 13);
    assert_eq!(state.count_of("GET /user/repos"), 6);
}

#[test]
fn a_refresh_of_100_repositories_costs_one_request_each_file_and_none_when_unchanged() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    {
        let mut state = fake.state();
        state.page_size = 100;
        state.repositories = (0..100)
            .map(|index| FakeRepository {
                name: format!("fake-account/r{index:03}"),
                is_public: false,
                pushed_at: "2026-12-24T00:00:00Z".to_owned(),
            })
            .collect();
    }
    for index in 0..100 {
        let name = format!("fake-account/r{index:03}");
        fake.add_file(&name, ".gitattributes", TRACKED);
        if index % 10 == 0 {
            fake.add_file(&name, ".lfsconfig", STORAGE_R2);
        }
    }
    sign_in(scratch.path(), &fake, 8 * 3600);
    let first = run(scratch.path(), fake.address(), &["repo", "list"]);
    assert!(first.status.success(), "{first:?}");
    let count = || fake.state().requests.len();
    assert_eq!(count(), 1 + 100 + 100 + 10);
    let second = run(scratch.path(), fake.address(), &["repo", "list"]);
    assert!(second.status.success(), "{second:?}");
    assert_eq!(count(), 211 + 1);
    println!("refresh of 100 repositories: first 211 requests, unchanged 1");
}

#[test]
fn a_recorded_folder_not_on_disk_is_listed_from_the_site_and_kept() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    add_site_files(&fake);
    let dev_root = sign_in(scratch.path(), &fake, 8 * 3600);
    let gone = folder_with(scratch.path(), "atlas", &[]);
    record_folders(&dev_root, &[("fake-account/atlas", &gone)]);
    fs::remove_dir_all(&gone).unwrap();
    let output = run(scratch.path(), fake.address(), &["repo", "list"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        row_of(&output, "fake-account/atlas"),
        words(&format!(
            "fake-account/atlas private storage r2-main The folder {} does not exist.",
            gone.display()
        ))
    );
    assert_eq!(fake.state().count_of("GET /repos/fake-account/atlas/"), 3);
    let config = fs::read_to_string(dev_root.join("config.json")).unwrap();
    assert!(config.contains("fake-account/atlas"), "{config}");
}

#[test]
fn a_repository_with_a_local_folder_is_read_from_the_folder() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    add_site_files(&fake);
    let dev_root = sign_in(scratch.path(), &fake, 8 * 3600);
    let none = folder_with(scratch.path(), "atlas", &[]);
    let site = folder_with(
        scratch.path(),
        "press-kit",
        &[(".gitattributes", "*.psd filter=lfs\n")],
    );
    let storage = folder_with(
        scratch.path(),
        "field-notes",
        &[(".lfsconfig", STORAGE_NAS), (".gitattributes", TRACKED)],
    );
    let sub_folder = folder_with(
        scratch.path(),
        "tide-gen",
        &[("models/.gitattributes", "*.ckpt filter=lfs\n")],
    );
    record_folders(
        &dev_root,
        &[
            ("fake-account/atlas", &none),
            ("fake-account/press-kit", &site),
            ("fake-account/field-notes", &storage),
            ("fake-account/tide-gen", &sub_folder),
        ],
    );
    let output = run(scratch.path(), fake.address(), &["repo", "list"]);
    assert!(output.status.success(), "{output:?}");
    let expected = |name: &str, state: &str, folder: &Path| {
        words(&format!("{name} {state} {}", folder.display()))
    };
    assert_eq!(
        row_of(&output, "fake-account/atlas"),
        expected("fake-account/atlas", "private no LFS", &none)
    );
    assert_eq!(
        row_of(&output, "fake-account/press-kit"),
        expected("fake-account/press-kit", "public no LFS", &site)
    );
    assert_eq!(
        row_of(&output, "fake-account/field-notes"),
        expected(
            "fake-account/field-notes",
            "private storage lab-nas",
            &storage
        )
    );
    assert_eq!(
        row_of(&output, "fake-account/tide-gen"),
        expected("fake-account/tide-gen", "private no LFS", &sub_folder)
    );
    let state = fake.state();
    assert_eq!(state.count_of("GET /repos/fake-account/atlas/"), 0);
    assert_eq!(state.count_of("GET /repos/fake-account/field-notes/"), 0);
    assert_eq!(state.count_of("GET /repos/"), 1);
}

#[test]
fn with_the_network_gone_the_last_list_is_printed_from_the_cache() {
    let scratch = tempfile::tempdir().unwrap();
    let gone = {
        let fake = FakeGithub::start();
        add_site_files(&fake);
        sign_in(scratch.path(), &fake, 8 * 3600);
        let online = run(scratch.path(), fake.address(), &["repo", "list"]);
        assert!(online.status.success(), "{online:?}");
        fake.address().to_owned()
    };
    let offline = run(scratch.path(), &gone, &["repo", "list"]);
    assert_eq!(offline.status.code(), Some(1), "{offline:?}");
    assert!(
        stderr_of(&offline).starts_with("The request to github.com failed: "),
        "{offline:?}"
    );
    let text = stdout_of(&offline);
    assert!(
        text.contains("\n  The list from 0 minutes ago.\n"),
        "{text}"
    );
    assert_eq!(
        row_of(&offline, "fake-account/atlas"),
        words("fake-account/atlas private storage r2-main no local folder")
    );
    assert_eq!(text.lines().count(), 7, "{text}");
}

#[test]
fn with_the_network_gone_and_no_cache_the_site_says_so() {
    let scratch = tempfile::tempdir().unwrap();
    let gone = {
        let fake = FakeGithub::start();
        sign_in(scratch.path(), &fake, 8 * 3600);
        fake.address().to_owned()
    };
    let output = run(scratch.path(), &gone, &["repo", "list"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        stdout_of(&output),
        "github.com · fake-account\n  No list of github.com is cached.\n"
    );
}

#[test]
fn two_processes_with_an_ending_token_send_one_refresh() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    let dev_root = sign_in(scratch.path(), &fake, 60);
    fake.state().refresh_delay = Duration::from_millis(300);
    let children: Vec<Child> = (0..2)
        .map(|_| {
            gluono_at(scratch.path(), fake.address())
                .args(["--dev", "repo", "list"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for child in children {
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(stdout_of(&output).lines().count(), 6);
    }
    let state = fake.state();
    assert_eq!(state.refresh_count, 1);
    let newest = state.access_tokens.iter().next().unwrap().clone();
    drop(state);
    assert_eq!(stored_token(&dev_root), Some(newest));
}

#[test]
fn a_refused_refresh_expires_the_sign_in_and_nothing_retries() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    let dev_root = sign_in(scratch.path(), &fake, 60);
    fake.state().is_refresh_refused = true;
    let first = run(scratch.path(), fake.address(), &["repo", "list"]);
    assert_eq!(first.status.code(), Some(1), "{first:?}");
    assert_eq!(
        stderr_of(&first),
        "The sign-in to github.com expired. Sign in again with gluono repo site add github.\n"
    );
    assert_eq!(stored_token(&dev_root), None);
    let requests = fake.state().requests.len();
    assert_eq!(requests, 1);
    let second = run(scratch.path(), fake.address(), &["repo", "list"]);
    assert_eq!(second.status.code(), Some(1), "{second:?}");
    assert_eq!(fake.state().requests.len(), requests);
    let list = run(scratch.path(), fake.address(), &["repo", "site", "list"]);
    assert_eq!(
        stdout_of(&list),
        "github.com · fake-account · sign-in expired\n"
    );
}

#[test]
fn a_token_the_site_rejects_signs_out_and_the_last_list_is_printed_with_no_request() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    add_site_files(&fake);
    let dev_root = sign_in(scratch.path(), &fake, 8 * 3600);
    let online = run(scratch.path(), fake.address(), &["repo", "list"]);
    assert!(online.status.success(), "{online:?}");
    {
        let mut state = fake.state();
        state.access_tokens.clear();
        state.is_refresh_refused = true;
    }
    let before = fake.state().requests.len();
    let rejected = run(scratch.path(), fake.address(), &["repo", "list"]);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert_eq!(stored_token(&dev_root), None);
    assert_eq!(fake.state().requests.len(), before + 2);
    let requests = fake.state().requests.len();
    for output in [
        rejected,
        run(scratch.path(), fake.address(), &["repo", "list"]),
    ] {
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(
            stderr_of(&output),
            "The sign-in to github.com expired. Sign in again with gluono repo site add github.\n"
        );
        let text = stdout_of(&output);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[..2],
            [
                "github.com · fake-account · sign-in expired",
                "  The list from 0 minutes ago."
            ],
            "{text}"
        );
        assert_eq!(lines.len(), 7, "{text}");
        assert_eq!(
            row_of(&output, "fake-account/atlas"),
            words("fake-account/atlas private storage r2-main no local folder")
        );
    }
    assert_eq!(fake.state().requests.len(), requests);
    let list = run(scratch.path(), fake.address(), &["repo", "site", "list"]);
    assert_eq!(
        stdout_of(&list),
        "github.com · fake-account · sign-in expired\n"
    );
}

#[test]
fn an_unreachable_site_stays_signed_in() {
    let scratch = tempfile::tempdir().unwrap();
    let gone = {
        let fake = FakeGithub::start();
        sign_in(scratch.path(), &fake, 8 * 3600);
        fake.address().to_owned()
    };
    let output = run(scratch.path(), &gone, &["repo", "list"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(stored_token(&scratch.path().join("dev")).is_some());
    let list = run(scratch.path(), &gone, &["repo", "site", "list"]);
    assert_eq!(stdout_of(&list), "github.com · fake-account · signed in\n");
}

#[test]
fn a_rate_limit_is_reported_and_the_cache_is_printed() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    sign_in(scratch.path(), &fake, 8 * 3600);
    let online = run(scratch.path(), fake.address(), &["repo", "list"]);
    assert!(online.status.success(), "{online:?}");
    fake.state().rate_limit = Some(RateLimit::Primary);
    let limited = run(scratch.path(), fake.address(), &["repo", "list"]);
    assert_eq!(limited.status.code(), Some(1), "{limited:?}");
    assert_eq!(
        stderr_of(&limited),
        "github.com's rate limit is reached. Try again in 2 min.\n"
    );
    assert_eq!(stdout_of(&limited).lines().count(), 7);
}

#[test]
fn no_token_is_in_any_output_log_cache_or_document() {
    let scratch = tempfile::tempdir().unwrap();
    let mut outputs = Vec::new();
    let fake = FakeGithub::start();
    add_site_files(&fake);
    fake.state()
        .device_answers
        .extend([DeviceAnswer::Pending, DeviceAnswer::Grant]);
    outputs.push(run(
        scratch.path(),
        fake.address(),
        &["repo", "site", "add", "github"],
    ));
    let dev_root = scratch.path().join("dev");
    let secrets_path = dev_root.join("secrets.json");
    let mut secrets: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&secrets_path).unwrap()).unwrap();
    secrets["sites"][0]["expires_at"] = (fakes::unix_now() + 60).into();
    fs::write(&secrets_path, secrets.to_string()).unwrap();
    outputs.push(run(scratch.path(), fake.address(), &["repo", "list"]));
    assert_eq!(fake.state().refresh_count, 1);
    fake.state().rate_limit = Some(RateLimit::Secondary);
    outputs.push(run(scratch.path(), fake.address(), &["repo", "list"]));
    outputs.push(run(
        scratch.path(),
        fake.address(),
        &["repo", "site", "list"],
    ));
    let issued = fake.state().issued.clone();
    let address = fake.address().to_owned();
    drop(fake);
    outputs.push(run(scratch.path(), &address, &["repo", "list"]));
    let before_removal = files_except_secrets(scratch.path());
    outputs.push(run(
        scratch.path(),
        &address,
        &["repo", "site", "remove", "github.com", "--yes"],
    ));
    assert_eq!(issued.len(), 5, "{issued:?}");
    for (index, output) in outputs.iter().enumerate() {
        for value in &issued {
            assert!(
                !stdout_of(output).contains(value.as_str()),
                "{value} in stdout {index}"
            );
            assert!(
                !stderr_of(output).contains(value.as_str()),
                "{value} in stderr {index}"
            );
        }
    }
    let mut files = before_removal;
    files.extend(files_except_secrets(scratch.path()));
    files.push((secrets_path.clone(), fs::read(&secrets_path).unwrap()));
    assert!(
        files
            .iter()
            .any(|(path, _)| path.ends_with("github.com.json"))
    );
    for (path, bytes) in &files {
        let text = String::from_utf8_lossy(bytes);
        for value in &issued {
            assert!(
                !text.contains(value.as_str()),
                "{value} in {}",
                path.display()
            );
        }
    }
}

/// Returns a scratch machine signed in to the fake account, with the
/// repository `fake-account/atlas` and one commit on its remote, or `None`
/// when git is not on the `PATH`.
fn clone_scratch() -> Option<LfsScratch> {
    let scratch = LfsScratch::new()?;
    write_signed_in(&scratch.path().join("dev"), "some-token", None, None);
    scratch.new_remote("fake-account/atlas");
    let work = scratch.path().join("seed");
    fs::create_dir_all(&work).unwrap();
    scratch.git(&work, &["init", "-q"]);
    fs::write(work.join("README.md"), "atlas\n").unwrap();
    scratch.commit(&work, "first");
    scratch.git(
        &work,
        &[
            "push",
            "-q",
            "https://github.com/fake-account/atlas.git",
            "main",
        ],
    );
    Some(scratch)
}

/// Returns the repositories and the last parent `config.json` records.
fn recorded(scratch: &LfsScratch) -> (Vec<serde_json::Value>, serde_json::Value) {
    let text = fs::read_to_string(scratch.path().join("dev").join("config.json")).unwrap();
    let config: serde_json::Value = serde_json::from_str(&text).unwrap();
    (
        config["repositories"]
            .as_array()
            .cloned()
            .unwrap_or_default(),
        config["clone_parent"].clone(),
    )
}

#[test]
fn clone_clones_records_the_folder_and_refuses_an_existing_folder() {
    let Some(scratch) = clone_scratch() else {
        return;
    };
    let parent = scratch.path().join("clones");
    fs::create_dir_all(&parent).unwrap();
    let parent_text = parent.to_str().unwrap();
    let output = scratch.gluono(
        scratch.path(),
        &[
            "repo",
            "clone",
            "fake-account/atlas",
            "--into",
            parent_text,
            "--yes",
        ],
        "",
    );
    assert!(output.status.success(), "{output:?}");
    let folder = parent.join("atlas");
    assert_eq!(
        stdout_of(&output),
        format!("Cloned fake-account/atlas into {}.\n", folder.display())
    );
    assert_eq!(stderr_of(&output), "");
    assert_eq!(
        fs::read_to_string(folder.join("README.md")).unwrap(),
        "atlas\n"
    );
    let (repositories, clone_parent) = recorded(&scratch);
    assert_eq!(repositories.len(), 1, "{repositories:?}");
    assert_eq!(repositories[0]["name"], "fake-account/atlas");
    assert_eq!(repositories[0]["folder"], folder.to_str().unwrap());
    assert_eq!(clone_parent, parent_text);

    let again = scratch.gluono(
        scratch.path(),
        &[
            "repo",
            "clone",
            "fake-account/atlas",
            "--into",
            parent_text,
            "--yes",
        ],
        "",
    );
    assert_eq!(again.status.code(), Some(1), "{again:?}");
    assert_eq!(
        stderr_of(&again),
        format!(
            "The folder {} exists already. Choose another parent folder.\n",
            folder.display()
        )
    );
}

#[test]
fn clone_goes_into_the_folder_you_are_in_and_asks_first() {
    let Some(scratch) = clone_scratch() else {
        return;
    };
    let parent = scratch.path().join("here");
    fs::create_dir_all(&parent).unwrap();
    let declined = scratch.gluono(&parent, &["repo", "clone", "fake-account/atlas"], "n\n");
    assert_eq!(declined.status.code(), Some(1), "{declined:?}");
    let question = |folder: &Path| {
        format!(
            "Clone https://github.com/fake-account/atlas.git into {}? [y/N] Nothing was changed.\n",
            folder.join("atlas").display()
        )
    };
    // The system names the folder you are in through its links.
    let canonical = fs::canonicalize(&parent).unwrap();
    let stdout = stdout_of(&declined);
    assert!(
        stdout == question(&parent) || stdout == question(&canonical),
        "{stdout}"
    );
    assert!(!parent.join("atlas").exists());
    let accepted = scratch.gluono(&parent, &["repo", "clone", "fake-account/atlas"], "y\n");
    assert!(accepted.status.success(), "{accepted:?}");
    assert!(parent.join("atlas").join("README.md").is_file());
}

#[test]
fn clone_refuses_a_missing_parent_a_name_that_is_no_repository_and_no_site() {
    let Some(scratch) = clone_scratch() else {
        return;
    };
    let missing = scratch.path().join("missing");
    let output = scratch.gluono(
        scratch.path(),
        &[
            "repo",
            "clone",
            "fake-account/atlas",
            "--into",
            missing.to_str().unwrap(),
            "--yes",
        ],
        "",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        stderr_of(&output),
        format!("The folder {} does not exist.\n", missing.display())
    );
    let output = scratch.gluono(scratch.path(), &["repo", "clone", "atlas", "--yes"], "");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        stderr_of(&output),
        "atlas is no prefix. An account and a repository use ASCII letters, digits, -, _ and . \
         alone.\n"
    );
    let output = scratch.gluono(
        scratch.path(),
        &["repo", "clone", "fake-account/no-such", "--yes"],
        "",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr_of(&output).starts_with("git clone failed with status 128:"),
        "{output:?}"
    );
    assert!(!scratch.path().join("no-such").exists());
    let config = scratch.path().join("dev").join("config.json");
    let mut document: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&config).unwrap()).unwrap();
    document["sites"] = serde_json::json!([]);
    fs::write(&config, document.to_string()).unwrap();
    let output = scratch.gluono(
        scratch.path(),
        &["repo", "clone", "fake-account/atlas", "--yes"],
        "",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        stderr_of(&output),
        "No site. Sign in to one with gluono repo site add github.\n"
    );
}

#[test]
fn clone_of_a_site_whose_sign_in_expired_is_refused_before_anything_changes() {
    let Some(scratch) = clone_scratch() else {
        return;
    };
    let secrets = scratch.path().join("dev").join("secrets.json");
    let mut document: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&secrets).unwrap()).unwrap();
    document["sites"] = serde_json::json!([]);
    fs::write(&secrets, document.to_string()).unwrap();
    let parent = scratch.path().join("clones");
    fs::create_dir_all(&parent).unwrap();
    let config = fs::read(scratch.path().join("dev").join("config.json")).unwrap();
    let output = scratch.gluono(
        scratch.path(),
        &[
            "repo",
            "clone",
            "fake-account/atlas",
            "--into",
            parent.to_str().unwrap(),
            "--yes",
        ],
        "",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        stderr_of(&output),
        "The sign-in to github.com expired. Sign in again with gluono repo site add github.\n"
    );
    assert_eq!(stdout_of(&output), "");
    assert!(!parent.join("atlas").exists());
    assert_eq!(
        fs::read(scratch.path().join("dev").join("config.json")).unwrap(),
        config
    );
}

#[test]
fn folder_records_a_clone_of_the_repository() {
    let Some(scratch) = clone_scratch() else {
        return;
    };
    let folder = scratch.path().join("mine");
    scratch.git(
        scratch.path(),
        &[
            "clone",
            "-q",
            "https://github.com/fake-account/atlas.git",
            folder.to_str().unwrap(),
        ],
    );
    let declined = scratch.gluono(
        scratch.path(),
        &[
            "repo",
            "folder",
            "fake-account/atlas",
            folder.to_str().unwrap(),
        ],
        "n\n",
    );
    assert_eq!(declined.status.code(), Some(1), "{declined:?}");
    assert_eq!(
        stdout_of(&declined),
        format!(
            "Record {} as the local folder of fake-account/atlas? [y/N] Nothing was changed.\n",
            folder.display()
        )
    );
    assert!(recorded(&scratch).0.is_empty());
    let output = scratch.gluono(
        scratch.path(),
        &[
            "repo",
            "folder",
            "fake-account/atlas",
            folder.to_str().unwrap(),
            "--yes",
        ],
        "",
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        stdout_of(&output),
        format!(
            "{} is the local folder of fake-account/atlas.\n",
            folder.display()
        )
    );
    let (repositories, _) = recorded(&scratch);
    assert_eq!(repositories[0]["folder"], folder.to_str().unwrap());
}

#[test]
fn folder_refuses_a_missing_folder_one_below_the_top_and_another_repository() {
    let Some(scratch) = clone_scratch() else {
        return;
    };
    let folder = scratch.path().join("mine");
    scratch.git(
        scratch.path(),
        &[
            "clone",
            "-q",
            "https://github.com/fake-account/atlas.git",
            folder.to_str().unwrap(),
        ],
    );
    let below = folder.join("docs");
    fs::create_dir_all(&below).unwrap();
    let missing = scratch.path().join("missing");
    for (repository, path, text) in [
        (
            "fake-account/atlas",
            &missing,
            format!("The folder {} does not exist.", missing.display()),
        ),
        (
            "fake-account/atlas",
            &below,
            format!(
                "{} is not the top folder of a git repository.",
                below.display()
            ),
        ),
        (
            "fake-account/lantern",
            &folder,
            format!("No remote of {} is fake-account/lantern.", folder.display()),
        ),
    ] {
        let output = scratch.gluono(
            scratch.path(),
            &[
                "repo",
                "folder",
                repository,
                path.to_str().unwrap(),
                "--yes",
            ],
            "",
        );
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(stderr_of(&output), format!("{text}\n"));
    }
    assert!(recorded(&scratch).0.is_empty());
}
