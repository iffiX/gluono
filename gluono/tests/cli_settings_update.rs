//! Drives `gluono settings update` through the built program, against a
//! scratch root and the fake GitHub: a newer release, the latest one, none,
//! and a GitHub that cannot be reached.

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

use std::path::Path;
use std::process::Output;

use fakes::{FakeGithub, gluono_at};

fn update(scratch: &Path, fake_address: &str) -> Output {
    gluono_at(scratch, fake_address)
        .args(["--dev", "settings", "update"])
        .output()
        .unwrap()
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

#[test]
fn a_newer_release_is_printed_with_its_page() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    fake.state().latest_release = Some("99.0.0".to_owned());
    let output = update(scratch.path(), fake.address());
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        stdout_of(&output),
        format!(
            "This machine: {}\nNew version: 99.0.0 · {}/iffiX/gluono/releases/tag/v99.0.0\n",
            env!("CARGO_PKG_VERSION"),
            fake.address()
        )
    );
    assert_eq!(
        fake.state()
            .count_of("GET /repos/iffiX/gluono/releases/latest"),
        1
    );
}

#[test]
fn the_latest_release_and_no_release_are_each_one_line() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    fake.state().latest_release = Some(env!("CARGO_PKG_VERSION").to_owned());
    let latest = update(scratch.path(), fake.address());
    assert!(latest.status.success(), "{latest:?}");
    assert!(
        stdout_of(&latest).ends_with("\nThis machine has the latest version.\n"),
        "{latest:?}"
    );
    fake.state().latest_release = None;
    let none = update(scratch.path(), fake.address());
    assert!(none.status.success(), "{none:?}");
    assert!(
        stdout_of(&none).ends_with("\nGitHub has no release of Gluono.\n"),
        "{none:?}"
    );
}

#[test]
fn a_github_that_cannot_be_reached_exits_1() {
    let scratch = tempfile::tempdir().unwrap();
    let address = FakeGithub::start().address().to_owned();
    let output = update(scratch.path(), &address);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8(output.stderr.clone())
            .unwrap()
            .starts_with("The request to github.com failed: "),
        "{output:?}"
    );
}

#[test]
fn the_words_are_english_when_the_system_speaks_chinese() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    let output = gluono_at(scratch.path(), fake.address())
        .env("LC_ALL", "zh_CN.UTF-8")
        .args(["--dev", "settings", "update"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        stdout_of(&output),
        format!(
            "This machine: {}\nGitHub has no release of Gluono.\n",
            env!("CARGO_PKG_VERSION")
        )
    );
}
