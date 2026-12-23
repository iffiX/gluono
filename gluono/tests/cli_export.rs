//! Drives `gluono export` through the built program, against a scratch
//! root.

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
use std::path::{Path, PathBuf};
use std::process::Output;

use fakes::{FAKE_ACCOUNT, gluono, run_with_input, write_signed_in};
use gluono::config::{ConfigExport, Secret};

const PASSPHRASE: &str = "Planted-Pass-77";
const TOKEN: &str = "planted-site-token-4417";
const REFRESH: &str = "planted-refresh-token-5521";
const KEY_ID: &str = "planted-key-id-6630";
const SECRET_KEY: &str = "planted-secret-key-7742";

/// Runs `gluono --dev` with the arguments and the text on its standard
/// input, in the scratch environment.
fn run(scratch: &Path, arguments: &[&str], input: &str) -> Output {
    run_with_input(gluono(scratch).arg("--dev").args(arguments), input)
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

fn config_root(scratch: &Path) -> PathBuf {
    scratch.join("dev")
}

fn read_json(path: &Path) -> serde_json::Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// Writes a machine signed in to the fake account, with a directory
/// storage and an S3 storage on a port nothing listens on.
fn write_source(scratch: &Path) -> PathBuf {
    let root = config_root(scratch);
    write_signed_in(&root, TOKEN, Some(REFRESH), Some(3600));
    let nas = scratch.join("nas");
    fs::create_dir_all(&nas).unwrap();
    let mut config = read_json(&root.join("config.json"));
    config["storages"] = serde_json::json!([
        { "name": "lab-nas", "address": { "kind": "directory", "path": nas } },
        { "name": "far-s3", "address": { "kind": "s3", "provider": "minio",
          "endpoint": "http://127.0.0.1:9", "bucket": "gluono", "region": "us-east-1",
          "is_path_style": true } },
    ]);
    config["repositories"] = serde_json::json!([
        { "host": "github.com", "name": "fake-account/atlas", "folder": "/home/sample/atlas" },
    ]);
    config["appearance"]["theme"] = "dark".into();
    fs::write(root.join("config.json"), config.to_string()).unwrap();
    let mut secrets = read_json(&root.join("secrets.json"));
    secrets["storages"] = serde_json::json!([
        { "name": "far-s3", "access_key_id": KEY_ID, "secret_access_key": SECRET_KEY },
    ]);
    fs::write(root.join("secrets.json"), secrets.to_string()).unwrap();
    nas
}

#[test]
fn an_export_printed_on_standard_output_opens_from_standard_input() {
    let source = tempfile::tempdir().unwrap();
    write_source(source.path());
    let exported = run(source.path(), &["export"], &format!("{PASSPHRASE}\n"));
    assert!(exported.status.success(), "{exported:?}");
    let text = stdout_of(&exported);
    assert!(
        text.lines().next() == Some("-----BEGIN AGE ENCRYPTED FILE-----"),
        "{text}"
    );
    assert!(
        text.lines().last() == Some("-----END AGE ENCRYPTED FILE-----"),
        "{text}"
    );
    let summary = stderr_of(&exported);
    assert!(
        summary.contains(&format!(
            "Site github.com ({FAKE_ACCOUNT}), with its token."
        )),
        "{summary}"
    );
    assert!(
        summary.contains("Storage far-s3 at http://127.0.0.1:9/gluono, with its key."),
        "{summary}"
    );
    let opened = ConfigExport::open(&text, &Secret::new(PASSPHRASE.to_owned())).unwrap();
    assert_eq!(opened.sites.len(), 1);
    assert_eq!(opened.storages.len(), 2);
}

#[test]
fn a_passphrase_the_rule_refuses_exports_nothing() {
    let source = tempfile::tempdir().unwrap();
    write_source(source.path());
    for (passphrase, sentence) in [
        ("Short1", "The passphrase needs at least 8 characters.\n"),
        (
            "ABCDEFG1",
            "The passphrase still needs a lowercase letter.\n",
        ),
        (
            "abcdefg1",
            "The passphrase still needs an uppercase letter.\n",
        ),
        ("Abcdefgh", "The passphrase still needs a digit.\n"),
    ] {
        let refused = run(source.path(), &["export"], &format!("{passphrase}\n"));
        assert_eq!(refused.status.code(), Some(1), "{refused:?}");
        assert_eq!(stdout_of(&refused), "");
        assert_eq!(stderr_of(&refused), sentence);
    }
}

#[test]
fn an_empty_machine_has_nothing_to_export() {
    let scratch = tempfile::tempdir().unwrap();
    let refused = run(scratch.path(), &["export"], &format!("{PASSPHRASE}\n"));
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    assert_eq!(
        stderr_of(&refused),
        "This machine has no site and no storage to export.\n"
    );
}
