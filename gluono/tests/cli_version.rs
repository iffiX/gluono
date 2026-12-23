//! Drives `gluono version` and `gluono --version` through the built program.

// A test fails by panicking.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]

use std::process::Command;

#[test]
fn version_prints_the_command_and_its_version() {
    let output = Command::new(env!("CARGO_BIN_EXE_gluono"))
        .arg("version")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("gluono {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn an_unknown_subcommand_exits_with_a_usage_error() {
    let output = Command::new(env!("CARGO_BIN_EXE_gluono"))
        .arg("no-such-subcommand")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
}

#[test]
fn the_version_option_prints_what_version_prints() {
    let output = Command::new(env!("CARGO_BIN_EXE_gluono"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("gluono {}\n", env!("CARGO_PKG_VERSION"))
    );
}
