//! Drives `gluono repo site add`, `list` and `remove` through the built program,
//! against a scratch root and the fake GitHub.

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
use std::process::{Output, Stdio};

use fakes::{
    DeviceAnswer, FAKE_ACCOUNT, FakeGithub, git, gluono_at, has_git, machine_key, run_with_input,
    stdout_lines, stored_token, write_signed_in,
};

fn run(scratch: &Path, fake: &FakeGithub, arguments: &[&str]) -> Output {
    gluono_at(scratch, fake.address())
        .arg("--dev")
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn answer(scratch: &Path, fake: &FakeGithub, arguments: &[&str], input: &str) -> Output {
    run_with_input(
        gluono_at(scratch, fake.address())
            .arg("--dev")
            .args(arguments),
        input,
    )
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

fn sites_in_config(dev_root: &Path) -> Vec<serde_json::Value> {
    let text = fs::read_to_string(dev_root.join("config.json")).unwrap();
    let config: serde_json::Value = serde_json::from_str(&text).unwrap();
    config["sites"].as_array().unwrap().clone()
}

#[test]
fn site_add_prints_the_code_waits_and_names_the_account() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    fake.state().device_answers.extend([
        DeviceAnswer::Pending,
        DeviceAnswer::SlowDown,
        DeviceAnswer::Grant,
    ]);
    let output = run(scratch.path(), &fake, &["repo", "site", "add", "github"]);
    assert!(output.status.success(), "{output:?}");
    let lines: Vec<String> = stdout_of(&output).lines().map(str::to_owned).collect();
    assert_eq!(
        lines,
        [
            format!(
                "Open {}/login/device and enter the code FAKE-1234.",
                fake.address()
            ),
            "Waiting for authorization.".to_owned(),
            "Signed in to github.com as fake-account.".to_owned(),
        ]
    );
    let dev_root = scratch.path().join("dev");
    assert_eq!(
        sites_in_config(&dev_root),
        [serde_json::json!({
            "kind": "github",
            "host": "github.com",
            "account": "fake-account",
            "scopes": ["repo", "workflow"],
        })]
    );
    assert_eq!(fake.state().asked_scope.as_deref(), Some("repo workflow"));
    let issued = fake.state().issued.clone();
    assert_eq!(stored_token(&dev_root).as_deref(), Some(issued[1].as_str()));
}

#[test]
fn a_token_that_does_not_expire_is_used_until_the_site_rejects_it() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    {
        let mut state = fake.state();
        state.is_expiring = false;
        state.device_answers.push_back(DeviceAnswer::Grant);
    }
    let added = run(scratch.path(), &fake, &["repo", "site", "add", "github"]);
    assert!(added.status.success(), "{added:?}");
    let dev_root = scratch.path().join("dev");
    let text = fs::read_to_string(dev_root.join("secrets.json")).unwrap();
    let secrets: serde_json::Value = serde_json::from_str(&text).unwrap();
    let stored = &secrets["sites"][0];
    let access = fake.state().issued[1].clone();
    assert_eq!(stored["token"], access.as_str());
    assert!(stored.get("refresh_token").is_none(), "{stored}");
    assert!(stored.get("expires_at").is_none(), "{stored}");
    let requests = fake.state().requests.len();
    let helper = run_with_input(
        gluono_at(scratch.path(), fake.address()).args(["--dev", "credential", "get"]),
        "protocol=https\nhost=github.com\n\n",
    );
    assert_eq!(
        stdout_of(&helper),
        format!("username=fake-account\npassword={access}\n")
    );
    let listed = run(scratch.path(), &fake, &["repo", "site", "list"]);
    assert_eq!(
        stdout_of(&listed),
        "github.com · fake-account · signed in\n"
    );
    assert_eq!(fake.state().requests.len(), requests);
    fake.state().access_tokens.clear();
    let rejected = run(scratch.path(), &fake, &["repo", "list"]);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert_eq!(
        stderr_of(&rejected),
        "The sign-in to github.com expired. Sign in again with gluono repo site add github.\n"
    );
    assert_eq!(stored_token(&dev_root), None);
    assert_eq!(fake.state().refresh_count, 0);
    let expired = run(scratch.path(), &fake, &["repo", "site", "list"]);
    assert_eq!(
        stdout_of(&expired),
        "github.com · fake-account · sign-in expired\n"
    );
}

/// Writes `config.json` and `secrets.json` as Gluono 0.1.0 wrote them: a
/// site with no stored scopes, a storage, a local folder and the settings.
fn write_0_1_0_machine(dev_root: &Path, access: &str) {
    fs::create_dir_all(dev_root).unwrap();
    let config = r#"{
  "version": 1,
  "sites": [
    {
      "kind": "github",
      "host": "github.com",
      "account": "fake-account"
    }
  ],
  "storages": [
    {
      "name": "lab-nas",
      "address": {
        "kind": "directory",
        "path": "/srv/lab-nas"
      }
    }
  ],
  "repositories": [
    {
      "host": "github.com",
      "name": "fake-account/atlas",
      "folder": "/work/atlas"
    }
  ],
  "clone_parent": "/work",
  "appearance": {
    "language": "zh-CN",
    "theme": "dark"
  },
  "is_start_at_login": false
}"#;
    fs::write(dev_root.join("config.json"), config).unwrap();
    let secrets = serde_json::json!({
        "version": 1,
        "machine_key": "00".repeat(32),
        "sites": [{ "host": "github.com", "account": "fake-account", "token": access }],
        "storages": [],
    });
    fs::write(
        dev_root.join("secrets.json"),
        serde_json::to_string_pretty(&secrets).unwrap(),
    )
    .unwrap();
}

/// Returns `config.json` without its sites.
fn config_beside_sites(dev_root: &Path) -> serde_json::Value {
    let text = fs::read_to_string(dev_root.join("config.json")).unwrap();
    let mut config: serde_json::Value = serde_json::from_str(&text).unwrap();
    let fields = config.as_object_mut().unwrap();
    fields.remove("sites");
    fields.remove("version");
    fields.remove("gluono");
    config
}

#[test]
fn a_0_1_0_sign_in_needs_a_new_one_for_workflow_files_and_each_sign_in_replaces_the_scopes() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    let dev_root = scratch.path().join("dev");
    fake.state().is_expiring = false;
    let (access, _) = fake.state().grant();
    write_0_1_0_machine(&dev_root, &access);
    let config_before = fs::read_to_string(dev_root.join("config.json")).unwrap();
    let secrets_before = fs::read_to_string(dev_root.join("secrets.json")).unwrap();
    let beside_before = config_beside_sites(&dev_root);
    let listed = run(scratch.path(), &fake, &["repo", "site", "list"]);
    assert!(listed.status.success(), "{listed:?}");
    assert_eq!(
        stdout_of(&listed),
        "github.com · fake-account · signed in · workflow files need a new sign-in\n"
    );
    let helper = run_with_input(
        gluono_at(scratch.path(), fake.address()).args(["--dev", "credential", "get"]),
        "protocol=https\nhost=github.com\n\n",
    );
    assert_eq!(
        stdout_of(&helper),
        format!("username=fake-account\npassword={access}\n")
    );
    assert_eq!(
        fs::read_to_string(dev_root.join("config.json")).unwrap(),
        config_before
    );
    assert_eq!(
        fs::read_to_string(dev_root.join("secrets.json")).unwrap(),
        secrets_before
    );
    {
        let mut state = fake.state();
        state.granted_scope = Some("repo".to_owned());
        state.header_scopes = Some("repo".to_owned());
        state.device_answers.push_back(DeviceAnswer::Grant);
    }
    let narrower = run(scratch.path(), &fake, &["repo", "site", "add", "github"]);
    assert!(narrower.status.success(), "{narrower:?}");
    assert_eq!(
        sites_in_config(&dev_root)[0]["scopes"],
        serde_json::json!(["repo"])
    );
    assert_eq!(config_beside_sites(&dev_root), beside_before);
    let written: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(dev_root.join("config.json")).unwrap()).unwrap();
    assert_eq!(written["gluono"], env!("CARGO_PKG_VERSION"));
    assert!(written.get("version").is_none(), "{written}");
    let listed = run(scratch.path(), &fake, &["repo", "site", "list"]);
    assert_eq!(
        stdout_of(&listed),
        "github.com · fake-account · signed in · workflow files need a new sign-in\n"
    );
    {
        let mut state = fake.state();
        state.granted_scope = Some("repo,workflow".to_owned());
        state.device_answers.push_back(DeviceAnswer::Grant);
    }
    let again = run(scratch.path(), &fake, &["repo", "site", "add", "github"]);
    assert!(again.status.success(), "{again:?}");
    assert_eq!(
        sites_in_config(&dev_root),
        [serde_json::json!({
            "kind": "github",
            "host": "github.com",
            "account": "fake-account",
            "scopes": ["repo", "workflow"],
        })]
    );
    assert_eq!(config_beside_sites(&dev_root), beside_before);
    let issued = fake.state().issued.clone();
    assert_eq!(
        stored_token(&dev_root).as_deref(),
        issued.last().map(String::as_str)
    );
    let listed = run(scratch.path(), &fake, &["repo", "site", "list"]);
    assert_eq!(
        stdout_of(&listed),
        "github.com · fake-account · signed in\n"
    );
}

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
    stdout_of(&output).lines().map(str::to_owned).collect()
}

#[test]
fn a_site_added_or_removed_after_the_init_rewrites_gluono_s_file_alone() {
    let scratch = tempfile::tempdir().unwrap();
    if !has_git() {
        return;
    }
    let fake = FakeGithub::start();
    let dev_root = scratch.path().join("dev");
    let gluono_config = dev_root.join("gluono.gitconfig");
    fake.state().device_answers.push_back(DeviceAnswer::Grant);
    let before_init = run(scratch.path(), &fake, &["repo", "site", "add", "github"]);
    assert!(before_init.status.success(), "{before_init:?}");
    assert!(!gluono_config.exists());
    let plan = run(scratch.path(), &fake, &["init", "--dry-run"]);
    assert!(plan.status.success(), "{plan:?}");
    let printed = stdout_of(&plan);
    assert!(
        printed.contains("+ [credential \"https://github.com\"]"),
        "{printed}"
    );
    for secret in [stored_token(&dev_root).unwrap(), machine_key(&dev_root)] {
        assert!(!printed.contains(&secret), "{printed}");
    }
    let removed = run(
        scratch.path(),
        &fake,
        &["repo", "site", "remove", "github.com", "--yes"],
    );
    assert!(removed.status.success(), "{removed:?}");
    assert!(!gluono_config.exists());

    let global_config = dev_root.join("gitconfig");
    fs::write(&global_config, b"[user]\n\tname = Sample\n").unwrap();
    let init = run(scratch.path(), &fake, &["init", "--yes"]);
    assert!(init.status.success(), "{init:?}");
    let after_init = fs::read(&global_config).unwrap();
    assert!(
        !fs::read_to_string(&gluono_config)
            .unwrap()
            .contains("github.com")
    );

    fake.state().device_answers.push_back(DeviceAnswer::Grant);
    let added = run(scratch.path(), &fake, &["repo", "site", "add", "github"]);
    assert!(added.status.success(), "{added:?}");
    assert_eq!(fs::read(&global_config).unwrap(), after_init);
    let origins = helper_origins(scratch.path(), &global_config, "https://github.com");
    assert_eq!(origins.len(), 2, "{origins:?}");
    assert!(origins[1].contains("gluono.gitconfig"), "{origins:?}");
    assert!(origins[1].contains("--dev credential"), "{origins:?}");
    let filled = run_with_input(
        git(scratch.path(), &global_config).args(["credential", "fill"]),
        "protocol=https\nhost=github.com\n\n",
    );
    assert!(filled.status.success(), "{filled:?}");
    let token = stored_token(&dev_root).unwrap();
    assert!(
        stdout_of(&filled).contains(&format!("password={token}\n")),
        "{filled:?}"
    );

    let removed = run(
        scratch.path(),
        &fake,
        &["repo", "site", "remove", "github.com", "--yes"],
    );
    assert!(removed.status.success(), "{removed:?}");
    assert_eq!(fs::read(&global_config).unwrap(), after_init);
    assert!(
        !fs::read_to_string(&gluono_config)
            .unwrap()
            .contains("github.com")
    );
    assert!(helper_origins(scratch.path(), &global_config, "https://github.com").is_empty());
}

#[test]
fn git_s_use_of_a_sign_in_is_switched_off_and_on_and_the_list_says_so() {
    let scratch = tempfile::tempdir().unwrap();
    if !has_git() {
        return;
    }
    let fake = FakeGithub::start();
    let dev_root = scratch.path().join("dev");
    let global_config = dev_root.join("gitconfig");
    let gluono_config = dev_root.join("gluono.gitconfig");
    fake.state().device_answers.push_back(DeviceAnswer::Grant);
    assert!(
        run(scratch.path(), &fake, &["repo", "site", "add", "github"])
            .status
            .success()
    );
    let init = run(scratch.path(), &fake, &["init", "--yes"]);
    assert!(init.status.success(), "{init:?}");
    let after_init = fs::read(&global_config).unwrap();
    assert_eq!(
        helper_origins(scratch.path(), &global_config, "https://github.com").len(),
        2
    );

    let declined = answer(
        scratch.path(),
        &fake,
        &["repo", "site", "git", "github.com", "off"],
        "n\n",
    );
    assert_eq!(declined.status.code(), Some(1), "{declined:?}");
    assert_eq!(
        stdout_of(&declined),
        format!(
            "Turn git's use of the sign-in of github.com ({FAKE_ACCOUNT}) off? [y/N] Nothing was changed.\n"
        )
    );
    assert_eq!(sites_in_config(&dev_root)[0].get("is_used_by_git"), None);

    let off = run(
        scratch.path(),
        &fake,
        &["repo", "site", "git", "github.com", "off", "--yes"],
    );
    assert!(off.status.success(), "{off:?}");
    assert_eq!(
        stdout_of(&off),
        format!("git does not use the sign-in of github.com ({FAKE_ACCOUNT}).\n")
    );
    assert_eq!(sites_in_config(&dev_root)[0]["is_used_by_git"], false);
    assert!(helper_origins(scratch.path(), &global_config, "https://github.com").is_empty());
    assert!(
        !fs::read_to_string(&gluono_config)
            .unwrap()
            .contains("github.com")
    );
    assert_eq!(fs::read(&global_config).unwrap(), after_init);
    let list = run(scratch.path(), &fake, &["repo", "site", "list"]);
    assert!(
        stdout_of(&list).ends_with(" · git does not use this sign-in\n"),
        "{list:?}"
    );
    let plan = run(scratch.path(), &fake, &["init", "--dry-run"]);
    assert_eq!(
        stdout_lines(&plan)[0],
        "This account is set up, and nothing changes."
    );

    let on = run(
        scratch.path(),
        &fake,
        &["repo", "site", "git", "github.com", "on", "--yes"],
    );
    assert!(on.status.success(), "{on:?}");
    assert_eq!(sites_in_config(&dev_root)[0].get("is_used_by_git"), None);
    assert_eq!(
        helper_origins(scratch.path(), &global_config, "https://github.com").len(),
        2
    );
    let unknown = run(
        scratch.path(),
        &fake,
        &["repo", "site", "git", "gitlab.com", "off", "--yes"],
    );
    assert_eq!(unknown.status.code(), Some(1), "{unknown:?}");
}

#[test]
fn site_add_refused_by_the_person_records_nothing() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    fake.state().device_answers.push_back(DeviceAnswer::Denied);
    let output = run(scratch.path(), &fake, &["repo", "site", "add", "github"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr_of(&output).contains("The sign-in to github.com was refused on its page."),
        "{output:?}"
    );
    assert!(sites_in_config(&scratch.path().join("dev")).is_empty());
}

#[test]
fn site_add_with_an_expired_code_records_nothing() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    fake.state().device_answers.push_back(DeviceAnswer::Expired);
    let output = run(scratch.path(), &fake, &["repo", "site", "add", "github"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr_of(&output).contains("expired before it was entered"),
        "{output:?}"
    );
    assert!(sites_in_config(&scratch.path().join("dev")).is_empty());
}

#[test]
fn site_add_of_an_unknown_kind_is_refused_with_no_request() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    let output = run(scratch.path(), &fake, &["repo", "site", "add", "gitlab"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr_of(&output).contains("no site kind named gitlab"),
        "{output:?}"
    );
    assert!(fake.state().requests.is_empty());
}

#[test]
fn site_list_prints_each_site_and_its_state() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    let empty = run(scratch.path(), &fake, &["repo", "site", "list"]);
    assert!(empty.status.success(), "{empty:?}");
    assert_eq!(
        stdout_of(&empty),
        "No site. Sign in to one with gluono repo site add github.\n"
    );
    let dev_root = scratch.path().join("dev");
    write_signed_in(&dev_root, "some-token", None, None);
    let signed_in = run(scratch.path(), &fake, &["repo", "site", "list"]);
    assert_eq!(
        stdout_of(&signed_in),
        "github.com · fake-account · signed in\n"
    );
    let secrets = dev_root.join("secrets.json");
    let mut value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&secrets).unwrap()).unwrap();
    value["sites"] = serde_json::json!([]);
    fs::write(&secrets, value.to_string()).unwrap();
    let expired = run(scratch.path(), &fake, &["repo", "site", "list"]);
    assert_eq!(
        stdout_of(&expired),
        "github.com · fake-account · sign-in expired\n"
    );
    assert!(fake.state().requests.is_empty());
}

#[test]
fn site_remove_asks_first_and_names_the_page_that_revokes_access() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    let dev_root = scratch.path().join("dev");
    write_signed_in(&dev_root, "some-token", Some("some-refresh"), Some(3600));
    let cache = dev_root.join("cache").join("sites").join("github.com.json");
    fs::create_dir_all(cache.parent().unwrap()).unwrap();
    fs::write(&cache, "{}").unwrap();

    let declined = answer(
        scratch.path(),
        &fake,
        &["repo", "site", "remove", "github.com"],
        "n\n",
    );
    assert_eq!(declined.status.code(), Some(1), "{declined:?}");
    assert_eq!(
        stdout_of(&declined),
        "Remove github.com (fake-account) and its token from this machine? [y/N] Nothing was changed.\n"
    );
    assert_eq!(sites_in_config(&dev_root).len(), 1);
    assert_eq!(stored_token(&dev_root).as_deref(), Some("some-token"));

    let closed = run(
        scratch.path(),
        &fake,
        &["repo", "site", "remove", "github.com"],
    );
    assert_eq!(closed.status.code(), Some(1), "{closed:?}");
    assert!(stdout_of(&closed).ends_with("Nothing was changed.\n"));

    let accepted = answer(
        scratch.path(),
        &fake,
        &["repo", "site", "remove", "github.com"],
        "y\n",
    );
    assert!(accepted.status.success(), "{accepted:?}");
    let text = stdout_of(&accepted);
    assert!(
        text.contains("Removed github.com and its token from this machine.\n"),
        "{text}"
    );
    assert!(
        text.contains(&format!(
            "Revoke Gluono's access to fake-account at {}/settings/connections/applications/Ov23liKdwbP389jYqFb4", // gitleaks:allow
            fake.address()
        )),
        "{text}"
    );
    assert!(sites_in_config(&dev_root).is_empty());
    assert_eq!(stored_token(&dev_root), None);
    assert!(!cache.exists());
    assert!(fake.state().requests.is_empty());
}

#[test]
fn site_remove_with_yes_asks_nothing() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    let dev_root = scratch.path().join("dev");
    write_signed_in(&dev_root, "some-token", None, None);
    let output = run(
        scratch.path(),
        &fake,
        &["repo", "site", "remove", "github.com", "--yes"],
    );
    assert!(output.status.success(), "{output:?}");
    assert!(stdout_of(&output).starts_with("Removed github.com"));
    assert!(sites_in_config(&dev_root).is_empty());
}

#[test]
fn site_remove_of_an_unknown_host_is_refused() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    let output = run(
        scratch.path(),
        &fake,
        &["repo", "site", "remove", "gitlab.com", "--yes"],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr_of(&output).contains("gitlab.com is no site of this machine."),
        "{output:?}"
    );
}
