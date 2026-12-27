//! Drives the page's routes over HTTP: the page's files, the state
//! document, its stream and each action, on a server of the library on a
//! port the system picks, against a fake GitHub, a fake S3 and directory
//! storages in a scratch directory.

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

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fakes::gitlab::{FAKE_GITLAB_ACCOUNT, FakeGitlab};
use fakes::{DeviceAnswer, FAKE_ACCOUNT, FAKE_USER_CODE, FakeGithub, FakeS3, stored_token};
use gluono::config::SiteKind;
use gluono::errors::{ProgramRunError, Refusal, ServiceRegistrationError};
use gluono::git_setup::{AccountSetup, GitConfigApplier, GitConfigRewriter};
use gluono::platforms::{
    Platform, PlatformEnvironment, QuitDelivery, Roots, ServiceRegistration, ServiceUnitPlace,
};
use gluono::service::{ControlServer, ControlServerOptions};
use gluono::sites::{SiteAddressBook, SiteAddresses};
use gluono::system::PackageManagerKind;
use reqwest::header::{CONTENT_TYPE, HOST};
use reqwest::{Client, RequestBuilder, Response, StatusCode};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const MACHINE_KEY: &str = "6c8f1d2e4b7a90c3d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c";
const S3_KEY_ID: &str = "planted-key-id-31c7";
const S3_SECRET: &str = "planted-secret-58e2";
const ADDED_SECRET: &str = "planted-added-secret-90d4";
const EXPORT_PASSPHRASE: &str = "Sample-Pass-2026";
const WAIT: Duration = Duration::from_secs(30);

/// What a machine of a test holds before its service starts.
#[derive(Default)]
struct Machine {
    /// The site's token and refresh token, when the machine is signed in to
    /// the fake.
    token: Option<(String, Option<String>)>,
    /// The storages' entries of `config.json`.
    storages: Vec<Value>,
    /// The storages' keys of `secrets.json`.
    keys: Vec<Value>,
    /// Whether `gluono init` wrote Gluono's git configuration file.
    is_initialized: bool,
    /// The fake GitLab's addresses and the pair of tokens, when the machine
    /// is signed in to it too.
    gitlab: Option<GitlabSignIn>,
}

/// A sign-in to the fake GitLab.
struct GitlabSignIn {
    api: String,
    web: String,
    access: String,
    refresh: String,
}

/// A service of the library, running on its own task.
struct Service {
    scratch: tempfile::TempDir,
    port: u16,
    client: Client,
    stop: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<io::Result<()>>>,
}

impl Service {
    /// Starts a service on a machine, with GitHub at the fake.
    async fn start(fake: &FakeGithub, machine: Machine) -> Self {
        let scratch = tempfile::tempdir().unwrap();
        Self::start_in(scratch, fake, machine).await
    }

    /// Starts a service in a scratch directory, whose `gitconfig` is the
    /// service's git configuration, under `--dev`.
    async fn start_in(scratch: tempfile::TempDir, fake: &FakeGithub, machine: Machine) -> Self {
        Self::start_with(scratch, fake, machine, system_platform().into(), true).await
    }

    /// Starts a service in a scratch directory on a platform, under `--dev`
    /// or as an installed service.
    async fn start_with(
        scratch: tempfile::TempDir,
        fake: &FakeGithub,
        machine: Machine,
        platform: Arc<dyn Platform>,
        is_dev: bool,
    ) -> Self {
        let config_root = scratch.path().join("config");
        let gluono_config = config_root.join("gluono.gitconfig");
        if machine.is_initialized {
            fs::create_dir_all(&config_root).unwrap();
            fs::write(&gluono_config, "# initialized\n").unwrap();
        }
        let mut site_addresses = SiteAddressBook::new().with(
            SiteKind::Github,
            SiteAddresses {
                api: fake.address().to_owned(),
                web: fake.address().to_owned(),
            },
        );
        if let Some(gitlab) = &machine.gitlab {
            site_addresses = site_addresses.with(
                SiteKind::Gitlab,
                SiteAddresses {
                    api: gitlab.api.clone(),
                    web: gitlab.web.clone(),
                },
            );
        }
        write_machine(&config_root, machine);
        let applier = GitConfigApplier::new(
            scratch.path().join("gitconfig"),
            gluono_config.clone(),
            &gluono_config.to_string_lossy(),
        );
        let server = ControlServer::bind(ControlServerOptions {
            named_port: 0,
            spare_ports: Vec::new(),
            config_root: scratch.path().join("config"),
            state_root: scratch.path().join("state"),
            cache_root: scratch.path().join("cache"),
            platform,
            git_global_config: Some(scratch.path().join("gitconfig")),
            site_addresses: Some(site_addresses),
            is_dev,
            stop_grace: Duration::from_secs(10),
            purge_interval: Duration::from_secs(24 * 3600),
            is_log_on_stderr: false,
            account_setup: Some(AccountSetup {
                rewriter: GitConfigRewriter {
                    applier,
                    helper_command: "gluono-test credential".to_owned(),
                },
                program: None,
            }),
            known_hosts: None,
        })
        .await
        .unwrap();
        let port = server.port();
        let (stop, stop_receiver) = oneshot::channel::<()>();
        let task = tokio::spawn(server.run(async move {
            let _ = stop_receiver.await;
        }));
        Self {
            scratch,
            port,
            client: Client::builder().no_proxy().build().unwrap(),
            stop: Some(stop),
            task: Some(task),
        }
    }

    fn path(&self) -> &Path {
        self.scratch.path()
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn with_key(&self, request: RequestBuilder) -> RequestBuilder {
        request.basic_auth("gluono", Some(MACHINE_KEY))
    }

    /// Returns the state document.
    async fn state(&self) -> Value {
        let response = self
            .with_key(self.client.get(self.url("/api/state")))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        json_of(response).await
    }

    /// Asks an action and returns the answer's status and body.
    async fn ask(&self, action: &str, parameters: Value) -> (StatusCode, Value) {
        let response = self
            .with_key(
                self.client
                    .post(self.url(&format!("/api/actions/{action}"))),
            )
            .header(CONTENT_TYPE, "application/json")
            .body(parameters.to_string())
            .send()
            .await
            .unwrap();
        let status = response.status();
        (status, json_of(response).await)
    }

    /// Asks an action the service takes and returns the document it answers.
    async fn ask_ok(&self, action: &str, parameters: Value) -> Value {
        let (status, body) = self.ask(action, parameters).await;
        assert_eq!(status, StatusCode::OK, "{action}: {body}");
        body
    }

    /// Asks an action the service refuses and returns the answer's code.
    async fn ask_refused(&self, action: &str, parameters: Value, status: StatusCode) -> String {
        let (answered, body) = self.ask(action, parameters).await;
        assert_eq!(answered, status, "{action}: {body}");
        assert!(body["parameters"].is_object(), "{action}: {body}");
        body["code"].as_str().unwrap().to_owned()
    }

    /// Opens the stream of state documents.
    async fn events(&self) -> Events {
        let response = self
            .with_key(self.client.get(self.url("/api/events")))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[CONTENT_TYPE], "text/event-stream");
        Events {
            response,
            text: String::new(),
        }
    }

    /// Reads the stream until a document passes a check, and returns it.
    async fn wait_for(&self, check: impl Fn(&Value) -> bool) -> Value {
        let mut events = self.events().await;
        let deadline = Instant::now() + WAIT;
        loop {
            let document = events.next(deadline).await;
            if check(&document) {
                return document;
            }
        }
    }

    /// Reads the stream until a document passes a check, failing the test
    /// when a repository's job shows no progress for `WAIT`.
    async fn wait_for_job(&self, full_name: &str, check: impl Fn(&Value) -> bool) -> Value {
        let mut events = self.events().await;
        let mut progress = JobProgress::new();
        loop {
            let document = events.next(progress.deadline).await;
            if check(&document) {
                return document;
            }
            progress.read(&document, full_name);
        }
    }

    /// Stops the service and returns the text of its log.
    async fn stop(mut self) -> String {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(task) = self.task.take() {
            task.await.unwrap().unwrap();
        }
        fs::read_to_string(self.path().join("state").join("service.log")).unwrap()
    }
}

/// The platform of this system, with the account Windows names the owner
/// of `secrets.json` by.
fn system_platform() -> Box<dyn Platform> {
    gluono::platforms::current(PlatformEnvironment {
        ..PlatformEnvironment::default()
    })
}

/// The system's platform with a service manager of its own: the
/// registration and its start at login are fields, and a manager that fails
/// refuses with `service_manager_missing`.
struct FakeManagerPlatform {
    system: Box<dyn Platform>,
    registration: Mutex<ServiceRegistration>,
    unit: Mutex<Option<String>>,
    is_failing: bool,
}

impl Platform for FakeManagerPlatform {
    fn roots(&self) -> Result<Roots, Refusal> {
        self.system.roots()
    }

    fn create_owner_only(&self, path: &Path) -> io::Result<fs::File> {
        self.system.create_owner_only(path)
    }

    fn package_managers(&self) -> &'static [PackageManagerKind] {
        self.system.package_managers()
    }

    fn is_sudo_needed(&self) -> bool {
        self.system.is_sudo_needed()
    }

    fn git_path_text(&self, path: &Path) -> Option<String> {
        self.system.git_path_text(path)
    }

    fn service_unit_place(&self) -> Result<ServiceUnitPlace, Refusal> {
        self.system.service_unit_place()
    }

    fn render_service_unit(&self, program: &Path) -> Result<String, Refusal> {
        self.system.render_service_unit(program)
    }

    fn service_registration(&self) -> Result<ServiceRegistration, ServiceRegistrationError> {
        Ok(*self.registration.lock().unwrap())
    }

    fn register_service(&self, unit: &str) -> Result<(), ServiceRegistrationError> {
        self.registration.lock().unwrap().is_registered = true;
        *self.unit.lock().unwrap() = Some(unit.to_owned());
        Ok(())
    }

    fn unregister_service(&self, _service_port: u16) -> Result<(), ServiceRegistrationError> {
        *self.registration.lock().unwrap() = ServiceRegistration::absent();
        *self.unit.lock().unwrap() = None;
        Ok(())
    }

    fn service_unit_text(&self) -> Result<Option<String>, ServiceRegistrationError> {
        Ok(self.unit.lock().unwrap().clone())
    }

    fn start_at_login_place(&self) -> Result<String, ServiceRegistrationError> {
        Ok("fake-manager/gluono.service".to_owned())
    }

    fn set_service_start_at_login(
        &self,
        is_start_at_login: bool,
    ) -> Result<(), ServiceRegistrationError> {
        if self.is_failing {
            return Err(Refusal::service_manager_missing("systemd").into());
        }
        self.registration.lock().unwrap().is_start_at_login = is_start_at_login;
        Ok(())
    }

    fn start_service(&self) -> Result<bool, ServiceRegistrationError> {
        Ok(false)
    }

    fn open_files(&self, files: &[PathBuf]) -> BTreeSet<PathBuf> {
        self.system.open_files(files)
    }

    fn check_service_manager(&self) -> Result<(), ServiceRegistrationError> {
        Ok(())
    }

    fn stop_service_process(&self, _port: u16) -> Result<(), ProgramRunError> {
        Ok(())
    }

    fn request_quit(&self, _process: u32) -> QuitDelivery {
        QuitDelivery::Unreachable
    }

    fn start_detached(
        &self,
        program: &Path,
        arguments: &[&OsStr],
        environment: &[(&str, &OsStr)],
    ) -> Result<Child, ProgramRunError> {
        self.system.start_detached(program, arguments, environment)
    }
}

/// The stream of state documents of one request.
struct Events {
    response: Response,
    text: String,
}

impl Events {
    /// Returns the next document, failing the test past a deadline.
    async fn next(&mut self, deadline: Instant) -> Value {
        loop {
            while let Some(end) = self.text.find("\n\n") {
                let event: String = self.text.drain(..end + 2).collect();
                if let Some(data) = event.lines().find_map(|line| line.strip_prefix("data: ")) {
                    assert!(event.starts_with("event: state\n"), "{event}");
                    return serde_json::from_str(data).unwrap();
                }
            }
            let left = deadline
                .checked_duration_since(Instant::now())
                .expect("no document passed the check in time");
            let chunk = tokio::time::timeout(left, self.response.chunk())
                .await
                .expect("no document passed the check in time")
                .unwrap()
                .expect("the stream ended");
            self.text.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    }
}

/// The last progress a repository's job showed, and the deadline of its
/// next progress.
struct JobProgress {
    shown: Value,
    deadline: Instant,
}

impl JobProgress {
    fn new() -> Self {
        Self {
            shown: Value::Null,
            deadline: Instant::now() + WAIT,
        }
    }

    /// Moves the deadline when a document shows a new job, a new step, a
    /// count that rose or the job's end.
    fn read(&mut self, document: &Value, full_name: &str) {
        let job = &row(document, full_name)["job"];
        let transfer = &job["transfer"];
        let shown = json!([
            job["kind"],
            job["step"],
            transfer["objects"],
            transfer["bytes"]
        ]);
        if shown != self.shown {
            self.shown = shown;
            self.deadline = Instant::now() + WAIT;
        }
    }
}

async fn json_of(response: Response) -> Value {
    let text = response.text().await.unwrap();
    serde_json::from_str(&text).unwrap_or(Value::String(text))
}

/// Writes `config.json` and `secrets.json` of a machine.
fn write_machine(config_root: &Path, machine: Machine) {
    fs::create_dir_all(config_root).unwrap();
    let mut sites = match &machine.token {
        Some(_) => json!([{ "kind": "github", "host": "github.com", "account": FAKE_ACCOUNT }]),
        None => json!([]),
    };
    let mut tokens = match machine.token {
        Some((access, refresh)) => {
            let mut token = json!({
                "host": "github.com",
                "account": FAKE_ACCOUNT,
                "token": access,
            });
            if let Some(refresh) = refresh {
                token["refresh_token"] = refresh.into();
                token["expires_at"] = (fakes::unix_now() + 3600).into();
            }
            json!([token])
        }
        None => json!([]),
    };
    if let Some(gitlab) = &machine.gitlab {
        sites.as_array_mut().unwrap().push(json!({
            "kind": "gitlab", "host": "gitlab.com", "account": FAKE_GITLAB_ACCOUNT,
            "scopes": ["api", "read_user", "read_repository", "write_repository"],
        }));
        tokens.as_array_mut().unwrap().push(json!({
            "host": "gitlab.com", "account": FAKE_GITLAB_ACCOUNT, "token": gitlab.access,
            "refresh_token": gitlab.refresh, "expires_at": fakes::unix_now() + 7200,
        }));
    }
    let config = json!({
        "gluono": env!("CARGO_PKG_VERSION"),
        "sites": sites,
        "storages": machine.storages,
        "repositories": [],
        "appearance": { "language": "en", "theme": "system" },
        "is_start_at_login": false,
    });
    let secrets = json!({
        "gluono": env!("CARGO_PKG_VERSION"),
        "machine_key": MACHINE_KEY,
        "sites": tokens,
        "storages": machine.keys,
    });
    fs::write(config_root.join("config.json"), config.to_string()).unwrap();
    fs::write(config_root.join("secrets.json"), secrets.to_string()).unwrap();
}

fn directory_storage(name: &str, path: &Path) -> Value {
    json!({ "name": name, "address": { "kind": "directory", "path": path } })
}

/// Returns the row of a repository of the document's one site.
fn row<'a>(document: &'a Value, full_name: &str) -> &'a Value {
    document["sites"][0]["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|repository| repository["full_name"] == full_name)
        .unwrap_or(&Value::Null)
}

/// Returns a storage's entry of the document.
fn storage<'a>(document: &'a Value, name: &str) -> &'a Value {
    document["storages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|storage| storage["name"] == name)
        .unwrap_or(&Value::Null)
}

/// Returns whether git and git-lfs are installed.
fn has_git_lfs() -> bool {
    fakes::has_git()
        && Command::new("git")
            .args(["lfs", "version"])
            .output()
            .is_ok_and(|output| output.status.success())
}

/// Runs git in a folder with the scratch's git configuration.
fn run_git(scratch: &Path, folder: &Path, arguments: &[&str]) {
    let output = fakes::git(scratch, &scratch.join("gitconfig"))
        .current_dir(folder)
        .args(arguments)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_page_s_files_need_no_key_and_the_api_needs_one() {
    let fake = FakeGithub::start();
    let service = Service::start(&fake, Machine::default()).await;
    for (path, content_type) in [
        ("/", "text/html; charset=utf-8"),
        ("/app.js", "text/javascript; charset=utf-8"),
        ("/bridge.js", "text/javascript; charset=utf-8"),
        ("/style.css", "text/css; charset=utf-8"),
    ] {
        let response = service.client.get(service.url(path)).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let headers = response.headers();
        assert_eq!(headers[CONTENT_TYPE], content_type, "{path}");
        assert_eq!(headers["cache-control"], "no-store", "{path}");
        assert_eq!(headers["x-content-type-options"], "nosniff", "{path}");
        assert!(
            headers["content-security-policy"]
                .to_str()
                .unwrap()
                .starts_with("default-src 'self'"),
            "{path}"
        );
    }
    let page = service
        .client
        .get(service.url("/"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(
        page.contains(r#""zh-CN":{"#),
        "the catalogs are in the page"
    );
    for path in ["/api/state", "/api/events"] {
        let response = service.client.get(service.url(path)).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
        let response = service
            .client
            .get(service.url(path))
            .basic_auth("gluono", Some("00".repeat(32)))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
    }
    let response = service
        .client
        .post(service.url("/api/actions/set_theme"))
        .body(json!({ "theme": "dark" }).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let response = service
        .client
        .get(service.url("/"))
        .header(HOST, "evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let response = service
        .client
        .get(service.url("/index.html"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let document = service.state().await;
    assert_eq!(document["machine"]["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(document["machine"]["language"], "en");
    assert_eq!(document["machine"]["is_start_at_login"], false);
    assert_eq!(document["sign_in"], Value::Null);
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_stream_sends_the_document_at_once_and_each_change_after() {
    let fake = FakeGithub::start();
    let service = Service::start(&fake, Machine::default()).await;
    let mut events = service.events().await;
    let first = events.next(Instant::now() + Duration::from_secs(5)).await;
    assert_eq!(first["machine"]["theme"], "system");
    let mut revision = first["revision"].as_u64().unwrap();
    assert!(revision >= 1);
    let answer = service
        .ask_ok("set_theme", json!({ "theme": "dark" }))
        .await;
    assert_eq!(answer["machine"]["theme"], "dark");
    assert!(answer["revision"].as_u64().unwrap() > revision);
    let deadline = Instant::now() + WAIT;
    for (field, value) in [("theme", "dark"), ("language", "zh-CN")] {
        if field == "language" {
            service
                .ask_ok("set_language", json!({ "language": value }))
                .await;
        }
        loop {
            let document = events.next(deadline).await;
            let next = document["revision"].as_u64().unwrap();
            assert!(next > revision, "{next} after {revision}");
            revision = next;
            if document["machine"][field] == value {
                break;
            }
        }
    }
    let config = fs::read_to_string(service.path().join("config").join("config.json")).unwrap();
    let config: Value = serde_json::from_str(&config).unwrap();
    assert_eq!(
        config["appearance"],
        json!({ "language": "zh-CN", "theme": "dark" })
    );
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_of_config_json_from_elsewhere_reaches_the_stream() {
    let fake = FakeGithub::start();
    let service = Service::start(&fake, Machine::default()).await;
    let mut events = service.events().await;
    let deadline = Instant::now() + WAIT;
    events.next(deadline).await;
    let file = service.path().join("config").join("config.json");
    let mut config: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    config["appearance"]["theme"] = json!("light");
    fs::write(&file, config.to_string()).unwrap();
    loop {
        if events.next(deadline).await["machine"]["theme"] == "light" {
            break;
        }
    }
    service.stop().await;
}

/// Signs a service in to the fake and waits for the site's row.
async fn sign_in_to_the_fake(service: &Service, fake: &FakeGithub) {
    service.ask_ok("sign_in", json!({ "kind": "github" })).await;
    service
        .wait_for(|document| document["sign_in"]["user_code"] == FAKE_USER_CODE)
        .await;
    fake.state().device_answers.push_back(DeviceAnswer::Grant);
    service
        .wait_for(|document| document["sign_in"].is_null() && document["sites"][0]["state"] == "ok")
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_service_writes_the_git_file_an_older_gluono_wrote_again_at_its_start() {
    let fake = FakeGithub::start();
    let machine = Machine {
        token: Some(fake.state().grant()),
        is_initialized: true,
        ..Machine::default()
    };
    let service = Service::start(&fake, machine).await;
    let text = fs::read_to_string(service.path().join("config/gluono.gitconfig")).unwrap();
    assert!(
        text.starts_with(
            "# Gluono's git configuration. Gluono rewrites this file, and `gluono deinit` \
             deletes it.\n"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "[credential \"https://github.com\"]\n\thelper =\n\thelper = gluono-test credential\n"
        ),
        "{text}"
    );
    assert!(!service.path().join("gitconfig").exists());
    service.stop().await;

    let fake = FakeGithub::start();
    let machine = Machine {
        token: Some(fake.state().grant()),
        ..Machine::default()
    };
    let service = Service::start(&fake, machine).await;
    assert!(!service.path().join("config/gluono.gitconfig").exists());
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn git_s_use_of_a_sign_in_is_switched_off_and_on_and_the_git_file_follows() {
    let fake = FakeGithub::start();
    let machine = Machine {
        token: Some(fake.state().grant()),
        is_initialized: true,
        ..Machine::default()
    };
    let service = Service::start(&fake, machine).await;
    let gluono_config = service.path().join("config/gluono.gitconfig");
    let site_lines = || {
        let text = fs::read_to_string(&gluono_config).unwrap();
        (
            text.contains("[credential \"https://github.com\"]"),
            text.contains("insteadOf = git@github.com:"),
        )
    };
    assert_eq!(site_lines(), (true, true));
    let shown = service.state().await;
    assert_eq!(shown["sites"][0]["is_used_by_git"], true, "{shown}");
    service
        .ask_ok(
            "set_site_used_by_git",
            json!({ "host": "github.com", "is_on": false }),
        )
        .await;
    assert_eq!(site_lines(), (false, false));
    let off = service
        .wait_for(|document| document["sites"][0]["is_used_by_git"] == false)
        .await;
    assert_eq!(off["sites"][0]["state"], "ok");
    let config = fs::read_to_string(service.path().join("config/config.json")).unwrap();
    assert!(config.contains("\"is_used_by_git\": false"), "{config}");
    service
        .ask_ok(
            "set_site_used_by_git",
            json!({ "host": "github.com", "is_on": true }),
        )
        .await;
    assert_eq!(site_lines(), (true, true));
    let config = fs::read_to_string(service.path().join("config/config.json")).unwrap();
    assert!(!config.contains("is_used_by_git"), "{config}");
    assert_eq!(
        service
            .ask_refused(
                "set_site_used_by_git",
                json!({ "host": "gitlab.com", "is_on": false }),
                StatusCode::NOT_FOUND,
            )
            .await,
        "site_unknown"
    );
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_sign_in_to_a_listed_site_replaces_its_token_and_scopes_and_adds_no_site() {
    let fake = FakeGithub::start();
    {
        let mut state = fake.state();
        state.granted_scope = Some("repo".to_owned());
        state.header_scopes = Some("repo".to_owned());
    }
    let service = Service::start(&fake, Machine::default()).await;
    sign_in_to_the_fake(&service, &fake).await;
    service
        .wait_for(|document| document["sites"][0]["is_workflow_scope_missing"] == true)
        .await;
    let config_root = service.path().join("config");
    let first = stored_token(&config_root).unwrap();
    {
        let mut state = fake.state();
        state.granted_scope = Some("repo,workflow".to_owned());
        state.header_scopes = Some("repo, workflow".to_owned());
    }
    service.ask_ok("sign_in", json!({ "kind": "github" })).await;
    service
        .wait_for(|document| document["sign_in"]["user_code"] == FAKE_USER_CODE)
        .await;
    fake.state().device_answers.push_back(DeviceAnswer::Grant);
    let document = service
        .wait_for(|document| {
            document["sign_in"].is_null()
                && document["sites"][0]["is_workflow_scope_missing"] == false
        })
        .await;
    assert_eq!(document["sites"].as_array().unwrap().len(), 1);
    assert_eq!(document["sites"][0]["account"], FAKE_ACCOUNT);
    assert_eq!(document["sites"][0]["state"], "ok");
    let second = stored_token(&config_root).unwrap();
    assert_ne!(second, first);
    assert!(fake.state().access_tokens.contains(&second));
    let config: Value =
        serde_json::from_str(&fs::read_to_string(config_root.join("config.json")).unwrap())
            .unwrap();
    assert_eq!(config["sites"].as_array().unwrap().len(), 1);
    assert_eq!(config["sites"][0]["scopes"], json!(["repo", "workflow"]));
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_after_the_init_rewrites_gluono_s_git_file_alone() {
    let fake = FakeGithub::start();
    let machine = Machine {
        is_initialized: true,
        ..Machine::default()
    };
    let service = Service::start(&fake, machine).await;
    let person_config = service.path().join("gitconfig");
    fs::write(&person_config, b"[user]\n\tname = Sample\n").unwrap();
    sign_in_to_the_fake(&service, &fake).await;
    let text = fs::read_to_string(service.path().join("config/gluono.gitconfig")).unwrap();
    assert!(
        text.contains("[credential \"https://github.com\"]"),
        "{text}"
    );
    assert!(
        text.contains("\thelper = gluono-test credential\n"),
        "{text}"
    );
    assert_eq!(
        fs::read(&person_config).unwrap(),
        b"[user]\n\tname = Sample\n"
    );
    service.stop().await;

    let fake = FakeGithub::start();
    let service = Service::start(&fake, Machine::default()).await;
    sign_in_to_the_fake(&service, &fake).await;
    assert!(!service.path().join("config/gluono.gitconfig").exists());
    assert!(!service.path().join("gitconfig").exists());
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_is_in_the_answer_and_a_second_request_is_dropped() {
    let fake = FakeGithub::start();
    let service = Service::start(&fake, Machine::default()).await;
    let answer = service.ask_ok("sign_in", json!({ "kind": "github" })).await;
    assert_eq!(answer["sign_in"]["is_running"], true);
    assert_eq!(answer["sign_in"]["kind"], "github");
    let second = service.ask_ok("sign_in", json!({ "kind": "github" })).await;
    assert_eq!(second["sign_in"]["is_running"], true);
    let shown = service
        .wait_for(|document| document["sign_in"]["user_code"] == FAKE_USER_CODE)
        .await;
    assert_eq!(
        shown["sign_in"]["address"],
        format!("{}/login/device", fake.address())
    );
    assert_eq!(fake.state().count_of("POST /login/device/code"), 1);
    fake.state().device_answers.push_back(DeviceAnswer::Grant);
    let signed_in = service
        .wait_for(|document| {
            document["sign_in"].is_null()
                && document["sites"][0]["repositories"]
                    .as_array()
                    .is_some_and(|repositories| repositories.len() == 5)
        })
        .await;
    let site = &signed_in["sites"][0];
    assert_eq!(site["host"], "github.com");
    assert_eq!(site["account"], FAKE_ACCOUNT);
    assert_eq!(site["state"], "ok");
    assert_eq!(fake.state().count_of("POST /login/device/code"), 1);
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_and_a_cancelled_sign_in_end_in_the_document() {
    let fake = FakeGithub::start();
    let service = Service::start(&fake, Machine::default()).await;
    fake.state().device_answers.push_back(DeviceAnswer::Denied);
    service.ask_ok("sign_in", json!({ "kind": "github" })).await;
    let refused = service
        .wait_for(|document| document["sign_in"]["is_running"] == false)
        .await;
    assert_eq!(refused["sign_in"]["failure"]["code"], "sign_in_denied");
    let answer = service.ask_ok("sign_in", json!({ "kind": "github" })).await;
    assert_eq!(answer["sign_in"]["is_running"], true);
    assert_eq!(answer["sign_in"]["failure"], Value::Null);
    let answer = service.ask_ok("cancel_sign_in", json!({})).await;
    assert_eq!(answer["sign_in"], Value::Null);
    assert!(answer["sites"].as_array().unwrap().is_empty());
    service.stop().await;
}

/// Returns whether the document's one site has its five repositories and
/// no refresh running.
fn is_listed(document: &Value) -> bool {
    let site = &document["sites"][0];
    site["job"].is_null()
        && site["repositories"]
            .as_array()
            .is_some_and(|repositories| repositories.len() == 5)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_whose_sign_in_ends_keeps_its_rows_and_gets_no_request() {
    let fake = FakeGithub::start();
    let token = fake.state().grant();
    let machine = Machine {
        token: Some(token),
        ..Machine::default()
    };
    let service = Service::start(&fake, machine).await;
    let first = service.wait_for(is_listed).await;
    assert_eq!(first["sites"][0]["state"], "ok");
    let fetched_at = first["sites"][0]["fetched_at"].clone();
    assert!(fetched_at.is_u64(), "{first}");
    {
        let mut state = fake.state();
        state.access_tokens.clear();
        state.is_refresh_refused = true;
    }
    service.ask_ok("refresh_repositories", json!({})).await;
    let expired = service
        .wait_for(|document| {
            document["sites"][0]["state"] == "sign_in_expired" && is_listed(document)
        })
        .await;
    let site = &expired["sites"][0];
    assert_eq!(site["fetched_at"], fetched_at);
    assert_eq!(site["failure"], Value::Null);
    assert_eq!(fake.state().refresh_count, 1);

    let requests = fake.state().requests.len();
    let answer = service.ask_ok("refresh_repositories", json!({})).await;
    assert_eq!(answer["sites"][0]["job"], Value::Null);
    assert_eq!(answer["sites"][0]["state"], "sign_in_expired");
    let document = service.state().await;
    assert!(is_listed(&document), "{document}");
    assert_eq!(document["sites"][0]["fetched_at"], fetched_at);
    assert_eq!(fake.state().requests.len(), requests);

    let folder = service.path().join("lantern");
    fs::create_dir_all(&folder).unwrap();
    let config_path = service.path().join("config").join("config.json");
    let mut config: Value =
        serde_json::from_str(&fs::read_to_string(&config_path).unwrap()).unwrap();
    config["repositories"] = json!([
        { "host": "github.com", "name": "fake-account/lantern", "folder": folder }
    ]);
    fs::write(&config_path, config.to_string()).unwrap();
    let parent = service.path().to_path_buf();
    let code = service
        .ask_refused(
            "clone_repository",
            json!({ "host": "github.com", "repository": "fake-account/atlas", "parent": parent }),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert_eq!(code, "sign_in_expired");
    assert!(!parent.join("atlas").exists());
    let code = service
        .ask_refused(
            "configure_lfs",
            json!({
                "host": "github.com", "repository": "fake-account/lantern", "storage": null,
                "is_site_lfs": true, "patterns": ["*.bin"], "is_convert": false,
                "is_push": true, "message": null,
            }),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert_eq!(code, "sign_in_expired");
    assert!(!folder.join(".gitattributes").exists());
    assert_eq!(fake.state().requests.len(), requests);

    fake.state().is_refresh_refused = false;
    fake.state().device_answers.push_back(DeviceAnswer::Grant);
    service.ask_ok("sign_in", json!({ "kind": "github" })).await;
    let signed_in = service
        .wait_for(|document| {
            document["sites"][0]["state"] == "ok"
                && document["sign_in"].is_null()
                && is_listed(document)
                && fake.state().count_of("GET /user/repos") >= 2
        })
        .await;
    assert_eq!(signed_in["sites"][0]["failure"], Value::Null);
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unreachable_site_keeps_its_sign_in_and_shows_its_failure() {
    let fake = FakeGithub::start();
    let token = fake.state().grant();
    let machine = Machine {
        token: Some(token),
        ..Machine::default()
    };
    let service = Service::start(&fake, machine).await;
    service.wait_for(is_listed).await;
    fake.state().is_offline = true;
    service.ask_ok("refresh_repositories", json!({})).await;
    let failed = service
        .wait_for(|document| is_listed(document) && !document["sites"][0]["failure"].is_null())
        .await;
    let site = &failed["sites"][0];
    assert_eq!(site["state"], "ok");
    assert_eq!(site["failure"]["code"], "site_unreachable");
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn each_refusal_is_its_code_and_its_status() {
    let fake = FakeGithub::start();
    let token = fake.state().grant();
    let scratch = tempfile::tempdir().unwrap();
    let nas = scratch.path().join("nas");
    fs::create_dir_all(&nas).unwrap();
    let plain = scratch.path().join("plain");
    fs::create_dir_all(&plain).unwrap();
    let machine = Machine {
        token: Some(token),
        storages: vec![directory_storage("lab-nas", &nas)],
        ..Machine::default()
    };
    let service = Service::start_in(scratch, &fake, machine).await;
    let unprocessable = StatusCode::UNPROCESSABLE_ENTITY;
    let cases = [
        (
            "open_door",
            json!({}),
            StatusCode::NOT_FOUND,
            "action_unknown",
        ),
        (
            "set_theme",
            json!({ "theme": "purple" }),
            unprocessable,
            "action_invalid",
        ),
        (
            "set_theme",
            json!({ "theme": "dark", "x": 1 }),
            unprocessable,
            "action_invalid",
        ),
        ("plan_clean", json!({}), unprocessable, "action_invalid"),
        (
            "plan_clean",
            json!({ "storage": "nope" }),
            StatusCode::NOT_FOUND,
            "storage_unknown",
        ),
        (
            "clean_storage",
            json!({ "storage": "nope" }),
            StatusCode::NOT_FOUND,
            "storage_unknown",
        ),
        ("plan_purge", json!({}), unprocessable, "action_invalid"),
        (
            "plan_purge",
            json!({ "storage": "nope" }),
            StatusCode::NOT_FOUND,
            "storage_unknown",
        ),
        (
            "purge_storage",
            json!({ "storage": "nope" }),
            StatusCode::NOT_FOUND,
            "storage_unknown",
        ),
        (
            "forget_storage",
            json!({ "storage": "nope" }),
            StatusCode::NOT_FOUND,
            "storage_unknown",
        ),
        (
            "sign_in",
            json!({ "kind": "gitea" }),
            StatusCode::NOT_FOUND,
            "site_kind_unknown",
        ),
        (
            "clone_repository",
            json!({ "host": "gitlab.com", "repository": "a/b", "parent": plain }),
            StatusCode::NOT_FOUND,
            "site_unknown",
        ),
        (
            "continue_clone",
            json!({ "host": "gitlab.com", "repository": "a/b" }),
            StatusCode::NOT_FOUND,
            "site_unknown",
        ),
        (
            "continue_clone",
            json!({ "host": "github.com", "repository": "fake-account/atlas" }),
            StatusCode::NOT_FOUND,
            "repository_unknown",
        ),
        (
            "configure_lfs",
            json!({
                "host": "github.com", "repository": "fake-account/atlas", "storage": "lab-nas",
                "is_site_lfs": false, "patterns": ["*.bin"], "is_convert": false,
                "is_push": false, "message": null,
            }),
            StatusCode::NOT_FOUND,
            "repository_unknown",
        ),
        (
            "add_storage",
            json!({ "provider": "tape" }),
            unprocessable,
            "storage_field_invalid",
        ),
        (
            "add_storage",
            json!({ "provider": "directory", "path": nas, "name": "lab-nas" }),
            unprocessable,
            "storage_name_taken",
        ),
        (
            "add_storage",
            json!({ "provider": "minio", "endpoint": "http://127.0.0.1:9", "bucket": "gluono" }),
            unprocessable,
            "storage_field_missing",
        ),
        (
            "add_storage",
            json!({ "provider": "google_drive", "folder": "Gluono" }),
            unprocessable,
            "drive_sign_in_missing",
        ),
        (
            "add_storage",
            json!({ "provider": "google_drive", "folder": "a/b" }),
            unprocessable,
            "storage_field_invalid",
        ),
        (
            "add_storage",
            json!({ "provider": "google_drive", "bucket": "b" }),
            unprocessable,
            "storage_field_invalid",
        ),
        (
            "add_storage",
            json!({ "provider": "directory", "path": nas, "folder": "f" }),
            unprocessable,
            "storage_field_invalid",
        ),
        (
            "sign_in",
            json!({ "kind": "github", "storage": "lab-nas" }),
            unprocessable,
            "action_invalid",
        ),
        (
            "set_start_at_login",
            json!({ "is_on": true }),
            unprocessable,
            "service_not_registered",
        ),
    ];
    for (action, parameters, status, code) in cases {
        let answered = service.ask_refused(action, parameters, status).await;
        assert_eq!(answered, code, "{action}");
    }
    let drive_code = if gluono::backends::GoogleClient::compiled().is_none() {
        "drive_client_missing"
    } else {
        "storage_field_invalid"
    };
    let answered = service
        .ask_refused(
            "sign_in",
            json!({ "kind": "google_drive", "storage": "lab-nas" }),
            unprocessable,
        )
        .await;
    assert_eq!(answered, drive_code);
    let response = service
        .with_key(service.client.post(service.url("/api/actions/set_theme")))
        .body("{")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), unprocessable);
    assert_eq!(json_of(response).await["code"], "action_invalid");
    let document = service.state().await;
    assert_eq!(
        document["machine"]["failure"]["code"],
        "service_not_registered"
    );
    assert_eq!(document["machine"]["is_start_at_login"], false);
    service
        .wait_for(|document| row(document, "fake-account/press-kit").is_object())
        .await;
    let code = service
        .ask_refused(
            "choose_local_folder",
            json!({ "host": "github.com", "repository": "fake-account/press-kit", "folder": plain }),
            unprocessable,
        )
        .await;
    assert_eq!(code, "folder_not_repository");
    let document = service.state().await;
    let failure = &row(&document, "fake-account/press-kit")["failure"];
    assert_eq!(failure["code"], "folder_not_repository");
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recorded_folder_gone_from_disk_shows_the_site_s_state_and_refuses_a_configure() {
    if !fakes::has_git() {
        return;
    }
    let fake = FakeGithub::start();
    fake.add_file(
        "fake-account/press-kit",
        "assets/.gitattributes",
        "*.psd filter=lfs\n",
    );
    fake.add_pointer("fake-account/press-kit", "assets/cover.psd", "cover", true);
    let token = fake.state().grant();
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().to_path_buf();
    fs::write(root.join("gitconfig"), "").unwrap();
    let folder = root.join("press-kit");
    fs::create_dir_all(&folder).unwrap();
    run_git(&root, &folder, &["init", "-q"]);
    run_git(
        &root,
        &folder,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/fake-account/press-kit.git",
        ],
    );
    let machine = Machine {
        token: Some(token),
        ..Machine::default()
    };
    let service = Service::start_in(scratch, &fake, machine).await;
    service
        .wait_for(|document| row(document, "fake-account/press-kit").is_object())
        .await;
    let chosen =
        json!({ "host": "github.com", "repository": "fake-account/press-kit", "folder": folder });
    let answer = service.ask_ok("choose_local_folder", chosen).await;
    assert_eq!(row(&answer, "fake-account/press-kit")["lfs"], "none");
    remove_folder_when_free(&folder).await;
    service.ask_ok("refresh_repositories", json!({})).await;
    let missing = service
        .wait_for(|document| {
            let press_kit = row(document, "fake-account/press-kit");
            press_kit["job"].is_null() && press_kit["failure"]["code"] == "folder_missing"
        })
        .await;
    let press_kit = row(&missing, "fake-account/press-kit");
    assert_eq!(press_kit["lfs"], "site");
    assert_eq!(press_kit["patterns"], json!(["*.psd (assets/)"]));
    assert_eq!(
        press_kit["pattern_files"],
        json!({ "*.psd (assets/)": "assets/.gitattributes" })
    );
    assert_eq!(press_kit["folder"], folder.display().to_string());
    assert_eq!(
        press_kit["failure"]["parameters"]["folder"],
        folder.display().to_string()
    );
    let configure = json!({
        "host": "github.com", "repository": "fake-account/press-kit", "storage": null,
        "is_site_lfs": true, "patterns": ["*.bin"], "is_convert": false,
        "is_push": false, "message": null,
    });
    let code = service
        .ask_refused("configure_lfs", configure, StatusCode::UNPROCESSABLE_ENTITY)
        .await;
    assert_eq!(code, "folder_missing");
    assert!(!folder.exists());
    service.stop().await;
}

/// Removes a folder, and tries again while Windows refuses it with error 32
/// because another process uses it. The service's watch of `config.json`
/// reads a recorded folder's state with git, whose working folder it is,
/// after the action that recorded it answered.
async fn remove_folder_when_free(folder: &Path) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match fs::remove_dir_all(folder) {
            Ok(()) => return,
            Err(error) if error.raw_os_error() == Some(32) && Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(error) => panic!("cannot remove {}: {error}", folder.display()),
        }
    }
}

/// The top folder's `.gitattributes` of the sample clone.
const PRESS_KIT_TOP: &str = "*.png filter=lfs diff=lfs merge=lfs -text\n";

/// Starts a service with the storage `lab-nas` and records the clone
/// `press-kit` on it: `*.png` tracked at the top, `*.psd` in
/// `design/.gitattributes`, and each large file given left untracked.
/// Returns the service and the clone's folder.
async fn start_with_press_kit(fake: &FakeGithub, large: &[(&str, u64)]) -> (Service, PathBuf) {
    let token = fake.state().grant();
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().to_path_buf();
    fs::write(
        root.join("gitconfig"),
        "[user]\n\tname = Lab\n\temail = lab@lab.invalid\n[init]\n\tdefaultBranch = main\n",
    )
    .unwrap();
    let nas = root.join("nas");
    fs::create_dir_all(&nas).unwrap();
    let folder = root.join("press-kit");
    fs::create_dir_all(folder.join("design")).unwrap();
    run_git(&root, &folder, &["init", "-q"]);
    fs::write(folder.join(".gitattributes"), PRESS_KIT_TOP).unwrap();
    fs::write(folder.join("design/.gitattributes"), "*.psd filter=lfs\n").unwrap();
    run_git(
        &root,
        &folder,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/fake-account/press-kit.git",
        ],
    );
    for (path, size) in large {
        let file = folder.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::File::create(file).unwrap().set_len(*size).unwrap();
    }
    let machine = Machine {
        token: Some(token),
        storages: vec![directory_storage("lab-nas", &nas)],
        ..Machine::default()
    };
    let service = Service::start_in(scratch, fake, machine).await;
    fs::write(
        folder.join(".lfsconfig"),
        format!(
            "[lfs]\n\turl = http://127.0.0.1:{}/s/lab-nas/fake-account/press-kit\n",
            service.port
        ),
    )
    .unwrap();
    run_git(
        &root,
        &folder,
        &["add", ".gitattributes", ".lfsconfig", "design"],
    );
    run_git(&root, &folder, &["commit", "-q", "-m", "Start."]);
    service
        .wait_for(|document| row(document, "fake-account/press-kit").is_object())
        .await;
    let chosen =
        json!({ "host": "github.com", "repository": "fake-account/press-kit", "folder": folder });
    service.ask_ok("choose_local_folder", chosen).await;
    (service, folder)
}

/// Returns the standard output of git in a service's clone.
fn git_stdout(service: &Service, folder: &Path, arguments: &[&str]) -> String {
    let output = fakes::git(service.path(), &service.path().join("gitconfig"))
        .current_dir(folder)
        .args(arguments)
        .output()
        .unwrap();
    String::from_utf8(output.stdout).unwrap()
}

/// Asks for a configure of `press-kit` that keeps its storage.
async fn configure_press_kit(service: &Service, patterns: &[&str]) {
    service
        .ask_ok(
            "configure_lfs",
            json!({
                "host": "github.com", "repository": "fake-account/press-kit", "storage": null,
                "is_site_lfs": false, "patterns": patterns, "is_convert": false,
                "is_push": false, "message": null,
            }),
        )
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_configure_removes_a_pattern_of_a_sub_folder_s_file_in_its_commit() {
    if !fakes::has_git() {
        return;
    }
    let fake = FakeGithub::start();
    let (service, folder) = start_with_press_kit(&fake, &[]).await;
    let read = service
        .wait_for(|document| row(document, "fake-account/press-kit")["lfs"] == "storage")
        .await;
    let press_kit = row(&read, "fake-account/press-kit");
    assert_eq!(press_kit["patterns"], json!(["*.png", "*.psd (design/)"]));
    assert_eq!(
        press_kit["pattern_files"],
        json!({ "*.psd (design/)": "design/.gitattributes" })
    );
    configure_press_kit(&service, &["*.png"]).await;
    let configured = service
        .wait_for(|document| {
            let press_kit = row(document, "fake-account/press-kit");
            press_kit["job"].is_null() && press_kit["patterns"] == json!(["*.png"])
        })
        .await;
    let press_kit = row(&configured, "fake-account/press-kit");
    assert_eq!(press_kit["failure"], Value::Null);
    assert_eq!(press_kit["pattern_files"], json!({}));
    assert_eq!(
        git_stdout(
            &service,
            &folder,
            &["show", "--name-only", "--format=%s", "HEAD"]
        ),
        "LFS: untrack *.psd (design/)\n\ndesign/.gitattributes\n"
    );
    assert_eq!(fs::read(folder.join("design/.gitattributes")).unwrap(), b"");
    assert_eq!(
        fs::read_to_string(folder.join(".gitattributes")).unwrap(),
        PRESS_KIT_TOP
    );
    assert_eq!(
        git_stdout(&service, &folder, &["status", "--porcelain=v1"]),
        ""
    );
    service.stop().await;
}

/// Returns the patterns `gluono --dev repo lfs set --dry-run` suggests in a
/// folder, from the table under its title.
fn suggested_by_the_command_line(folder: &Path) -> Vec<String> {
    let scratch = tempfile::tempdir().unwrap();
    let output = fakes::gluono(scratch.path())
        .current_dir(folder)
        .args(["--dev", "repo", "lfs", "set", "--dry-run"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    stdout
        .lines()
        .skip_while(|line| !line.starts_with("Files over 10 MB"))
        .skip(1)
        .take_while(|line| line.starts_with("  "))
        .map(|line| line.split_whitespace().next().unwrap().to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_configured_clone_is_suggested_what_the_command_line_suggests_and_a_dismissal_writes_nothing()
 {
    if !fakes::has_git() {
        return;
    }
    let fake = FakeGithub::start();
    let mega = 1024 * 1024;
    let large = [("film.mp4", 11 * mega), ("raw/scan.tif", 12 * mega)];
    let (service, folder) = start_with_press_kit(&fake, &large).await;
    let read = service
        .wait_for(|document| {
            let press_kit = row(document, "fake-account/press-kit");
            press_kit["lfs"] == "storage" && press_kit["suggestions"].as_array().unwrap().len() == 2
        })
        .await;
    let suggestions = &row(&read, "fake-account/press-kit")["suggestions"];
    assert_eq!(
        suggestions[0],
        json!({ "pattern": "*.tif", "count": 1, "size": 12 * mega })
    );
    let suggested: Vec<String> = suggestions
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["pattern"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(suggested, ["*.tif", "*.mp4"]);
    assert_eq!(suggested_by_the_command_line(&folder), suggested);

    let head = git_stdout(&service, &folder, &["rev-parse", "HEAD"]);
    configure_press_kit(&service, &["*.png", "*.psd (design/)"]).await;
    service
        .wait_for(|document| row(document, "fake-account/press-kit")["job"].is_null())
        .await;
    assert_eq!(git_stdout(&service, &folder, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        fs::read_to_string(folder.join(".gitattributes")).unwrap(),
        PRESS_KIT_TOP
    );
    assert_eq!(
        git_stdout(&service, &folder, &["status", "--porcelain=v1"]),
        "?? film.mp4\n?? raw/\n"
    );
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_document_the_stream_and_the_log_hold_no_key_and_no_token() {
    let fake = FakeGithub::start();
    let s3 = FakeS3::start(&[], false);
    let (access, refresh) = fake.state().grant();
    let machine = Machine {
        token: Some((access.clone(), refresh.clone())),
        storages: vec![json!({
            "name": "lab-minio",
            "address": {
                "kind": "s3", "provider": "minio", "endpoint": s3.address(),
                "bucket": "gluono", "region": "us-east-1", "is_path_style": true,
            },
        })],
        keys: vec![json!({
            "kind": "s3",
            "name": "lab-minio",
            "access_key_id": S3_KEY_ID,
            "secret_access_key": S3_SECRET,
        })],
        is_initialized: false,
        gitlab: None,
    };
    let service = Service::start(&fake, machine).await;
    let mut events = service.events().await;
    let first = events.next(Instant::now() + WAIT).await;
    let settled = service
        .wait_for(|document| {
            !storage(document, "lab-minio")["state"].is_null()
                && !document["sites"][0]["fetched_at"].is_null()
        })
        .await;
    let (_, refused) = service
        .ask(
            "add_storage",
            json!({
                "provider": "minio", "endpoint": "http://127.0.0.1:9", "bucket": "gluono",
                "access_key_id": S3_KEY_ID, "secret": ADDED_SECRET,
            }),
        )
        .await;
    assert_eq!(refused["code"], "storage_unreachable", "{refused}");
    let state = service.state().await;
    let log = service.stop().await;
    let planted = [
        MACHINE_KEY,
        &access,
        refresh.as_deref().unwrap(),
        S3_KEY_ID,
        S3_SECRET,
        ADDED_SECRET,
        "X-Amz-Signature",
        "X-Amz-Credential",
        "Signature=",
    ];
    for (name, text) in [
        ("the first event", first.to_string()),
        ("a later event", settled.to_string()),
        ("the refusal", refused.to_string()),
        ("the state", state.to_string()),
        ("the log", log),
    ] {
        for value in planted {
            assert!(!text.contains(value), "{name} holds {value}");
        }
    }
}

/// Returns each storage of a document as its name and address.
fn storage_addresses(document: &Value) -> Vec<(Value, Value)> {
    document["storages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|storage| (storage["name"].clone(), storage["address"].clone()))
        .collect()
}

/// The fake S3 holds no object it is sent, so its storage fails the check
/// of an import and stays imported.
#[tokio::test(flavor = "multi_thread")]
async fn an_export_of_one_service_is_imported_by_another_and_reaches_no_log() {
    let fake = FakeGithub::start();
    let s3 = FakeS3::start(&[], false);
    let nas = tempfile::tempdir().unwrap();
    let (token, refresh) = fake.state().grant();
    let machine = Machine {
        token: Some((token.clone(), refresh)),
        storages: vec![
            directory_storage("lab-nas", nas.path()),
            json!({
                "name": "lab-minio",
                "address": {
                    "kind": "s3", "provider": "minio", "endpoint": s3.address(),
                    "bucket": "gluono", "region": "us-east-1", "is_path_style": true,
                },
            }),
        ],
        keys: vec![json!({
            "kind": "s3",
            "name": "lab-minio",
            "access_key_id": S3_KEY_ID,
            "secret_access_key": S3_SECRET,
        })],
        is_initialized: false,
        gitlab: None,
    };
    let first = Service::start(&fake, machine).await;
    let mut events = first.events().await;
    events.next(Instant::now() + WAIT).await;
    let refused = first
        .ask_refused(
            "export",
            json!({ "passphrase": "Abc12" }),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert_eq!(refused, "passphrase_too_short");
    let exported = first
        .ask_ok("export", json!({ "passphrase": EXPORT_PASSPHRASE }))
        .await;
    let text = exported["text"].as_str().unwrap().to_owned();
    assert!(
        text.starts_with("-----BEGIN AGE ENCRYPTED FILE-----"),
        "{text}"
    );
    assert_eq!(
        (exported["sites"].clone(), exported["storages"].clone()),
        (json!(1), json!(2))
    );
    let armor_line = text.lines().nth(1).unwrap().to_owned();
    first.ask_ok("set_theme", json!({ "theme": "dark" })).await;
    let mut streamed = Vec::new();
    loop {
        let document = events.next(Instant::now() + WAIT).await;
        streamed.push(document.to_string());
        if document["machine"]["theme"] == "dark" {
            break;
        }
    }
    let first_state = first
        .wait_for(|document| !storage(document, "lab-minio")["state"].is_null())
        .await;
    let first_log = first.stop().await;

    let second = Service::start(&fake, Machine::default()).await;
    let config_root = second.path().join("config");
    let before = (
        fs::read(config_root.join("config.json")).unwrap(),
        fs::read(config_root.join("secrets.json")).unwrap(),
    );
    let import = |passphrase: &str, is_replace: bool| json!({ "text": text, "passphrase": passphrase, "is_replace": is_replace });
    let unprocessable = StatusCode::UNPROCESSABLE_ENTITY;
    for (parameters, code) in [
        (import("Sample-Pass-2025", false), "export_passphrase_wrong"),
        (
            json!({ "text": "hello", "passphrase": EXPORT_PASSPHRASE, "is_replace": false }),
            "export_invalid",
        ),
    ] {
        assert_eq!(
            second
                .ask_refused("import", parameters, unprocessable)
                .await,
            code
        );
    }
    let after = (
        fs::read(config_root.join("config.json")).unwrap(),
        fs::read(config_root.join("secrets.json")).unwrap(),
    );
    assert_eq!(after, before);
    let imported = second
        .ask_ok("import", import(EXPORT_PASSPHRASE, false))
        .await;
    assert_eq!(
        imported,
        json!({
            "added_sites": [{ "kind": "github", "host": "github.com", "account": FAKE_ACCOUNT }],
            "replaced_sites": [],
            "skipped_sites": [],
            "added_storages": [{ "name": "lab-nas" }, { "name": "lab-minio" }],
            "replaced_storages": [],
            "skipped_storages": [],
            "unreachable": ["lab-minio"],
        })
    );
    let second_state = second
        .wait_for(|document| {
            document["sites"][0]["state"] == "ok"
                && !storage(document, "lab-minio")["state"].is_null()
                && storage(document, "lab-nas")["state"] == "ok"
        })
        .await;
    assert_eq!(
        (
            second_state["sites"][0]["host"].clone(),
            second_state["sites"][0]["account"].clone()
        ),
        (
            first_state["sites"][0]["host"].clone(),
            first_state["sites"][0]["account"].clone()
        )
    );
    assert_eq!(
        storage_addresses(&second_state),
        storage_addresses(&first_state)
    );
    let secrets = fs::read_to_string(config_root.join("secrets.json")).unwrap();
    assert!(
        secrets.contains(&token) && secrets.contains(S3_SECRET),
        "{secrets}"
    );
    let again = second
        .ask_ok("import", import(EXPORT_PASSPHRASE, false))
        .await;
    assert_eq!(again["added_sites"], json!([]));
    assert_eq!(again["skipped_sites"].as_array().unwrap().len(), 1);
    assert_eq!(again["skipped_storages"].as_array().unwrap().len(), 2);
    let second_log = second.stop().await;

    let mut texts = vec![
        ("the first service's log", first_log),
        ("the second service's log", second_log),
        ("the first state", first_state.to_string()),
        ("the second state", second_state.to_string()),
    ];
    texts.extend(streamed.into_iter().map(|text| ("an event", text)));
    for (name, held) in texts {
        for value in [
            EXPORT_PASSPHRASE,
            &armor_line,
            &token,
            S3_SECRET,
            "BEGIN AGE",
        ] {
            assert!(!held.contains(value), "{name} holds {value}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_repository_is_cloned_configured_and_its_storage_cleaned() {
    if !has_git_lfs() {
        return;
    }
    let fake = FakeGithub::start();
    let token = fake.state().grant();
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().to_path_buf();
    let remotes = root.join("remotes");
    let remotes_text = fakes::slash_path(&remotes);
    let address = if remotes_text.starts_with('/') {
        format!("file://{remotes_text}/")
    } else {
        format!("file:///{remotes_text}/")
    };
    fs::write(
        root.join("gitconfig"),
        format!(
            "[user]\n\tname = Lab\n\temail = lab@lab.invalid\n[init]\n\tdefaultBranch = main\n\
             [url \"{address}\"]\n\tinsteadOf = https://github.com/\n[protocol \"file\"]\n\tallow = always\n"
        ),
    )
    .unwrap();
    let work = root.join("work");
    fs::create_dir_all(&work).unwrap();
    run_git(&root, &work, &["init", "-q"]);
    fs::write(work.join("model.bin"), vec![7u8; 4096]).unwrap();
    fs::write(work.join("notes.txt"), "notes\n").unwrap();
    run_git(&root, &work, &["add", "-A"]);
    run_git(&root, &work, &["commit", "-q", "-m", "Start."]);
    fs::create_dir_all(remotes.join(FAKE_ACCOUNT)).unwrap();
    run_git(
        &root,
        &root,
        &[
            "clone",
            "-q",
            "--bare",
            "work",
            &fakes::slash_path(&remotes.join(FAKE_ACCOUNT).join("atlas.git")),
        ],
    );
    let nas = root.join("nas");
    fs::create_dir_all(&nas).unwrap();
    let parent = root.join("clones");
    fs::create_dir_all(&parent).unwrap();
    let machine = Machine {
        token: Some(token),
        storages: vec![directory_storage("lab-nas", &nas)],
        ..Machine::default()
    };
    let service = Service::start_in(scratch, &fake, machine).await;
    service
        .wait_for(|document| row(document, "fake-account/atlas").is_object())
        .await;

    let clone =
        json!({ "host": "github.com", "repository": "fake-account/atlas", "parent": parent });
    let answer = service.ask_ok("clone_repository", clone.clone()).await;
    assert_eq!(row(&answer, "fake-account/atlas")["job"]["kind"], "clone");
    service.ask_ok("clone_repository", clone).await;
    let cloned = service
        .wait_for(|document| {
            let atlas = row(document, "fake-account/atlas");
            atlas["job"].is_null() && atlas["folder"].is_string()
        })
        .await;
    let atlas = row(&cloned, "fake-account/atlas");
    assert_eq!(atlas["failure"], Value::Null);
    assert_eq!(atlas["lfs"], "none");
    let folder = PathBuf::from(atlas["folder"].as_str().unwrap());
    assert_eq!(folder, parent.join("atlas"));
    assert_eq!(
        cloned["machine"]["clone_parent"],
        parent.display().to_string()
    );

    let answer = service
        .ask_ok(
            "configure_lfs",
            json!({
                "host": "github.com", "repository": "fake-account/atlas", "storage": "lab-nas",
                "is_site_lfs": false, "patterns": ["*.bin"], "is_convert": true,
                "is_push": false, "message": null,
            }),
        )
        .await;
    assert_eq!(
        row(&answer, "fake-account/atlas")["job"]["kind"],
        "configure"
    );
    let configured = service
        .wait_for(|document| {
            let atlas = row(document, "fake-account/atlas");
            atlas["job"].is_null() && atlas["lfs"] == "storage"
        })
        .await;
    let atlas = row(&configured, "fake-account/atlas");
    assert_eq!(atlas["failure"], Value::Null);
    assert_eq!(atlas["storage"], "lab-nas");
    assert_eq!(atlas["patterns"], json!(["*.bin"]));
    assert_eq!(atlas["prefix"], "fake-account/atlas");

    let code = service
        .ask_refused(
            "forget_storage",
            json!({ "storage": "lab-nas" }),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert_eq!(code, "storage_in_use");
    let document = service.state().await;
    assert_eq!(
        storage(&document, "lab-nas")["failure"]["code"],
        "storage_in_use"
    );

    service
        .wait_for(|document| storage(document, "lab-nas")["job"].is_null())
        .await;
    let deadline = Instant::now() + WAIT;
    loop {
        let answer = service
            .ask_ok("plan_clean", json!({ "storage": "lab-nas" }))
            .await;
        let kind = storage(&answer, "lab-nas")["job"]["kind"].clone();
        if kind == "plan_clean" || storage(&answer, "lab-nas")["clean"].is_object() {
            break;
        }
        assert_eq!(kind, "refresh", "{answer}");
        assert!(Instant::now() < deadline, "the refresh did not end in time");
        service
            .wait_for(|document| storage(document, "lab-nas")["job"].is_null())
            .await;
    }
    let planned = service
        .wait_for(|document| storage(document, "lab-nas")["clean"].is_object())
        .await;
    assert_eq!(storage(&planned, "lab-nas")["clean"]["objects"], 0);
    assert_eq!(
        storage(&planned, "lab-nas")["clean"]["repositories"],
        json!([])
    );
    let answer = service
        .ask_ok("clean_storage", json!({ "storage": "lab-nas" }))
        .await;
    let nas_entry = storage(&answer, "lab-nas");
    assert!(nas_entry["clean"].is_null(), "{nas_entry}");
    assert!(
        ["clean", "refresh"].contains(&nas_entry["job"]["kind"].as_str().unwrap_or("clean")),
        "{nas_entry}"
    );
    service
        .wait_for(|document| {
            let nas = storage(document, "lab-nas");
            nas["job"].is_null() && nas["clean"].is_null() && nas["state"] == "ok"
        })
        .await;

    // The trash holds the converted model.bin and an object of another
    // repository, which has no local folder here.
    let model = vec![7u8; 4096];
    let model_oid = gluono::backends::sha256_hex(&model);
    let unknown_oid = "ab".repeat(32);
    for (prefix, oid, bytes) in [
        ("fake-account/atlas", model_oid.as_str(), model.as_slice()),
        (
            "fake-account/gone",
            unknown_oid.as_str(),
            b"gone".as_slice(),
        ),
    ] {
        let file = nas.join("_gluono").join("trash").join(prefix).join(oid);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, bytes).unwrap();
    }
    let deadline = Instant::now() + WAIT;
    loop {
        let answer = service
            .ask_ok("plan_purge", json!({ "storage": "lab-nas" }))
            .await;
        let kind = storage(&answer, "lab-nas")["job"]["kind"].clone();
        if kind == "plan_purge" || storage(&answer, "lab-nas")["purge"].is_object() {
            break;
        }
        assert_eq!(kind, "refresh", "{answer}");
        assert!(Instant::now() < deadline, "the refresh did not end in time");
        service
            .wait_for(|document| storage(document, "lab-nas")["job"].is_null())
            .await;
    }
    let read = service
        .wait_for(|document| storage(document, "lab-nas")["purge"].is_object())
        .await;
    let purge = &storage(&read, "lab-nas")["purge"];
    assert_eq!(purge["objects"], 2, "{purge}");
    assert_eq!(purge["size"], 4100, "{purge}");
    let repositories = purge["repositories"].as_array().unwrap();
    assert_eq!(repositories[0]["prefix"], "fake-account/atlas", "{purge}");
    let file = &repositories[0]["files"][0];
    assert_eq!(file["path"], "model.bin", "{purge}");
    assert_eq!(file["count"], 1, "{purge}");
    let version = &file["versions"][0];
    assert_eq!(version["size"], 4096, "{purge}");
    assert_eq!(version["commit"].as_str().unwrap().len(), 40, "{purge}");
    assert!(
        version["committed_at"].as_u64().unwrap() > 1_700_000_000,
        "{purge}"
    );
    assert_eq!(repositories[1]["prefix"], "fake-account/gone", "{purge}");
    assert_eq!(repositories[1]["files"], Value::Null, "{purge}");
    assert_eq!(repositories[1]["objects"], 1, "{purge}");
    let answer = service
        .ask_ok("purge_storage", json!({ "storage": "lab-nas" }))
        .await;
    assert!(storage(&answer, "lab-nas")["purge"].is_null(), "{answer}");
    service
        .wait_for(|document| {
            let nas = storage(document, "lab-nas");
            nas["job"].is_null() && nas["trash"] == 0 && nas["state"] == "ok"
        })
        .await;
    assert!(!nas.join("_gluono").exists());
    assert_eq!(
        storage(&service.state().await, "lab-nas")["failure"],
        Value::Null
    );

    let other = root.join("other");
    fs::create_dir_all(&other).unwrap();
    let answer = service
        .ask_ok(
            "add_storage",
            json!({ "provider": "directory", "path": other, "name": "" }),
        )
        .await;
    assert!(storage(&answer, "dir-main").is_object(), "{answer}");
    let answer = service
        .ask_ok("forget_storage", json!({ "storage": "dir-main" }))
        .await;
    assert!(storage(&answer, "dir-main").is_null());
    service.stop().await;
}

/// Asks for a configure of `atlas` on `lab-nas` with a push, and returns
/// the row when its job ended.
async fn configure_atlas_and_push(service: &Service, patterns: &[&str]) -> Value {
    service
        .ask_ok(
            "configure_lfs",
            json!({
                "host": "github.com", "repository": "fake-account/atlas", "storage": "lab-nas",
                "is_site_lfs": false, "patterns": patterns, "is_convert": true,
                "is_push": true, "message": null,
            }),
        )
        .await;
    let ended = service
        .wait_for(|document| row(document, "fake-account/atlas")["job"].is_null())
        .await;
    row(&ended, "fake-account/atlas").clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_clone_of_an_empty_repository_with_no_identity_is_configured_as_gluono_and_pushed() {
    if !has_git_lfs() {
        return;
    }
    let fake = FakeGithub::start();
    let token = fake.state().grant();
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().to_path_buf();
    let remotes = root.join("remotes");
    let remotes_text = fakes::slash_path(&remotes);
    let address = if remotes_text.starts_with('/') {
        format!("file://{remotes_text}/")
    } else {
        format!("file:///{remotes_text}/")
    };
    fs::write(
        root.join("gitconfig"),
        format!(
            "[init]\n\tdefaultBranch = main\n[url \"{address}\"]\n\tinsteadOf = https://github.com/\n\
             [protocol \"file\"]\n\tallow = always\n"
        ),
    )
    .unwrap();
    let remote = remotes.join(FAKE_ACCOUNT).join("atlas.git");
    fs::create_dir_all(&remote).unwrap();
    run_git(&root, &remote, &["init", "-q", "--bare"]);
    let nas = root.join("nas");
    fs::create_dir_all(&nas).unwrap();
    let parent = root.join("clones");
    fs::create_dir_all(&parent).unwrap();
    let machine = Machine {
        token: Some(token),
        storages: vec![directory_storage("lab-nas", &nas)],
        ..Machine::default()
    };
    let service = Service::start_in(scratch, &fake, machine).await;
    service
        .wait_for(|document| row(document, "fake-account/atlas").is_object())
        .await;
    let clone =
        json!({ "host": "github.com", "repository": "fake-account/atlas", "parent": parent });
    service.ask_ok("clone_repository", clone).await;
    let cloned = service
        .wait_for(|document| {
            let atlas = row(document, "fake-account/atlas");
            atlas["job"].is_null() && atlas["folder"].is_string()
        })
        .await;
    assert_eq!(
        row(&cloned, "fake-account/atlas")["is_gluono_identity"],
        true
    );
    assert_eq!(cloned["machine"]["commit_name"], "Gluono");
    assert_eq!(cloned["machine"]["commit_email"], "gluono@noreply.invalid");
    assert_eq!(
        row(&cloned, "fake-account/press-kit")["is_gluono_identity"],
        false
    );
    let folder = parent.join("atlas");
    let main = |service: &Service| git_stdout(service, &remote, &["rev-parse", "main"]);
    let head = |service: &Service| git_stdout(service, &folder, &["rev-parse", "HEAD"]);

    let atlas = configure_atlas_and_push(&service, &["*.bin"]).await;
    assert_eq!(atlas["failure"], Value::Null);
    assert_eq!(atlas["is_push_due"], false);
    assert_eq!(
        git_stdout(&service, &folder, &["log", "--format=%an <%ae>|%cn <%ce>"]),
        "Gluono <gluono@noreply.invalid>|Gluono <gluono@noreply.invalid>\n"
    );
    assert_eq!(main(&service), head(&service));

    let away = remotes.join(FAKE_ACCOUNT).join("away.git");
    fs::rename(&remote, &away).unwrap();
    let atlas = configure_atlas_and_push(&service, &["*.bin", "*.psd"]).await;
    assert_eq!(atlas["failure"]["code"], "git_failed");
    assert_eq!(atlas["failure"]["parameters"]["command"], "push");
    assert_eq!(atlas["is_push_due"], true);
    assert_eq!(
        git_stdout(&service, &folder, &["log", "-1", "--format=%s"]),
        "LFS: track *.psd in lab-nas\n"
    );
    fs::rename(&away, &remote).unwrap();
    let atlas = configure_atlas_and_push(&service, &["*.bin", "*.psd"]).await;
    assert_eq!(atlas["failure"], Value::Null);
    assert_eq!(atlas["is_push_due"], false);
    assert_eq!(main(&service), head(&service));

    run_git(&root, &folder, &["config", "user.name", "Lab"]);
    run_git(&root, &folder, &["config", "user.email", "lab@lab.invalid"]);
    run_git(
        &root,
        &folder,
        &["commit", "-q", "--allow-empty", "-m", "plain git"],
    );
    service.ask_ok("refresh_repositories", json!({})).await;
    let refreshed = service
        .wait_for(|document| row(document, "fake-account/atlas")["is_gluono_identity"] == false)
        .await;
    assert_eq!(row(&refreshed, "fake-account/atlas")["is_push_due"], false);
    let target = json!({ "host": "github.com", "repository": "fake-account/atlas" });
    let read = service.ask_ok("read_push_due", target.clone()).await;
    assert_eq!(row(&read, "fake-account/atlas")["is_push_due"], true);
    let unknown = json!({ "host": "github.com", "repository": "fake-account/lantern" });
    let code = service
        .ask_refused("read_push_due", unknown, StatusCode::NOT_FOUND)
        .await;
    assert_eq!(code, "repository_unknown");
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_configure_s_push_shows_its_step_and_rising_numbers_and_ends_with_no_job() {
    if !has_git_lfs() {
        return;
    }
    const OBJECTS: usize = 60;
    let fake = FakeGithub::start();
    let s3 = FakeS3::start_accepting(Duration::from_millis(50));
    let token = fake.state().grant();
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().to_path_buf();
    let remotes = root.join("remotes");
    let remotes_text = fakes::slash_path(&remotes);
    let address = if remotes_text.starts_with('/') {
        format!("file://{remotes_text}/")
    } else {
        format!("file:///{remotes_text}/")
    };
    fs::write(
        root.join("gitconfig"),
        format!(
            "[user]\n\tname = Lab\n\temail = lab@lab.invalid\n[init]\n\tdefaultBranch = main\n\
             [url \"{address}\"]\n\tinsteadOf = https://github.com/\n[protocol \"file\"]\n\tallow = always\n\
             [filter \"lfs\"]\n\trequired = true\n\tclean = git-lfs clean -- %f\n\
             \tsmudge = git-lfs smudge -- %f\n\tprocess = git-lfs filter-process\n"
        ),
    )
    .unwrap();
    let work = root.join("work");
    fs::create_dir_all(&work).unwrap();
    run_git(&root, &work, &["init", "-q"]);
    for index in 0..OBJECTS {
        fs::write(
            work.join(format!("model-{index}.bin")),
            format!("model {index}\0").repeat(500),
        )
        .unwrap();
    }
    run_git(&root, &work, &["add", "-A"]);
    run_git(&root, &work, &["commit", "-q", "-m", "Start."]);
    fs::create_dir_all(remotes.join(FAKE_ACCOUNT)).unwrap();
    let remote = remotes.join(FAKE_ACCOUNT).join("atlas.git");
    run_git(
        &root,
        &root,
        &["clone", "-q", "--bare", "work", &fakes::slash_path(&remote)],
    );
    let parent = root.join("clones");
    fs::create_dir_all(&parent).unwrap();
    let machine = Machine {
        token: Some(token),
        storages: vec![json!({
            "name": "lab-minio",
            "address": {
                "kind": "s3", "provider": "minio", "endpoint": s3.address(),
                "bucket": "gluono", "region": "us-east-1", "is_path_style": true,
            },
        })],
        keys: vec![json!({
            "kind": "s3",
            "name": "lab-minio",
            "access_key_id": S3_KEY_ID,
            "secret_access_key": S3_SECRET,
        })],
        ..Machine::default()
    };
    let service = Service::start_in(scratch, &fake, machine).await;
    let mut gitconfig = fs::read_to_string(root.join("gitconfig")).unwrap();
    gitconfig.push_str(&format!(
        "[credential \"http://127.0.0.1:{}\"]\n\thelper = \"!f() {{ echo username=gluono; echo password={MACHINE_KEY}; }}; f\"\n",
        service.port
    ));
    fs::write(root.join("gitconfig"), gitconfig).unwrap();
    service
        .wait_for(|document| row(document, "fake-account/atlas").is_object())
        .await;
    let clone =
        json!({ "host": "github.com", "repository": "fake-account/atlas", "parent": parent });
    service.ask_ok("clone_repository", clone).await;
    service
        .wait_for_job("fake-account/atlas", |document| {
            let atlas = row(document, "fake-account/atlas");
            atlas["job"].is_null() && atlas["folder"].is_string()
        })
        .await;

    let mut events = service.events().await;
    let answer = service
        .ask_ok(
            "configure_lfs",
            json!({
                "host": "github.com", "repository": "fake-account/atlas", "storage": "lab-minio",
                "is_site_lfs": false, "patterns": ["*.bin"], "is_convert": true,
                "is_push": true, "message": null,
            }),
        )
        .await;
    assert_eq!(
        row(&answer, "fake-account/atlas")["job"]["kind"],
        "configure"
    );
    let mut progress = JobProgress::new();
    let mut steps: Vec<String> = Vec::new();
    let mut pushed: Vec<(u64, u64, u64)> = Vec::new();
    let last = loop {
        let document = events.next(progress.deadline).await;
        progress.read(&document, "fake-account/atlas");
        let job = &row(&document, "fake-account/atlas")["job"];
        if job.is_null() {
            if steps.is_empty() {
                continue;
            }
            break document;
        }
        if let Some(step) = job["step"].as_str() {
            if steps.last().map(String::as_str) != Some(step) {
                steps.push(step.to_owned());
            }
            let transfer = &job["transfer"];
            if step == "push" && transfer.is_object() {
                assert_eq!(
                    job["percent"],
                    Value::from(
                        transfer["objects"].as_u64().unwrap() * 100
                            / transfer["objects_total"].as_u64().unwrap(),
                    )
                );
                pushed.push((
                    transfer["objects"].as_u64().unwrap(),
                    transfer["objects_total"].as_u64().unwrap(),
                    transfer["bytes"].as_u64().unwrap(),
                ));
            } else {
                assert!(transfer.is_null(), "{job}");
                assert!(job["percent"].is_null(), "{job}");
            }
        }
    };
    let atlas = row(&last, "fake-account/atlas");
    assert_eq!(atlas["failure"], Value::Null);
    assert_eq!(steps, ["commit", "convert", "push"]);
    assert!(pushed.len() >= 2, "{pushed:?}");
    assert!(
        pushed
            .windows(2)
            .all(|pair| pair[0].0 <= pair[1].0 && pair[0].2 <= pair[1].2),
        "{pushed:?}"
    );
    assert!(
        pushed.first().unwrap().0 < pushed.last().unwrap().0,
        "{pushed:?}"
    );
    assert_eq!(pushed.last().unwrap().0, OBJECTS as u64, "{pushed:?}");
    assert_eq!(atlas["lfs"], "storage");
    assert_eq!(s3.object_count(), OBJECTS);
    let log = service.stop().await;
    for line in [
        "configure fake-account/atlas commit start",
        "configure fake-account/atlas commit end",
        "configure fake-account/atlas convert start",
        &format!("configure fake-account/atlas convert end files {OBJECTS}"),
        "configure fake-account/atlas push start",
        &format!("configure fake-account/atlas push end objects {OBJECTS} bytes "),
    ] {
        assert!(log.contains(line), "{line}\n{log}");
    }
    assert!(!log.contains("X-Amz-"), "{log}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_update_check_writes_the_latest_release() {
    let fake = FakeGithub::start();
    let service = Service::start(&fake, Machine::default()).await;
    let answer = service.ask_ok("check_update", json!({})).await;
    assert_eq!(answer["machine"]["update"]["job"]["kind"], "check_update");
    let checked = service
        .wait_for(|document| {
            let update = &document["machine"]["update"];
            update["job"].is_null() && !update["checked_at"].is_null()
        })
        .await;
    let update = &checked["machine"]["update"];
    assert_eq!(update["latest"], Value::Null);
    assert_eq!(update["is_newer"], false);
    fake.state().latest_release = Some("99.0.0".to_owned());
    service.ask_ok("check_update", json!({})).await;
    let checked = service
        .wait_for(|document| document["machine"]["update"]["latest"] == "99.0.0")
        .await;
    let update = &checked["machine"]["update"];
    assert_eq!(update["is_newer"], true);
    assert_eq!(
        update["address"],
        format!("{}/iffiX/gluono/releases/tag/v99.0.0", fake.address())
    );
    assert_eq!(update["failure"], Value::Null);
    service.stop().await;
}

/// Reads `is_start_at_login` of a scratch's `config.json`.
fn config_start_at_login(scratch: &Path) -> Value {
    let text = fs::read_to_string(scratch.join("config").join("config.json")).unwrap();
    serde_json::from_str::<Value>(&text).unwrap()["is_start_at_login"].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn start_at_login_is_written_applied_and_read_back() {
    let fake = FakeGithub::start();
    let platform = Arc::new(FakeManagerPlatform {
        system: system_platform(),
        registration: Mutex::new(ServiceRegistration {
            is_registered: true,
            is_start_at_login: false,
        }),
        unit: Mutex::new(Some(String::new())),
        is_failing: false,
    });
    let scratch = tempfile::tempdir().unwrap();
    let service =
        Service::start_with(scratch, &fake, Machine::default(), platform.clone(), false).await;
    let document = service
        .wait_for(|document| document["machine"]["git"].is_string())
        .await;
    assert_eq!(document["machine"]["is_start_at_login"], false);
    let answer = service
        .ask_ok("set_start_at_login", json!({ "is_on": true }))
        .await;
    assert_eq!(answer["machine"]["is_start_at_login"], true);
    assert_eq!(answer["machine"]["failure"], Value::Null);
    assert!(platform.registration.lock().unwrap().is_start_at_login);
    assert_eq!(config_start_at_login(service.path()), true);
    let answer = service
        .ask_ok("set_start_at_login", json!({ "is_on": false }))
        .await;
    assert_eq!(answer["machine"]["is_start_at_login"], false);
    assert_eq!(config_start_at_login(service.path()), false);
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn start_at_login_is_refused_without_a_registration_or_a_manager() {
    let fake = FakeGithub::start();
    let absent = Arc::new(FakeManagerPlatform {
        system: system_platform(),
        registration: Mutex::new(ServiceRegistration::absent()),
        unit: Mutex::new(None),
        is_failing: false,
    });
    let service = Service::start_with(
        tempfile::tempdir().unwrap(),
        &fake,
        Machine::default(),
        absent,
        false,
    )
    .await;
    let code = service
        .ask_refused(
            "set_start_at_login",
            json!({ "is_on": true }),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert_eq!(code, "service_not_registered");
    assert_eq!(config_start_at_login(service.path()), false);
    service.stop().await;

    let failing = Arc::new(FakeManagerPlatform {
        system: system_platform(),
        registration: Mutex::new(ServiceRegistration {
            is_registered: true,
            is_start_at_login: false,
        }),
        unit: Mutex::new(Some(String::new())),
        is_failing: true,
    });
    let service = Service::start_with(
        tempfile::tempdir().unwrap(),
        &fake,
        Machine::default(),
        failing,
        false,
    )
    .await;
    let code = service
        .ask_refused(
            "set_start_at_login",
            json!({ "is_on": true }),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert_eq!(code, "service_manager_missing");
    assert_eq!(config_start_at_login(service.path()), false);
    let document = service.state().await;
    assert_eq!(
        document["machine"]["failure"]["code"],
        "service_manager_missing"
    );
    assert_eq!(document["machine"]["is_start_at_login"], false);
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_credential_helper_is_gluono_s_own_another_or_unset() {
    if !fakes::has_git() {
        return;
    }
    let fake = FakeGithub::start();
    let service = Service::start(&fake, Machine::default()).await;
    let document = service
        .wait_for(|document| !document["machine"]["credential_helper"].is_null())
        .await;
    assert_eq!(document["machine"]["credential_helper"], "unset");
    service.stop().await;

    for (other, owner) in [("", "gluono"), ("\thelper = store\n", "other")] {
        let scratch = tempfile::tempdir().unwrap();
        let gluono_config = scratch.path().join("config").join("gluono.gitconfig");
        let service = Service::start_in(scratch, &fake, Machine::default()).await;
        fs::write(
            &gluono_config,
            format!(
                "[credential \"http://127.0.0.1:{}\"]\n\thelper =\n\thelper = !gluono credential\n{other}",
                service.port
            ),
        )
        .unwrap();
        fs::write(
            service.path().join("gitconfig"),
            format!(
                "[include]\n\tpath = {}\n",
                fakes::slash_path(&gluono_config)
            ),
        )
        .unwrap();
        let document = service
            .wait_for(|document| !document["machine"]["credential_helper"].is_null())
            .await;
        assert_eq!(document["machine"]["credential_helper"], owner);
        service.stop().await;
    }
}

/// Returns the lines of a place of an init's plan as `-text` and `+text`.
fn plan_lines_of(change: &Value) -> Vec<String> {
    change["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| {
            let sign = if line["kind"] == "removed" { "-" } else { "+" };
            format!("{sign}{}", line["text"].as_str().unwrap())
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_init_applies_the_plan_of_the_document_and_a_second_document_asks_nothing() {
    if !has_git_lfs() {
        return;
    }
    let fake = FakeGithub::start();
    let service = Service::start(&fake, Machine::default()).await;
    let person_config = service.path().join("gitconfig");
    fs::write(&person_config, b"[user]\n\tname = Sample\n").unwrap();
    service.state().await;
    let shown = service
        .wait_for(|document| document["machine"]["init"].is_object())
        .await;
    let init = &shown["machine"]["init"];
    assert_eq!(init["is_done"], false, "{init}");
    assert_eq!(init["missing"], json!([]), "{init}");
    assert_eq!(init["changes"].as_array().unwrap().len(), 2, "{init}");
    assert_eq!(
        init["changes"][0]["place"],
        person_config.display().to_string()
    );

    sign_in_to_the_fake(&service, &fake).await;
    let token = fakes::stored_token(&service.path().join("config")).unwrap();
    service.ask_ok("init", json!({})).await;
    let fresh = service
        .wait_for(|document| {
            document["machine"]["init"]["job"].is_null()
                && document["machine"]["init"]
                    .to_string()
                    .contains("github.com")
        })
        .await;
    assert_eq!(fresh["machine"]["init"]["is_done"], false);
    assert_eq!(
        fs::read(&person_config).unwrap(),
        b"[user]\n\tname = Sample\n"
    );
    let text = fresh["machine"]["init"].to_string();
    assert!(!text.contains(&token), "{text}");
    assert!(!text.contains(MACHINE_KEY), "{text}");

    service.ask_ok("init", json!({})).await;
    let done = service
        .wait_for(|document| document["machine"]["init"]["is_done"] == true)
        .await;
    let gluono_config = service.path().join("config").join("gluono.gitconfig");
    let written: Vec<String> = fs::read_to_string(&gluono_config)
        .unwrap()
        .lines()
        .map(|line| format!("+{line}"))
        .collect();
    assert_eq!(
        plan_lines_of(&fresh["machine"]["init"]["changes"][1]),
        written
    );
    assert_eq!(
        plan_lines_of(&fresh["machine"]["init"]["changes"][0]),
        [
            "+".to_owned(),
            "+[include]".to_owned(),
            format!(
                "+{}",
                gluono::git_setup::include_section(&gluono_config.to_string_lossy())
                    .lines()
                    .nth(1)
                    .unwrap()
            ),
        ]
    );
    assert_eq!(done["machine"]["init"]["changes"], json!([]));
    assert!(done["machine"]["init"]["failure"].is_null());
    service.stop().await;
}

/// Returns the row of a repository of a site of the document.
fn site_row<'a>(document: &'a Value, host: &str, full_name: &str) -> &'a Value {
    document["sites"]
        .as_array()
        .unwrap()
        .iter()
        .find(|site| site["host"] == host)
        .and_then(|site| {
            site["repositories"]
                .as_array()
                .unwrap()
                .iter()
                .find(|repository| repository["full_name"] == full_name)
        })
        .unwrap_or(&Value::Null)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_gitlab_project_of_three_parts_is_cloned_and_configured_with_its_lfs_turned_off() {
    if !has_git_lfs() {
        return;
    }
    let project = "gluono-test-group/gluono-test-sub/field-notes";
    let fake = FakeGithub::start();
    let token = fake.state().grant();
    let gitlab = FakeGitlab::start();
    let (access, refresh) = gitlab.state().grant();
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().to_path_buf();
    let remotes = root.join("remotes");
    let remotes_text = fakes::slash_path(&remotes);
    let address = if remotes_text.starts_with('/') {
        format!("file://{remotes_text}/")
    } else {
        format!("file:///{remotes_text}/")
    };
    fs::write(
        root.join("gitconfig"),
        format!(
            "[user]\n\tname = Lab\n\temail = lab@lab.invalid\n[init]\n\tdefaultBranch = main\n\
             [url \"{address}\"]\n\tinsteadOf = https://gitlab.com/\n[protocol \"file\"]\n\tallow = always\n"
        ),
    )
    .unwrap();
    let work = root.join("work");
    fs::create_dir_all(&work).unwrap();
    run_git(&root, &work, &["init", "-q"]);
    fs::write(work.join("model.bin"), vec![7u8; 4096]).unwrap();
    run_git(&root, &work, &["add", "-A"]);
    run_git(&root, &work, &["commit", "-q", "-m", "Start."]);
    let bare = remotes.join(format!("{project}.git"));
    fs::create_dir_all(bare.parent().unwrap()).unwrap();
    run_git(
        &root,
        &root,
        &["clone", "-q", "--bare", "work", &fakes::slash_path(&bare)],
    );
    let nas = root.join("nas");
    fs::create_dir_all(&nas).unwrap();
    let parent = root.join("clones");
    fs::create_dir_all(&parent).unwrap();
    let machine = Machine {
        token: Some(token),
        storages: vec![directory_storage("lab-nas", &nas)],
        gitlab: Some(GitlabSignIn {
            api: gitlab.api_address(),
            web: gitlab.address().to_owned(),
            access,
            refresh,
        }),
        ..Machine::default()
    };
    let service = Service::start_in(scratch, &fake, machine).await;
    let listed = service
        .wait_for(|document| site_row(document, "gitlab.com", project).is_object())
        .await;
    assert!(site_row(&listed, "github.com", "fake-account/atlas").is_object());
    let gitlab_site = listed["sites"]
        .as_array()
        .unwrap()
        .iter()
        .find(|site| site["host"] == "gitlab.com")
        .unwrap();
    assert_eq!(gitlab_site["kind"], "gitlab");
    assert_eq!(gitlab_site["label"], "GitLab");
    assert_eq!(gitlab_site["is_workflow_scope_missing"], false);
    let own = site_row(&listed, "gitlab.com", "fake-gitlab-account/atlas");
    assert_eq!(own["name"], "atlas");
    let row = site_row(&listed, "gitlab.com", project);
    assert_eq!(row["name"], project);
    assert_eq!(row["is_site_lfs_check_on"], true);

    let clone = json!({ "host": "gitlab.com", "repository": project, "parent": parent });
    service.ask_ok("clone_repository", clone).await;
    let cloned = service
        .wait_for(|document| {
            let row = site_row(document, "gitlab.com", project);
            row["job"].is_null() && row["folder"].is_string()
        })
        .await;
    assert_eq!(
        site_row(&cloned, "gitlab.com", project)["folder"],
        parent.join("field-notes").display().to_string()
    );

    service
        .ask_ok(
            "configure_lfs",
            json!({
                "host": "gitlab.com", "repository": project, "storage": "lab-nas",
                "is_site_lfs": false, "patterns": ["*.bin"], "is_convert": true,
                "is_push": false, "message": null,
            }),
        )
        .await;
    assert!(!gitlab.state().project(project).unwrap().is_lfs_enabled);
    let configured = service
        .wait_for(|document| {
            let row = site_row(document, "gitlab.com", project);
            row["job"].is_null() && row["lfs"] == "storage"
        })
        .await;
    let row = site_row(&configured, "gitlab.com", project);
    assert_eq!(row["failure"], Value::Null);
    assert_eq!(row["prefix"], format!("gitlab.com/{project}"));
    assert_eq!(
        fs::read_to_string(parent.join("field-notes").join(".lfsconfig")).unwrap(),
        format!(
            "[lfs]\n\turl = http://127.0.0.1:{}/s/lab-nas/gitlab.com/{project}\n",
            service.port
        )
    );

    gitlab.state().projects[1].may_change = false;
    let other = "gluono-test-group/press-kit";
    let bare = remotes.join(format!("{other}.git"));
    run_git(
        &root,
        &root,
        &["clone", "-q", "--bare", "work", &fakes::slash_path(&bare)],
    );
    let clone = json!({ "host": "gitlab.com", "repository": other, "parent": parent });
    service.ask_ok("clone_repository", clone).await;
    service
        .wait_for(|document| {
            let row = site_row(document, "gitlab.com", other);
            row["job"].is_null() && row["folder"].is_string()
        })
        .await;
    let code = service
        .ask_refused(
            "configure_lfs",
            json!({
                "host": "gitlab.com", "repository": other, "storage": "lab-nas",
                "is_site_lfs": false, "patterns": ["*.bin"], "is_convert": true,
                "is_push": false, "message": null,
            }),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert_eq!(code, "site_lfs_off_refused");
    assert!(!parent.join("press-kit").join(".lfsconfig").exists());
    service.stop().await;
}
