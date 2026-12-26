//! Drives the window program in a real web view against a fake service on
//! a loopback port: the page gets each document of the stream in order, a
//! request comes back with its status and body and carries the machine key,
//! a path outside `/api/` is refused, a second copy shows the first one's
//! window and exits, a service whose first answer is late is reached, and
//! the screen of a service that does not answer tries again. Each needs a display and a session bus, and runs with `--ignored`
//! (`packaging/lab/gui_check.sh`).

// A test fails by panicking.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// The machine key of the scratch `--dev` root.
const KEY: &str = "77696e646f772074657374206b6579206f6620676c756f6e6f20302e312e30";

/// The page the fake serves, and its script.
const PAGE: &str = include_str!("fake_page/index.html");
const PAGE_SCRIPT: &str = include_str!("fake_page/fake_page.js");

/// The policy R012's page is assumed to send.
const PAGE_POLICY: &str = "default-src 'self'";

/// How long a step of the window waits before it fails.
const STEP_WAIT: Duration = Duration::from_secs(60);

/// A pause longer than one probe of the window program.
const LATE: Duration = Duration::from_millis(1500);

/// A request the fake received.
#[derive(Debug, Clone)]
struct Received {
    method: String,
    path: String,
    authorization: Option<String>,
}

/// A fake service: the page, its script, `/api/version`, the stream, an
/// echo and the page's reports.
struct FakeService {
    port: u16,
    received: Arc<Mutex<Vec<Received>>>,
    reports: Receiver<Value>,
    is_gluono: Arc<AtomicBool>,
    is_version_late: Arc<AtomicBool>,
    is_stopped: Arc<AtomicBool>,
    server: Option<thread::JoinHandle<()>>,
}

impl FakeService {
    /// Starts the fake on a port the system picks.
    ///
    /// # Arguments
    ///
    /// * `is_gluono` - Whether `/api/version` names Gluono. Another program
    ///   answers otherwise.
    fn start(is_gluono: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let received = Arc::new(Mutex::new(Vec::new()));
        let (report_sender, reports) = mpsc::channel();
        let is_gluono = Arc::new(AtomicBool::new(is_gluono));
        let is_version_late = Arc::new(AtomicBool::new(false));
        let is_stopped = Arc::new(AtomicBool::new(false));
        let shared = Shared {
            received: Arc::clone(&received),
            reports: report_sender,
            is_gluono: Arc::clone(&is_gluono),
            is_version_late: Arc::clone(&is_version_late),
            is_stopped: Arc::clone(&is_stopped),
            is_ready: Arc::new(AtomicBool::new(false)),
            streams: Arc::new(Mutex::new(0)),
        };
        let server = thread::spawn(move || {
            let mut connections = Vec::new();
            while !shared.is_stopped.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        stream.set_nonblocking(false).unwrap();
                        let shared = shared.clone();
                        connections.push(thread::spawn(move || serve(stream, &shared)));
                    }
                    Err(_) => thread::sleep(Duration::from_millis(20)),
                }
            }
            for connection in connections {
                let _ = connection.join();
            }
        });
        Self {
            port,
            received,
            reports,
            is_gluono,
            is_version_late,
            is_stopped,
            server: Some(server),
        }
    }

    /// Returns the reports of the page until one of a kind, by kind, in the
    /// order they came.
    fn reports_until(&self, last: &str) -> Vec<(String, Value)> {
        let mut reports = Vec::new();
        let deadline = Instant::now() + STEP_WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let report = self
                .reports
                .recv_timeout(left)
                .unwrap_or_else(|error| panic!("no report {last:?}: {error}; got {reports:?}"));
            let kind = report["kind"].as_str().unwrap().to_owned();
            let is_last = kind == last;
            reports.push((kind, report["value"].clone()));
            if is_last {
                return reports;
            }
        }
    }

    fn received(&self) -> Vec<Received> {
        self.received.lock().unwrap().clone()
    }
}

impl Drop for FakeService {
    fn drop(&mut self) {
        self.is_stopped.store(true, Ordering::SeqCst);
        if let Some(server) = self.server.take() {
            let _ = server.join();
        }
    }
}

/// What the fake's connections share.
#[derive(Clone)]
struct Shared {
    received: Arc<Mutex<Vec<Received>>>,
    reports: Sender<Value>,
    is_gluono: Arc<AtomicBool>,
    /// Whether the next answer of `/api/version` waits [`LATE`] first, as
    /// a service that is still starting.
    is_version_late: Arc<AtomicBool>,
    is_stopped: Arc<AtomicBool>,
    /// Whether the page reported it is ready for documents.
    is_ready: Arc<AtomicBool>,
    /// The connections of the stream so far.
    streams: Arc<Mutex<u32>>,
}

/// Serves the requests of one connection.
fn serve(stream: TcpStream, shared: &Shared) {
    stream
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let mut reader = BufReader::new(stream);
    loop {
        if shared.is_stopped.load(Ordering::SeqCst) {
            return;
        }
        let mut request_line = String::new();
        match reader.read_line(&mut request_line) {
            Ok(0) => return,
            Ok(_) => {}
            Err(_) => continue,
        }
        let mut parts = request_line.split_whitespace();
        let method = parts.next().unwrap_or_default().to_owned();
        let path = parts.next().unwrap_or_default().to_owned();
        let mut length = 0;
        let mut authorization = None;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let lower = line.to_ascii_lowercase();
            if let Some(value) = lower.strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
            if lower.starts_with("authorization:") {
                authorization = Some(line["authorization:".len()..].trim().to_owned());
            }
            if line == "\r\n" {
                break;
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        shared.received.lock().unwrap().push(Received {
            method: method.clone(),
            path: path.clone(),
            authorization,
        });
        let stream = reader.get_mut();
        if path == "/api/version" && shared.is_version_late.swap(false, Ordering::SeqCst) {
            thread::sleep(LATE);
        }
        match (method.as_str(), path.as_str()) {
            ("GET", "/") => answer(stream, 200, "text/html", PAGE),
            ("GET", "/fake_page.js") => answer(stream, 200, "text/javascript", PAGE_SCRIPT),
            ("GET", "/api/version") if shared.is_gluono.load(Ordering::SeqCst) => answer(
                stream,
                200,
                "application/json",
                "{\"name\": \"gluono\", \"version\": \"0.1.0\"}",
            ),
            ("GET", "/api/version") => answer(stream, 404, "text/plain", "another program"),
            ("GET", "/api/events") => {
                stream_events(stream, shared);
                return;
            }
            ("POST", "/api/echo") => {
                let request: Value = serde_json::from_slice(&body).unwrap();
                let answer_body = json!({ "echo": request }).to_string();
                answer(stream, 201, "application/json", &answer_body);
            }
            ("GET", "/api/echo") => answer(stream, 200, "application/json", "{\"echo\": null}"),
            ("POST", "/api/report") => {
                let report: Value = serde_json::from_slice(&body).unwrap();
                if report["kind"] == "ready" {
                    shared.is_ready.store(true, Ordering::SeqCst);
                }
                let _ = shared.reports.send(report);
                answer(stream, 200, "application/json", "{}");
            }
            _ => answer(stream, 404, "text/plain", "none"),
        }
    }
}

/// Writes an answer with the page's policy.
fn answer(stream: &mut TcpStream, status: u16, content_type: &str, body: &str) {
    let head = format!(
        "HTTP/1.1 {status} X\r\ncontent-type: {content_type}\r\n\
         content-security-policy: {PAGE_POLICY}\r\ncontent-length: {}\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}

/// Serves the stream: once the page is ready, the first connection sends
/// the documents 1 to 3 and ends, and the next one sends 4 and a comment
/// every second until the fake stops.
fn stream_events(stream: &mut TcpStream, shared: &Shared) {
    let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n";
    if stream.write_all(head.as_bytes()).is_err() {
        return;
    }
    while !shared.is_ready.load(Ordering::SeqCst) {
        if shared.is_stopped.load(Ordering::SeqCst) || stream.write_all(b": wait\n\n").is_err() {
            return;
        }
        thread::sleep(Duration::from_millis(200));
    }
    let connection = {
        let mut streams = shared.streams.lock().unwrap();
        *streams += 1;
        *streams
    };
    let numbers: &[u32] = if connection == 1 { &[1, 2, 3] } else { &[4] };
    for number in numbers {
        let event = format!("event: state\ndata: {{\"n\": {number}}}\n\n");
        if stream.write_all(event.as_bytes()).is_err() {
            return;
        }
    }
    if connection == 1 {
        return;
    }
    while !shared.is_stopped.load(Ordering::SeqCst) {
        if stream.write_all(b": beat\n\n").is_err() {
            return;
        }
        thread::sleep(Duration::from_millis(1000));
    }
}

/// Writes the `--dev` root of a scratch directory with the machine key.
fn write_dev_root(scratch: &Path) -> PathBuf {
    let dev_root = scratch.join("dev");
    std::fs::create_dir_all(&dev_root).unwrap();
    std::fs::write(
        dev_root.join("secrets.json"),
        format!("{{\"version\": 1, \"machine_key\": \"{KEY}\", \"sites\": [], \"storages\": []}}"),
    )
    .unwrap();
    dev_root
}

/// Takes the lock of the `--dev` root's service, as a running service of
/// the account holds it. The window program then starts no service.
fn hold_service_lock(scratch: &Path) -> std::fs::File {
    let state = scratch.join("dev").join("state");
    std::fs::create_dir_all(&state).unwrap();
    let lock = std::fs::File::create(state.join("service.lock")).unwrap();
    lock.try_lock().unwrap();
    lock
}

/// Returns the window program under `--dev` against the fake's port.
fn window_program(scratch: &Path, port: u16) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_gluono_gui"));
    command
        .arg("--dev")
        .env("GLUONO_DEV_ROOT", scratch.join("dev"))
        .env("GLUONO_DEV_SERVICE_PORT", port.to_string())
        .env("HOME", scratch.join("home"))
        .env("LC_ALL", "C")
        .env_remove("CARGO_MANIFEST_DIR")
        .stdin(Stdio::null());
    command
}

/// A window program that is killed when the test ends.
struct WindowProcess(Child);

impl Drop for WindowProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Returns the identifiers of the visible windows titled Gluono, or `None`
/// where xdotool is missing.
fn visible_windows() -> Option<Vec<String>> {
    let output = Command::new("xdotool")
        .args(["search", "--onlyvisible", "--name", "^Gluono$"])
        .output()
        .ok()?;
    Some(
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect(),
    )
}

/// Waits until a check holds, up to the step's wait.
fn wait_until(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + STEP_WAIT;
    while !check() {
        assert!(Instant::now() < deadline, "{what}: not after {STEP_WAIT:?}");
        thread::sleep(Duration::from_millis(200));
    }
}

/// Saves a picture of the whole display where the test is asked for one.
fn save_screenshot(name: &str) {
    if let Some(directory) = std::env::var_os("GLUONO_TEST_SCREENSHOT_DIR") {
        let path = Path::new(&directory).join(name);
        let saved = Command::new("import")
            .args(["-window", "root"])
            .arg(&path)
            .status()
            .unwrap();
        assert!(saved.success());
    }
}

#[test]
#[ignore = "needs a display and a session bus"]
fn the_window_hosts_the_page_of_the_service() {
    let scratch = tempfile::tempdir().unwrap();
    write_dev_root(scratch.path());
    let _lock = hold_service_lock(scratch.path());
    let fake = FakeService::start(true);
    let _window = WindowProcess(window_program(scratch.path(), fake.port).spawn().unwrap());
    let reports = fake.reports_until("ready");
    let value_of = |kind: &str| {
        reports
            .iter()
            .find(|(found, _)| found == kind)
            .map(|(_, value)| value.clone())
            .unwrap_or_else(|| panic!("no report {kind}: {reports:?}"))
    };
    assert_eq!(value_of("host"), json!("object"));
    assert_eq!(value_of("quit"), json!("function"));
    assert_eq!(
        value_of("echo"),
        json!({ "status": 201, "body": { "echo": { "x": 1 } } })
    );
    assert_eq!(
        value_of("get"),
        json!({ "status": 200, "body": { "echo": null } })
    );
    for (kind, method, path) in [
        ("outside", "GET", "/index.html"),
        ("dot_dot", "GET", "/api/../index.html"),
        ("method", "PUT", "/api/echo"),
    ] {
        assert_eq!(
            value_of(kind),
            json!({
                "status": 0,
                "body": {
                    "code": "host_request_refused",
                    "parameters": { "method": method, "path": path },
                },
            }),
            "{kind}"
        );
    }
    assert_eq!(
        value_of("open_url"),
        json!({ "code": "host_url_refused", "parameters": { "url": "file:///etc/passwd" } })
    );
    let mut states = Vec::new();
    while states.len() < 4 {
        for (kind, value) in fake.reports_until("state") {
            if kind == "state" {
                states.push(value);
            }
        }
    }
    assert_eq!(states, [json!(1), json!(2), json!(3), json!(4)]);
    let received = fake.received();
    assert!(
        received
            .iter()
            .all(|request| request.path != "/index.html" && request.method != "PUT"),
        "{received:?}"
    );
    let api: Vec<&Received> = received
        .iter()
        .filter(|request| request.path.starts_with("/api/") && request.path != "/api/version")
        .collect();
    assert!(api.len() >= 8, "{received:?}");
    let expected = format!("Basic {}", base64_encode(&format!("gluono:{KEY}")));
    for request in &api {
        assert_eq!(
            request.authorization.as_deref(),
            Some(expected.as_str()),
            "{request:?}"
        );
    }
    let reported = format!("{reports:?}");
    assert!(!reported.contains(KEY));
    assert!(
        received
            .iter()
            .filter(|request| request.path == "/api/events")
            .count()
            >= 2
    );
    save_screenshot("window_page.png");

    let Some(before) = visible_windows() else {
        return;
    };
    assert_eq!(before.len(), 1, "{before:?}");
    let closed = Command::new("wmctrl")
        .args(["-c", "Gluono"])
        .status()
        .unwrap();
    assert!(closed.success());
    wait_until("the window hidden", || {
        visible_windows().unwrap().is_empty()
    });
    let started = Instant::now();
    let second = window_program(scratch.path(), fake.port).output().unwrap();
    assert!(second.status.success(), "{second:?}");
    assert!(started.elapsed() < STEP_WAIT);
    wait_until("the first window shown again", || {
        visible_windows().unwrap() == before
    });
}

#[test]
#[ignore = "needs a display and a session bus"]
fn the_window_reaches_a_service_whose_first_answer_is_late() {
    let scratch = tempfile::tempdir().unwrap();
    write_dev_root(scratch.path());
    let _lock = hold_service_lock(scratch.path());
    let fake = FakeService::start(true);
    fake.is_version_late.store(true, Ordering::SeqCst);
    let _window = WindowProcess(window_program(scratch.path(), fake.port).spawn().unwrap());
    let reports = fake.reports_until("ready");
    assert!(!reports.is_empty());
    let probes = fake
        .received()
        .iter()
        .filter(|request| request.path == "/api/version")
        .count();
    assert!(probes >= 2, "{probes}");
}

#[test]
#[ignore = "needs a display and a session bus"]
fn the_screen_of_a_service_that_does_not_answer_tries_again() {
    let scratch = tempfile::tempdir().unwrap();
    write_dev_root(scratch.path());
    let _lock = hold_service_lock(scratch.path());
    let fake = FakeService::start(false);
    let _window = WindowProcess(window_program(scratch.path(), fake.port).spawn().unwrap());
    wait_until("the probe of the port", || {
        fake.received()
            .iter()
            .any(|request| request.path == "/api/version")
    });
    let Some(windows) = visible_windows() else {
        return;
    };
    wait_until("the window", || !visible_windows().unwrap().is_empty());
    // The screen draws once the probe found another program.
    thread::sleep(Duration::from_secs(2));
    save_screenshot("service_unreachable.png");
    assert!(windows.len() <= 1, "{windows:?}");
    fake.is_gluono.store(true, Ordering::SeqCst);
    let window = visible_windows().unwrap().remove(0);
    let deadline = Instant::now() + STEP_WAIT;
    loop {
        let pressed = Command::new("xdotool")
            .args([
                "windowactivate",
                "--sync",
                &window,
                "key",
                "--clearmodifiers",
                "Tab",
                "Return",
            ])
            .status()
            .unwrap();
        assert!(pressed.success());
        if let Ok(report) = fake.reports.recv_timeout(Duration::from_secs(3)) {
            assert_eq!(report["kind"], "host", "{report}");
            break;
        }
        assert!(Instant::now() < deadline, "the retry reached no page");
    }
}

/// Encodes standard base64.
fn base64_encode(text: &str) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = text.as_bytes();
    let mut encoded = String::new();
    for chunk in bytes.chunks(3) {
        let triple = chunk.iter().enumerate().fold(0_u32, |acc, (index, byte)| {
            acc | (u32::from(*byte) << (16 - 8 * index))
        });
        for index in 0..4 {
            if index <= chunk.len() {
                encoded.push(ALPHABET[(triple >> (18 - 6 * index)) as usize & 63] as char);
            } else {
                encoded.push('=');
            }
        }
    }
    encoded
}
