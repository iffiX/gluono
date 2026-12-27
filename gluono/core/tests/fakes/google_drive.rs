//! A fake of Google's OAuth endpoints and of the Drive API on a loopback
//! port the system picks: the device sign-in, the refresh, folders and
//! files with their ids, queries by name and parent, resumable uploads,
//! ranges, copies, moves and deletes, and answers a test plants.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use sha2::{Digest, Sha256};

/// The client id the fake takes.
pub const FAKE_GOOGLE_CLIENT_ID: &str = "fake-google-client-id";
/// The client secret the fake takes.
pub const FAKE_GOOGLE_CLIENT_SECRET: &str = "fake-google-client-value";
/// The account the fake's sign-in names.
pub const FAKE_GOOGLE_ACCOUNT: &str = "iris@example.com";
/// The one-time code of the fake's sign-in.
pub const FAKE_GOOGLE_USER_CODE: &str = "WXYZ-ABCD";
/// The id of the top of My Drive.
pub const FAKE_DRIVE_ROOT: &str = "fake-root";

const FOLDER_TYPE: &str = "application/vnd.google-apps.folder";

/// What the fake answers a device sign-in's poll with, in order. After the
/// last one it grants the tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GooglePoll {
    /// `authorization_pending`.
    Pending,
    /// `slow_down`.
    SlowDown,
    /// `access_denied`.
    Denied,
    /// `expired_token`.
    Expired,
}

/// A file or a folder of the fake.
#[derive(Debug, Clone)]
pub struct FakeDriveFile {
    pub id: String,
    pub name: String,
    pub parent: String,
    pub is_folder: bool,
    pub bytes: Vec<u8>,
    pub created: u64,
    pub modified: u64,
}

/// An upload session.
#[derive(Debug, Clone)]
struct Session {
    existing: Option<String>,
    name: String,
    parent: String,
    length: u64,
}

/// What the fake holds and what it was asked.
#[derive(Debug)]
pub struct FakeDriveState {
    pub files: BTreeMap<String, FakeDriveFile>,
    pub polls: VecDeque<GooglePoll>,
    pub access_tokens: BTreeSet<String>,
    pub refresh_token: String,
    pub is_refresh_refused: bool,
    pub refreshes: usize,
    pub failures: VecDeque<(u16, &'static str)>,
    pub page_size: usize,
    pub room: Option<u64>,
    pub requests: Vec<String>,
    counter: u64,
    clock: u64,
    sessions: BTreeMap<String, Session>,
}

impl FakeDriveState {
    fn next_id(&mut self, kind: &str) -> String {
        self.counter += 1;
        format!("{kind}{:05}", self.counter)
    }

    fn tick(&mut self) -> u64 {
        self.clock += 7;
        self.clock
    }

    /// Adds a file or a folder under a parent and returns its id.
    pub fn add(&mut self, name: &str, parent: &str, is_folder: bool, bytes: &[u8]) -> String {
        let id = self.next_id(if is_folder { "d" } else { "f" });
        let now = self.tick();
        self.files.insert(
            id.clone(),
            FakeDriveFile {
                id: id.clone(),
                name: name.to_owned(),
                parent: parent.to_owned(),
                is_folder,
                bytes: bytes.to_vec(),
                created: now,
                modified: now,
            },
        );
        id
    }

    /// Returns the ids of a parent's children of a name, made first first.
    pub fn named(&self, parent: &str, name: &str) -> Vec<String> {
        let mut found: Vec<&FakeDriveFile> = self
            .files
            .values()
            .filter(|file| file.parent == parent && file.name == name)
            .collect();
        found.sort_by_key(|file| (file.created, file.id.clone()));
        found.into_iter().map(|file| file.id.clone()).collect()
    }

    /// Returns the id of the folder or file at a path of names under a
    /// parent, the first of each name, or `None`.
    pub fn at(&self, parent: &str, path: &str) -> Option<String> {
        let mut id = parent.to_owned();
        for name in path.split('/').filter(|name| !name.is_empty()) {
            id = self.named(&id, name).into_iter().next()?;
        }
        Some(id)
    }

    /// Adds the folders of a path under a parent where they are missing,
    /// and a file at its end, and returns the file's id.
    pub fn plant(&mut self, parent: &str, path: &str, bytes: &[u8]) -> String {
        let mut names: Vec<&str> = path.split('/').collect();
        let name = names.pop().unwrap();
        let mut id = parent.to_owned();
        for folder in names {
            id = match self.named(&id, folder).into_iter().next() {
                Some(found) => found,
                None => self.add(folder, &id, true, &[]),
            };
        }
        self.add(name, &id, false, bytes)
    }

    /// Returns how many files and folders lie under a folder, at any depth.
    pub fn count_under(&self, parent: &str) -> usize {
        self.files
            .values()
            .filter(|file| file.parent == parent)
            .map(|file| 1 + self.count_under(&file.id))
            .sum()
    }

    /// Returns how many requests started with a text.
    pub fn count_of(&self, start: &str) -> usize {
        self.requests
            .iter()
            .filter(|request| request.starts_with(start))
            .count()
    }

    fn remove_tree(&mut self, id: &str) {
        let children: Vec<String> = self
            .files
            .values()
            .filter(|file| file.parent == id)
            .map(|file| file.id.clone())
            .collect();
        for child in children {
            self.remove_tree(&child);
        }
        self.files.remove(id);
    }

    fn exists(&self, id: &str) -> bool {
        id == FAKE_DRIVE_ROOT || self.files.contains_key(id)
    }
}

/// The fake on its port.
pub struct FakeDrive {
    address: String,
    state: Arc<Mutex<FakeDriveState>>,
    is_stopping: Arc<AtomicBool>,
    acceptor: Option<JoinHandle<()>>,
}

impl FakeDrive {
    /// Starts the fake on a port the system picks, with one valid access
    /// token and refresh token.
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(FakeDriveState {
            files: BTreeMap::new(),
            polls: VecDeque::new(),
            access_tokens: BTreeSet::new(),
            refresh_token: "fake-refresh-token".to_owned(),
            is_refresh_refused: false,
            refreshes: 0,
            failures: VecDeque::new(),
            page_size: 1000,
            room: None,
            requests: Vec::new(),
            counter: 0,
            clock: 0,
            sessions: BTreeMap::new(),
        }));
        let is_stopping = Arc::new(AtomicBool::new(false));
        let acceptor = {
            let state = Arc::clone(&state);
            let is_stopping = Arc::clone(&is_stopping);
            let address = address.clone();
            thread::spawn(move || {
                let mut workers = Vec::new();
                for stream in listener.incoming() {
                    if is_stopping.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(stream) = stream else { continue };
                    let state = Arc::clone(&state);
                    let address = address.clone();
                    workers.push(thread::spawn(move || serve(stream, &state, &address)));
                }
                for worker in workers {
                    let _ = worker.join();
                }
            })
        };
        Self {
            address,
            state,
            is_stopping,
            acceptor: Some(acceptor),
        }
    }

    /// Returns the fake's base address, for the OAuth endpoints and the API
    /// alike.
    pub fn address(&self) -> &str {
        &self.address
    }

    /// Returns the fake's state.
    pub fn state(&self) -> MutexGuard<'_, FakeDriveState> {
        self.state.lock().unwrap()
    }
}

impl Drop for FakeDrive {
    fn drop(&mut self) {
        self.is_stopping.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.address.trim_start_matches("http://"));
        if let Some(acceptor) = self.acceptor.take() {
            let _ = acceptor.join();
        }
    }
}

/// An answer of the fake.
struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Reply {
    fn json(status: u16, value: serde_json::Value) -> Self {
        Self {
            status,
            headers: vec![("content-type".to_owned(), "application/json".to_owned())],
            body: value.to_string().into_bytes(),
        }
    }

    fn error(status: u16, reason: &str) -> Self {
        Self::json(
            status,
            serde_json::json!({ "error": { "code": status, "message": reason,
                "errors": [{ "reason": reason, "message": reason }] } }),
        )
    }

    fn empty(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }
}

/// Serves one connection: reads one request and writes its answer.
fn serve(stream: TcpStream, state: &Mutex<FakeDriveState>, address: &str) {
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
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
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let query = decode_pairs(query);
    state
        .lock()
        .unwrap()
        .requests
        .push(format!("{method} {path}"));
    let reply = route(&method, path, &query, &headers, &body, state, address);
    let mut stream = reader.into_inner();
    let mut text = format!(
        "HTTP/1.1 {} Fake\r\ncontent-length: {}\r\nconnection: close\r\n",
        reply.status,
        reply.body.len()
    );
    for (name, value) in &reply.headers {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    text.push_str("\r\n");
    let _ = stream.write_all(text.as_bytes());
    let _ = stream.write_all(&reply.body);
    let _ = stream.flush();
}

fn route(
    method: &str,
    path: &str,
    query: &BTreeMap<String, String>,
    headers: &BTreeMap<String, String>,
    body: &[u8],
    state: &Mutex<FakeDriveState>,
    address: &str,
) -> Reply {
    let mut state = state.lock().unwrap();
    match (method, path) {
        ("POST", "/device/code") => {
            let form = decode_pairs(&String::from_utf8_lossy(body));
            assert_eq!(
                form.get("client_id").map(String::as_str),
                Some(FAKE_GOOGLE_CLIENT_ID)
            );
            assert_eq!(
                form.get("scope").map(String::as_str),
                Some("https://www.googleapis.com/auth/drive.file")
            );
            return Reply::json(
                200,
                serde_json::json!({ "device_code": "fake-device-code", "user_code": FAKE_GOOGLE_USER_CODE,
                    "verification_url": format!("{address}/device"), "expires_in": 1800, "interval": 0 }),
            );
        }
        ("POST", "/token") => {
            return token_reply(&mut state, &decode_pairs(&String::from_utf8_lossy(body)));
        }
        _ => {}
    }
    if let Some(session) = path.strip_prefix("/upload/session/") {
        return finish_upload(&mut state, session, body);
    }
    let token = headers
        .get("authorization")
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or_default();
    if !state.access_tokens.contains(token) {
        return Reply::error(401, "authError");
    }
    if let Some((status, reason)) = state.failures.pop_front() {
        return Reply::error(status, reason);
    }
    let file_id = path.strip_prefix("/drive/v3/files/");
    match (method, path, file_id) {
        ("GET", "/drive/v3/about", _) => Reply::json(
            200,
            serde_json::json!({ "user": { "emailAddress": FAKE_GOOGLE_ACCOUNT } }),
        ),
        ("GET", "/drive/v3/files", _) => list_reply(&state, query),
        ("POST", "/drive/v3/files", _) => {
            let meta: serde_json::Value = serde_json::from_slice(body).unwrap();
            let parent = parent_of(&meta);
            if !state.exists(&parent) {
                return Reply::error(404, "notFound");
            }
            let is_folder = meta["mimeType"] == FOLDER_TYPE;
            let id = state.add(meta["name"].as_str().unwrap(), &parent, is_folder, &[]);
            Reply::json(200, file_json(&state.files[&id]))
        }
        ("POST", "/upload/drive/v3/files", _) | ("PATCH", _, _)
            if path.starts_with("/upload/drive/v3/files") =>
        {
            start_upload(&mut state, method, path, body, headers, address)
        }
        ("POST", _, Some(rest)) if rest.ends_with("/copy") => {
            let source = rest.trim_end_matches("/copy");
            let meta: serde_json::Value = serde_json::from_slice(body).unwrap();
            let parent = parent_of(&meta);
            let Some(bytes) = state.files.get(source).map(|file| file.bytes.clone()) else {
                return Reply::error(404, "notFound");
            };
            if !state.exists(&parent) {
                return Reply::error(404, "notFound");
            }
            let id = state.add(meta["name"].as_str().unwrap(), &parent, false, &bytes);
            Reply::json(200, file_json(&state.files[&id]))
        }
        ("PATCH", _, Some(id)) => {
            let to = query.get("addParents").cloned().unwrap_or_default();
            if !state.exists(&to) || !state.files.contains_key(id) {
                return Reply::error(404, "notFound");
            }
            state.files.get_mut(id).unwrap().parent = to;
            Reply::json(200, serde_json::json!({ "id": id }))
        }
        ("DELETE", _, Some(id)) => {
            if !state.files.contains_key(id) {
                return Reply::error(404, "notFound");
            }
            state.remove_tree(id);
            Reply::empty(204)
        }
        ("GET", _, Some(id)) => {
            let Some(file) = state.files.get(id) else {
                return Reply::error(404, "notFound");
            };
            if query.get("alt").map(String::as_str) != Some("media") {
                return Reply::json(200, file_json(file));
            }
            media_reply(file, headers.get("range"))
        }
        _ => Reply::error(404, "notFound"),
    }
}

fn token_reply(state: &mut FakeDriveState, form: &BTreeMap<String, String>) -> Reply {
    if form.get("client_secret").map(String::as_str) != Some(FAKE_GOOGLE_CLIENT_SECRET) {
        return Reply::json(
            400,
            serde_json::json!({ "error": "invalid_request", "error_description": "client_secret is missing." }),
        );
    }
    let oauth_error =
        |status, error: &str| Reply::json(status, serde_json::json!({ "error": error }));
    match form.get("grant_type").map(String::as_str) {
        Some("urn:ietf:params:oauth:grant-type:device_code") => match state.polls.pop_front() {
            Some(GooglePoll::Pending) => oauth_error(428, "authorization_pending"),
            Some(GooglePoll::SlowDown) => oauth_error(403, "slow_down"),
            Some(GooglePoll::Denied) => oauth_error(403, "access_denied"),
            Some(GooglePoll::Expired) => oauth_error(400, "expired_token"),
            None => {
                let token = state.next_id("access-");
                state.access_tokens.insert(token.clone());
                Reply::json(
                    200,
                    serde_json::json!({ "access_token": token, "expires_in": 3599,
                        "refresh_token": state.refresh_token, "scope": "https://www.googleapis.com/auth/drive.file",
                        "token_type": "Bearer", "refresh_token_expires_in": 604799 }),
                )
            }
        },
        Some("refresh_token") => {
            state.refreshes += 1;
            if state.is_refresh_refused || form.get("refresh_token") != Some(&state.refresh_token) {
                return Reply::json(
                    400,
                    serde_json::json!({ "error": "invalid_grant", "error_description": "Token has been expired or revoked." }),
                );
            }
            let token = state.next_id("access-");
            state.access_tokens.insert(token.clone());
            Reply::json(
                200,
                serde_json::json!({ "access_token": token, "expires_in": 3599,
                    "scope": "https://www.googleapis.com/auth/drive.file", "token_type": "Bearer" }),
            )
        }
        _ => oauth_error(400, "unsupported_grant_type"),
    }
}

fn start_upload(
    state: &mut FakeDriveState,
    method: &str,
    path: &str,
    body: &[u8],
    headers: &BTreeMap<String, String>,
    address: &str,
) -> Reply {
    let length: u64 = headers
        .get("x-upload-content-length")
        .and_then(|value| value.parse().ok())
        .unwrap();
    let session = if method == "PATCH" {
        let id = path
            .trim_start_matches("/upload/drive/v3/files/")
            .to_owned();
        let Some(file) = state.files.get(&id) else {
            return Reply::error(404, "notFound");
        };
        Session {
            existing: Some(id),
            name: file.name.clone(),
            parent: file.parent.clone(),
            length,
        }
    } else {
        let meta: serde_json::Value = serde_json::from_slice(body).unwrap();
        let parent = parent_of(&meta);
        if !state.exists(&parent) {
            return Reply::error(404, "notFound");
        }
        Session {
            existing: None,
            name: meta["name"].as_str().unwrap().to_owned(),
            parent,
            length,
        }
    };
    let id = state.next_id("s");
    state.sessions.insert(id.clone(), session);
    let mut reply = Reply::empty(200);
    reply.headers.push((
        "location".to_owned(),
        format!("{address}/upload/session/{id}"),
    ));
    reply
}

fn finish_upload(state: &mut FakeDriveState, session: &str, body: &[u8]) -> Reply {
    let Some(session) = state.sessions.remove(session) else {
        return Reply::error(404, "notFound");
    };
    if body.len() as u64 != session.length {
        return Reply::error(400, "badContent");
    }
    if let Some(room) = state.room {
        if room < session.length {
            return Reply::error(403, "storageQuotaExceeded");
        }
        state.room = Some(room - session.length);
    }
    let now = state.tick();
    let id = match session.existing {
        Some(id) if state.files.contains_key(&id) => {
            let file = state.files.get_mut(&id).unwrap();
            file.bytes = body.to_vec();
            file.modified = now;
            id
        }
        Some(_) => return Reply::error(404, "notFound"),
        None => state.add(&session.name, &session.parent, false, body),
    };
    Reply::json(200, file_json(&state.files[&id]))
}

fn media_reply(file: &FakeDriveFile, range: Option<&String>) -> Reply {
    let size = file.bytes.len() as u64;
    let Some(range) = range.and_then(|range| range.strip_prefix("bytes=")) else {
        return Reply {
            status: 200,
            headers: Vec::new(),
            body: file.bytes.clone(),
        };
    };
    let (start, last) = range.split_once('-').unwrap();
    let start: u64 = start.parse().unwrap();
    let last: u64 = if last.is_empty() {
        size.saturating_sub(1)
    } else {
        last.parse::<u64>().unwrap().min(size.saturating_sub(1))
    };
    if start >= size {
        return Reply::error(416, "requestedRangeNotSatisfiable");
    }
    Reply {
        status: 206,
        headers: vec![(
            "content-range".to_owned(),
            format!("bytes {start}-{last}/{size}"),
        )],
        body: file.bytes[start as usize..=last as usize].to_vec(),
    }
}

fn list_reply(state: &FakeDriveState, query: &BTreeMap<String, String>) -> Reply {
    let q = query.get("q").cloned().unwrap_or_default();
    let filter = Filter::parse(&q);
    let matched: Vec<&FakeDriveFile> = state
        .files
        .values()
        .filter(|file| filter.matches(file))
        .collect();
    let offset: usize = query
        .get("pageToken")
        .and_then(|token| token.parse().ok())
        .unwrap_or(0);
    let page_size: usize = query
        .get("pageSize")
        .and_then(|size| size.parse().ok())
        .unwrap_or(100)
        .min(state.page_size);
    let page: Vec<serde_json::Value> = matched
        .iter()
        .skip(offset)
        .take(page_size)
        .map(|file| file_json(file))
        .collect();
    let mut answer = serde_json::json!({ "files": page });
    if offset + page_size < matched.len() {
        answer["nextPageToken"] = serde_json::json!((offset + page_size).to_string());
    }
    Reply::json(200, answer)
}

/// The terms of a query the kind sends: parents, a name, a type.
struct Filter {
    parents: Vec<String>,
    name: Option<String>,
    is_folder: Option<bool>,
}

impl Filter {
    fn parse(q: &str) -> Self {
        let mut parents = Vec::new();
        let mut rest = q;
        while let Some(at) = rest.find("' in parents") {
            let before = &rest[..at];
            let open = before.rfind('\'').unwrap();
            let parent = &before[open + 1..];
            parents.push(if parent == "root" {
                FAKE_DRIVE_ROOT.to_owned()
            } else {
                parent.to_owned()
            });
            rest = &rest[at + 1..];
        }
        let name = q.find("name = '").map(|at| {
            let mut name = String::new();
            let mut chars = q[at + 8..].chars();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => name.push(chars.next().unwrap()),
                    '\'' => break,
                    c => name.push(c),
                }
            }
            name
        });
        let is_folder = if q.contains("mimeType = ") {
            Some(true)
        } else if q.contains("mimeType != ") {
            Some(false)
        } else {
            None
        };
        assert!(q.contains("trashed = false"), "{q}");
        Self {
            parents,
            name,
            is_folder,
        }
    }

    fn matches(&self, file: &FakeDriveFile) -> bool {
        self.parents.contains(&file.parent)
            && self.name.as_ref().is_none_or(|name| *name == file.name)
            && self
                .is_folder
                .is_none_or(|is_folder| is_folder == file.is_folder)
    }
}

fn parent_of(meta: &serde_json::Value) -> String {
    let parent = meta["parents"][0].as_str().unwrap();
    if parent == "root" {
        FAKE_DRIVE_ROOT.to_owned()
    } else {
        parent.to_owned()
    }
}

/// Returns a moment of the fake's clock, milliseconds into one day, as
/// Drive writes it.
pub fn drive_time(milliseconds: u64) -> String {
    let seconds = milliseconds / 1000;
    format!(
        "2026-12-27T{:02}:{:02}:{:02}.{:03}Z",
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60,
        milliseconds % 1000
    )
}

fn file_json(file: &FakeDriveFile) -> serde_json::Value {
    let mut json = serde_json::json!({
        "id": file.id, "name": file.name, "parents": [file.parent],
        "createdTime": drive_time(file.created), "modifiedTime": drive_time(file.modified),
        "trashed": false,
    });
    if file.is_folder {
        json["mimeType"] = serde_json::json!(FOLDER_TYPE);
    } else {
        json["mimeType"] = serde_json::json!("application/octet-stream");
        json["size"] = serde_json::json!(file.bytes.len().to_string());
        let digest = Sha256::digest(&file.bytes);
        json["sha256Checksum"] = serde_json::json!(
            digest
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
    }
    json
}

/// Returns the pairs of a query or a form, decoded.
fn decode_pairs(text: &str) -> BTreeMap<String, String> {
    text.split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(name), decode(value))
        })
        .collect()
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => out.push(b' '),
            b'%' => {
                out.push(u8::from_str_radix(&text[index + 1..index + 3], 16).unwrap());
                index += 2;
            }
            byte => out.push(byte),
        }
        index += 1;
    }
    String::from_utf8(out).unwrap()
}
