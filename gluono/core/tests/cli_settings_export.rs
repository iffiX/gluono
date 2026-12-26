//! Drives `gluono settings export` and `import` through the built program:
//! one scratch root exports, another imports.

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

use fakes::{
    FAKE_ACCOUNT, FakeGithub, files_except_secrets, gluono, gluono_at, has_git, run_with_input,
    stored_token, write_signed_in,
};
use gluono::config::{ConfigExport, ExportPassphrase, Secret};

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

/// Exports the source machine into a file and returns its path.
fn export_file(scratch: &Path) -> PathBuf {
    let path = scratch.join("machine.age");
    let exported = run(
        scratch,
        &["settings", "export", "--output", path.to_str().unwrap()],
        &format!("{PASSPHRASE}\n"),
    );
    assert!(exported.status.success(), "{exported:?}");
    path
}

/// Asserts that no planted secret is in a text.
fn assert_no_secret(text: &str) {
    for planted in [PASSPHRASE, TOKEN, REFRESH, SECRET_KEY] {
        assert!(!text.contains(planted), "{planted} in {text}");
    }
}

#[test]
fn an_export_imported_into_a_new_machine_carries_every_site_and_storage() {
    let source = tempfile::tempdir().unwrap();
    write_source(source.path());
    let path = export_file(source.path());
    let text = fs::read_to_string(&path).unwrap();
    assert!(
        text.lines().next() == Some("-----BEGIN AGE ENCRYPTED FILE-----"),
        "{text}"
    );
    assert_no_secret(&text);
    assert!(!text.contains(KEY_ID), "{text}");

    let target = tempfile::tempdir().unwrap();
    let target_root = config_root(target.path());
    if has_git() {
        let after_init = run(target.path(), &["init", "--yes"], "");
        assert!(after_init.status.success(), "{after_init:?}");
    }
    let before = run(target.path(), &["settings", "show"], "");
    assert!(before.status.success(), "{before:?}");
    let machine_key = read_json(&target_root.join("secrets.json"))["machine_key"].clone();
    let imported = run(
        target.path(),
        &["settings", "import", path.to_str().unwrap(), "--yes"],
        &format!("{PASSPHRASE}\n"),
    );
    assert!(imported.status.success(), "{imported:?}");
    let out = stdout_of(&imported);
    assert!(
        out.contains(&format!("Add site github.com ({FAKE_ACCOUNT}).")),
        "{out}"
    );
    assert!(out.contains("Add storage lab-nas at "), "{out}");
    assert!(
        out.contains("Add storage far-s3 at http://127.0.0.1:9/gluono."),
        "{out}"
    );
    assert!(out.contains("Storage lab-nas at "), "{out}");
    assert!(out.contains(": connected."), "{out}");
    assert!(
        out.contains("Imported storage far-s3. Its check failed at put"),
        "{out}"
    );
    assert!(out.ends_with("Imported.\n"), "{out}");
    assert_no_secret(&out);
    assert_no_secret(&stderr_of(&imported));

    let source_root = config_root(source.path());
    let source_config = read_json(&source_root.join("config.json"));
    let source_secrets = read_json(&source_root.join("secrets.json"));
    let config = read_json(&target_root.join("config.json"));
    let secrets = read_json(&target_root.join("secrets.json"));
    assert_eq!(config["sites"], source_config["sites"]);
    assert_eq!(config["storages"], source_config["storages"]);
    assert_eq!(secrets["sites"], source_secrets["sites"]);
    assert_eq!(secrets["storages"], source_secrets["storages"]);
    assert_eq!(secrets["machine_key"], machine_key);
    assert_eq!(config["repositories"], serde_json::json!([]));
    assert_eq!(config["appearance"]["theme"], "system");

    if has_git() {
        let gitconfig = fs::read_to_string(target_root.join("gluono.gitconfig")).unwrap();
        assert!(
            gitconfig.contains("[credential \"https://github.com\"]"),
            "{gitconfig}"
        );
        assert!(out.contains("Wrote the sites into "), "{out}");
    }
}

#[test]
fn an_export_printed_on_standard_output_opens_from_standard_input() {
    let source = tempfile::tempdir().unwrap();
    write_source(source.path());
    let exported = run(
        source.path(),
        &["settings", "export"],
        &format!("{PASSPHRASE}\n"),
    );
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
        let refused = run(
            source.path(),
            &["settings", "export"],
            &format!("{passphrase}\n"),
        );
        assert_eq!(refused.status.code(), Some(1), "{refused:?}");
        assert_eq!(stdout_of(&refused), "");
        assert_eq!(stderr_of(&refused), sentence);
    }
}

#[test]
fn an_empty_machine_has_nothing_to_export() {
    let scratch = tempfile::tempdir().unwrap();
    let refused = run(
        scratch.path(),
        &["settings", "export"],
        &format!("{PASSPHRASE}\n"),
    );
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    assert_eq!(
        stderr_of(&refused),
        "This machine has no site and no storage to export.\n"
    );
}

/// Returns an export's text sealed by the library, with a payload's
/// version changed.
fn sealed_with_version(version: u32) -> String {
    let export = ConfigExport {
        format: "gluono-export".to_owned(),
        version,
        sites: Vec::new(),
        storages: Vec::new(),
        site_tokens: Vec::new(),
        storage_keys: Vec::new(),
    };
    let passphrase = ExportPassphrase::new(Secret::new(PASSPHRASE.to_owned())).unwrap();
    export.seal(&passphrase, Some(2)).unwrap()
}

#[test]
fn each_unreadable_export_has_its_code_and_writes_nothing() {
    let source = tempfile::tempdir().unwrap();
    write_source(source.path());
    let text = fs::read_to_string(export_file(source.path())).unwrap();
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let last = lines.len() - 2;
    let first = if lines[last].starts_with('A') {
        "B"
    } else {
        "A"
    };
    lines[last].replace_range(..1, first);
    let damaged = lines.join("\n") + "\n";
    let target = tempfile::tempdir().unwrap();
    assert!(
        run(target.path(), &["settings", "show"], "")
            .status
            .success()
    );
    let root = config_root(target.path());
    let secrets = fs::read(root.join("secrets.json")).unwrap();
    let files = files_except_secrets(&root);
    for (input, passphrase, sentence) in [
        (
            text.clone(),
            "Planted-Pass-78",
            "The passphrase does not open this export.\n",
        ),
        (
            damaged,
            PASSPHRASE,
            "The export is damaged. Copy the whole text again, from its first line to its last.\n",
        ),
        (
            sealed_with_version(2),
            PASSPHRASE,
            "A newer Gluono wrote this export, in format 2. Update Gluono to import it.\n",
        ),
        (
            "hello\n".to_owned(),
            PASSPHRASE,
            "The text is no export of Gluono's.\n",
        ),
    ] {
        let file = target.path().join("input.age");
        fs::write(&file, &input).unwrap();
        let refused = run(
            target.path(),
            &["settings", "import", file.to_str().unwrap(), "--yes"],
            &format!("{passphrase}\n"),
        );
        assert_eq!(refused.status.code(), Some(1), "{refused:?}");
        assert_eq!(stderr_of(&refused), sentence);
        assert_eq!(stdout_of(&refused), "");
        assert_eq!(fs::read(root.join("secrets.json")).unwrap(), secrets);
        assert_eq!(files_except_secrets(&root), files);
    }
}

#[test]
fn names_the_machine_has_are_skipped_unless_replace_is_given() {
    let source = tempfile::tempdir().unwrap();
    write_source(source.path());
    let path = export_file(source.path());
    let target = tempfile::tempdir().unwrap();
    let target_root = config_root(target.path());
    write_signed_in(&target_root, "target-token", None, None);
    let other = target.path().join("other");
    fs::create_dir_all(&other).unwrap();
    let added = run(
        target.path(),
        &[
            "storage",
            "add",
            "--yes",
            "--kind",
            "directory",
            "--path",
            other.to_str().unwrap(),
            "--name",
            "lab-nas",
        ],
        "",
    );
    assert!(added.status.success(), "{added:?}");
    let config_before = read_json(&target_root.join("config.json"));

    let declined = run(
        target.path(),
        &["settings", "import", path.to_str().unwrap()],
        &format!("{PASSPHRASE}\nn\n"),
    );
    assert_eq!(declined.status.code(), Some(1), "{declined:?}");
    assert!(
        stdout_of(&declined).ends_with("Nothing was changed.\n"),
        "{declined:?}"
    );
    assert_eq!(read_json(&target_root.join("config.json")), config_before);

    let skipped = run(
        target.path(),
        &["settings", "import", path.to_str().unwrap(), "--yes"],
        &format!("{PASSPHRASE}\n"),
    );
    assert!(skipped.status.success(), "{skipped:?}");
    let out = stdout_of(&skipped);
    assert!(out.contains(&format!(
        "Skip site github.com ({FAKE_ACCOUNT}): this machine has a site on github.com. --replace replaces it.\n"
    )), "{out}");
    assert!(
        out.contains("Skip storage lab-nas: this machine has a storage of that name."),
        "{out}"
    );
    assert!(out.contains("Add storage far-s3 at "), "{out}");
    let config = read_json(&target_root.join("config.json"));
    assert_eq!(config["storages"][0], config_before["storages"][0]);
    assert_eq!(config["storages"][1]["name"], "far-s3");
    let secrets = read_json(&target_root.join("secrets.json"));
    assert_eq!(secrets["sites"][0]["token"], "target-token");

    let replaced = run(
        target.path(),
        &[
            "settings",
            "import",
            path.to_str().unwrap(),
            "--replace",
            "--yes",
        ],
        &format!("{PASSPHRASE}\n"),
    );
    assert!(replaced.status.success(), "{replaced:?}");
    let out = stdout_of(&replaced);
    assert!(
        out.contains(&format!(
            "Replace site github.com with the account {FAKE_ACCOUNT}."
        )),
        "{out}"
    );
    assert!(out.contains("Replace storage lab-nas with "), "{out}");
    let source_config = read_json(&config_root(source.path()).join("config.json"));
    let config = read_json(&target_root.join("config.json"));
    assert_eq!(config["storages"][0], source_config["storages"][0]);
    let secrets = read_json(&target_root.join("secrets.json"));
    assert_eq!(secrets["sites"][0]["token"], TOKEN);
}

#[test]
fn a_token_with_no_expiry_moves_as_it_is_and_signs_git_in() {
    let source = tempfile::tempdir().unwrap();
    write_signed_in(&config_root(source.path()), TOKEN, None, None);
    let path = export_file(source.path());
    let target = tempfile::tempdir().unwrap();
    let imported = run(
        target.path(),
        &["settings", "import", path.to_str().unwrap(), "--yes"],
        &format!("{PASSPHRASE}\n"),
    );
    assert!(imported.status.success(), "{imported:?}");
    let source_secrets = read_json(&config_root(source.path()).join("secrets.json"));
    let secrets = read_json(&config_root(target.path()).join("secrets.json"));
    assert_eq!(secrets["sites"], source_secrets["sites"]);
    assert_eq!(
        secrets["sites"][0],
        serde_json::json!({ "host": "github.com", "account": FAKE_ACCOUNT, "token": TOKEN })
    );
    let credential = run(
        target.path(),
        &["credential", "get"],
        "protocol=https\nhost=github.com\n\n",
    );
    assert_eq!(
        stdout_of(&credential),
        format!("username={FAKE_ACCOUNT}\npassword={TOKEN}\n")
    );
}

#[test]
fn an_imported_token_the_site_rejects_ends_the_sign_in_at_its_first_use() {
    let source = tempfile::tempdir().unwrap();
    write_signed_in(&config_root(source.path()), TOKEN, None, None);
    let path = export_file(source.path());
    let target = tempfile::tempdir().unwrap();
    let imported = run(
        target.path(),
        &["settings", "import", path.to_str().unwrap(), "--yes"],
        &format!("{PASSPHRASE}\n"),
    );
    assert!(imported.status.success(), "{imported:?}");
    let fake = FakeGithub::start();
    let listed = run_with_input(
        gluono_at(target.path(), fake.address()).args(["--dev", "repo", "list"]),
        "",
    );
    assert_eq!(listed.status.code(), Some(1), "{listed:?}");
    assert_eq!(
        stderr_of(&listed),
        "The sign-in to github.com expired. Sign in again with gluono repo site add github.\n"
    );
    assert_eq!(stored_token(&config_root(target.path())), None);
    let sites = run(target.path(), &["repo", "site", "list"], "");
    assert_eq!(
        stdout_of(&sites),
        format!("github.com · {FAKE_ACCOUNT} · sign-in expired\n")
    );
}
