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

use fakes::{gluono, machine_key, run_with_input};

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
