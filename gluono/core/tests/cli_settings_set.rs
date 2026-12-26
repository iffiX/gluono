//! Drives `gluono settings set` through the built program, against a
//! scratch root: the language, the theme, the question, and start at login,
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

use fakes::{gluono, gluono_not_set_up, run_with_input};

fn settings(scratch: &Path, arguments: &[&str], input: &str) -> Output {
    run_with_input(
        gluono(scratch).args(["--dev", "settings"]).args(arguments),
        input,
    )
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn appearance_in_config(scratch: &Path, field: &str) -> serde_json::Value {
    let text = fs::read_to_string(scratch.join("dev").join("config.json")).unwrap();
    let config: serde_json::Value = serde_json::from_str(&text).unwrap();
    config["appearance"][field].clone()
}

fn language_in_config(scratch: &Path) -> serde_json::Value {
    appearance_in_config(scratch, "language")
}

#[test]
fn set_language_asks_and_writes_the_window_s_language() {
    let scratch = tempfile::tempdir().unwrap();
    let declined = settings(scratch.path(), &["set", "--language", "zh-CN"], "n\n");
    assert_eq!(declined.status.code(), Some(1), "{declined:?}");
    assert_eq!(
        stdout_of(&declined),
        "Sets the language to Simplified Chinese.\nChange these settings? [y/N] Nothing was changed.\n"
    );
    assert_eq!(language_in_config(scratch.path()), "system");
    let accepted = settings(scratch.path(), &["set", "--language", "zh-CN"], "y\n");
    assert!(accepted.status.success(), "{accepted:?}");
    assert!(
        stdout_of(&accepted).ends_with("[y/N] Language: Simplified Chinese\n"),
        "{accepted:?}"
    );
    assert_eq!(language_in_config(scratch.path()), "zh-CN");
    let shown = settings(scratch.path(), &["show"], "");
    assert!(
        stdout_of(&shown)
            .ends_with("\nLanguage: Simplified Chinese\nTheme: System\nStart at login: off\n"),
        "{shown:?}"
    );
    let back = settings(scratch.path(), &["set", "--language", "en", "--yes"], "");
    assert!(back.status.success(), "{back:?}");
    assert_eq!(
        stdout_of(&back),
        "Sets the language to English.\nLanguage: English\n"
    );
}

#[test]
fn set_theme_asks_and_writes_the_window_s_theme() {
    let scratch = tempfile::tempdir().unwrap();
    let declined = settings(scratch.path(), &["set", "--theme", "dark"], "n\n");
    assert_eq!(declined.status.code(), Some(1), "{declined:?}");
    assert_eq!(
        stdout_of(&declined),
        "Sets the theme to Dark.\nChange these settings? [y/N] Nothing was changed.\n"
    );
    assert_eq!(appearance_in_config(scratch.path(), "theme"), "system");
    let accepted = settings(
        scratch.path(),
        &["set", "--theme", "light", "--language", "en", "--yes"],
        "",
    );
    assert!(accepted.status.success(), "{accepted:?}");
    assert_eq!(
        stdout_of(&accepted),
        "Sets the language to English.\nSets the theme to Light.\nLanguage: English\nTheme: Light\n"
    );
    assert_eq!(appearance_in_config(scratch.path(), "theme"), "light");
    assert_eq!(language_in_config(scratch.path()), "en");
    let refused = settings(scratch.path(), &["set", "--theme", "blue", "--yes"], "");
    assert_eq!(refused.status.code(), Some(2), "{refused:?}");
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
        "Gluono's service is not registered with the service manager. gluono init registers \
         it.\n"
    );
    let text = fs::read_to_string(scratch.path().join("dev").join("config.json")).unwrap();
    assert!(text.contains("\"is_start_at_login\": true"), "{text}");
}

#[test]
fn set_without_a_setting_is_a_usage_error() {
    let scratch = tempfile::tempdir().unwrap();
    let output = run_with_input(
        gluono_not_set_up(scratch.path()).args(["--dev", "settings", "set", "--yes"]),
        "",
    );
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(!scratch.path().join("dev").exists());
}
