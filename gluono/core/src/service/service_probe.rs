//! Which program listens on the service's port: Gluono's service with its
//! version, another program, a program with no answer yet, or none, from
//! the answer of `/api/version`.

use std::net::SocketAddr;
use std::time::Duration;

use serde::Deserialize;
use tokio::net::TcpStream;

use crate::constants::{GLUONO_COMMAND, SERVICE_HOST, SERVICE_VERSION_PATH};

/// Returns which program listens on `127.0.0.1` at the port. The connection
/// and the answer each take at most the timeout.
pub async fn probe_service(port: u16, timeout: Duration) -> ServiceProbe {
    let address = SocketAddr::from((SERVICE_HOST, port));
    if !matches!(
        tokio::time::timeout(timeout, TcpStream::connect(address)).await,
        Ok(Ok(_))
    ) {
        return ServiceProbe::Nothing;
    }
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .timeout(timeout)
        .build()
    else {
        return ServiceProbe::Other;
    };
    let Ok(response) = client
        .get(format!("http://{address}{SERVICE_VERSION_PATH}"))
        .send()
        .await
    else {
        return ServiceProbe::Silent;
    };
    if !response.status().is_success() {
        return ServiceProbe::Other;
    }
    let Ok(text) = response.text().await else {
        return ServiceProbe::Silent;
    };
    match serde_json::from_str::<VersionAnswer>(&text) {
        Ok(answer) if answer.name == GLUONO_COMMAND => ServiceProbe::Gluono {
            version: answer.version,
        },
        _ => ServiceProbe::Other,
    }
}

/// The program that listens on the service's port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceProbe {
    /// Gluono's service.
    Gluono {
        /// Its version.
        version: String,
    },
    /// A program whose `/api/version` names no Gluono.
    Other,
    /// A program that took the connection and sent no whole answer within
    /// the timeout. Gluono's service that bound its port and is still
    /// starting is one.
    Silent,
    /// No program.
    Nothing,
}

/// The answer of `/api/version`.
#[derive(Deserialize)]
struct VersionAnswer {
    name: String,
    version: String,
}

#[cfg(test)]
// A test fails by panicking.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::thread;

    use super::*;

    #[tokio::test]
    async fn another_program_and_a_closed_port_are_told_apart() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let other = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let (mut stream_two, _) = listener.accept().unwrap();
            let mut request = [0_u8; 1024];
            let _ = stream_two.read(&mut request).unwrap();
            stream_two
                .write_all(
                    b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello",
                )
                .unwrap();
            drop(stream_two);
            let _ = stream.flush();
        });
        assert_eq!(
            probe_service(port, Duration::from_secs(5)).await,
            ServiceProbe::Other
        );
        other.join().unwrap();
        // The client's own port has no listener. The system gives it to no
        // other socket while the client is open.
        let holder = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(holder.local_addr().unwrap()).unwrap();
        let closed = client.local_addr().unwrap().port();
        assert_eq!(
            probe_service(closed, Duration::from_secs(5)).await,
            ServiceProbe::Nothing
        );
        drop(client);
    }

    #[tokio::test]
    async fn a_program_with_no_answer_within_the_timeout_is_silent() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (probed, probe_ended) = std::sync::mpsc::channel::<()>();
        let silent = thread::spawn(move || {
            let (_check, _) = listener.accept().unwrap();
            let (mut request_stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 1024];
            let _ = request_stream.read(&mut request).unwrap();
            // The request stays unanswered until the probe has ended.
            let _ = probe_ended.recv();
        });
        assert_eq!(
            probe_service(port, Duration::from_millis(500)).await,
            ServiceProbe::Silent
        );
        probed.send(()).unwrap();
        silent.join().unwrap();
    }
}
