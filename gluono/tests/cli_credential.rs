//! Drives `gluono credential` through the built program, as git runs it.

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

use fakes::{
    FakeGithub, git, gluono, gluono_at, has_git, machine_key, run_with_input, stored_token,
    write_signed_in,
};

/// Runs `gluono --dev credential <operation>` with git's request.
fn credential(scratch: &Path, operation: &str, request: &str) -> (Option<i32>, String) {
    let output = run_with_input(
        gluono(scratch).args(["--dev", "credential", operation]),
        request,
    );
    assert!(output.stderr.is_empty(), "{output:?}");
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap(),
    )
}

/// Writes a new machine's two files into the `--dev` root.
fn set_up(scratch: &Path) {
    let output = gluono(scratch).args(["--dev", "status"]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn get_prints_the_machine_key_for_the_service() {
    let scratch = tempfile::tempdir().unwrap();
    set_up(scratch.path());
    let key = machine_key(&scratch.path().join("dev"));
    let (code, stdout) = credential(
        scratch.path(),
        "get",
        "protocol=http\nhost=127.0.0.1:47322\npath=s/lab/lab/e2\n\n",
    );
    assert_eq!(code, Some(0));
    assert_eq!(stdout, format!("username=gluono\npassword={key}\n"));
}

#[test]
fn get_prints_nothing_for_any_other_address() {
    let scratch = tempfile::tempdir().unwrap();
    set_up(scratch.path());
    for request in [
        "protocol=http\nhost=127.0.0.1:47321\n\n",
        "protocol=https\nhost=github.com\n\n",
        "host=127.0.0.1:47322\n\n",
    ] {
        assert_eq!(
            credential(scratch.path(), "get", request),
            (Some(0), String::new()),
            "{request}"
        );
    }
}

#[test]
fn store_and_erase_print_nothing() {
    let scratch = tempfile::tempdir().unwrap();
    set_up(scratch.path());
    let secrets = scratch.path().join("dev").join("secrets.json");
    let before = fs::read(&secrets).unwrap();
    for operation in ["store", "erase", "unknown"] {
        let (code, stdout) = credential(
            scratch.path(),
            operation,
            "protocol=http\nhost=127.0.0.1:47322\nusername=gluono\npassword=other\n\n",
        );
        assert_eq!((code, stdout.as_str()), (Some(0), ""), "{operation}");
    }
    assert_eq!(fs::read(&secrets).unwrap(), before);
}

#[test]
fn get_without_a_secrets_file_prints_nothing_and_writes_nothing() {
    let scratch = tempfile::tempdir().unwrap();
    let (code, stdout) = credential(
        scratch.path(),
        "get",
        "protocol=http\nhost=127.0.0.1:47322\n\n",
    );
    assert_eq!((code, stdout.as_str()), (Some(0), ""));
    assert!(!scratch.path().join("dev").exists());
}

/// Runs `gluono --dev credential get` for github.com against the fake, and
/// returns the exit code, the standard output and the standard error.
fn get_site(scratch: &Path, fake: &FakeGithub) -> (Option<i32>, String, String) {
    let output = run_with_input(
        gluono_at(scratch, fake.address()).args(["--dev", "credential", "get"]),
        "protocol=https\nhost=github.com\n\n",
    );
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn get_prints_a_site_s_token_with_no_request() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    let (access, refresh) = fake.state().grant();
    write_signed_in(
        &scratch.path().join("dev"),
        &access,
        refresh.as_deref(),
        Some(8 * 3600),
    );
    let (code, stdout, stderr) = get_site(scratch.path(), &fake);
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(
        stdout,
        format!("username=fake-account\npassword={access}\n")
    );
    assert!(stderr.is_empty(), "{stderr}");
    assert!(fake.state().requests.is_empty());
}

#[test]
fn get_refreshes_a_site_s_token_that_ends_soon() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    let dev_root = scratch.path().join("dev");
    let (access, refresh) = fake.state().grant();
    write_signed_in(&dev_root, &access, refresh.as_deref(), Some(60));
    let (code, stdout, stderr) = get_site(scratch.path(), &fake);
    assert_eq!(code, Some(0), "{stderr}");
    let refreshed = stored_token(&dev_root).unwrap();
    assert_ne!(refreshed, access);
    assert_eq!(
        stdout,
        format!("username=fake-account\npassword={refreshed}\n")
    );
    assert_eq!(fake.state().refresh_count, 1);
}

#[test]
fn get_after_a_refused_refresh_prints_nothing_and_git_reports_no_credential() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    let dev_root = scratch.path().join("dev");
    let (access, refresh) = fake.state().grant();
    write_signed_in(&dev_root, &access, refresh.as_deref(), Some(60));
    fake.state().is_refresh_refused = true;
    let (code, stdout, stderr) = get_site(scratch.path(), &fake);
    assert_eq!((code, stdout.as_str()), (Some(0), ""));
    assert_eq!(
        stderr,
        "The sign-in to github.com expired. Sign in again with gluono site add github.\n"
    );
    assert_eq!(stored_token(&dev_root), None);
    let again = get_site(scratch.path(), &fake);
    assert_eq!((again.0, again.1.as_str()), (Some(0), ""));
    assert_eq!(fake.state().refresh_count, 1);
    if !has_git() {
        return;
    }
    let global_config = scratch.path().join("gitconfig");
    let program = env!("CARGO_BIN_EXE_gluono").replace('\\', "/");
    fs::write(
        &global_config,
        format!("[credential \"https://github.com\"]\n\thelper =\n\thelper = \"!'{program}' --dev credential\"\n"),
    )
    .unwrap();
    let output = run_with_input(
        git(scratch.path(), &global_config)
            .env("GLUONO_DEV_GITHUB_API_ADDRESS", fake.address())
            .env("GLUONO_DEV_GITHUB_WEB_ADDRESS", fake.address())
            .args(["credential", "fill"]),
        "protocol=https\nhost=github.com\n\n",
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    eprintln!("git credential fill: {stderr}");
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(
        stderr.contains("could not read Username for 'https://github.com'"),
        "{stderr}"
    );
}
