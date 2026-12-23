//! Drives `gluono repo list` through the built program, against a scratch
//! root and the fake GitHub: the LFS state from the site and from a local
//! folder, the cache, the refresh across processes, an expired sign-in, the
//! rate limit, and no token in anything the program wrote.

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
    DeviceAnswer, FakeGithub, RateLimit, files_except_secrets, gluono_at, stored_token,
    write_signed_in,
};

const STORAGE_R2: &str = "[lfs]\n\turl = http://127.0.0.1:47322/s/r2-main/fake-account/atlas\n";
const STORAGE_NAS: &str =
    "[lfs]\n\turl = http://127.0.0.1:47322/s/lab-nas/fake-account/field-notes\n";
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

/// Makes a folder with the files of a working tree.
fn folder_with(scratch: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let folder = scratch.join("work").join(name);
    fs::create_dir_all(&folder).unwrap();
    for (file, text) in files {
        fs::write(folder.join(file), text).unwrap();
    }
    folder
}

fn add_site_files(fake: &FakeGithub) {
    fake.add_file("fake-account/atlas", ".lfsconfig", STORAGE_R2);
    fake.add_file("fake-account/atlas", ".gitattributes", TRACKED);
    fake.add_file("fake-account/press-kit", ".gitattributes", TRACKED);
}

#[test]
fn each_repository_is_listed_with_its_lfs_state_from_the_site() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    add_site_files(&fake);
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
    assert_eq!(fake.state().count_of("GET /repos/"), 10);
    assert!(
        scratch
            .path()
            .join("dev/cache/sites/github.com.json")
            .is_file()
    );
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
    record_folders(
        &dev_root,
        &[
            ("fake-account/atlas", &none),
            ("fake-account/press-kit", &site),
            ("fake-account/field-notes", &storage),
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
        expected("fake-account/press-kit", "public site LFS", &site)
    );
    assert_eq!(
        row_of(&output, "fake-account/field-notes"),
        expected(
            "fake-account/field-notes",
            "private storage lab-nas",
            &storage
        )
    );
    let state = fake.state();
    assert_eq!(state.count_of("GET /repos/fake-account/atlas/"), 0);
    assert_eq!(state.count_of("GET /repos/fake-account/field-notes/"), 0);
    assert_eq!(state.count_of("GET /repos/"), 4);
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
        "The sign-in to github.com expired. Sign in again with gluono site add github.\n"
    );
    assert_eq!(stored_token(&dev_root), None);
    let requests = fake.state().requests.len();
    assert_eq!(requests, 1);
    let second = run(scratch.path(), fake.address(), &["repo", "list"]);
    assert_eq!(second.status.code(), Some(1), "{second:?}");
    assert_eq!(fake.state().requests.len(), requests);
    let list = run(scratch.path(), fake.address(), &["site", "list"]);
    assert_eq!(
        stdout_of(&list),
        "github.com · fake-account · sign-in expired\n"
    );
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
        &["site", "add", "github"],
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
    outputs.push(run(scratch.path(), fake.address(), &["site", "list"]));
    let issued = fake.state().issued.clone();
    let address = fake.address().to_owned();
    drop(fake);
    outputs.push(run(scratch.path(), &address, &["repo", "list"]));
    let before_removal = files_except_secrets(scratch.path());
    outputs.push(run(
        scratch.path(),
        &address,
        &["site", "remove", "github.com", "--yes"],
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
