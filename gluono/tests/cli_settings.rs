//! Drives `gluono settings show` and `set` through the built program,
//! against a scratch root: the language, the question, and start at login,
//! which `--dev` refuses.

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
use std::process::Output;

use fakes::{gluono, run_with_input};

fn settings(scratch: &Path, arguments: &[&str], input: &str) -> Output {
    run_with_input(
        gluono(scratch).args(["--dev", "settings"]).args(arguments),
        input,
    )
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn language_in_config(scratch: &Path) -> serde_json::Value {
    let text = fs::read_to_string(scratch.join("dev").join("config.json")).unwrap();
    let config: serde_json::Value = serde_json::from_str(&text).unwrap();
    config["appearance"]["language"].clone()
}

#[test]
fn show_prints_the_language_and_start_at_login() {
    let scratch = tempfile::tempdir().unwrap();
    let output = settings(scratch.path(), &["show"], "");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        stdout_of(&output),
        "Language: System\nStart at login: off\n"
    );
}

#[test]
fn set_language_asks_writes_and_speaks_the_new_language() {
    let scratch = tempfile::tempdir().unwrap();
    let declined = settings(scratch.path(), &["set", "--language", "zh-CN"], "n\n");
    assert_eq!(declined.status.code(), Some(1), "{declined:?}");
    assert_eq!(
        stdout_of(&declined),
        "Sets the language to 简体中文.\nChange these settings? [y/N] Nothing was changed.\n"
    );
    assert_eq!(language_in_config(scratch.path()), "system");
    let accepted = settings(scratch.path(), &["set", "--language", "zh-CN"], "y\n");
    assert!(accepted.status.success(), "{accepted:?}");
    assert!(
        stdout_of(&accepted).ends_with("[y/N] 语言：简体中文\n"),
        "{accepted:?}"
    );
    assert_eq!(language_in_config(scratch.path()), "zh-CN");
    let shown = settings(scratch.path(), &["show"], "");
    assert_eq!(stdout_of(&shown), "语言：简体中文\n登录时启动：关\n");
    let back = settings(scratch.path(), &["set", "--language", "en", "--yes"], "");
    assert!(back.status.success(), "{back:?}");
    assert_eq!(
        stdout_of(&back),
        "把语言设为“English”。\nLanguage: English\n"
    );
}

#[test]
fn set_start_at_login_under_dev_is_refused() {
    let scratch = tempfile::tempdir().unwrap();
    let output = settings(
        scratch.path(),
        &["set", "--start-at-login", "on", "--yes"],
        "",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "Gluono's service is not registered with the service manager. gluono install registers \
         it.\n"
    );
    let text = fs::read_to_string(scratch.path().join("dev").join("config.json")).unwrap();
    assert!(text.contains("\"is_start_at_login\": true"), "{text}");
}

#[test]
fn set_without_a_setting_is_a_usage_error() {
    let scratch = tempfile::tempdir().unwrap();
    let output = settings(scratch.path(), &["set", "--yes"], "");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(!scratch.path().join("dev").exists());
}
