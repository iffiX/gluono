//! A fake of gitlab.com on a loopback port the system picks: the device
//! sign-in, the refresh, the REST API of the account, the projects and a
//! project's settings, the GraphQL queries of the head commits and of a
//! tree, the raw blobs, and each project's own LFS with its push check.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use std::{fs, process::Command};

use super::{DeviceAnswer, gluono, lfs_oid, lfs_pointer, unix_now};

/// The account the fake signs in.
pub const FAKE_GITLAB_ACCOUNT: &str = "fake-gitlab-account";

/// The one-time code the fake gives.
pub const FAKE_GITLAB_USER_CODE: &str = "GLAB-1234";

/// A project the fake account is a member of.
#[derive(Debug, Clone)]
pub struct FakeProject {
    /// The project's number.
    pub id: u64,
    /// The project's path, as `group/sub/project`.
    pub path: String,
    /// `public`, `internal` or `private`.
    pub visibility: String,
    /// Whether the project's own LFS is on.
    pub is_lfs_enabled: bool,
    /// Whether the account may change the project's settings.
    pub may_change: bool,
    /// The commit at the head of the default branch.
    pub head: String,
}

/// What the fake holds and what it was asked.
#[derive(Debug)]
pub struct FakeGitlabState {
    /// The answers of the next polls, in order. An empty queue answers
    /// `authorization_pending`.
    pub polls: VecDeque<DeviceAnswer>,
    /// Whether a refresh answers `invalid_grant`.
    pub is_refresh_refused: bool,
    /// The projects, in order.
    pub projects: Vec<FakeProject>,
    /// The projects of one page of `GET /projects`.
    pub page_size: usize,
    /// The blobs of one page of a tree.
    pub tree_page_size: usize,
    /// The files at each project's default branch, by path and file.
    pub files: BTreeMap<(String, String), String>,
    /// The oids each project's own LFS holds, by project path.
    pub lfs_held: BTreeSet<(String, String)>,
    /// The access tokens the API takes.
    pub access_tokens: BTreeSet<String>,
    /// The refresh token a refresh takes.
    pub refresh_token: Option<String>,
    /// Every token and device code the fake gave, in order.
    pub issued: Vec<String>,
    /// Each request, as `METHOD /path?query`, and a GraphQL query's first
    /// word after its operation.
    pub requests: Vec<String>,
    /// The user names of the requests to a project's LFS.
    pub lfs_users: Vec<String>,
    /// The number of refreshes.
    pub refreshes: usize,
    /// The `ratelimit-remaining` of each API answer, or `None` for none.
    pub rate_remaining: Option<u64>,
    /// Whether the next API request answers 429.
    pub is_rate_limited: bool,
    counter: usize,
}

impl FakeGitlabState {
    /// Grants a new pair of tokens and returns the access token. Every
    /// older access token stops working.
    pub fn grant(&mut self) -> (String, String) {
        self.counter += 1;
        let access = format!("fake-gitlab-access-{}", self.counter);
        let refresh = format!("fake-gitlab-refresh-{}", self.counter);
        self.access_tokens.clear();
        self.access_tokens.insert(access.clone());
        self.refresh_token = Some(refresh.clone());
        self.issued.push(access.clone());
        self.issued.push(refresh.clone());
        (access, refresh)
    }

    /// Returns the number of requests whose line starts with a text.
    pub fn count_of(&self, start: &str) -> usize {
        self.requests
            .iter()
            .filter(|line| line.starts_with(start))
            .count()
    }

    /// Returns a project by its path.
    pub fn project(&self, path: &str) -> Option<&FakeProject> {
        self.projects.iter().find(|project| project.path == path)
    }
}

/// A fake gitlab.com.
pub struct FakeGitlab {
    address: String,
    state: Arc<Mutex<FakeGitlabState>>,
    is_stopping: Arc<AtomicBool>,
    acceptor: Option<JoinHandle<()>>,
    connections: Arc<Mutex<Vec<JoinHandle<()>>>>,
}

impl FakeGitlab {
    /// Starts a fake with four projects: one of the account's own
    /// namespace, one of a group, one of a subgroup and one five parts
    /// deep, each with its LFS on.
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let projects = [
            format!("{FAKE_GITLAB_ACCOUNT}/atlas"),
            "gluono-test-group/press-kit".to_owned(),
            "gluono-test-group/gluono-test-sub/field-notes".to_owned(),
            "gluono-test-group/a/b/c/deep-lantern".to_owned(),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, path)| FakeProject {
            id: 1000 + index as u64,
            path,
            visibility: if index == 1 { "public" } else { "private" }.to_owned(),
            is_lfs_enabled: true,
            may_change: true,
            head: format!("{:040x}", index + 1),
        })
        .collect();
        let state = Arc::new(Mutex::new(FakeGitlabState {
            polls: VecDeque::new(),
            is_refresh_refused: false,
            projects,
            page_size: 3,
            tree_page_size: 100,
            files: BTreeMap::new(),
            lfs_held: BTreeSet::new(),
            access_tokens: BTreeSet::new(),
            refresh_token: None,
            issued: Vec::new(),
            requests: Vec::new(),
            lfs_users: Vec::new(),
            refreshes: 0,
            rate_remaining: Some(90),
            is_rate_limited: false,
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

    /// Returns the fake's web address.
    pub fn address(&self) -> &str {
        &self.address
    }

    /// Returns the fake's API address.
    pub fn api_address(&self) -> String {
        format!("{}/api", self.address)
    }

    /// Returns the fake's script and records.
    pub fn state(&self) -> MutexGuard<'_, FakeGitlabState> {
        self.state.lock().unwrap()
    }

    /// Adds a file at a project's default branch, as a push does: the
    /// head commit moves.
    pub fn add_file(&self, project: &str, path: &str, text: &str) {
        let mut state = self.state();
        state
            .files
            .insert((project.to_owned(), path.to_owned()), text.to_owned());
        state.counter += 1;
        let head = format!("{:040x}", 0x1000 + state.counter);
        if let Some(found) = state
            .projects
            .iter_mut()
            .find(|found| found.path == project)
        {
            found.head = head;
        }
    }

    /// Adds the pointer file of an object's contents to a project's default
    /// branch, and makes the project's LFS hold the object when `is_held`.
    /// Returns the oid.
    pub fn add_pointer(&self, project: &str, path: &str, contents: &str, is_held: bool) -> String {
        let oid = lfs_oid(contents);
        self.add_file(project, path, &lfs_pointer(contents));
        if is_held {
            self.state()
                .lfs_held
                .insert((project.to_owned(), oid.clone()));
        }
        oid
    }
}

impl Drop for FakeGitlab {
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

/// Returns the built `gluono` in the scratch environment, with GitLab at
/// the fake.
pub fn gluono_at_gitlab(scratch: &Path, fake: &FakeGitlab) -> Command {
    let mut command = gluono(scratch);
    command
        .env("GLUONO_DEV_GITLAB_API_ADDRESS", fake.api_address())
        .env("GLUONO_DEV_GITLAB_WEB_ADDRESS", fake.address());
    command
}

/// Writes `config.json` and `secrets.json` of a machine signed in to the
/// fake's account on gitlab.com with a token that ends in two hours, or
/// adds the site to the files a test wrote.
pub fn write_signed_in_gitlab(config_root: &Path, access: &str, refresh: &str, ends_in: i64) {
    fs::create_dir_all(config_root).unwrap();
    let read = |name: &str, empty: serde_json::Value| -> serde_json::Value {
        fs::read_to_string(config_root.join(name))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(empty)
    };
    let mut config = read(
        "config.json",
        serde_json::json!({
            "gluono": env!("CARGO_PKG_VERSION"),
            "sites": [],
            "storages": [],
            "repositories": [],
            "appearance": { "language": "system", "theme": "system" },
            "is_start_at_login": true,
        }),
    );
    config["sites"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "kind": "gitlab",
            "host": "gitlab.com",
            "account": FAKE_GITLAB_ACCOUNT,
            "scopes": ["api", "read_user", "read_repository", "write_repository"],
        }));
    fs::write(
        config_root.join("config.json"),
        serde_json::to_string_pretty(&config).unwrap(),
    )
    .unwrap();
    let mut secrets = read(
        "secrets.json",
        serde_json::json!({
            "gluono": env!("CARGO_PKG_VERSION"),
            "machine_key": "00".repeat(32),
            "sites": [],
            "storages": [],
        }),
    );
    secrets["sites"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "host": "gitlab.com",
            "account": FAKE_GITLAB_ACCOUNT,
            "token": access,
            "refresh_token": refresh,
            "expires_at": unix_now() as i64 + ends_in,
        }));
    fs::write(
        config_root.join("secrets.json"),
        serde_json::to_string_pretty(&secrets).unwrap(),
    )
    .unwrap();
}

/// Serves one connection: reads one request and writes its answer.
fn serve(stream: TcpStream, state: &Mutex<FakeGitlabState>, address: &str) {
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

    fn not_found() -> Self {
        Self::json(
            "404 Not Found",
            serde_json::json!({ "message": "404 Not Found" }),
        )
    }
}

fn route(
    method: &str,
    target: &str,
    headers: &BTreeMap<String, String>,
    body: &[u8],
    state: &Mutex<FakeGitlabState>,
    address: &str,
) -> Answer {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let form = decode_form(&String::from_utf8_lossy(body));
    match (method, path) {
        ("POST", "/oauth/authorize_device") => {
            let mut state = state.lock().unwrap();
            assert_eq!(
                form.get("scope").map(String::as_str),
                Some("api read_user read_repository write_repository")
            );
            state.counter += 1;
            let device_code = format!("fake-gitlab-device-{}", state.counter);
            state.issued.push(device_code.clone());
            Answer::json(
                "200 OK",
                serde_json::json!({
                    "device_code": device_code,
                    "user_code": FAKE_GITLAB_USER_CODE,
                    "verification_uri": format!("{address}/oauth/device"),
                    "verification_uri_complete": format!("{address}/oauth/device?user_code={FAKE_GITLAB_USER_CODE}"),
                    "expires_in": 300,
                    "interval": 0,
                }),
            )
        }
        ("POST", "/oauth/token") => token_answer(&form, state),
        ("POST", _) if path.ends_with(".git/info/lfs/objects/batch") => {
            lfs_batch_answer(path, headers, body, state)
        }
        _ if path.starts_with("/api/") => {
            api_answer(method, path, query, headers, body, state, address)
        }
        _ => Answer::not_found(),
    }
}

/// Answers the token endpoint: a device sign-in's poll, or a refresh.
fn token_answer(form: &BTreeMap<String, String>, state: &Mutex<FakeGitlabState>) -> Answer {
    let mut state = state.lock().unwrap();
    let error = |code: &str| {
        Answer::json(
            "400 Bad Request",
            serde_json::json!({ "error": code, "error_description": "fake" }),
        )
    };
    if form.get("grant_type").map(String::as_str) == Some("refresh_token") {
        state.refreshes += 1;
        let is_current = state.refresh_token.is_some()
            && form.get("refresh_token") == state.refresh_token.as_ref();
        if state.is_refresh_refused || !is_current {
            return error("invalid_grant");
        }
        return grant_answer(&mut state);
    }
    match state.polls.pop_front().unwrap_or(DeviceAnswer::Pending) {
        DeviceAnswer::Grant => grant_answer(&mut state),
        DeviceAnswer::Pending => error("authorization_pending"),
        DeviceAnswer::SlowDown => error("slow_down"),
        DeviceAnswer::Denied => error("access_denied"),
        DeviceAnswer::Expired => error("expired_token"),
    }
}

fn grant_answer(state: &mut FakeGitlabState) -> Answer {
    let (access, refresh) = state.grant();
    Answer::json(
        "200 OK",
        serde_json::json!({
            "access_token": access,
            "token_type": "Bearer",
            "expires_in": 7200,
            "refresh_token": refresh,
            "scope": "api read_user read_repository write_repository",
            "created_at": unix_now(),
        }),
    )
}

/// Answers a project's own LFS Batch API: 404 while the project's LFS is
/// off, an object it holds with a download action, any other with error
/// 404.
fn lfs_batch_answer(
    path: &str,
    headers: &BTreeMap<String, String>,
    body: &[u8],
    state: &Mutex<FakeGitlabState>,
) -> Answer {
    let mut state = state.lock().unwrap();
    let (user, password) = headers
        .get("authorization")
        .and_then(|value| value.strip_prefix("Basic "))
        .and_then(decode_base64)
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|pair| {
            pair.split_once(':')
                .map(|(user, password)| (user.to_owned(), password.to_owned()))
        })
        .unwrap_or_default();
    state.lfs_users.push(user);
    if !state.access_tokens.contains(&password) {
        return Answer::json(
            "401 Unauthorized",
            serde_json::json!({ "message": "HTTP Basic: Access denied" }),
        );
    }
    let project = path
        .trim_start_matches('/')
        .trim_end_matches(".git/info/lfs/objects/batch")
        .to_owned();
    if !state
        .project(&project)
        .is_some_and(|found| found.is_lfs_enabled)
    {
        return Answer {
            status: "404 Not Found",
            content_type: "text/html",
            headers: Vec::new(),
            body: "<html><body>The page could not be found</body></html>".to_owned(),
        };
    }
    let request: serde_json::Value = serde_json::from_slice(body).unwrap();
    assert_eq!(request["operation"], "download");
    let objects: Vec<serde_json::Value> = request["objects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|object| {
            let oid = object["oid"].as_str().unwrap().to_owned();
            if state.lfs_held.contains(&(project.clone(), oid.clone())) {
                serde_json::json!({
                    "oid": oid,
                    "size": object["size"],
                    "authenticated": true,
                    "actions": { "download": { "href": "https://gitlab.invalid/gitlab-lfs/objects/x" } },
                })
            } else {
                serde_json::json!({
                    "oid": oid,
                    "size": object["size"],
                    "error": { "code": 404, "message": "Object does not exist on the server or you don't have permissions to access it" },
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

/// Answers the REST and the GraphQL API.
fn api_answer(
    method: &str,
    path: &str,
    query: &str,
    headers: &BTreeMap<String, String>,
    body: &[u8],
    state: &Mutex<FakeGitlabState>,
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
            serde_json::json!({ "error": "invalid_token", "error_description": "Token was revoked. You have to re-authorize from the user." }),
        );
    }
    let mut answer = if std::mem::take(&mut state.is_rate_limited) {
        let mut limited = Answer::json(
            "429 Too Many Requests",
            serde_json::json!({ "message": "Retry later" }),
        );
        limited.headers = vec![("retry-after".to_owned(), "30".to_owned())];
        limited
    } else {
        rest_or_graphql(method, path, query, body, &mut state, address)
    };
    if let Some(remaining) = state.rate_remaining {
        answer.headers.extend([
            ("ratelimit-limit".to_owned(), "100".to_owned()),
            ("ratelimit-remaining".to_owned(), remaining.to_string()),
            ("ratelimit-reset".to_owned(), (unix_now() + 2).to_string()),
        ]);
    }
    answer
}

fn rest_or_graphql(
    method: &str,
    path: &str,
    query: &str,
    body: &[u8],
    state: &mut FakeGitlabState,
    address: &str,
) -> Answer {
    if (method, path) == ("POST", "/api/graphql") {
        return graphql_answer(body, state);
    }
    if (method, path) == ("GET", "/api/v4/user") {
        return Answer::json(
            "200 OK",
            serde_json::json!({ "id": 7, "username": FAKE_GITLAB_ACCOUNT }),
        );
    }
    if (method, path) == ("GET", "/api/v4/projects") {
        let parameters = decode_form(query);
        assert_eq!(
            parameters.get("membership").map(String::as_str),
            Some("true")
        );
        assert_eq!(
            parameters.get("min_access_level").map(String::as_str),
            Some("30")
        );
        let page: usize = parameters
            .get("page")
            .and_then(|page| page.parse().ok())
            .unwrap_or(1);
        let start = (page - 1) * state.page_size;
        let items: Vec<serde_json::Value> = state
            .projects
            .iter()
            .skip(start)
            .take(state.page_size)
            .map(|project| {
                serde_json::json!({
                    "id": project.id,
                    "path_with_namespace": project.path,
                    "visibility": project.visibility,
                    "default_branch": "main",
                    "lfs_enabled": project.is_lfs_enabled,
                    "last_activity_at": "2026-12-24T00:00:00Z",
                })
            })
            .collect();
        let mut answer = Answer::json("200 OK", serde_json::Value::Array(items));
        if start + state.page_size < state.projects.len() {
            answer.headers = vec![(
                "link".to_owned(),
                format!(
                    "<{address}/api/v4/projects?membership=true&min_access_level=30&order_by=id&sort=asc&per_page=100&page={}>; rel=\"next\"",
                    page + 1
                ),
            )];
        }
        return answer;
    }
    let Some(rest) = path.strip_prefix("/api/v4/projects/") else {
        return Answer::not_found();
    };
    let (encoded, tail) = rest.split_once('/').unwrap_or((rest, ""));
    let project_path = encoded.replace("%2F", "/");
    let Some(index) = state
        .projects
        .iter()
        .position(|project| project.path == project_path)
    else {
        return Answer::not_found();
    };
    match (method, tail) {
        ("GET", "") => Answer::json(
            "200 OK",
            serde_json::json!({
                "id": state.projects[index].id,
                "path_with_namespace": project_path,
                "lfs_enabled": state.projects[index].is_lfs_enabled,
            }),
        ),
        ("PUT", "") => {
            if !state.projects[index].may_change {
                return Answer::json(
                    "403 Forbidden",
                    serde_json::json!({ "message": "403 Forbidden" }),
                );
            }
            let form = decode_form(&String::from_utf8_lossy(body));
            if let Some(value) = form.get("lfs_enabled") {
                state.projects[index].is_lfs_enabled = value == "true";
            }
            Answer::json(
                "200 OK",
                serde_json::json!({ "lfs_enabled": state.projects[index].is_lfs_enabled }),
            )
        }
        ("GET", tail) => {
            let Some(id) = tail
                .strip_prefix("repository/blobs/")
                .and_then(|rest| rest.strip_suffix("/raw"))
            else {
                return Answer::not_found();
            };
            let found = state.files.iter().find(|((owner, file), text)| {
                *owner == project_path && blob_id(owner, file, text) == id
            });
            match found {
                Some((_, text)) => Answer {
                    status: "200 OK",
                    content_type: "text/plain",
                    headers: Vec::new(),
                    body: text.clone(),
                },
                None => Answer::not_found(),
            }
        }
        _ => Answer::not_found(),
    }
}

/// Answers the GraphQL query of the head commits or of a tree's blobs.
fn graphql_answer(body: &[u8], state: &mut FakeGitlabState) -> Answer {
    let request: serde_json::Value = serde_json::from_slice(body).unwrap();
    let query = request["query"].as_str().unwrap();
    let variables = &request["variables"];
    if query.contains("projects(ids") {
        state.requests.push("GRAPHQL heads".to_owned());
        let ids: Vec<&str> = variables["ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_str().unwrap())
            .collect();
        assert!(ids.len() <= 100);
        let nodes: Vec<serde_json::Value> = state
            .projects
            .iter()
            .filter(|project| {
                ids.contains(&format!("gid://gitlab/Project/{}", project.id).as_str())
            })
            .map(|project| {
                serde_json::json!({
                    "id": format!("gid://gitlab/Project/{}", project.id),
                    "repository": { "tree": { "lastCommit": { "sha": project.head } } },
                })
            })
            .collect();
        return Answer::json(
            "200 OK",
            serde_json::json!({ "data": { "projects": { "nodes": nodes } } }),
        );
    }
    if query.contains("blobs(") {
        state.requests.push("GRAPHQL tree".to_owned());
        let project = variables["path"].as_str().unwrap().to_owned();
        if state.project(&project).is_none() {
            return Answer::json("200 OK", serde_json::json!({ "data": { "project": null } }));
        }
        let start: usize = variables["after"]
            .as_str()
            .and_then(|cursor| cursor.parse().ok())
            .unwrap_or(0);
        let first = variables["first"].as_u64().unwrap() as usize;
        let size = first.min(state.tree_page_size);
        let files: Vec<(&(String, String), &String)> = state
            .files
            .iter()
            .filter(|((owner, _), _)| *owner == project)
            .collect();
        let nodes: Vec<serde_json::Value> = files
            .iter()
            .skip(start)
            .take(size)
            .map(|((owner, file), text)| {
                let is_pointer = text.starts_with("version https://git-lfs.github.com/spec/v1");
                serde_json::json!({
                    "path": file,
                    "sha": blob_id(owner, file, text),
                    "mode": "100644",
                    "lfsOid": if is_pointer { serde_json::Value::String(lfs_oid_of_pointer(text)) } else { serde_json::Value::Null },
                })
            })
            .collect();
        let has_next = start + size < files.len();
        return Answer::json(
            "200 OK",
            serde_json::json!({ "data": { "project": { "repository": { "tree": { "blobs": {
                "pageInfo": { "endCursor": (start + size).to_string(), "hasNextPage": has_next },
                "nodes": nodes,
            } } } } } }),
        );
    }
    Answer::json(
        "200 OK",
        serde_json::json!({ "errors": [{ "message": "unknown query" }] }),
    )
}

/// Returns the oid a pointer file's text names.
fn lfs_oid_of_pointer(text: &str) -> String {
    text.lines()
        .find_map(|line| line.strip_prefix("oid sha256:"))
        .unwrap_or_default()
        .to_owned()
}

/// Returns the fake's id of a file's blob: 40 hex digits of the SHA-256 of
/// its project, its path and its text.
fn blob_id(project: &str, path: &str, text: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("{project}\0{path}\0{text}").as_bytes());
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
