//! Drives `gluono install` and `gluono uninstall` through the built
//! program, then asks git what it reads.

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
use std::io;
use std::path::Path;
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use fakes::{git, gluono, has_git, machine_key, run_with_input, scratch_command, stdout_lines};

/// A person's global file with comments, odd spacing, CRLF line ends, an
/// include of the person's own and no final newline.
const HARD_FILE: &[u8] = b"# The person's own settings\r\n\
    [user]\r\n\
    \tname = Sample   ; a comment\r\n\
    [core]  \n\
        editor=vi\n\
    [include]\n\
    \tpath = ~/.gitconfig.local\n\
    [alias]\n\
    \tst = status";

/// Returns the helpers git reads for an address, each after its origin.
fn helper_origins(scratch: &Path, global_config: &Path, url: &str) -> Vec<String> {
    let output = git(scratch, global_config)
        .args([
            "config",
            "--show-origin",
            "--get-all",
            &format!("credential.{url}.helper"),
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    stdout_lines(&output)
}

/// Asks git for the credential of an address through its helpers.
fn credential_fill(scratch: &Path, global_config: &Path, protocol: &str, host: &str) -> String {
    let output = run_with_input(
        git(scratch, global_config).args(["credential", "fill"]),
        &format!("protocol={protocol}\nhost={host}\n\n"),
    );
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_dev_install_is_read_by_git_and_an_uninstall_restores_the_bytes() {
    let scratch = tempfile::tempdir().unwrap();
    if !has_git() {
        return;
    }
    let dev_root = scratch.path().join("dev");
    let global_config = dev_root.join("gitconfig");
    fs::create_dir_all(&dev_root).unwrap();
    fs::write(&global_config, HARD_FILE).unwrap();
    let install = gluono(scratch.path())
        .args(["--dev", "install"])
        .output()
        .unwrap();
    assert!(install.status.success(), "{install:?}");
    let gluono_config = dev_root.join("gluono.gitconfig");
    assert!(gluono_config.is_file());
    let installed = fs::read(&global_config).unwrap();
    assert!(installed.starts_with(HARD_FILE));
    let origins = helper_origins(scratch.path(), &global_config, "http://127.0.0.1:47322");
    assert_eq!(origins.len(), 2, "{origins:?}");
    for origin in &origins {
        assert!(origin.contains("gluono.gitconfig"), "{origin}");
    }
    assert!(origins[1].contains("--dev credential"), "{}", origins[1]);
    let answer = credential_fill(scratch.path(), &global_config, "http", "127.0.0.1:47322");
    assert!(
        answer.contains(&format!(
            "username=gluono\npassword={}\n",
            machine_key(&dev_root)
        )),
        "{answer}"
    );
    let uninstall = gluono(scratch.path())
        .args(["--dev", "uninstall", "--yes"])
        .output()
        .unwrap();
    assert!(uninstall.status.success(), "{uninstall:?}");
    assert_eq!(fs::read(&global_config).unwrap(), HARD_FILE);
    assert!(!gluono_config.exists());
    assert!(dev_root.join("secrets.json").is_file());
}

#[test]
fn a_dry_run_prints_the_change_and_writes_nothing() {
    let scratch = tempfile::tempdir().unwrap();
    let output = gluono(scratch.path())
        .args(["--dev", "install", "--dry-run"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let lines = stdout_lines(&output);
    let dev_root = scratch.path().join("dev");
    assert!(
        lines.contains(&format!(
            "Writes {}:",
            dev_root.join("gluono.gitconfig").display()
        )),
        "{lines:?}"
    );
    assert!(
        lines.contains(&"    [filter \"lfs\"]".to_owned()),
        "{lines:?}"
    );
    assert!(
        lines.contains(&format!(
            "Adds to the end of {}:",
            dev_root.join("gitconfig").display()
        )),
        "{lines:?}"
    );
    assert!(lines.contains(&"    [include]".to_owned()), "{lines:?}");
    assert!(!dev_root.exists());
}

#[test]
fn a_second_install_leaves_the_person_s_file_as_it_is() {
    let scratch = tempfile::tempdir().unwrap();
    if !has_git() {
        return;
    }
    let global_config = scratch.path().join("dev").join("gitconfig");
    let first = gluono(scratch.path())
        .args(["--dev", "install"])
        .output()
        .unwrap();
    assert!(first.status.success(), "{first:?}");
    let installed = fs::read(&global_config).unwrap();
    let second = gluono(scratch.path())
        .args(["--dev", "install"])
        .output()
        .unwrap();
    assert!(second.status.success(), "{second:?}");
    assert!(
        stdout_lines(&second)
            .iter()
            .any(|line| line.starts_with("Leaves ")),
        "{second:?}"
    );
    assert_eq!(fs::read(&global_config).unwrap(), installed);
    let uninstall = gluono(scratch.path())
        .args(["--dev", "uninstall", "--yes"])
        .output()
        .unwrap();
    assert!(uninstall.status.success(), "{uninstall:?}");
    assert!(!global_config.exists());
}

#[test]
fn a_program_path_with_a_space_and_other_characters_is_run_by_git() {
    let scratch = tempfile::tempdir().unwrap();
    if !has_git() {
        return;
    }
    let directory = scratch.path().join("my tools (x) 样例 it's");
    fs::create_dir_all(&directory).unwrap();
    let program = directory.join(format!("gluono{EXE_SUFFIX}"));
    fs::copy(env!("CARGO_BIN_EXE_gluono"), &program).unwrap();
    let install = output_of_copied_program(
        scratch_command(&program, scratch.path()).args(["--dev", "install"]),
    );
    assert!(install.status.success(), "{install:?}");
    let dev_root = scratch.path().join("dev");
    let answer = credential_fill(
        scratch.path(),
        &dev_root.join("gitconfig"),
        "http",
        "127.0.0.1:47322",
    );
    assert!(
        answer.contains(&format!("password={}\n", machine_key(&dev_root))),
        "{answer}"
    );
}

#[test]
fn an_uninstall_answered_no_changes_nothing() {
    let scratch = tempfile::tempdir().unwrap();
    if !has_git() {
        return;
    }
    let global_config = scratch.path().join("dev").join("gitconfig");
    let install = gluono(scratch.path())
        .args(["--dev", "install"])
        .output()
        .unwrap();
    assert!(install.status.success(), "{install:?}");
    let installed = fs::read(&global_config).unwrap();
    let output = run_with_input(gluono(scratch.path()).args(["--dev", "uninstall"]), "n\n");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let lines = stdout_lines(&output);
    assert!(
        lines
            .last()
            .unwrap()
            .ends_with("? [y/N] Nothing was changed."),
        "{lines:?}"
    );
    assert_eq!(fs::read(&global_config).unwrap(), installed);
    assert!(
        scratch
            .path()
            .join("dev")
            .join("gluono.gitconfig")
            .is_file()
    );
}

#[test]
fn an_uninstall_with_nothing_installed_changes_nothing() {
    let scratch = tempfile::tempdir().unwrap();
    let output = gluono(scratch.path())
        .args(["--dev", "uninstall"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        stdout_lines(&output),
        ["git's configuration has no line of Gluono's."]
    );
    assert!(!scratch.path().join("dev").exists());
}

#[test]
fn without_dev_the_file_git_names_gets_the_include() {
    let scratch = tempfile::tempdir().unwrap();
    if !has_git() {
        return;
    }
    let global_config = scratch.path().join("gitconfig");
    fs::write(&global_config, HARD_FILE).unwrap();
    let install = gluono(scratch.path()).arg("install").output().unwrap();
    if !install.status.success() {
        let lines = stdout_lines(&install);
        assert!(
            lines.iter().any(|line| line.starts_with("Missing: ")),
            "{install:?}"
        );
        assert_eq!(fs::read(&global_config).unwrap(), HARD_FILE);
        return;
    }
    let installed = String::from_utf8(fs::read(&global_config).unwrap()).unwrap();
    assert!(installed.ends_with("gluono.gitconfig\"\n"), "{installed}");
    let home = scratch.path().join("home");
    assert!(installed.contains(&home.display().to_string().replace('\\', "/")));
    let answer = credential_fill(scratch.path(), &global_config, "http", "127.0.0.1:47321");
    assert!(answer.contains("username=gluono\n"), "{answer}");
    let uninstall = gluono(scratch.path())
        .args(["uninstall", "--yes"])
        .output()
        .unwrap();
    assert!(uninstall.status.success(), "{uninstall:?}");
    assert_eq!(fs::read(&global_config).unwrap(), HARD_FILE);
    assert!(!scratch.path().join("dev").exists());
}

/// Runs a program copied by this test. A test thread that starts a process
/// while the copy is being written leaves the copy open in that process until
/// its exec, and Linux refuses to run a file open for writing. The start is
/// tried again while that refusal lasts, up to 10 seconds.
fn output_of_copied_program(command: &mut Command) -> Output {
    let started = Instant::now();
    loop {
        match command.output() {
            Err(error)
                if error.kind() == io::ErrorKind::ExecutableFileBusy
                    && started.elapsed() < Duration::from_secs(10) =>
            {
                std::thread::yield_now();
            }
            result => return result.unwrap(),
        }
    }
}
