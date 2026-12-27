//! What the tests of the built program share: the program and git, run
//! with an environment that reaches nothing outside a scratch directory, a
//! fake GitHub, a fake GitLab and a fake S3 on loopback ports, the files of
//! a signed-in site, and a running service.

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

pub mod gitlab;
pub mod google_drive;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Returns a program's command without git's repository-local variables, as
/// Gluono starts its programs. A test run from a hook or from
/// `git rebase --exec` would otherwise reach that repository.
pub fn local_command(program: &Path) -> Command {
    let mut command = Command::new(program);
    for name in gluono::constants::ENV_GIT_LOCAL_VARIABLES {
        command.env_remove(name);
    }
    command
}

/// Returns a program with an environment that reaches nothing outside the
/// scratch directory: its home, its `--dev` root and git's global
/// configuration are there, git reads no system configuration, and its
/// language is English.
pub fn scratch_command(program: &Path, scratch: &Path) -> Command {
    let home = scratch.join("home");
    let mut command = local_command(program);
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

/// Returns the built `gluono` in the scratch environment, whose `--dev`
/// account is set up: its git configuration includes Gluono's file, unless
/// the test wrote that file itself.
pub fn gluono(scratch: &Path) -> Command {
    set_up_dev_account(scratch);
    gluono_not_set_up(scratch)
}

/// Returns the built `gluono` in the scratch environment, with the `--dev`
/// account as the test left it.
pub fn gluono_not_set_up(scratch: &Path) -> Command {
    scratch_command(Path::new(env!("CARGO_BIN_EXE_gluono")), scratch)
}

/// Writes the include of Gluono's file into the `--dev` account's git
/// configuration, when the file does not exist, as `gluono init` writes it.
pub fn set_up_dev_account(scratch: &Path) {
    let dev_root = scratch.join("dev");
    let person = dev_root.join("gitconfig");
    if person.exists() {
        return;
    }
    fs::create_dir_all(&dev_root).unwrap();
    let section =
        gluono::git_setup::include_section(&slash_path(&dev_root.join("gluono.gitconfig")));
    fs::write(&person, section).unwrap();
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
    local_command(Path::new("git"))
        .arg("--version")
        .output()
        .is_ok()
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

/// The account the fake signs in.
pub const FAKE_ACCOUNT: &str = "fake-account";

/// The one-time code the fake gives.
pub const FAKE_USER_CODE: &str = "FAKE-1234";

/// What a poll of the token endpoint answers during a device sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceAnswer {
    /// `authorization_pending`.
    Pending,
    /// `slow_down`, naming the interval 0.
    SlowDown,
    /// `access_denied`.
    Denied,
    /// `expired_token`.
    Expired,
    /// A token.
    Grant,
}

/// What the next API request answers in place of its own answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateLimit {
    /// 403 with `x-ratelimit-remaining: 0` and a reset 90 seconds away.
    Primary,
    /// 429 with `retry-after: 30`.
    Secondary,
}

/// A repository of the fake account.
#[derive(Debug, Clone)]
pub struct FakeRepository {
    /// The repository, as `owner/name`.
    pub name: String,
    /// Whether it is public.
    pub is_public: bool,
    /// The moment of its last push, as `GET /user/repos` writes it.
    pub pushed_at: String,
}

/// The fake's script and what it recorded.
#[derive(Debug)]
pub struct FakeState {
    /// The answers of the next polls, in order. An empty queue answers
    /// `authorization_pending`.
    pub device_answers: VecDeque<DeviceAnswer>,
    /// The `expires_in` of a device code.
    pub code_expires_in: u64,
    /// Whether a grant carries a refresh token and an end.
    pub is_expiring: bool,
    /// Whether a refresh answers `bad_refresh_token`.
    pub is_refresh_refused: bool,
    /// How long a refresh waits before it answers.
    pub refresh_delay: Duration,
    /// The answer of the next API request, when set.
    pub rate_limit: Option<RateLimit>,
    /// The account's repositories, in order.
    pub repositories: Vec<FakeRepository>,
    /// The repositories in one page of `GET /user/repos`.
    pub page_size: usize,
    /// The files at each repository's default branch, by repository and
    /// path.
    pub files: BTreeMap<(String, String), String>,
    /// The repositories whose tree listing the fake cuts short.
    pub truncated: BTreeSet<String>,
    /// The repositories with no commit, whose tree the fake answers with
    /// 409.
    pub empty: BTreeSet<String>,
    /// The access tokens the API takes.
    pub access_tokens: BTreeSet<String>,
    /// The refresh token a refresh takes.
    pub refresh_token: Option<String>,
    /// Every token and device code the fake gave, in order.
    pub issued: Vec<String>,
    /// Each request, as `METHOD /path?query`.
    pub requests: Vec<String>,
    /// The refresh requests.
    pub refresh_count: usize,
    /// The token requests of device sign-ins.
    pub poll_count: usize,
    /// The version of Gluono's latest release, as `0.2.0`, or `None` for no
    /// release.
    pub latest_release: Option<String>,
    /// The scope of the last device code request.
    pub asked_scope: Option<String>,
    /// The `scope` of a token answer, or `None` for an answer without it.
    pub granted_scope: Option<String>,
    /// The `X-OAuth-Scopes` of an API answer, or `None` for no header.
    pub header_scopes: Option<String>,
    /// The oids the site's own LFS holds, by repository as `owner/name`.
    pub lfs_held: BTreeSet<(String, String)>,
    /// Whether a request to the site's LFS answers 500.
    pub is_lfs_failing: bool,
    /// Whether a request to the site's LFS answers 401.
    pub is_lfs_unauthorized: bool,
    /// Whether the fake closes each connection with no answer, as a site
    /// the network does not reach. Its port stays its own.
    pub is_offline: bool,
    counter: usize,
    pushes: usize,
}

impl FakeState {
    /// Grants a new token as a sign-in or a refresh does, and returns the
    /// access token and the refresh token. Every older access token stops
    /// working.
    pub fn grant(&mut self) -> (String, Option<String>) {
        self.counter += 1;
        let access = format!("fake-access-token-{}", self.counter);
        self.access_tokens.clear();
        self.access_tokens.insert(access.clone());
        self.issued.push(access.clone());
        let refresh = self.is_expiring.then(|| {
            let refresh = format!("fake-refresh-token-{}", self.counter);
            self.issued.push(refresh.clone());
            refresh
        });
        self.refresh_token = refresh.clone();
        (access, refresh)
    }

    /// Returns the number of requests whose line starts with a text.
    pub fn count_of(&self, start: &str) -> usize {
        self.requests
            .iter()
            .filter(|line| line.starts_with(start))
            .count()
    }
}

/// A fake GitHub: the device endpoints, the token endpoint and the API.
pub struct FakeGithub {
    address: String,
    state: Arc<Mutex<FakeState>>,
    is_stopping: Arc<AtomicBool>,
    acceptor: Option<JoinHandle<()>>,
    connections: Arc<Mutex<Vec<JoinHandle<()>>>>,
}

impl FakeGithub {
    /// Starts a fake on a port the system picks, with five repositories in
    /// two pages and expiring tokens.
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let repositories = [
            ("atlas", false),
            ("press-kit", true),
            ("field-notes", false),
            ("lantern", true),
            ("tide-gen", false),
        ]
        .into_iter()
        .map(|(name, is_public)| FakeRepository {
            name: format!("{FAKE_ACCOUNT}/{name}"),
            is_public,
            pushed_at: "2026-12-24T00:00:00Z".to_owned(),
        })
        .collect();
        let state = Arc::new(Mutex::new(FakeState {
            device_answers: VecDeque::new(),
            code_expires_in: 900,
            is_expiring: true,
            is_refresh_refused: false,
            refresh_delay: Duration::ZERO,
            rate_limit: None,
            repositories,
            page_size: 3,
            files: BTreeMap::new(),
            truncated: BTreeSet::new(),
            empty: BTreeSet::new(),
            access_tokens: BTreeSet::new(),
            refresh_token: None,
            issued: Vec::new(),
            requests: Vec::new(),
            refresh_count: 0,
            poll_count: 0,
            latest_release: None,
            asked_scope: None,
            granted_scope: Some("repo,workflow".to_owned()),
            header_scopes: Some("repo, workflow".to_owned()),
            lfs_held: BTreeSet::new(),
            is_lfs_failing: false,
            is_lfs_unauthorized: false,
            is_offline: false,
            counter: 0,
            pushes: 0,
        }));
        let is_stopping = Arc::new(AtomicBool::new(false));
        let connections = Arc::new(Mutex::new(Vec::new()));
        let acceptor = {
            let state = Arc::clone(&state);
            let is_stopping = Arc::clone(&is_stopping);
            let connections = Arc::clone(&connections);
            let address = address.clone();
            thread::spawn(move || {
                for stream in listener.incoming() {
                    if is_stopping.load(Ordering::SeqCst) {
                        return;
                    }
                    let Ok(stream) = stream else { continue };
                    if state.lock().unwrap().is_offline {
                        continue;
                    }
                    let state = Arc::clone(&state);
                    let address = address.clone();
                    let handle = thread::spawn(move || serve(stream, &state, &address));
                    connections.lock().unwrap().push(handle);
                }
            })
        };
        Self {
            address,
            state,
            is_stopping,
            acceptor: Some(acceptor),
            connections,
        }
    }

    /// Returns the fake's base address, for the API and the web alike.
    pub fn address(&self) -> &str {
        &self.address
    }

    /// Returns the fake's script and records.
    pub fn state(&self) -> MutexGuard<'_, FakeState> {
        self.state.lock().unwrap()
    }

    /// Adds the pointer file of an object's contents to a repository's
    /// default branch, and makes the site's LFS hold the object when
    /// `is_held` is true. Returns the oid.
    pub fn add_pointer(
        &self,
        repository: &str,
        path: &str,
        contents: &str,
        is_held: bool,
    ) -> String {
        let oid = lfs_oid(contents);
        self.add_file(repository, path, &lfs_pointer(contents));
        if is_held {
            self.state()
                .lfs_held
                .insert((repository.to_owned(), oid.clone()));
        }
        oid
    }

    /// Adds a file at a repository's default branch, as a push does: the
    /// repository's `pushed_at` moves.
    pub fn add_file(&self, repository: &str, path: &str, text: &str) {
        let mut state = self.state();
        state
            .files
            .insert((repository.to_owned(), path.to_owned()), text.to_owned());
        state.pushes += 1;
        let pushes = state.pushes;
        let pushed_at = format!(
            "2026-12-24T{:02}:{:02}:{:02}Z",
            pushes / 3600 % 24,
            pushes / 60 % 60,
            pushes % 60
        );
        if let Some(found) = state
            .repositories
            .iter_mut()
            .find(|found| found.name == repository)
        {
            found.pushed_at = pushed_at;
        }
    }
}

impl Drop for FakeGithub {
    fn drop(&mut self) {
        self.is_stopping.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.address.trim_start_matches("http://"));
        if let Some(acceptor) = self.acceptor.take() {
            let _ = acceptor.join();
        }
        let handles: Vec<JoinHandle<()>> = self.connections.lock().unwrap().drain(..).collect();
        for handle in handles {
            let _ = handle.join();
        }
    }
}

/// Returns the built `gluono` in the scratch environment, with GitHub at
/// the fake.
pub fn gluono_at(scratch: &Path, fake_address: &str) -> Command {
    let mut command = gluono(scratch);
    command
        .env("GLUONO_DEV_GITHUB_API_ADDRESS", fake_address)
        .env("GLUONO_DEV_GITHUB_WEB_ADDRESS", fake_address);
    command
}

/// Writes `config.json` and `secrets.json` of a machine signed in to the
/// fake's account with a token that ends in a number of seconds.
pub fn write_signed_in(
    config_root: &Path,
    access: &str,
    refresh: Option<&str>,
    ends_in: Option<i64>,
) {
    fs::create_dir_all(config_root).unwrap();
    let config = serde_json::json!({
        "gluono": env!("CARGO_PKG_VERSION"),
        "sites": [{
            "kind": "github",
            "host": "github.com",
            "account": FAKE_ACCOUNT,
            "scopes": ["repo", "workflow"],
        }],
        "storages": [],
        "repositories": [],
        "appearance": { "language": "system", "theme": "system" },
        "is_start_at_login": true,
    });
    fs::write(
        config_root.join("config.json"),
        serde_json::to_string_pretty(&config).unwrap(),
    )
    .unwrap();
    let mut token = serde_json::json!({
        "host": "github.com",
        "account": FAKE_ACCOUNT,
        "token": access,
    });
    if let Some(refresh) = refresh {
        token["refresh_token"] = refresh.into();
    }
    if let Some(ends_in) = ends_in {
        token["expires_at"] = (unix_now() as i64 + ends_in).into();
    }
    let secrets = serde_json::json!({
        "gluono": env!("CARGO_PKG_VERSION"),
        "machine_key": "00".repeat(32),
        "sites": [token],
        "storages": [],
    });
    fs::write(
        config_root.join("secrets.json"),
        serde_json::to_string_pretty(&secrets).unwrap(),
    )
    .unwrap();
}

/// Returns the token stored for the fake's account in `secrets.json`.
pub fn stored_token(config_root: &Path) -> Option<String> {
    let text = fs::read_to_string(config_root.join("secrets.json")).unwrap();
    let secrets: serde_json::Value = serde_json::from_str(&text).unwrap();
    secrets["sites"]
        .as_array()?
        .iter()
        .find(|site| site["host"] == "github.com")
        .and_then(|site| site["token"].as_str())
        .map(str::to_owned)
}

/// Returns every file under a directory, `secrets.json` left out, with its
/// bytes.
pub fn files_except_secrets(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    let mut directories = vec![root.to_path_buf()];
    while let Some(directory) = directories.pop() {
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                directories.push(path);
            } else if path.file_name().is_some_and(|name| name != "secrets.json") {
                let bytes = fs::read(&path).unwrap();
                files.push((path, bytes));
            }
        }
    }
    files
}

/// Returns the seconds since the Unix epoch.
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// Serves one connection: reads one request and writes its answer.
fn serve(stream: TcpStream, state: &Mutex<FakeState>, address: &str) {
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let mut headers = BTreeMap::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    let length: usize = headers
        .get("content-length")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; length];
    if reader.read_exact(&mut body).is_err() {
        return;
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let target = parts.next().unwrap_or_default().to_owned();
    state
        .lock()
        .unwrap()
        .requests
        .push(format!("{method} {target}"));
    let answer = route(&method, &target, &headers, &body, state, address);
    let mut stream = reader.into_inner();
    let mut text = format!(
        "HTTP/1.1 {}\r\ncontent-type: {}\r\ncontent-length: {}\r\nconnection: close\r\n",
        answer.status,
        answer.content_type,
        answer.body.len()
    );
    for (name, value) in &answer.headers {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    text.push_str("\r\n");
    let _ = stream.write_all(text.as_bytes());
    let _ = stream.write_all(answer.body.as_bytes());
    let _ = stream.flush();
}

/// An answer of the fake.
struct Answer {
    status: &'static str,
    content_type: &'static str,
    headers: Vec<(String, String)>,
    body: String,
}

impl Answer {
    fn json(status: &'static str, value: serde_json::Value) -> Self {
        Self {
            status,
            content_type: "application/json",
            headers: Vec::new(),
            body: value.to_string(),
        }
    }
}

fn route(
    method: &str,
    target: &str,
    headers: &BTreeMap<String, String>,
    body: &[u8],
    state: &Mutex<FakeState>,
    address: &str,
) -> Answer {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let form = decode_form(&String::from_utf8_lossy(body));
    match (method, path) {
        ("POST", "/login/device/code") => {
            let mut state = state.lock().unwrap();
            state.asked_scope = form.get("scope").cloned();
            state.counter += 1;
            let device_code = format!("fake-device-code-{}", state.counter);
            state.issued.push(device_code.clone());
            Answer::json(
                "200 OK",
                serde_json::json!({
                    "device_code": device_code,
                    "user_code": FAKE_USER_CODE,
                    "verification_uri": format!("{address}/login/device"),
                    "expires_in": state.code_expires_in,
                    "interval": 0,
                }),
            )
        }
        ("POST", "/login/oauth/access_token") => token_answer(&form, state),
        ("POST", _) if path.ends_with(".git/info/lfs/objects/batch") => {
            lfs_batch_answer(path, headers, body, state)
        }
        ("GET", _) => api_answer(path, query, headers, state, address),
        _ => Answer::json(
            "404 Not Found",
            serde_json::json!({ "message": "Not Found" }),
        ),
    }
}

/// Returns the bytes of a base64 text, or `None` for another text.
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bits = 0_u32;
    let mut count = 0;
    let mut bytes = Vec::new();
    for byte in text.trim_end_matches('=').bytes() {
        let value = ALPHABET.iter().position(|letter| *letter == byte)? as u32;
        bits = (bits << 6) | value;
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    Some(bytes)
}

/// Answers the site's LFS Batch API: an object it holds with a download
/// action, any other with error 404.
fn lfs_batch_answer(
    path: &str,
    headers: &BTreeMap<String, String>,
    body: &[u8],
    state: &Mutex<FakeState>,
) -> Answer {
    let state = state.lock().unwrap();
    if state.is_lfs_failing {
        return Answer::json(
            "500 Internal Server Error",
            serde_json::json!({ "message": "down" }),
        );
    }
    let password = headers
        .get("authorization")
        .and_then(|value| value.strip_prefix("Basic "))
        .and_then(decode_base64)
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|pair| {
            pair.split_once(':')
                .map(|(_, password)| password.to_owned())
        })
        .unwrap_or_default();
    if state.is_lfs_unauthorized || !state.access_tokens.contains(&password) {
        return Answer::json(
            "401 Unauthorized",
            serde_json::json!({ "message": "Credentials needed" }),
        );
    }
    let repository = path
        .trim_start_matches('/')
        .trim_end_matches(".git/info/lfs/objects/batch")
        .to_owned();
    let request: serde_json::Value = serde_json::from_slice(body).unwrap();
    assert_eq!(request["operation"], "download");
    let objects: Vec<serde_json::Value> = request["objects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|object| {
            let oid = object["oid"].as_str().unwrap().to_owned();
            if state.lfs_held.contains(&(repository.clone(), oid.clone())) {
                serde_json::json!({
                    "oid": oid,
                    "size": object["size"],
                    "actions": { "download": { "href": "https://lfs.invalid/signed-address" } },
                })
            } else {
                serde_json::json!({
                    "oid": oid,
                    "size": object["size"],
                    "error": { "code": 404, "message": "Object does not exist on the server" },
                })
            }
        })
        .collect();
    assert!(
        objects.len() <= 100,
        "{} objects in one request",
        objects.len()
    );
    let mut answer = Answer::json("200 OK", serde_json::json!({ "objects": objects }));
    answer.content_type = "application/vnd.git-lfs+json";
    answer
}

fn token_answer(form: &BTreeMap<String, String>, state: &Mutex<FakeState>) -> Answer {
    let grant_type = form.get("grant_type").map(String::as_str);
    if grant_type == Some("refresh_token") {
        let delay = {
            let mut state = state.lock().unwrap();
            state.refresh_count += 1;
            state.refresh_delay
        };
        thread::sleep(delay);
        let mut state = state.lock().unwrap();
        let is_current = state.refresh_token.is_some()
            && form.get("refresh_token") == state.refresh_token.as_ref();
        if state.is_refresh_refused || !is_current {
            return Answer::json(
                "200 OK",
                serde_json::json!({ "error": "bad_refresh_token" }),
            );
        }
        return grant_answer(&mut state);
    }
    let mut state = state.lock().unwrap();
    state.poll_count += 1;
    let answer = state
        .device_answers
        .pop_front()
        .unwrap_or(DeviceAnswer::Pending);
    let error = match answer {
        DeviceAnswer::Grant => return grant_answer(&mut state),
        DeviceAnswer::Pending => serde_json::json!({ "error": "authorization_pending" }),
        DeviceAnswer::SlowDown => serde_json::json!({ "error": "slow_down", "interval": 0 }),
        DeviceAnswer::Denied => serde_json::json!({ "error": "access_denied" }),
        DeviceAnswer::Expired => serde_json::json!({ "error": "expired_token" }),
    };
    Answer::json("200 OK", error)
}

fn grant_answer(state: &mut FakeState) -> Answer {
    let (access, refresh) = state.grant();
    let mut answer = serde_json::json!({
        "access_token": access,
        "token_type": "bearer",
    });
    if let Some(scope) = &state.granted_scope {
        answer["scope"] = scope.as_str().into();
    }
    if let Some(refresh) = refresh {
        answer["refresh_token"] = refresh.into();
        answer["expires_in"] = 28_800.into();
        answer["refresh_token_expires_in"] = 15_724_800.into();
    }
    Answer::json("200 OK", answer)
}

fn api_answer(
    path: &str,
    query: &str,
    headers: &BTreeMap<String, String>,
    state: &Mutex<FakeState>,
    address: &str,
) -> Answer {
    let mut state = state.lock().unwrap();
    if path == "/repos/iffiX/gluono/releases/latest" {
        return match &state.latest_release {
            Some(version) => Answer::json(
                "200 OK",
                serde_json::json!({
                    "tag_name": format!("v{version}"),
                    "html_url": format!("{address}/iffiX/gluono/releases/tag/v{version}"),
                }),
            ),
            None => Answer::json(
                "404 Not Found",
                serde_json::json!({ "message": "Not Found" }),
            ),
        };
    }
    let token = headers
        .get("authorization")
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or_default();
    if !state.access_tokens.contains(token) {
        return Answer::json(
            "401 Unauthorized",
            serde_json::json!({ "message": "Bad credentials" }),
        );
    }
    if let Some(rate_limit) = state.rate_limit.take() {
        let mut answer = Answer::json(
            "403 Forbidden",
            serde_json::json!({ "message": "API rate limit exceeded" }),
        );
        match rate_limit {
            RateLimit::Primary => {
                answer.headers = vec![
                    ("x-ratelimit-remaining".to_owned(), "0".to_owned()),
                    (
                        "x-ratelimit-reset".to_owned(),
                        (unix_now() + 90).to_string(),
                    ),
                ];
            }
            RateLimit::Secondary => {
                answer.status = "429 Too Many Requests";
                answer.headers = vec![("retry-after".to_owned(), "30".to_owned())];
            }
        }
        return answer;
    }
    if path == "/user" {
        let mut answer = Answer::json("200 OK", serde_json::json!({ "login": FAKE_ACCOUNT }));
        if let Some(scopes) = &state.header_scopes {
            answer.headers = vec![("x-oauth-scopes".to_owned(), scopes.clone())];
        }
        return answer;
    }
    if path == "/user/repos" {
        let parameters = decode_form(query);
        assert_eq!(
            parameters.get("affiliation").map(String::as_str),
            Some("owner")
        );
        let page: usize = parameters
            .get("page")
            .and_then(|page| page.parse().ok())
            .unwrap_or(1);
        let start = (page - 1) * state.page_size;
        let items: Vec<serde_json::Value> = state
            .repositories
            .iter()
            .skip(start)
            .take(state.page_size)
            .map(|repository| {
                serde_json::json!({
                    "full_name": repository.name,
                    "private": !repository.is_public,
                    "default_branch": "main",
                    "pushed_at": repository.pushed_at,
                })
            })
            .collect();
        let mut answer = Answer::json("200 OK", serde_json::Value::Array(items));
        if start + state.page_size < state.repositories.len() {
            answer.headers = vec![(
                "link".to_owned(),
                format!(
                    "<{address}/user/repos?affiliation=owner&per_page=100&page={}>; rel=\"next\"",
                    page + 1
                ),
            )];
        }
        return answer;
    }
    if let Some(rest) = path.strip_prefix("/repos/")
        && let Some(repository) = rest.strip_suffix("/git/trees/HEAD")
    {
        assert_eq!(
            decode_form(query).get("recursive").map(String::as_str),
            Some("1")
        );
        if state.empty.contains(repository) {
            return Answer::json(
                "409 Conflict",
                serde_json::json!({ "message": "Git Repository is empty." }),
            );
        }
        let tree: Vec<serde_json::Value> = state
            .files
            .iter()
            .filter(|((owner, _), _)| owner == repository)
            .map(|((_, file), text)| {
                serde_json::json!({
                    "path": file,
                    "mode": "100644",
                    "type": "blob",
                    "sha": blob_id(repository, file, text),
                    "size": text.len(),
                })
            })
            .collect();
        return Answer::json(
            "200 OK",
            serde_json::json!({
                "sha": "0000000000000000000000000000000000000000",
                "tree": tree,
                "truncated": state.truncated.contains(repository),
            }),
        );
    }
    if let Some(rest) = path.strip_prefix("/repos/")
        && let Some((repository, id)) = rest.split_once("/git/blobs/")
    {
        assert_eq!(
            headers.get("accept").map(String::as_str),
            Some("application/vnd.github.raw+json")
        );
        let found = state
            .files
            .iter()
            .find(|((owner, file), text)| owner == repository && blob_id(owner, file, text) == id);
        return match found {
            Some((_, text)) => Answer {
                status: "200 OK",
                content_type: "application/vnd.github.raw+json",
                headers: Vec::new(),
                body: text.clone(),
            },
            None => Answer::json(
                "404 Not Found",
                serde_json::json!({ "message": "Not Found" }),
            ),
        };
    }
    Answer::json(
        "404 Not Found",
        serde_json::json!({ "message": "Not Found" }),
    )
}

/// Returns the fake's id of a file's blob: 40 hex digits of the SHA-256 of
/// its repository, its path and its text.
fn blob_id(repository: &str, path: &str, text: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("{repository}\0{path}\0{text}").as_bytes());
    digest
        .iter()
        .take(20)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Returns the fields of a form or a query.
fn decode_form(text: &str) -> BTreeMap<String, String> {
    text.split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode_component(name), decode_component(value))
        })
        .collect()
}

/// Returns a form component with `+` and `%XX` decoded.
fn decode_component(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => decoded.push(b' '),
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap();
                decoded.push(u8::from_str_radix(hex, 16).unwrap());
                index += 2;
            }
            byte => decoded.push(byte),
        }
        index += 1;
    }
    String::from_utf8(decoded).unwrap()
}

/// A fake S3 bucket `gluono`, addressed by path. A HEAD of an object it
/// holds returns the object's size, and of any other 404. Every request
/// returns 403 from a refusing fake. An accepting fake stores the size of
/// each PUT after a delay, one request at a time.
pub struct FakeS3 {
    address: String,
    sizes: Arc<Mutex<BTreeMap<String, u64>>>,
    is_stopping: Arc<AtomicBool>,
    acceptor: Option<JoinHandle<()>>,
}

impl FakeS3 {
    /// Starts a fake on a port the system picks.
    ///
    /// # Arguments
    ///
    /// * `objects` - The keys it holds, with their sizes.
    pub fn start(objects: &[(&str, u64)], is_refusing: bool) -> Self {
        Self::start_with(objects, is_refusing, None)
    }

    /// Starts a fake that holds nothing and takes each PUT after a delay.
    pub fn start_accepting(put_delay: Duration) -> Self {
        Self::start_with(&[], false, Some(put_delay))
    }

    fn start_with(objects: &[(&str, u64)], is_refusing: bool, put_delay: Option<Duration>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let sizes: BTreeMap<String, u64> = objects
            .iter()
            .map(|(key, size)| (format!("/gluono/{key}"), *size))
            .collect();
        let sizes = Arc::new(Mutex::new(sizes));
        let is_stopping = Arc::new(AtomicBool::new(false));
        let acceptor = {
            let is_stopping = Arc::clone(&is_stopping);
            let sizes = Arc::clone(&sizes);
            thread::spawn(move || {
                for stream in listener.incoming() {
                    if is_stopping.load(Ordering::SeqCst) {
                        return;
                    }
                    let Ok(stream) = stream else { continue };
                    serve_s3(stream, &sizes, is_refusing, put_delay);
                }
            })
        };
        Self {
            address,
            sizes,
            is_stopping,
            acceptor: Some(acceptor),
        }
    }

    /// Returns the fake's endpoint.
    pub fn address(&self) -> &str {
        &self.address
    }

    /// Returns how many objects the fake holds.
    pub fn object_count(&self) -> usize {
        self.sizes.lock().unwrap().len()
    }
}

impl Drop for FakeS3 {
    fn drop(&mut self) {
        self.is_stopping.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.address.trim_start_matches("http://"));
        if let Some(acceptor) = self.acceptor.take() {
            let _ = acceptor.join();
        }
    }
}

/// Answers one request of the fake S3 and closes the connection. A PUT is
/// taken only with a delay, and its body's length is stored.
fn serve_s3(
    stream: TcpStream,
    sizes: &Mutex<BTreeMap<String, u64>>,
    is_refusing: bool,
    put_delay: Option<Duration>,
) {
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let mut length = 0_u64;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim_end().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();
    let path = target.split('?').next().unwrap_or_default().to_owned();
    let head = match (is_refusing, method, put_delay) {
        (true, _, _) => "HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n".to_owned(),
        (false, "PUT", Some(delay)) => {
            let read = io::copy(&mut (&mut reader).take(length), &mut io::sink()).unwrap_or(0);
            thread::sleep(delay);
            sizes.lock().unwrap().insert(path, read);
            "HTTP/1.1 200 OK\r\netag: \"fake\"\r\ncontent-length: 0\r\n".to_owned()
        }
        (false, _, _) => match sizes.lock().unwrap().get(&path) {
            Some(size) => format!(
                "HTTP/1.1 200 OK\r\ncontent-length: {size}\r\n\
                 last-modified: Wed, 23 Dec 2026 12:00:00 GMT\r\n"
            ),
            None => "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n".to_owned(),
        },
    };
    let mut stream = reader.into_inner();
    let _ = stream.write_all(format!("{head}connection: close\r\n\r\n").as_bytes());
    let _ = stream.flush();
}

/// A `gluono --dev serve` started on a port the system picks, with its
/// standard error read line by line.
pub struct ServeProcess {
    child: Child,
    port: u16,
    lines: Receiver<String>,
    reader: Option<JoinHandle<()>>,
}

impl ServeProcess {
    /// Starts the service in the scratch environment and waits for its
    /// start line.
    pub fn start(scratch: &Path) -> Self {
        Self::start_on(scratch, 0, &[])
    }

    /// Starts the service in the scratch environment with the port
    /// repositories name and the spare ports, and waits for its start line.
    pub fn start_on(scratch: &Path, named_port: u16, spare_ports: &[u16]) -> Self {
        let spare_ports: Vec<String> = spare_ports.iter().map(u16::to_string).collect();
        let mut child = gluono(scratch)
            .env("GLUONO_DEV_SERVICE_PORT", named_port.to_string())
            .env("GLUONO_DEV_SERVICE_SPARE_PORTS", spare_ports.join(","))
            .args(["--dev", "serve"])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stderr = child.stderr.take().unwrap();
        let (sender, lines) = mpsc::channel();
        let reader = thread::spawn(move || {
            for line in BufReader::new(stderr).lines() {
                let Ok(line) = line else { return };
                if sender.send(line).is_err() {
                    return;
                }
            }
        });
        let mut process = Self {
            child,
            port: 0,
            lines,
            reader: Some(reader),
        };
        let start = process.wait_for_line(" start 127.0.0.1:");
        let port = start.split("127.0.0.1:").nth(1).unwrap();
        process.port = port.split_whitespace().next().unwrap().parse().unwrap();
        process
    }

    /// Returns the port the service listens on.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Returns the first line of the standard error that contains the text,
    /// waiting up to 30 seconds.
    pub fn wait_for_line(&mut self, text: &str) -> String {
        loop {
            let line = self
                .lines
                .recv_timeout(Duration::from_secs(30))
                .unwrap_or_else(|error| panic!("no line with {text:?}: {error}"));
            if line.contains(text) {
                return line;
            }
        }
    }

    /// Stops the service with SIGTERM where a `kill` program exists, and
    /// returns its exit status. Without one, the process is killed and the
    /// status is `None`.
    pub fn stop(mut self) -> Option<ExitStatus> {
        let pid = self.child.id().to_string();
        let is_signalled = Command::new("kill")
            .args(["-TERM", &pid])
            .status()
            .is_ok_and(|status| status.success());
        if !is_signalled {
            let _ = self.child.kill();
        }
        let status = self.child.wait().unwrap();
        if let Some(reader) = self.reader.take() {
            reader.join().unwrap();
        }
        is_signalled.then_some(status)
    }
}

impl Drop for ServeProcess {
    fn drop(&mut self) {
        if self.reader.is_some() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// Returns a port no other call of this process returned, below the range
/// the system hands out for port 0 on Linux, macOS and Windows. A test that
/// binds `127.0.0.1:0` then never gets it. The first port depends on the
/// process id, so two test processes start apart. A port that takes a
/// connection is passed by. The port is never bound here: a child process
/// another test starts holds a copy of a socket until it runs its program,
/// and the port would stay taken.
pub fn unused_port() -> u16 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    // Below 32768, where Linux starts the ports of port 0, and above the
    // ports Gluono's services take.
    const FIRST: u32 = 24_000;
    const COUNT: u32 = 8_000;
    let start = std::process::id().wrapping_mul(97) % COUNT;
    for _ in 0..COUNT {
        let offset = (start + NEXT.fetch_add(1, Ordering::Relaxed)) % COUNT;
        let port = u16::try_from(FIRST + offset).unwrap();
        let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        let timeout = std::time::Duration::from_secs(1);
        if std::net::TcpStream::connect_timeout(&address, timeout).is_err() {
            return port;
        }
    }
    panic!("no unused port from {FIRST}");
}

/// Sends a GET to a port of `127.0.0.1`, and returns the status line and
/// the body.
pub fn http_get(port: u16, path: &str) -> (String, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\nconnection: close\r\n\r\n"
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    (head.lines().next().unwrap().to_owned(), body.to_owned())
}

// --- LFS histories ---

/// The service's port under `--dev`, which a scratch clone's `.lfsconfig`
/// names.
pub const LFS_DEV_PORT: u16 = gluono::constants::SERVICE_DEV_PORT;

/// The directory storage of an [`LfsScratch`].
pub const LFS_STORAGE: &str = "lab-nas";

/// The age of an object the scratch storage holds.
pub const LFS_OLD: Duration = Duration::from_secs(10 * 24 * 3600);

/// Returns an LFS object's oid: the SHA-256 of its contents in hex.
pub fn lfs_oid(contents: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(contents.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Returns the pointer file of an LFS object's contents.
pub fn lfs_pointer(contents: &str) -> String {
    format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
        lfs_oid(contents),
        contents.len()
    )
}

/// Returns a path as git's configuration and a `file://` address take it,
/// with `/` between its parts.
pub fn slash_path(path: &Path) -> String {
    path.to_str().unwrap().replace('\\', "/")
}

/// A scratch machine for the LFS commands: a `--dev` root with the
/// directory storage `lab-nas`, bare remotes that `https://github.com/`
/// reaches through `insteadOf`, and the name of each object it made.
pub struct LfsScratch {
    /// The scratch directory, removed when the value drops.
    pub root: tempfile::TempDir,
    /// The directory storage.
    pub storage: PathBuf,
    /// The name of each object, by oid.
    pub names: BTreeMap<String, String>,
    /// The contents of each object, by name.
    pub contents: BTreeMap<String, String>,
}

impl LfsScratch {
    /// Returns a scratch machine with the storage added, or `None` when
    /// git is not on the `PATH`.
    pub fn with_storage() -> Option<Self> {
        let scratch = Self::new()?;
        let added = scratch.gluono(
            scratch.root.path(),
            &[
                "storage",
                "add",
                "--yes",
                "--kind",
                "directory",
                "--path",
                scratch.storage.to_str().unwrap(),
                "--name",
                LFS_STORAGE,
            ],
            "",
        );
        assert!(added.status.success(), "{added:?}");
        Some(scratch)
    }

    /// Returns a scratch machine whose storage is not added to `config.json`,
    /// or `None` when git is not on the `PATH`. It runs no `gluono`.
    pub fn new() -> Option<Self> {
        if !has_git() {
            return None;
        }
        let root = tempfile::tempdir().unwrap();
        let remotes = root.path().join("remotes");
        let storage = root.path().join("nas");
        fs::create_dir_all(&remotes).unwrap();
        fs::create_dir_all(&storage).unwrap();
        fs::create_dir_all(root.path().join("dev")).unwrap();
        let remotes_text = slash_path(&remotes);
        let address = if remotes_text.starts_with('/') {
            format!("file://{remotes_text}/")
        } else {
            format!("file:///{remotes_text}/")
        };
        let config = format!(
            "[user]\n\tname = Lab User\n\temail = user@lab.invalid\n[init]\n\tdefaultBranch = main\n\
             [url \"{address}\"]\n\tinsteadOf = https://github.com/\n[protocol \"file\"]\n\tallow = always\n"
        );
        fs::write(root.path().join("gitconfig"), &config).unwrap();
        let dev_root = root.path().join("dev");
        let include =
            gluono::git_setup::include_section(&slash_path(&dev_root.join("gluono.gitconfig")));
        fs::write(dev_root.join("gitconfig"), format!("{config}{include}")).unwrap();
        Some(Self {
            root,
            storage,
            names: BTreeMap::new(),
            contents: BTreeMap::new(),
        })
    }

    /// Returns the scratch directory.
    pub fn path(&self) -> &Path {
        self.root.path()
    }

    /// Runs git in a folder and returns its standard output.
    pub fn git(&self, folder: &Path, arguments: &[&str]) -> String {
        let output = git(self.path(), &self.path().join("gitconfig"))
            .current_dir(folder)
            .args(arguments)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {arguments:?} in {}: {}",
            folder.display(),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    /// Runs `gluono --dev` in a folder, with a text on its standard input.
    pub fn gluono(&self, folder: &Path, arguments: &[&str], input: &str) -> Output {
        run_with_input(
            gluono(self.path())
                .current_dir(folder)
                .arg("--dev")
                .args(arguments),
            input,
        )
    }

    /// Returns a new bare remote of a repository, `owner/name`.
    pub fn new_remote(&self, repository: &str) -> PathBuf {
        let remote = self
            .path()
            .join("remotes")
            .join(format!("{repository}.git"));
        fs::create_dir_all(&remote).unwrap();
        self.git(&remote, &["init", "-q", "--bare"]);
        remote
    }

    /// Returns a new local clone in a folder of the scratch directory: its
    /// `.lfsconfig` names the storage and a prefix, `*.bin` is tracked, and
    /// its remote `origin` is the repository on `github.com`.
    pub fn new_clone(&self, folder: &str, repository: &str, prefix: &str) -> PathBuf {
        let work = self.path().join(folder);
        fs::create_dir_all(&work).unwrap();
        self.git(&work, &["init", "-q"]);
        fs::write(
            work.join(".lfsconfig"),
            format!("[lfs]\n\turl = http://127.0.0.1:{LFS_DEV_PORT}/s/{LFS_STORAGE}/{prefix}\n"),
        )
        .unwrap();
        fs::write(
            work.join(".gitattributes"),
            "*.bin filter=lfs diff=lfs merge=lfs -text\n",
        )
        .unwrap();
        let address = format!("https://github.com/{repository}.git");
        self.git(&work, &["remote", "add", "origin", &address]);
        work
    }

    /// Writes the pointer file of an object into a clone's working tree and
    /// records the object's name.
    pub fn put_file(&mut self, work: &Path, path: &str, name: &str) {
        let contents = format!("{name} contents\n");
        let file = work.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, lfs_pointer(&contents)).unwrap();
        self.names.insert(lfs_oid(&contents), name.to_owned());
        self.contents.insert(name.to_owned(), contents);
    }

    /// Commits every change of a clone and returns the commit's id.
    pub fn commit(&self, work: &Path, message: &str) -> String {
        self.git(work, &["add", "-A"]);
        self.git(work, &["commit", "-q", "-m", message]);
        self.git(work, &["rev-parse", "HEAD"]).trim().to_owned()
    }

    /// Puts an object into the storage under a prefix, stored an age ago.
    pub fn store(&mut self, prefix: &str, name: &str, age: Duration) {
        let contents = self
            .contents
            .entry(name.to_owned())
            .or_insert_with(|| format!("{name} contents\n"))
            .clone();
        let oid = lfs_oid(&contents);
        self.names.insert(oid.clone(), name.to_owned());
        let file = self
            .storage
            .join(prefix)
            .join(&oid[0..2])
            .join(&oid[2..4])
            .join(&oid);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, &contents).unwrap();
        fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(SystemTime::now() - age)
            .unwrap();
    }

    /// Returns the oid of an object by its name.
    pub fn oid(&self, name: &str) -> String {
        lfs_oid(&self.contents[name])
    }

    /// Returns every file of the storage as a key and a size, in key order.
    pub fn listing(&self) -> Vec<(String, u64)> {
        let mut listing: Vec<(String, u64)> = files_except_secrets(&self.storage)
            .into_iter()
            .map(|(path, bytes)| {
                let key = slash_path(path.strip_prefix(&self.storage).unwrap());
                (key, bytes.len() as u64)
            })
            .collect();
        listing.sort();
        listing
    }

    /// Returns the names of the objects of the storage under a key prefix,
    /// in name order.
    pub fn names_under(&self, prefix: &str) -> Vec<String> {
        let mut names: Vec<String> = self
            .listing()
            .into_iter()
            .filter(|(key, _)| key.starts_with(prefix))
            .map(|(key, _)| {
                let oid = key.rsplit('/').next().unwrap().to_owned();
                self.names.get(&oid).cloned().unwrap_or(oid)
            })
            .collect();
        names.sort();
        names
    }

    /// Records local folders of repositories in `config.json`.
    pub fn record_folders(&self, folders: &[(&str, &Path)]) {
        let path = self.path().join("dev").join("config.json");
        let mut config: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        config["repositories"] = folders
            .iter()
            .map(|(repository, folder)| {
                serde_json::json!({ "host": "github.com", "name": repository, "folder": folder })
            })
            .collect();
        fs::write(&path, serde_json::to_string_pretty(&config).unwrap()).unwrap();
    }
}

/// Builds a clone `tide` of a repository, its prefix the repository's name:
/// `data.bin` at W1 then W2 and `model.bin` at M1, pushed, with each object
/// in the storage 10 days old. In use: W2 and M1. Obsolete: W1. Each object
/// is 12 bytes.
pub fn build_two_files(scratch: &mut LfsScratch, repository: &str) -> PathBuf {
    scratch.new_remote(repository);
    let work = scratch.new_clone("tide", repository, repository);
    scratch.put_file(&work, "data.bin", "W1");
    scratch.put_file(&work, "model.bin", "M1");
    scratch.commit(&work, "W1");
    scratch.put_file(&work, "data.bin", "W2");
    scratch.commit(&work, "W2");
    scratch.git(&work, &["push", "-q", "origin", "main"]);
    for name in ["W1", "W2", "M1"] {
        scratch.store(repository, name, LFS_OLD);
    }
    work
}

/// The history of experiment E8 on a scratch machine, pushed to the remote
/// of `acme/atlas`, with every object in the storage.
pub struct E8History {
    /// The local clone, which has not fetched `remote-only` yet.
    pub work: PathBuf,
    /// The id of each commit, by its message.
    pub commits: BTreeMap<String, String>,
}

/// The objects E8 counts in use by hand.
pub const E8_IN_USE: [&str; 8] = ["A2", "A3", "AD", "AF", "F1", "N1", "R2", "T1"];

/// The objects E8 counts obsolete by hand.
pub const E8_OBSOLETE: [&str; 3] = ["A1", "D1", "R1"];

/// Builds the history of experiment E8 in the clone
/// `work` of `acme/atlas`, with the pointer files written by hand:
///
/// ```text
/// C1  model.bin=A1  tex.bin=T1  old.bin=D1  notes.dat plain
/// C2  model.bin=A2, old.bin deleted           tag v1
///     feature: model.bin=AF, feat.bin=F1      tag feat-v1 (annotated),
///                                             branch then deleted
/// C3  model.bin=A3
/// C4  tex.bin renamed to textures/tex.bin
/// C5  *.dat tracked, notes.dat=N1
/// dev (from C5): model.bin=AD
/// origin/remote-only, pushed from a second clone: only.bin=R1, then R2
/// ```
///
/// Every object is in the storage under `acme/atlas`, 10 days old. The
/// storage also has U1, which no history names, and A1
/// under `acme/other`.
pub fn build_e8(scratch: &mut LfsScratch) -> E8History {
    build_e8_of(scratch, "acme/atlas")
}

/// Builds the history of [`build_e8`] for a repository and the prefix of
/// its name.
pub fn build_e8_of(scratch: &mut LfsScratch, repository: &str) -> E8History {
    scratch.new_remote(repository);
    let work = scratch.new_clone("work", repository, repository);
    let mut commits = BTreeMap::new();
    scratch.put_file(&work, "model.bin", "A1");
    scratch.put_file(&work, "tex.bin", "T1");
    scratch.put_file(&work, "old.bin", "D1");
    fs::write(work.join("notes.dat"), "plain notes\n").unwrap();
    commits.insert("C1".to_owned(), scratch.commit(&work, "C1"));
    scratch.put_file(&work, "model.bin", "A2");
    fs::remove_file(work.join("old.bin")).unwrap();
    commits.insert("C2".to_owned(), scratch.commit(&work, "C2"));
    scratch.git(&work, &["tag", "v1"]);
    scratch.git(&work, &["checkout", "-q", "-b", "feature"]);
    scratch.put_file(&work, "model.bin", "AF");
    scratch.put_file(&work, "feat.bin", "F1");
    commits.insert("F1".to_owned(), scratch.commit(&work, "F1"));
    scratch.git(&work, &["tag", "-a", "feat-v1", "-m", "Feature one."]);
    scratch.git(&work, &["checkout", "-q", "main"]);
    scratch.git(&work, &["branch", "-q", "-D", "feature"]);
    scratch.put_file(&work, "model.bin", "A3");
    commits.insert("C3".to_owned(), scratch.commit(&work, "C3"));
    fs::create_dir_all(work.join("textures")).unwrap();
    scratch.git(&work, &["mv", "tex.bin", "textures/tex.bin"]);
    commits.insert("C4".to_owned(), scratch.commit(&work, "C4"));
    fs::write(
        work.join(".gitattributes"),
        "*.bin filter=lfs diff=lfs merge=lfs -text\n*.dat filter=lfs diff=lfs merge=lfs -text\n",
    )
    .unwrap();
    scratch.put_file(&work, "notes.dat", "N1");
    commits.insert("C5".to_owned(), scratch.commit(&work, "C5"));
    scratch.git(&work, &["checkout", "-q", "-b", "dev"]);
    scratch.put_file(&work, "model.bin", "AD");
    commits.insert("D1".to_owned(), scratch.commit(&work, "D1"));
    scratch.git(&work, &["checkout", "-q", "main"]);
    scratch.git(&work, &["push", "-q", "origin", "main", "dev", "--tags"]);
    let other = scratch.path().join("other");
    let address = format!("https://github.com/{repository}.git");
    scratch.git(scratch.path(), &["clone", "-q", &address, "other"]);
    scratch.git(&other, &["checkout", "-q", "-b", "remote-only"]);
    scratch.put_file(&other, "only.bin", "R1");
    commits.insert("R1".to_owned(), scratch.commit(&other, "R1"));
    scratch.put_file(&other, "only.bin", "R2");
    commits.insert("R2".to_owned(), scratch.commit(&other, "R2"));
    scratch.git(&other, &["push", "-q", "origin", "remote-only"]);
    for name in E8_IN_USE.iter().chain(&E8_OBSOLETE) {
        scratch.store(repository, name, LFS_OLD);
    }
    scratch.store(repository, "U1", LFS_OLD);
    scratch.store("acme/other", "A1", LFS_OLD);
    E8History { work, commits }
}

/// A fake `systemctl --user` with its state in files of its directory:
/// `no_session` makes it report no service manager, `enabled` and `active`
/// are the unit's state, and `calls` lists every call.
const FAKE_SYSTEMCTL: &str = r#"#!/bin/sh
state="$(dirname "$0")"
echo "$*" >> "$state/calls"
[ "$1" = "--user" ] || exit 2
shift
case "$1" in
  is-system-running)
    if [ -e "$state/no_session" ]; then echo offline; exit 1; fi
    echo running ;;
  daemon-reload) ;;
  enable) touch "$state/enabled" ;;
  disable) rm -f "$state/enabled" ;;
  is-enabled)
    if [ -e "$state/enabled" ]; then echo enabled; else echo disabled; exit 1; fi ;;
  start) touch "$state/active" ;;
  stop) rm -f "$state/active" ;;
  *) exit 3 ;;
esac
"#;

/// A fake launchctl with its state in files of its directory, for the user
/// id 501: `no_session` makes the GUI domain missing, `loaded`, `running`
/// and `disabled` are the service's state, and `calls` lists every call.
const FAKE_LAUNCHCTL: &str = r#"#!/bin/sh
state="$(dirname "$0")"
echo "$*" >> "$state/calls"
label=com.gluono.service
case "$1" in
  print)
    [ -e "$state/no_session" ] && exit 113
    case "$2" in
      gui/501) ;;
      gui/501/$label) [ -e "$state/loaded" ] || exit 113 ;;
      *) exit 113 ;;
    esac ;;
  print-disabled)
    [ -e "$state/no_session" ] && exit 113
    if [ -e "$state/disabled" ]; then echo "	\"$label\" => disabled"; fi ;;
  bootstrap)
    [ -e "$state/disabled" ] && exit 119
    touch "$state/loaded" "$state/running" ;;
  bootout) [ -e "$state/loaded" ] || exit 113; rm -f "$state/loaded" "$state/running" ;;
  kickstart) [ -e "$state/loaded" ] || exit 113; touch "$state/running" ;;
  enable) rm -f "$state/disabled" ;;
  disable) touch "$state/disabled" ;;
  *) exit 64 ;;
esac
"#;

/// A fake id that prints the user id 501.
const FAKE_ID: &str = "#!/bin/sh\necho 501\n";

/// Writes fake `systemctl`, `launchctl` and `id` programs into
/// `<scratch>/fake`, and returns the `PATH` that finds them first. The
/// fakes keep their state in that directory. Windows finds its own
/// programs before the `PATH`, and gets none.
pub fn fake_service_managers(scratch: &Path) -> std::ffi::OsString {
    let fake = scratch.join("fake");
    fs::create_dir_all(&fake).unwrap();
    for (name, text) in [
        ("systemctl", FAKE_SYSTEMCTL),
        ("launchctl", FAKE_LAUNCHCTL),
        ("id", FAKE_ID),
    ] {
        write_program(&fake.join(name), text);
    }
    let _ = fs::remove_file(fake.join("calls"));
    let mut paths = vec![fake];
    paths.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    std::env::join_paths(paths).unwrap()
}

/// Writes a shell program and waits until it can run, as
/// [`output_of_copied_program`] waits.
pub fn write_program(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        output_of_copied_program(Command::new(path).arg("probe"));
    }
}

/// Runs a program copied or written by this test. A test thread that starts
/// a process while the file is being written leaves it open in that process
/// until its exec, and Linux refuses to run a file open for writing. The
/// start is tried again while that refusal lasts, up to 10 seconds.
pub fn output_of_copied_program(command: &mut Command) -> Output {
    let started = Instant::now();
    loop {
        match command.output() {
            Err(error)
                if error.kind() == std::io::ErrorKind::ExecutableFileBusy
                    && started.elapsed() < Duration::from_secs(10) =>
            {
                std::thread::yield_now();
            }
            result => return result.unwrap(),
        }
    }
}
