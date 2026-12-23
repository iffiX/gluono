//! What the tests of the built program share: the program and git, run
//! with an environment that reaches nothing outside a scratch directory.

// A test fails by panicking.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
// Each test file uses a part of these.
#![allow(dead_code)]

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

/// Returns a program with an environment that reaches nothing outside the
/// scratch directory: its home, its `--dev` root and git's global
/// configuration are there, git reads no system configuration, and its
/// language is English.
pub fn scratch_command(program: &Path, scratch: &Path) -> Command {
    let home = scratch.join("home");
    let mut command = Command::new(program);
    command
        .env_remove("CARGO_MANIFEST_DIR")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_STATE_HOME")
        .env_remove("XDG_CACHE_HOME")
        .env("GLUONO_DEV_ROOT", scratch.join("dev"))
        .env("GIT_CONFIG_GLOBAL", scratch.join("gitconfig"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("APPDATA", home.join("AppData").join("Roaming"))
        .env("LOCALAPPDATA", home.join("AppData").join("Local"))
        .env("LC_ALL", "C")
        .stdin(Stdio::null());
    command
}

/// Returns the built `gluono` in the scratch environment.
pub fn gluono(scratch: &Path) -> Command {
    scratch_command(Path::new(env!("CARGO_BIN_EXE_gluono")), scratch)
}

/// Returns git in the scratch environment, reading a global file of the
/// test's choice.
pub fn git(scratch: &Path, global_config: &Path) -> Command {
    let mut command = scratch_command(Path::new("git"), scratch);
    command.env("GIT_CONFIG_GLOBAL", global_config);
    command
}

/// Returns whether git is on the `PATH`.
pub fn has_git() -> bool {
    Command::new("git").arg("--version").output().is_ok()
}

/// Runs a command with a text on its standard input.
pub fn run_with_input(command: &mut Command, input: &str) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

/// Returns the standard output's lines.
pub fn stdout_lines(output: &Output) -> Vec<String> {
    String::from_utf8(output.stdout.clone())
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Returns the machine key of the secrets file in a configuration root.
pub fn machine_key(config_root: &Path) -> String {
    let text = std::fs::read_to_string(config_root.join("secrets.json")).unwrap();
    let secrets: serde_json::Value = serde_json::from_str(&text).unwrap();
    secrets["machine_key"].as_str().unwrap().to_owned()
}
