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
    FakeGithub, git, gluono, gluono_at, gluono_not_set_up, has_git, machine_key, run_with_input,
    stored_token, write_signed_in,
};

/// Runs `gluono --dev credential <operation>` with git's request.
fn credential(scratch: &Path, operation: &str, request: &str) -> (Option<i32>, String) {
    let output = run_with_input(
        gluono_not_set_up(scratch).args(["--dev", "credential", operation]),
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
    let output = gluono(scratch)
        .args(["--dev", "settings", "show"])
        .output()
        .unwrap();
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
        "protocol=http\nhost=127.0.0.1:23246\npath=s/lab/lab/e2\n\n",
    );
    assert_eq!(code, Some(0));
    assert_eq!(stdout, format!("username=gluono\npassword={key}\n"));
}

#[test]
fn get_prints_nothing_for_any_other_address() {
    let scratch = tempfile::tempdir().unwrap();
    set_up(scratch.path());
    for request in [
        "protocol=http\nhost=127.0.0.1:23245\n\n",
        "protocol=https\nhost=github.com\n\n",
        "host=127.0.0.1:23246\n\n",
    ] {
        assert_eq!(
            credential(scratch.path(), "get", request),
            (Some(0), String::new()),
            "{request}"
        );
    }
}

#[test]
fn a_recorded_port_gets_the_machine_key_and_the_named_port_nothing() {
    let scratch = tempfile::tempdir().unwrap();
    set_up(scratch.path());
    let key = machine_key(&scratch.path().join("dev"));
    let config = scratch.path().join("dev").join("config.json");
    let mut document: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&config).unwrap()).unwrap();
    document["service_port"] = 23247.into();
    fs::write(&config, document.to_string()).unwrap();
    let (code, stdout) = credential(
        scratch.path(),
        "get",
        "protocol=http\nhost=127.0.0.1:23247\n\n",
    );
    assert_eq!(code, Some(0));
    assert_eq!(stdout, format!("username=gluono\npassword={key}\n"));
    assert_eq!(
        credential(
            scratch.path(),
            "get",
            "protocol=http\nhost=127.0.0.1:23246\n\n"
        ),
        (Some(0), String::new())
    );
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
            "protocol=http\nhost=127.0.0.1:23246\nusername=gluono\npassword=other\n\n",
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
        "protocol=http\nhost=127.0.0.1:23246\n\n",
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
        "The sign-in to github.com expired. Sign in again with gluono repo site add github.\n"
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

/// Runs `gluono --dev credential erase` for a token of github.com against
/// the fake, and returns the exit code, the standard output and the
/// standard error.
fn erase_site(scratch: &Path, fake: &FakeGithub, token: &str) -> (Option<i32>, String, String) {
    let output = run_with_input(
        gluono_at(scratch, fake.address()).args(["--dev", "credential", "erase"]),
        &format!("protocol=https\nhost=github.com\nusername=fake-account\npassword={token}\n\n"),
    );
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn erase_of_a_token_the_site_takes_or_of_another_token_keeps_it() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    let dev_root = scratch.path().join("dev");
    fake.state().is_expiring = false;
    let (access, _) = fake.state().grant();
    write_signed_in(&dev_root, &access, None, None);
    let (code, stdout, stderr) = erase_site(scratch.path(), &fake, &access);
    assert_eq!((code, stdout.as_str(), stderr.as_str()), (Some(0), "", ""));
    assert_eq!(stored_token(&dev_root), Some(access));
    assert_eq!(fake.state().count_of("GET /user"), 1);
    let (code, stdout, stderr) = erase_site(scratch.path(), &fake, "another-token");
    assert_eq!((code, stdout.as_str(), stderr.as_str()), (Some(0), "", ""));
    assert_eq!(fake.state().requests.len(), 1);
}

#[test]
fn a_token_git_and_the_site_reject_is_dropped_and_the_site_signed_out() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    let dev_root = scratch.path().join("dev");
    fake.state().is_expiring = false;
    let (access, _) = fake.state().grant();
    write_signed_in(&dev_root, &access, None, None);
    fake.state().access_tokens.clear();
    let global_config = scratch.path().join("gitconfig");
    let program = env!("CARGO_BIN_EXE_gluono").replace('\\', "/");
    fs::write(
        &global_config,
        format!("[credential \"https://github.com\"]\n\thelper =\n\thelper = \"!'{program}' --dev credential\"\n"),
    )
    .unwrap();
    let request =
        format!("protocol=https\nhost=github.com\nusername=fake-account\npassword={access}\n\n");
    if has_git() {
        let output = run_with_input(
            git(scratch.path(), &global_config)
                .env("GLUONO_DEV_GITHUB_API_ADDRESS", fake.address())
                .env("GLUONO_DEV_GITHUB_WEB_ADDRESS", fake.address())
                .args(["credential", "reject"]),
            &request,
        );
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            "The sign-in to github.com expired. Sign in again with gluono repo site add github.\n"
        );
    } else {
        let (code, _, stderr) = erase_site(scratch.path(), &fake, &access);
        assert_eq!(code, Some(0));
        assert_eq!(
            stderr,
            "The sign-in to github.com expired. Sign in again with gluono repo site add github.\n"
        );
    }
    assert_eq!(stored_token(&dev_root), None);
    assert_eq!(fake.state().count_of("GET /user"), 1);
    let listed = gluono_at(scratch.path(), fake.address())
        .args(["--dev", "repo", "site", "list"])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8(listed.stdout).unwrap(),
        "github.com · fake-account · sign-in expired\n"
    );
    let (code, stdout, stderr) = erase_site(scratch.path(), &fake, &access);
    assert_eq!((code, stdout.as_str(), stderr.as_str()), (Some(0), "", ""));
    assert_eq!(fake.state().requests.len(), 1);
}
