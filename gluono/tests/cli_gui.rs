//! Drives `gluono gui` through a copy of the built program, beside a fake
//! window program or none.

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

use std::env::consts::EXE_SUFFIX;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use fakes::{output_of_copied_program, scratch_command, stdout_lines, write_program};

/// Copies the built program into `<scratch>/bin`, and returns the copy.
fn copied_gluono(scratch: &Path) -> PathBuf {
    let bin = scratch.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let program = bin.join(format!("gluono{EXE_SUFFIX}"));
    fs::copy(env!("CARGO_BIN_EXE_gluono"), &program).unwrap();
    program
}

#[test]
fn a_missing_window_program_is_refused() {
    let scratch = tempfile::tempdir().unwrap();
    let program = copied_gluono(scratch.path());
    let output =
        output_of_copied_program(scratch_command(&program, scratch.path()).args(["--dev", "gui"]));
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let window = program.with_file_name(format!("gluono_gui{EXE_SUFFIX}"));
    assert_eq!(
        String::from_utf8(output.stderr.clone()).unwrap().trim_end(),
        format!(
            "The window program is not at {}. Install Gluono again.",
            window.display()
        )
    );
    assert!(stdout_lines(&output).is_empty());
}

#[test]
fn the_window_program_is_started_with_the_dev_root_and_the_port() {
    let scratch = tempfile::tempdir().unwrap();
    // The fake window program is a shell program.
    if std::env::consts::OS == "windows" {
        return;
    }
    let program = copied_gluono(scratch.path());
    let report = scratch.path().join("report");
    let made = Command::new("mkfifo").arg(&report).status().unwrap();
    assert!(made.success());
    let window = program.with_file_name("gluono_gui");
    write_program(
        &window,
        &format!(
            "#!/bin/sh\n[ \"$1\" = probe ] && exit 0\n\
             echo \"$* $GLUONO_DEV_ROOT $GLUONO_DEV_SERVICE_PORT\" > '{}'\n",
            report.display()
        ),
    );
    let (sender, received) = mpsc::channel();
    let reader = {
        let report = report.clone();
        thread::spawn(move || {
            let mut text = String::new();
            fs::File::open(&report)
                .unwrap()
                .read_to_string(&mut text)
                .unwrap();
            sender.send(text).unwrap();
        })
    };
    let output =
        output_of_copied_program(scratch_command(&program, scratch.path()).args(["--dev", "gui"]));
    assert!(output.status.success(), "{output:?}");
    let text = received.recv_timeout(Duration::from_secs(30)).unwrap();
    reader.join().unwrap();
    assert_eq!(
        text.trim_end(),
        format!("--dev {} 23246", scratch.path().join("dev").display())
    );
}

#[cfg(unix)]
#[test]
fn the_window_program_beside_the_target_of_a_link_is_found() {
    let scratch = tempfile::tempdir().unwrap();
    let program = copied_gluono(scratch.path());
    let links = scratch.path().join("links");
    fs::create_dir_all(&links).unwrap();
    let link = links.join("gluono");
    std::os::unix::fs::symlink(&program, &link).unwrap();
    let output =
        output_of_copied_program(scratch_command(&link, scratch.path()).args(["--dev", "gui"]));
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let window = fs::canonicalize(program.parent().unwrap())
        .unwrap()
        .join("gluono_gui");
    assert_eq!(
        String::from_utf8(output.stderr.clone()).unwrap().trim_end(),
        format!(
            "The window program is not at {}. Install Gluono again.",
            window.display()
        )
    );
}
