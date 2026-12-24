//! A page's request to the service: the checks of its method, its path and
//! its body, and its forwarding with the machine key. The key is added here
//! and never returned to the page.

use std::path::PathBuf;
use std::sync::{PoisonError, RwLock};

use gluono::config::{ConfigReader, Secret};
use gluono::constants::GIT_SETUP_SERVICE_USERNAME;
use gluono::errors::Refusal;
use reqwest::{Method, Url};
use serde::Serialize;
use serde_json::{Value, json};

use crate::constants::{HOST_API_PREFIX, HOST_CONNECT_TIMEOUT, HOST_REQUEST_TIMEOUT};
use crate::errors::{HostRefusal, WindowStartError};

/// Returns the service's origin, `http://127.0.0.1:<port>`.
///
/// # Errors
///
/// Returns [`WindowStartError::ServiceAddress`] when the address does not
/// parse.
pub fn service_origin(port: u16) -> Result<Url, WindowStartError> {
    Url::parse(&format!("http://127.0.0.1:{port}")).map_err(|_| WindowStartError::ServiceAddress)
}

/// Returns the answer of a service that does not answer: status 0 and the
/// code `service_unreachable`.
pub fn unreachable_answer() -> HostAnswer {
    let refusal = Refusal::service_unreachable();
    HostAnswer {
        status: 0,
        body: json!({ "code": refusal.code().as_str(), "parameters": {} }),
    }
}

/// A request of the page that passed the checks.
#[derive(Debug, Clone, PartialEq)]
pub struct HostRequest {
    method: Method,
    url: Url,
    body: Option<Value>,
}

impl HostRequest {
    /// Checks a page's request: `GET` or `POST`, a path under `/api/` of the
    /// service's origin once `..` and `\` are resolved, and no body on a
    /// `GET`.
    ///
    /// # Arguments
    ///
    /// * `origin` - The service's origin, `http://127.0.0.1:<port>`.
    /// * `body` - The body the page passed, `None` for none.
    ///
    /// # Errors
    ///
    /// Returns [`HostRefusal::RequestRefused`] for any other request.
    pub fn check(
        origin: &Url,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<Self, HostRefusal> {
        let refused = || HostRefusal::RequestRefused {
            method: method.to_owned(),
            path: path.to_owned(),
        };
        let method = match method {
            "GET" if body.is_none() => Method::GET,
            "POST" => Method::POST,
            _ => return Err(refused()),
        };
        if !path.starts_with(HOST_API_PREFIX) {
            return Err(refused());
        }
        let url = origin.join(path).map_err(|_| refused())?;
        let is_same_origin = url.origin() == origin.origin();
        if !is_same_origin || !url.path().starts_with(HOST_API_PREFIX) || url.fragment().is_some() {
            return Err(refused());
        }
        Ok(Self { method, url, body })
    }
}

/// The answer the page reads: the status and the parsed body.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HostAnswer {
    /// The HTTP status, or 0 when the service did not answer.
    pub status: u16,
    /// The body parsed as JSON, or null.
    pub body: Value,
}

/// The client the host reaches the service with.
#[derive(Debug)]
pub struct ServiceClient {
    origin: RwLock<Url>,
    config_root: PathBuf,
    client: reqwest::Client,
}

impl ServiceClient {
    /// Returns the client of the service at an origin.
    ///
    /// # Arguments
    ///
    /// * `origin` - The service's origin, as [`service_origin`] returns it.
    /// * `config_root` - The configuration root, whose `secrets.json` holds
    ///   the machine key.
    ///
    /// # Errors
    ///
    /// Returns the [`reqwest::Error`] of a client the system cannot build.
    pub fn new(origin: Url, config_root: PathBuf) -> Result<Self, reqwest::Error> {
        // A request with the machine key goes to the service's origin alone.
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(HOST_CONNECT_TIMEOUT)
            .build()?;
        Ok(Self {
            origin: RwLock::new(origin),
            config_root,
            client,
        })
    }

    /// Returns the service's origin the client reaches.
    pub fn origin(&self) -> Url {
        self.origin
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Reaches the service at another origin from the next request on.
    pub fn set_origin(&self, origin: Url) {
        *self.origin.write().unwrap_or_else(PoisonError::into_inner) = origin;
    }

    /// Sends a checked request with the machine key, and returns the
    /// service's answer, or [`unreachable_answer`] when it does not answer.
    pub async fn send(&self, request: &HostRequest) -> HostAnswer {
        let mut builder = self
            .client
            .request(request.method.clone(), request.url.clone())
            .timeout(HOST_REQUEST_TIMEOUT);
        if let Some(key) = self.machine_key() {
            builder = builder.basic_auth(GIT_SETUP_SERVICE_USERNAME, Some(key.expose()));
        }
        if let Some(body) = &request.body {
            builder = builder
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(body.to_string());
        }
        let Ok(response) = builder.send().await else {
            return unreachable_answer();
        };
        let status = response.status().as_u16();
        let Ok(bytes) = response.bytes().await else {
            return unreachable_answer();
        };
        HostAnswer {
            status,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        }
    }

    /// Opens the stream of state documents with the machine key.
    ///
    /// # Errors
    ///
    /// Returns the [`reqwest::Error`] of a service that does not answer.
    pub async fn open_events(&self, path: &str) -> Result<reqwest::Response, reqwest::Error> {
        let origin = self.origin();
        let url = origin.join(path).unwrap_or(origin);
        let mut builder = self.client.get(url);
        if let Some(key) = self.machine_key() {
            builder = builder.basic_auth(GIT_SETUP_SERVICE_USERNAME, Some(key.expose()));
        }
        builder.send().await
    }

    /// Returns the machine key of `secrets.json`, or `None` while the file
    /// is missing or cannot be read. The service then refuses the request.
    fn machine_key(&self) -> Option<Secret> {
        let secrets = ConfigReader::new(&self.config_root).read_secrets().ok()??;
        Some(secrets.machine_key)
    }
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
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;
    use std::thread;

    use super::*;

    const KEY: &str = "4b6579206f66207468697320746573742e2e2e2e2e2e2e2e2e2e2e2e2e2e2e2e";

    fn origin() -> Url {
        Url::parse("http://127.0.0.1:23245").unwrap()
    }

    fn refused(method: &str, path: &str, body: Option<Value>) -> bool {
        matches!(
            HostRequest::check(&origin(), method, path, body),
            Err(HostRefusal::RequestRefused { .. })
        )
    }

    #[test]
    fn get_and_post_under_the_api_pass() {
        let get = HostRequest::check(&origin(), "GET", "/api/state", None).unwrap();
        assert_eq!(get.url.as_str(), "http://127.0.0.1:23245/api/state");
        let post = HostRequest::check(
            &origin(),
            "POST",
            "/api/actions/refresh?page=storages",
            Some(json!({ "x": 1 })),
        )
        .unwrap();
        assert_eq!(post.method, Method::POST);
        assert_eq!(
            post.url.as_str(),
            "http://127.0.0.1:23245/api/actions/refresh?page=storages"
        );
    }

    #[test]
    fn every_other_method_path_and_body_is_refused() {
        for method in ["PUT", "DELETE", "get", "HEAD", "OPTIONS", ""] {
            assert!(refused(method, "/api/state", None), "{method}");
        }
        for path in [
            "/",
            "/index.html",
            "/s/lab/acme/data/objects/batch",
            "/api",
            "api/state",
            "/api/../s/lab/x",
            "/api/%2e%2e/secret",
            "/api\\..\\secret",
            "//evil.example/api/x",
            "http://evil.example/api/x",
            "/api/state#part",
        ] {
            assert!(refused("GET", path, None), "{path}");
        }
        assert!(refused("GET", "/api/state", Some(json!({}))));
        let error = HostRequest::check(&origin(), "PUT", "/api/x", None).unwrap_err();
        assert_eq!(
            error.to_body(),
            json!({
                "code": "host_request_refused",
                "parameters": { "method": "PUT", "path": "/api/x" },
            })
        );
    }

    /// Serves one request on a loopback port: returns what it received, and
    /// answers with the status, the header lines and the body given.
    fn serve_once(
        status: u16,
        headers: String,
        body: &'static str,
    ) -> (u16, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (sender, received) = mpsc::channel();
        thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut head = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                head.push_str(&line);
                if line == "\r\n" {
                    break;
                }
            }
            let mut request_body = vec![0; length];
            reader.read_exact(&mut request_body).unwrap();
            head.push_str(&String::from_utf8(request_body).unwrap());
            sender.send(head).unwrap();
            let answer = format!(
                "HTTP/1.1 {status} X\r\n{headers}content-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            reader.into_inner().write_all(answer.as_bytes()).unwrap();
        });
        (port, received)
    }

    fn client_with_key(port: u16) -> (tempfile::TempDir, ServiceClient) {
        let scratch = tempfile::tempdir().unwrap();
        std::fs::write(
            scratch.path().join("secrets.json"),
            format!(
                "{{\"version\": 1, \"machine_key\": \"{KEY}\", \"sites\": [], \"storages\": []}}"
            ),
        )
        .unwrap();
        let client =
            ServiceClient::new(service_origin(port).unwrap(), scratch.path().to_path_buf())
                .unwrap();
        (scratch, client)
    }

    #[tokio::test]
    async fn the_key_is_added_and_the_answer_holds_status_and_body_alone() {
        let (port, received) = serve_once(201, String::new(), "{\"echo\": [1, 2]}");
        let (_scratch, client) = client_with_key(port);
        let request = HostRequest::check(
            &client.origin(),
            "POST",
            "/api/actions/echo",
            Some(json!({ "x": "y" })),
        )
        .unwrap();
        let answer = client.send(&request).await;
        assert_eq!(
            answer,
            HostAnswer {
                status: 201,
                body: json!({ "echo": [1, 2] }),
            }
        );
        let head = received.recv().unwrap();
        assert!(
            head.starts_with("POST /api/actions/echo HTTP/1.1\r\n"),
            "{head}"
        );
        let authorization = head
            .lines()
            .find_map(|line| line.strip_prefix("authorization: Basic "))
            .unwrap();
        let decoded = base64_decode(authorization);
        assert_eq!(decoded, format!("gluono:{KEY}"));
        assert!(head.ends_with("{\"x\":\"y\"}"), "{head}");
        let text = serde_json::to_string(&answer).unwrap();
        assert!(!text.contains(KEY));
    }

    #[tokio::test]
    async fn a_body_that_is_no_json_is_null() {
        let (port, _received) = serve_once(404, String::new(), "not json");
        let (_scratch, client) = client_with_key(port);
        let request = HostRequest::check(&client.origin(), "GET", "/api/none", None).unwrap();
        assert_eq!(
            client.send(&request).await,
            HostAnswer {
                status: 404,
                body: Value::Null,
            }
        );
    }

    #[tokio::test]
    async fn a_redirect_comes_back_as_it_is_and_is_not_followed() {
        let elsewhere = TcpListener::bind("127.0.0.1:0").unwrap();
        elsewhere.set_nonblocking(true).unwrap();
        let target = format!(
            "http://127.0.0.1:{}/api/elsewhere",
            elsewhere.local_addr().unwrap().port()
        );
        let (port, received) = serve_once(302, format!("location: {target}\r\n"), "{}");
        let (_scratch, client) = client_with_key(port);
        let request = HostRequest::check(&client.origin(), "GET", "/api/state", None).unwrap();
        assert_eq!(
            client.send(&request).await,
            HostAnswer {
                status: 302,
                body: json!({}),
            }
        );
        assert!(received.recv().unwrap().starts_with("GET /api/state "));
        assert_eq!(
            elsewhere.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }

    #[tokio::test]
    async fn a_dead_service_answers_service_unreachable() {
        // The connection's own port has no listener. The system gives it to
        // no other socket while the connection is open.
        let holder = TcpListener::bind("127.0.0.1:0").unwrap();
        let connection = TcpStream::connect(holder.local_addr().unwrap()).unwrap();
        let port = connection.local_addr().unwrap().port();
        let (_scratch, client) = client_with_key(port);
        let request = HostRequest::check(&client.origin(), "GET", "/api/state", None).unwrap();
        let answer = client.send(&request).await;
        assert_eq!(
            serde_json::to_value(&answer).unwrap(),
            json!({
                "status": 0,
                "body": { "code": "service_unreachable", "parameters": {} },
            })
        );
        drop(connection);
    }

    /// Decodes standard base64.
    fn base64_decode(text: &str) -> String {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut bits = 0_u32;
        let mut count = 0;
        let mut bytes = Vec::new();
        for character in text.trim().bytes().filter(|byte| *byte != b'=') {
            let value = ALPHABET.iter().position(|a| *a == character).unwrap() as u32;
            bits = (bits << 6) | value;
            count += 6;
            if count >= 8 {
                count -= 8;
                bytes.push((bits >> count) as u8);
            }
        }
        String::from_utf8(bytes).unwrap()
    }
}
