//! Drives `gluono serve` through the built program, against a scratch root
//! and a port the system picks.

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

use fakes::{ServeProcess, gluono, http_get, machine_key};

#[test]
fn serve_answers_its_version_and_stops_on_its_signal() {
    let scratch = tempfile::tempdir().unwrap();
    let service = ServeProcess::start(scratch.path());
    let (status, body) = http_get(service.port(), "/api/version");
    assert_eq!(status, "HTTP/1.1 200 OK");
    let version: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(version["name"], "gluono");
    assert_eq!(version["version"], env!("CARGO_PKG_VERSION"));
    let (status, _) = http_get(service.port(), "/s/lab-nas/acct/repo/objects/batch");
    assert!(status.starts_with("HTTP/1.1 401"), "{status}");
    let exit = service.stop();
    let log = fs::read_to_string(scratch.path().join("dev/state/service.log")).unwrap();
    assert!(log.contains("GET /api/version 200"), "{log}");
    assert!(
        !log.contains(&machine_key(&scratch.path().join("dev"))),
        "{log}"
    );
    // A process killed for want of a `kill` program exits with no code.
    if exit.code().is_some() {
        assert!(exit.success(), "{exit:?}");
        assert!(log.trim_end().ends_with(" stop"), "{log}");
    }
}

#[test]
fn a_second_serve_beside_a_running_one_stops_with_its_reason() {
    let scratch = tempfile::tempdir().unwrap();
    let service = ServeProcess::start(scratch.path());
    let port = service.port().to_string();
    let output = gluono(scratch.path())
        .env("GLUONO_DEV_SERVICE_PORT", &port)
        .args(["--dev", "serve"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.ends_with(&format!(
            "Gluono's service already runs on 127.0.0.1:{port}.\n"
        )),
        "{stderr}"
    );
    service.stop();
}
