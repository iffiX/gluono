//! What the tests of the built program share: the program and git, run
//! with an environment that reaches nothing outside a scratch directory, a
//! fake GitHub on a loopback port, and the files of a signed-in site.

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

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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
    counter: usize,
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
            access_tokens: BTreeSet::new(),
            refresh_token: None,
            issued: Vec::new(),
            requests: Vec::new(),
            refresh_count: 0,
            poll_count: 0,
            counter: 0,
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

    /// Adds a file at a repository's default branch.
    pub fn add_file(&self, repository: &str, path: &str, text: &str) {
        self.state()
            .files
            .insert((repository.to_owned(), path.to_owned()), text.to_owned());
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
        "version": 1,
        "sites": [{ "kind": "github", "host": "github.com", "account": FAKE_ACCOUNT }],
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
        "version": 1,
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
            assert_eq!(form.get("scope").map(String::as_str), Some("repo"));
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
        ("GET", _) => api_answer(path, query, headers, state, address),
        _ => Answer::json(
            "404 Not Found",
            serde_json::json!({ "message": "Not Found" }),
        ),
    }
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
        "scope": "repo",
    });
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
        return Answer::json("200 OK", serde_json::json!({ "login": FAKE_ACCOUNT }));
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
        && let Some((repository, file)) = rest.split_once("/contents/")
    {
        assert_eq!(
            headers.get("accept").map(String::as_str),
            Some("application/vnd.github.raw+json")
        );
        let key = (repository.to_owned(), file.to_owned());
        return match state.files.get(&key) {
            Some(text) => Answer {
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
