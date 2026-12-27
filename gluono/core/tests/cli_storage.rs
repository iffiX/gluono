//! Drives `gluono storage add`, `list`, `show`, `forget`, `clean` and
//! `purge` through the built program, against a scratch root and a scratch
//! directory storage.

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

use fakes::{LFS_OLD, LfsScratch, build_e8, build_two_files, gluono, run_with_input};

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

fn add_directory(scratch: &Path, name: &str, path: &Path) -> Output {
    run(
        scratch,
        &[
            "storage",
            "add",
            "--yes",
            "--kind",
            "directory",
            "--path",
            path.to_str().unwrap(),
            "--name",
            name,
        ],
        "",
    )
}

#[test]
fn a_directory_storage_is_checked_added_and_listed() {
    let scratch = tempfile::tempdir().unwrap();
    let storage = scratch.path().join("nas");
    fs::create_dir_all(&storage).unwrap();
    let added = add_directory(scratch.path(), "lab-nas", &storage);
    assert!(added.status.success(), "{added:?}");
    assert!(
        stdout_of(&added).contains("Added storage lab-nas"),
        "{added:?}"
    );
    let config = fs::read_to_string(scratch.path().join("dev/config.json")).unwrap();
    assert!(config.contains("\"name\": \"lab-nas\""), "{config}");
    assert!(config.contains("\"kind\": \"directory\""), "{config}");
    let listed = run(scratch.path(), &["storage", "list"], "");
    assert!(listed.status.success(), "{listed:?}");
    assert_eq!(
        stdout_of(&listed),
        format!("lab-nas · directory · {} · connected\n", storage.display())
    );
    let mut left: Vec<_> = walk(&storage);
    left.retain(|path| path.is_file());
    assert_eq!(left, Vec::<std::path::PathBuf>::new());
}

#[test]
fn add_answered_no_adds_nothing() {
    let scratch = tempfile::tempdir().unwrap();
    let storage = scratch.path().join("nas");
    fs::create_dir_all(&storage).unwrap();
    let declined = run(
        scratch.path(),
        &[
            "storage",
            "add",
            "--kind",
            "directory",
            "--path",
            storage.to_str().unwrap(),
            "--name",
            "lab-nas",
        ],
        "n\n",
    );
    assert_eq!(declined.status.code(), Some(1), "{declined:?}");
    assert_eq!(
        stdout_of(&declined),
        format!(
            "Check storage lab-nas at {}, and add it? [y/N] Nothing was changed.\n",
            storage.display()
        )
    );
    let listed = run(scratch.path(), &["storage", "list"], "");
    assert_eq!(stdout_of(&listed), "No storage on this machine.\n");
}

#[test]
fn a_storage_without_its_key_is_listed_with_the_refusal() {
    let scratch = tempfile::tempdir().unwrap();
    assert!(
        run(scratch.path(), &["storage", "list"], "")
            .status
            .success()
    );
    let config = scratch.path().join("dev").join("config.json");
    let mut document: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&config).unwrap()).unwrap();
    document["storages"] = serde_json::json!([{
        "name": "r2-main",
        "address": {
            "kind": "s3",
            "provider": "r2",
            "endpoint": "https://4f2a.r2.cloudflarestorage.com",
            "bucket": "gluono-main",
            "region": "auto",
            "is_path_style": true
        }
    }]);
    fs::write(&config, document.to_string()).unwrap();
    let listed = run(scratch.path(), &["storage", "list"], "");
    assert!(listed.status.success(), "{listed:?}");
    assert_eq!(
        stdout_of(&listed),
        "r2-main · s3 Cloudflare R2 · https://4f2a.r2.cloudflarestorage.com/gluono-main · \
         unreachable: The secrets file has no key for storage r2-main. Forget the storage and add \
         it again.\n"
    );
}

#[test]
fn a_missing_directory_fails_the_check_and_adds_nothing() {
    let scratch = tempfile::tempdir().unwrap();
    let storage = scratch.path().join("not-mounted");
    let added = add_directory(scratch.path(), "lab-nas", &storage);
    assert_eq!(added.status.code(), Some(1), "{added:?}");
    let stderr = stderr_of(&added);
    assert!(
        stderr.contains("The check of lab-nas failed at put: the directory"),
        "{stderr}"
    );
    assert!(!storage.exists());
    let listed = run(scratch.path(), &["storage", "list"], "");
    assert_eq!(stdout_of(&listed), "No storage on this machine.\n");
}

#[test]
fn a_taken_or_invalid_name_is_refused() {
    let scratch = tempfile::tempdir().unwrap();
    let storage = scratch.path().join("nas");
    fs::create_dir_all(&storage).unwrap();
    assert!(
        add_directory(scratch.path(), "lab-nas", &storage)
            .status
            .success()
    );
    let taken = add_directory(scratch.path(), "lab-nas", &storage);
    assert_eq!(taken.status.code(), Some(1));
    assert!(stderr_of(&taken).contains("A storage named lab-nas exists already"));
    let invalid = add_directory(scratch.path(), "Lab_NAS", &storage);
    assert_eq!(invalid.status.code(), Some(1));
    assert!(stderr_of(&invalid).contains("Lab_NAS is no storage name"));
}

#[test]
fn a_relative_path_or_an_s3_flag_on_a_directory_is_refused() {
    let scratch = tempfile::tempdir().unwrap();
    let relative = run(
        scratch.path(),
        &[
            "storage",
            "add",
            "--yes",
            "--kind",
            "directory",
            "--path",
            "nas",
        ],
        "",
    );
    assert_eq!(relative.status.code(), Some(1));
    assert!(
        stderr_of(&relative).contains("path is not valid"),
        "{relative:?}"
    );
    let with_bucket = run(
        scratch.path(),
        &[
            "storage",
            "add",
            "--yes",
            "--kind",
            "directory",
            "--path",
            "/x",
            "--bucket",
            "b",
        ],
        "",
    );
    assert!(
        stderr_of(&with_bucket).contains("bucket is not valid"),
        "{with_bucket:?}"
    );
}

#[test]
fn an_sftp_storage_s_fields_are_checked_before_any_connection() {
    let scratch = tempfile::tempdir().unwrap();
    let not_a_key = scratch.path().join("not_a_key");
    fs::write(&not_a_key, "not a private key\n").unwrap();
    let not_a_key = not_a_key.to_str().unwrap();
    let no_file = scratch.path().join("no_such_key");
    let no_file = no_file.to_str().unwrap();
    let cases: [(&[&str], &str); 10] = [
        (&["--user", "u", "--path", "/srv/gluono"], "needs host"),
        (&["--host", "nas", "--path", "/srv/gluono"], "needs user"),
        (&["--host", "nas", "--user", "u"], "needs path"),
        (
            &["--host=-oProxyCommand=x", "--user", "u", "--path", "/srv"],
            "host is not valid",
        ),
        (
            &["--host", "nas", "--user", "a b", "--path", "/srv"],
            "user is not valid",
        ),
        (
            &["--host", "nas", "--user", "u", "--path", "srv/gluono"],
            "path is not valid",
        ),
        (
            &[
                "--host", "nas", "--user", "u", "--path", "/srv", "--bucket", "b",
            ],
            "bucket is not valid",
        ),
        (
            &["--host", "nas", "--user", "u", "--path", "/srv"],
            "needs password",
        ),
        (
            &[
                "--host",
                "nas",
                "--user",
                "u",
                "--path",
                "/srv",
                "--key-file",
                not_a_key,
            ],
            "holds no private key",
        ),
        (
            &[
                "--host",
                "nas",
                "--user",
                "u",
                "--path",
                "/srv",
                "--key-file",
                no_file,
            ],
            "holds no private key",
        ),
    ];
    for (arguments, refusal) in cases {
        let mut all = vec!["storage", "add", "--yes", "--kind", "sftp"];
        all.extend_from_slice(arguments);
        let refused = run(scratch.path(), &all, "");
        assert_eq!(refused.status.code(), Some(1), "{refused:?}");
        assert!(stderr_of(&refused).contains(refusal), "{refused:?}");
    }
    let port_on_directory = run(
        scratch.path(),
        &[
            "storage",
            "add",
            "--yes",
            "--kind",
            "directory",
            "--path",
            "/x",
            "--port",
            "22",
        ],
        "",
    );
    assert!(
        stderr_of(&port_on_directory).contains("port is not valid"),
        "{port_on_directory:?}"
    );
    let listed = run(scratch.path(), &["storage", "list"], "");
    assert_eq!(stdout_of(&listed), "No storage on this machine.\n");
}

#[test]
fn a_google_drive_storage_s_flags_are_checked_before_its_sign_in() {
    let scratch = tempfile::tempdir().unwrap();
    let cases: [(&[&str], &str); 4] = [
        (&["--folder", "a/b"], "folder is not valid"),
        (&["--bucket", "b"], "bucket is not valid"),
        (&["--host", "nas"], "host is not valid"),
        (&["--name", "Not A Name"], "is no storage name"),
    ];
    for (arguments, refusal) in cases {
        let mut all = vec!["storage", "add", "--yes", "--kind", "google_drive"];
        all.extend_from_slice(arguments);
        let refused = run(scratch.path(), &all, "");
        assert_eq!(refused.status.code(), Some(1), "{refused:?}");
        assert!(stderr_of(&refused).contains(refusal), "{refused:?}");
    }
    let folder_on_directory = run(
        scratch.path(),
        &[
            "storage",
            "add",
            "--yes",
            "--kind",
            "directory",
            "--path",
            "/x",
            "--folder",
            "f",
        ],
        "",
    );
    assert!(
        stderr_of(&folder_on_directory).contains("folder is not valid"),
        "{folder_on_directory:?}"
    );
    if gluono::backends::GoogleClient::compiled().is_none() {
        let refused = run(
            scratch.path(),
            &["storage", "add", "--yes", "--kind", "google_drive"],
            "",
        );
        assert_eq!(refused.status.code(), Some(1), "{refused:?}");
        assert!(
            stderr_of(&refused).contains("has no client of the Google app"),
            "{refused:?}"
        );
    }
    let listed = run(scratch.path(), &["storage", "list"], "");
    assert_eq!(stdout_of(&listed), "No storage on this machine.\n");
}

#[test]
fn an_unreachable_s3_storage_adds_nothing_and_shows_no_secret() {
    let scratch = tempfile::tempdir().unwrap();
    let secret = "storage-key-sample-value";
    let added = run(
        scratch.path(),
        &[
            "storage",
            "add",
            "--yes",
            "--kind",
            "s3",
            "--provider",
            "minio",
            "--endpoint",
            "http://127.0.0.1:9",
            "--bucket",
            "gluono",
            "--access-key-id",
            "gluono",
        ],
        &format!("{secret}\n"),
    );
    assert_eq!(added.status.code(), Some(1), "{added:?}");
    let stderr = stderr_of(&added);
    assert!(
        stderr.contains("The check of minio-gluono failed at put"),
        "{stderr}"
    );
    assert!(!stderr.contains(secret) && !stdout_of(&added).contains(secret));
    let secrets = fs::read_to_string(scratch.path().join("dev/secrets.json")).unwrap();
    assert!(!secrets.contains(secret));
}

#[test]
fn an_s3_storage_without_its_secret_or_key_id_is_refused() {
    let scratch = tempfile::tempdir().unwrap();
    let base = [
        "storage",
        "add",
        "--yes",
        "--kind",
        "s3",
        "--provider",
        "r2",
        "--account",
        "4f2a9c1e0b7d4e3f8a6b5c4d3e2f1a0b",
        "--bucket",
        "gluono-main",
    ];
    let no_key_id = run(scratch.path(), &base, "secret\n");
    assert!(
        stderr_of(&no_key_id).contains("needs access-key-id"),
        "{no_key_id:?}"
    );
    let mut with_key_id = base.to_vec();
    with_key_id.extend(["--access-key-id", "id"]);
    let no_secret = run(scratch.path(), &with_key_id, "");
    assert!(
        stderr_of(&no_secret).contains("needs secret"),
        "{no_secret:?}"
    );
    let no_account = run(
        scratch.path(),
        &[
            "storage",
            "add",
            "--yes",
            "--kind",
            "s3",
            "--provider",
            "r2",
            "--bucket",
            "b-1",
        ],
        "",
    );
    assert!(
        stderr_of(&no_account).contains("needs account"),
        "{no_account:?}"
    );
}

#[test]
fn forget_asks_and_removes_the_storage_alone() {
    let scratch = tempfile::tempdir().unwrap();
    let storage = scratch.path().join("nas");
    fs::create_dir_all(&storage).unwrap();
    fs::write(storage.join("kept"), b"object").unwrap();
    assert!(
        add_directory(scratch.path(), "lab-nas", &storage)
            .status
            .success()
    );
    let declined = run(scratch.path(), &["storage", "forget", "lab-nas"], "n\n");
    assert_eq!(declined.status.code(), Some(1));
    assert!(
        stdout_of(&declined).contains("[y/N] Nothing was changed."),
        "{declined:?}"
    );
    let confirmed = run(scratch.path(), &["storage", "forget", "lab-nas"], "y\n");
    assert!(confirmed.status.success(), "{confirmed:?}");
    assert!(stdout_of(&confirmed).contains("Forgot storage lab-nas"));
    assert_eq!(fs::read(storage.join("kept")).unwrap(), b"object");
    let again = run(
        scratch.path(),
        &["storage", "forget", "--yes", "lab-nas"],
        "",
    );
    assert_eq!(again.status.code(), Some(1));
    assert!(
        stderr_of(&again).contains("no storage named lab-nas"),
        "{again:?}"
    );
}

#[test]
fn forget_is_refused_while_a_local_folder_uses_the_storage() {
    let scratch = tempfile::tempdir().unwrap();
    let storage = scratch.path().join("nas");
    fs::create_dir_all(&storage).unwrap();
    assert!(
        add_directory(scratch.path(), "lab-nas", &storage)
            .status
            .success()
    );
    let folder = scratch.path().join("atlas-assets");
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        folder.join(".lfsconfig"),
        "[lfs]\n\turl = http://127.0.0.1:23246/s/lab-nas/sample-account/atlas-assets\n",
    )
    .unwrap();
    let config_path = scratch.path().join("dev/config.json");
    let mut config: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&config_path).unwrap()).unwrap();
    config["repositories"] = serde_json::json!([{
        "host": "github.com",
        "name": "sample-account/atlas-assets",
        "folder": folder,
    }]);
    fs::write(&config_path, serde_json::to_string_pretty(&config).unwrap()).unwrap();
    let refused = run(
        scratch.path(),
        &["storage", "forget", "--yes", "lab-nas"],
        "",
    );
    assert_eq!(refused.status.code(), Some(1));
    assert!(
        stderr_of(&refused).contains("sample-account/atlas-assets uses storage lab-nas"),
        "{refused:?}"
    );
    assert!(
        fs::read_to_string(&config_path)
            .unwrap()
            .contains("lab-nas")
    );
}

#[test]
fn processes_that_add_storages_at_once_keep_every_one() {
    let scratch = tempfile::tempdir().unwrap();
    let storage = scratch.path().join("nas");
    fs::create_dir_all(&storage).unwrap();
    let names: Vec<String> = (0..8).map(|n| format!("dir-{n}")).collect();
    let children: Vec<_> = names
        .iter()
        .map(|name| {
            gluono(scratch.path())
                .args([
                    "--dev",
                    "storage",
                    "add",
                    "--yes",
                    "--kind",
                    "directory",
                    "--path",
                ])
                .arg(&storage)
                .args(["--name", name])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for child in children {
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    let config: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(scratch.path().join("dev/config.json")).unwrap())
            .unwrap();
    let mut stored: Vec<&str> = config["storages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|storage| storage["name"].as_str().unwrap())
        .collect();
    stored.sort_unstable();
    assert_eq!(stored, names);
}

/// Returns every path under a directory.
fn walk(directory: &Path) -> Vec<std::path::PathBuf> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            paths.extend(walk(&path));
        }
        paths.push(path);
    }
    paths
}

#[test]
fn a_storage_clean_moves_every_local_repository_s_objects_after_one_question() {
    let Some(mut scratch) = LfsScratch::with_storage() else {
        return;
    };
    let atlas = build_e8(&mut scratch);
    scratch.new_remote("acme/tide");
    let tide = scratch.new_clone("tide", "acme/tide", "acme/tide");
    scratch.put_file(&tide, "data.bin", "W1");
    scratch.commit(&tide, "W1");
    scratch.put_file(&tide, "data.bin", "W2");
    scratch.commit(&tide, "W2");
    scratch.git(&tide, &["push", "-q", "origin", "main"]);
    scratch.store("acme/tide", "W1", LFS_OLD);
    scratch.store("acme/tide", "W2", LFS_OLD);
    scratch.record_folders(&[("acme/atlas", &atlas.work), ("acme/tide", &tide)]);
    let output = scratch.gluono(scratch.path(), &["storage", "clean", "lab-nas"], "y\n");
    let stdout = String::from_utf8(output.stdout.clone()).unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(stdout.matches("[y/N]").count(), 1, "{stdout}");
    assert!(
        stdout.contains("acme/atlas: 3 obsolete objects"),
        "{stdout}"
    );
    assert!(
        stdout.contains("acme/tide: 1 obsolete object, 12 B"),
        "{stdout}"
    );
    assert!(stdout.contains("Total: 4 objects, 48 B"), "{stdout}");
    assert_eq!(
        scratch.names_under("_gluono/trash/acme/atlas/"),
        ["A1", "D1", "R1"]
    );
    assert_eq!(scratch.names_under("_gluono/trash/acme/tide/"), ["W1"]);
    assert_eq!(scratch.names_under("acme/tide/"), ["W2"]);
    let unknown = scratch.gluono(scratch.path(), &["storage", "clean", "r2-main"], "");
    assert_eq!(unknown.status.code(), Some(1), "{unknown:?}");
    assert_eq!(
        String::from_utf8(unknown.stderr.clone()).unwrap(),
        "This machine has no storage named r2-main. gluono storage list shows the storages.\n"
    );
}

/// Returns each folder under a root that holds nothing.
fn empty_folders(root: &Path) -> Vec<std::path::PathBuf> {
    walk(root)
        .into_iter()
        .filter(|path| path.is_dir() && fs::read_dir(path).unwrap().next().is_none())
        .collect()
}

#[test]
fn a_purge_prints_the_trash_by_version_asks_and_deletes_it_for_good() {
    let Some(mut scratch) = LfsScratch::with_storage() else {
        return;
    };
    let atlas = build_e8(&mut scratch);
    scratch.record_folders(&[("acme/atlas", &atlas.work)]);
    let cleaned = scratch.gluono(
        scratch.path(),
        &["storage", "clean", "lab-nas", "--yes"],
        "",
    );
    assert!(cleaned.status.success(), "{cleaned:?}");
    let gone = scratch.storage.join("_gluono/trash/acme/gone");
    fs::create_dir_all(&gone).unwrap();
    fs::write(
        gone.join("cd".repeat(32)),
        "gone contents
",
    )
    .unwrap();
    let before = scratch.listing();
    assert!(
        empty_folders(&scratch.storage).is_empty(),
        "{:?}",
        empty_folders(&scratch.storage)
    );

    let dry = scratch.gluono(
        scratch.path(),
        &["storage", "purge", "lab-nas", "--dry-run"],
        "",
    );
    assert!(dry.status.success(), "{dry:?}");
    let commit = &atlas.commits["C1"][..10];
    let stdout = stdout_of(&dry);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines[0], "acme/atlas: 3 objects in the trash, 36 B",
        "{stdout}"
    );
    assert_eq!(lines[1], "  model.bin: 1 version, 12 B", "{stdout}");
    assert!(lines[2].starts_with(&format!("    {commit}  ")), "{stdout}");
    assert!(lines[2].ends_with("  12 B"), "{stdout}");
    assert_eq!(lines[3], "  old.bin: 1 version, 12 B", "{stdout}");
    assert!(lines[4].starts_with(&format!("    {commit}  ")), "{stdout}");
    assert_eq!(lines[5], "  only.bin: 1 version, 12 B", "{stdout}");
    let only = &atlas.commits["R1"][..10];
    assert!(lines[6].starts_with(&format!("    {only}  ")), "{stdout}");
    assert_eq!(
        &lines[7..],
        [
            "acme/gone: 1 object in the trash, 14 B",
            "Total: 4 objects, 50 B",
            "Nothing was deleted: --dry-run.",
        ],
        "{stdout}"
    );
    assert_eq!(scratch.listing(), before);

    let refused = scratch.gluono(
        scratch.path(),
        &["storage", "purge", "lab-nas"],
        "n
",
    );
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    assert!(
        stdout_of(&refused).contains(
            "Delete them from the trash of lab-nas for good? This cannot be undone. [y/N] "
        ),
        "{refused:?}"
    );
    assert_eq!(scratch.listing(), before);

    // A local branch never pushed holds C1: its A1 and D1 go back to their
    // keys before the deletion.
    scratch.git(&atlas.work, &["branch", "kept", &atlas.commits["C1"]]);
    let purged = scratch.gluono(
        scratch.path(),
        &["storage", "purge", "lab-nas"],
        "y
",
    );
    assert!(purged.status.success(), "{purged:?}");
    assert!(
        stdout_of(&purged).ends_with(
            "Deleted 2 objects, 26 B, from the trash of lab-nas.
"
        ),
        "{purged:?}"
    );
    let mut left: Vec<(String, u64)> = before
        .into_iter()
        .filter(|(key, _)| !key.starts_with("_gluono/trash/"))
        .collect();
    for name in ["A1", "D1"] {
        let oid = scratch.oid(name);
        left.push((
            format!("acme/atlas/{}/{}/{oid}", &oid[0..2], &oid[2..4]),
            12,
        ));
    }
    left.sort();
    assert_eq!(scratch.listing(), left);
    assert!(!scratch.storage.join("_gluono").exists());
    assert!(
        empty_folders(&scratch.storage).is_empty(),
        "{:?}",
        empty_folders(&scratch.storage)
    );

    let again = scratch.gluono(
        scratch.path(),
        &["storage", "purge", "lab-nas", "--yes"],
        "",
    );
    assert!(again.status.success(), "{again:?}");
    assert_eq!(stdout_of(&again), "The trash of lab-nas is empty.\n");
}

#[test]
fn show_prints_each_repository_s_usage_and_its_files_by_pattern_or_by_file() {
    let Some(mut scratch) = LfsScratch::with_storage() else {
        return;
    };
    let tide = build_two_files(&mut scratch, "acme/tide");
    scratch.store("acme/other", "X1", LFS_OLD);
    scratch.record_folders(&[("acme/tide", &tide)]);
    let address = scratch.storage.display().to_string();
    let shown = scratch.gluono(scratch.path(), &["storage", "show", "lab-nas"], "");
    assert!(shown.status.success(), "{shown:?}");
    assert_eq!(
        stdout_of(&shown),
        format!(
            "Storage: lab-nas\nKind: directory\nAddress: {address}\nState: connected\nObjects: \
             4\n\nRepository: acme/other\nTotal: 12 B\nTrash: 0\n\nRepository: acme/tide\nIn \
             use: 24 B\nObsolete: 12 B\nTrash: 0\nBy pattern:\n  *.bin  2 files · 36 B  in use \
             24 B  obsolete 1 version · 12 B\n"
        )
    );
    let by_file = scratch.gluono(
        scratch.path(),
        &["storage", "show", "lab-nas", "--by", "file"],
        "",
    );
    assert!(by_file.status.success(), "{by_file:?}");
    assert!(
        stdout_of(&by_file).ends_with(
            "By file:\n  data.bin   24 B  in use 12 B  obsolete 1 version · 12 B\n  model.bin  \
             12 B  in use 12 B  obsolete 0 versions · 0\n"
        ),
        "{by_file:?}"
    );
    let cleaned = scratch.gluono(
        scratch.path(),
        &["storage", "clean", "lab-nas", "--yes"],
        "",
    );
    assert!(cleaned.status.success(), "{cleaned:?}");
    let after = scratch.gluono(scratch.path(), &["storage", "show", "lab-nas"], "");
    assert!(
        stdout_of(&after).contains("In use: 24 B\nObsolete: 0\nTrash: 12 B\n"),
        "{after:?}"
    );
    let english = run_with_input(
        gluono(scratch.path())
            .env("LC_ALL", "zh_CN.UTF-8")
            .current_dir(scratch.path())
            .args(["--dev", "storage", "show", "lab-nas"]),
        "",
    );
    assert_eq!(stdout_of(&english), stdout_of(&after));
}

#[test]
fn show_counts_a_file_under_its_sub_folder_s_pattern() {
    let Some(mut scratch) = LfsScratch::with_storage() else {
        return;
    };
    scratch.new_remote("acme/nested");
    let work = scratch.new_clone("nested", "acme/nested", "acme/nested");
    fs::create_dir_all(work.join("assets")).unwrap();
    fs::write(work.join("assets/.gitattributes"), "*.npz filter=lfs\n").unwrap();
    scratch.put_file(&work, "assets/w.npz", "N1");
    scratch.put_file(&work, "assets/w.bin", "B1");
    scratch.put_file(&work, "other/w.npz", "O1");
    scratch.commit(&work, "N1");
    for name in ["N1", "B1", "O1"] {
        scratch.store("acme/nested", name, LFS_OLD);
    }
    scratch.record_folders(&[("acme/nested", &work)]);
    let shown = scratch.gluono(scratch.path(), &["storage", "show", "lab-nas"], "");
    assert!(shown.status.success(), "{shown:?}");
    let stdout = stdout_of(&shown);
    assert!(
        stdout.ends_with(
            "By pattern:\n  *.bin            1 file · 12 B  in use 12 B  obsolete 0 versions · 0\n  \
             *.npz (assets/)  1 file · 12 B  in use 12 B  obsolete 0 versions · 0\n  no pattern       \
             1 file · 12 B  in use 12 B  obsolete 0 versions · 0\n"
        ),
        "{stdout}"
    );
}

#[test]
fn show_refuses_an_unknown_storage_and_names_an_unreachable_one() {
    let Some(scratch) = LfsScratch::with_storage() else {
        return;
    };
    let unknown = scratch.gluono(scratch.path(), &["storage", "show", "r2-main"], "");
    assert_eq!(unknown.status.code(), Some(1), "{unknown:?}");
    assert_eq!(
        stderr_of(&unknown),
        "This machine has no storage named r2-main. gluono storage list shows the storages.\n"
    );
    fs::remove_dir_all(&scratch.storage).unwrap();
    let gone = scratch.gluono(scratch.path(), &["storage", "show", "lab-nas"], "");
    assert_eq!(gone.status.code(), Some(1), "{gone:?}");
    let stdout = stdout_of(&gone);
    assert!(
        stdout.starts_with("Storage: lab-nas\nKind: directory\nAddress: "),
        "{stdout}"
    );
    assert!(stdout.contains("\nState: unreachable: "), "{stdout}");
    assert!(!stdout.contains("Objects:"), "{stdout}");
}

#[test]
fn a_storage_and_a_site_of_an_unknown_kind_are_listed_and_kept_through_a_change() {
    let scratch = tempfile::tempdir().unwrap();
    let nas = scratch.path().join("nas");
    fs::create_dir_all(&nas).unwrap();
    assert!(
        add_directory(scratch.path(), "lab-nas", &nas)
            .status
            .success()
    );
    let root = scratch.path().join("dev");
    let mut config: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(root.join("config.json")).unwrap()).unwrap();
    config["sites"] = serde_json::json!([
        { "kind": "gitlab", "host": "gitlab.com", "account": "sample-account",
          "group": { "id": 12 } }
    ]);
    config["storages"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "name": "drive",
            "address": { "kind": "onedrive", "folder": "abc" },
            "is_public_download": false
        }));
    config["profiles"] = serde_json::json!([{ "id": 1 }]);
    fs::write(root.join("config.json"), config.to_string()).unwrap();
    let mut secrets: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(root.join("secrets.json")).unwrap()).unwrap();
    secrets["storages"] = serde_json::json!([
        { "kind": "onedrive_token", "name": "drive", "refresh_token": "planted-refresh" }
    ]);
    fs::write(root.join("secrets.json"), secrets.to_string()).unwrap();

    let listed = run(scratch.path(), &["storage", "list"], "");
    assert!(listed.status.success(), "{listed:?}");
    assert_eq!(
        stdout_of(&listed),
        format!(
            "lab-nas · directory · {} · connected\ndrive · onedrive · needs a newer Gluono\n",
            nas.display()
        )
    );
    let shown = run(scratch.path(), &["storage", "show", "drive"], "");
    assert!(shown.status.success(), "{shown:?}");
    assert_eq!(
        stdout_of(&shown),
        "Storage: drive\nKind: onedrive\nState: needs a newer Gluono\n"
    );
    let sites = run(scratch.path(), &["repo", "site", "list"], "");
    assert_eq!(
        stdout_of(&sites),
        "gitlab.com · sample-account · kind gitlab · needs a newer Gluono\n"
    );
    let forget = run(scratch.path(), &["storage", "forget", "drive", "--yes"], "");
    assert_eq!(forget.status.code(), Some(1), "{forget:?}");
    assert_eq!(
        stderr_of(&forget),
        "Storage drive is of kind onedrive, which needs a newer Gluono.\n"
    );
    let clean = run(scratch.path(), &["storage", "clean", "drive", "--yes"], "");
    assert_eq!(clean.status.code(), Some(1), "{clean:?}");

    let other = scratch.path().join("other");
    fs::create_dir_all(&other).unwrap();
    assert!(
        add_directory(scratch.path(), "other-nas", &other)
            .status
            .success()
    );
    let after: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(root.join("config.json")).unwrap()).unwrap();
    assert_eq!(after["sites"], config["sites"]);
    assert_eq!(after["storages"][1], config["storages"][1]);
    assert_eq!(after["storages"][2]["name"], "other-nas");
    assert_eq!(after["profiles"], config["profiles"]);
    let after_secrets: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(root.join("secrets.json")).unwrap()).unwrap();
    assert_eq!(after_secrets["storages"], secrets["storages"]);
    for output in [&listed, &shown, &sites, &forget, &clean] {
        assert!(!stdout_of(output).contains("planted"));
        assert!(!stderr_of(output).contains("planted"));
    }
}
