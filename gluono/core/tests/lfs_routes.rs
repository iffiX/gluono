//! Drives the service's LFS routes over HTTP: a server of the library on a
//! port the system picks, against directory storages in a scratch directory
//! and a fake S3.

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
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bytes::Bytes;
use fakes::FakeS3;
use gluono::backends::{S3Provider, sha256_hex};
use gluono::config::{
    ConfigDocument, DirectoryAddress, LanguageSetting, S3Address, S3Key, Secret, SecretsDocument,
    Storage, StorageAddress, StorageKey, UnknownFields,
};
use gluono::platforms::PlatformEnvironment;
use gluono::service::{ControlServer, ControlServerOptions};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HOST, RANGE};
use reqwest::{Client, RequestBuilder, StatusCode};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

const MACHINE_KEY: &str = "4d616368696e654b6579466f72546865526f7574655465737473303132333435";
const S3_SECRET: &str = "lab-secret-0123456789";

/// A service of the library, running on its own task.
struct Service {
    scratch: tempfile::TempDir,
    port: u16,
    client: Client,
    stop: Option<oneshot::Sender<()>>,
    stopped: mpsc::UnboundedReceiver<()>,
    task: Option<JoinHandle<io::Result<()>>>,
}

impl Service {
    /// Starts a service in English on the storages a function returns for
    /// the scratch directory `<scratch>/nas`.
    async fn start(storages: impl FnOnce(&Path) -> Vec<Storage>) -> Self {
        Self::start_with(storages, LanguageSetting::English, Duration::from_secs(10)).await
    }

    /// Starts a service on the storages a function returns for the scratch
    /// directory `<scratch>/nas`, in a language, with a grace for its stop.
    async fn start_with(
        storages: impl FnOnce(&Path) -> Vec<Storage>,
        language: LanguageSetting,
        stop_grace: Duration,
    ) -> Self {
        let scratch = tempfile::tempdir().unwrap();
        let nas = scratch.path().join("nas");
        fs::create_dir_all(&nas).unwrap();
        write_config(&config_root(scratch.path()), storages(&nas), language);
        let server = ControlServer::bind(ControlServerOptions {
            named_port: 0,
            spare_ports: Vec::new(),
            config_root: config_root(scratch.path()),
            state_root: scratch.path().join("state"),
            cache_root: scratch.path().join("cache"),
            platform: gluono::platforms::current(PlatformEnvironment::default()).into(),
            git_global_config: Some(scratch.path().join("gitconfig")),
            site_addresses: None,
            is_dev: true,
            stop_grace,
            purge_interval: Duration::from_secs(24 * 3600),
            is_log_on_stderr: false,
            account_setup: None,
            known_hosts: None,
        })
        .await
        .unwrap();
        let port = server.port();
        let (stop, stop_receiver) = oneshot::channel::<()>();
        let (stopped_sender, stopped) = mpsc::unbounded_channel();
        let task = tokio::spawn(server.run(async move {
            let _ = stop_receiver.await;
            let _ = stopped_sender.send(());
        }));
        Self {
            scratch,
            port,
            client: Client::builder().no_proxy().build().unwrap(),
            stop: Some(stop),
            stopped,
            task: Some(task),
        }
    }

    fn nas(&self) -> PathBuf {
        self.scratch.path().join("nas")
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn prefix_url(&self, storage: &str) -> String {
        self.url(&format!("/s/{storage}/sample-account/atlas-assets"))
    }

    fn with_key(&self, request: RequestBuilder) -> RequestBuilder {
        request.basic_auth("gluono", Some(MACHINE_KEY))
    }

    /// Returns the `Authorization` value the machine key gives.
    fn authorization(&self) -> String {
        let request = self
            .with_key(self.client.get(self.url("/")))
            .build()
            .unwrap();
        request.headers()[AUTHORIZATION]
            .to_str()
            .unwrap()
            .to_owned()
    }

    /// Sends a batch request of objects and returns its status and body.
    async fn batch(
        &self,
        storage: &str,
        operation: &str,
        objects: &[(&str, u64)],
    ) -> (StatusCode, Value) {
        let objects: Vec<Value> = objects
            .iter()
            .map(|(oid, size)| json!({ "oid": oid, "size": size }))
            .collect();
        let body = json!({ "operation": operation, "transfers": ["basic"], "objects": objects });
        let response = self
            .with_key(
                self.client
                    .post(format!("{}/objects/batch", self.prefix_url(storage))),
            )
            .header(CONTENT_TYPE, "application/vnd.git-lfs+json; charset=utf-8")
            .body(body.to_string())
            .send()
            .await
            .unwrap();
        let status = response.status();
        (status, response.json_value().await)
    }

    /// Sends an action's request as git-lfs does: its address and its
    /// headers.
    fn action(&self, method: reqwest::Method, action: &Value) -> RequestBuilder {
        let mut request = self
            .client
            .request(method, action["href"].as_str().unwrap());
        if let Some(header) = action["header"].as_object() {
            for (name, value) in header {
                request = request.header(name, value.as_str().unwrap());
            }
        }
        request
    }

    /// Stops the service and returns the text of its log.
    async fn stop(mut self) -> String {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(task) = self.task.take() {
            task.await.unwrap().unwrap();
        }
        fs::read_to_string(self.scratch.path().join("state").join("service.log")).unwrap()
    }
}

/// The JSON body of an answer.
trait JsonValue {
    async fn json_value(self) -> Value;
}

impl JsonValue for reqwest::Response {
    async fn json_value(self) -> Value {
        let text = self.text().await.unwrap();
        serde_json::from_str(&text).unwrap_or(Value::String(text))
    }
}

fn config_root(scratch: &Path) -> PathBuf {
    scratch.join("config")
}

/// Writes `config.json` and `secrets.json` with the storages, the key of
/// each S3 storage being `lab-id` and `S3_SECRET`.
fn write_config(config_root: &Path, storages: Vec<Storage>, language: LanguageSetting) {
    fs::create_dir_all(config_root).unwrap();
    let keys = storages
        .iter()
        .filter(|storage| matches!(storage.address, StorageAddress::S3(_)))
        .map(|storage| {
            StorageKey::S3(S3Key {
                name: storage.name.clone(),
                access_key_id: "lab-id".to_owned(),
                secret_access_key: Secret::new(S3_SECRET.to_owned()),
                unknown_fields: UnknownFields::default(),
            })
        })
        .collect();
    let mut document = ConfigDocument {
        storages,
        ..ConfigDocument::default()
    };
    document.appearance.language = language;
    let mut secrets = SecretsDocument::for_new_machine().unwrap();
    secrets.machine_key = Secret::new(MACHINE_KEY.to_owned());
    secrets.storages = keys;
    fs::write(
        config_root.join("config.json"),
        serde_json::to_string_pretty(&document).unwrap(),
    )
    .unwrap();
    fs::write(
        config_root.join("secrets.json"),
        serde_json::to_string_pretty(&secrets).unwrap(),
    )
    .unwrap();
}

fn directory_storage(name: &str, path: &Path) -> Storage {
    Storage {
        name: name.to_owned(),
        address: StorageAddress::Directory(DirectoryAddress {
            path: path.to_path_buf(),
            unknown_fields: UnknownFields::default(),
        }),
        unknown_fields: UnknownFields::default(),
    }
}

fn s3_storage(name: &str, endpoint: &str) -> Storage {
    Storage {
        name: name.to_owned(),
        address: StorageAddress::S3(S3Address {
            provider: S3Provider::Minio,
            endpoint: endpoint.to_owned(),
            bucket: "gluono".to_owned(),
            region: "us-east-1".to_owned(),
            is_path_style: true,
            unknown_fields: UnknownFields::default(),
        }),
        unknown_fields: UnknownFields::default(),
    }
}

/// Starts a service with the directory storage `lab-nas` at `<scratch>/nas`.
async fn nas_service() -> Service {
    Service::start(|nas| vec![directory_storage("lab-nas", nas)]).await
}

/// Returns every file under a directory.
fn files_under(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found
}

fn object_of(length: usize, seed: u8) -> (Vec<u8>, String) {
    let data: Vec<u8> = (0..length)
        .map(|n| (n as u8).wrapping_mul(31) ^ seed)
        .collect();
    let oid = sha256_hex(&data);
    (data, oid)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_version_needs_no_key() {
    let service = Service::start(|_| Vec::new()).await;
    let response = service
        .client
        .get(service.url("/api/version"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.json_value().await,
        json!({ "name": "gluono", "version": env!("CARGO_PKG_VERSION") })
    );
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_machine_key_is_a_configuration_the_service_cannot_read() {
    let service = nas_service().await;
    let secrets_file = config_root(service.scratch.path()).join("secrets.json");
    let mut secrets: Value =
        serde_json::from_str(&fs::read_to_string(&secrets_file).unwrap()).unwrap();
    secrets["machine_key"] = json!("");
    fs::write(&secrets_file, secrets.to_string()).unwrap();
    let response = service
        .client
        .post(format!("{}/objects/batch", service.prefix_url("lab-nas")))
        .basic_auth("gluono", Some(""))
        .body(json!({ "operation": "download", "objects": [] }).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        response.json_value().await["message"],
        "Gluono's service cannot read its configuration. gluono settings show prints why."
    );
    let log = service.stop().await;
    assert!(
        log.contains("failure the machine key in secrets.json is empty"),
        "{log}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn no_key_is_a_401_with_both_challenges_and_a_wrong_key_a_403() {
    let service = nas_service().await;
    let url = format!("{}/objects/batch", service.prefix_url("lab-nas"));
    let body = json!({ "operation": "download", "objects": [] }).to_string();
    let response = service
        .client
        .post(&url)
        .body(body.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        response.headers()["www-authenticate"],
        "Basic realm=\"Gluono\""
    );
    assert_eq!(
        response.headers()["lfs-authenticate"],
        "Basic realm=\"Gluono\""
    );
    assert_eq!(
        response.json_value().await["message"],
        "Gluono's service needs the machine key. Run gluono init on this machine."
    );
    for wrong in ["wrong", "", &MACHINE_KEY[1..]] {
        let response = service
            .client
            .post(&url)
            .basic_auth("gluono", Some(wrong))
            .body(body.clone())
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{wrong}");
        assert!(response.headers().get("lfs-authenticate").is_none());
    }
    let response = service
        .client
        .post(&url)
        .header(AUTHORIZATION, "Bearer abc")
        .body(body.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let response = service
        .with_key(service.client.post(&url))
        .body(body)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_for_another_host_is_refused() {
    let service = nas_service().await;
    let url = format!("{}/objects/batch", service.prefix_url("lab-nas"));
    let body = json!({ "operation": "download", "objects": [] }).to_string();
    for (host, status) in [
        ("evil.example:80".to_owned(), StatusCode::FORBIDDEN),
        (
            format!("127.0.0.1.evil.example:{}", service.port),
            StatusCode::FORBIDDEN,
        ),
        (format!("localhost:{}", service.port), StatusCode::OK),
    ] {
        let response = service
            .with_key(service.client.post(&url))
            .header(HOST, &host)
            .body(body.clone())
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), status, "{host}");
    }
    let response = service
        .client
        .get(service.url("/api/version"))
        .header(HOST, "evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        response.json_value().await["message"],
        "Gluono's service takes requests for 127.0.0.1 and localhost alone."
    );
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_goes_up_and_down_through_the_service() {
    let service = nas_service().await;
    let (data, oid) = object_of(300_000, 7);
    let size = data.len() as u64;
    let (status, answer) = service.batch("lab-nas", "upload", &[(&oid, size)]).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let object = &answer["objects"][0];
    assert_eq!(object["authenticated"], true);
    let upload = &object["actions"]["upload"];
    let verify = &object["actions"]["verify"];
    assert_eq!(upload["header"]["Authorization"], service.authorization());
    assert_eq!(verify["header"]["Authorization"], service.authorization());
    assert_eq!(upload["expires_in"], 3600);
    let response = service
        .action(reqwest::Method::PUT, upload)
        .body(data.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = service
        .action(reqwest::Method::POST, verify)
        .body(json!({ "oid": oid, "size": size }).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = service
        .action(reqwest::Method::POST, verify)
        .body(json!({ "oid": oid, "size": size + 1 }).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let (_, again) = service.batch("lab-nas", "upload", &[(&oid, size)]).await;
    assert_eq!(again["objects"][0], json!({ "oid": oid, "size": size }));

    let (_, down) = service.batch("lab-nas", "download", &[(&oid, size)]).await;
    let download = &down["objects"][0]["actions"]["download"];
    assert_eq!(download["header"]["Authorization"], service.authorization());
    let response = service
        .action(reqwest::Method::GET, download)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()["content-length"],
        size.to_string().as_str()
    );
    assert_eq!(response.bytes().await.unwrap(), Bytes::from(data.clone()));

    let response = service
        .action(reqwest::Method::GET, download)
        .header(RANGE, "bytes=1000-")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        response.headers()["content-range"],
        format!("bytes 1000-{}/{size}", size - 1).as_str()
    );
    assert_eq!(
        response.bytes().await.unwrap(),
        Bytes::from(data[1000..].to_vec())
    );
    let response = service
        .action(reqwest::Method::GET, download)
        .header(RANGE, format!("bytes={size}-"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_object_is_its_own_404_and_its_get_a_404() {
    let service = nas_service().await;
    let (_, oid) = object_of(10, 1);
    let (status, answer) = service.batch("lab-nas", "download", &[(&oid, 10)]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(answer["objects"][0]["error"]["code"], 404);
    assert_eq!(
        answer["objects"][0]["error"]["message"],
        format!("Storage lab-nas has no object {oid}.")
    );
    let response = service
        .with_key(
            service
                .client
                .get(format!("{}/objects/{oid}", service.prefix_url("lab-nas"))),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_of_an_object_in_the_trash_takes_it_back_and_two_at_once_agree() {
    let service = nas_service().await;
    let (bytes, oid) = object_of(10, 2);
    let trash = service
        .nas()
        .join("_gluono")
        .join("trash")
        .join("sample-account")
        .join("atlas-assets");
    fs::create_dir_all(&trash).unwrap();
    fs::write(trash.join(&oid), &bytes).unwrap();
    let objects = [(oid.as_str(), 10)];
    let ((first_status, first), (second_status, second)) = tokio::join!(
        service.batch("lab-nas", "download", &objects),
        service.batch("lab-nas", "download", &objects),
    );
    for (status, answer) in [(first_status, &first), (second_status, &second)] {
        assert_eq!(status, StatusCode::OK);
        assert!(
            answer["objects"][0]["actions"]["download"].is_object(),
            "{answer}"
        );
    }
    let key = service
        .nas()
        .join("sample-account")
        .join("atlas-assets")
        .join(&oid[0..2])
        .join(&oid[2..4])
        .join(&oid);
    assert_eq!(fs::read(&key).unwrap(), bytes);
    assert!(!trash.join(&oid).exists());
    let download = &first["objects"][0]["actions"]["download"];
    let response = service
        .action(reqwest::Method::GET, download)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.bytes().await.unwrap().as_ref(), bytes.as_slice());
    let log = service.stop().await;
    assert!(
        log.contains(&format!(
            "take back lab-nas sample-account/atlas-assets {}",
            &oid[..8]
        )),
        "{log}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_of_a_wrong_hash_or_length_leaves_nothing() {
    let service = nas_service().await;
    let (data, oid) = object_of(50_000, 3);
    let size = data.len();
    let put = |query: String, body: Vec<u8>| {
        service
            .with_key(service.client.put(format!(
                "{}/objects/{oid}{query}",
                service.prefix_url("lab-nas")
            )))
            .body(body)
    };
    let mut changed = data.clone();
    changed[size - 1] ^= 1;
    for (query, body, message) in [
        (
            format!("?size={size}"),
            changed,
            format!("The upload's SHA-256 is not {oid}. Nothing was stored."),
        ),
        (
            format!("?size={}", size + 10),
            data.clone(),
            format!(
                "The upload of {oid} is not {} bytes long. Nothing was stored.",
                size + 10
            ),
        ),
        (
            format!("?size={}", size - 10),
            data.clone(),
            format!(
                "The upload of {oid} is not {} bytes long. Nothing was stored.",
                size - 10
            ),
        ),
    ] {
        let response = put(query, body).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(response.json_value().await["message"], message);
        assert_eq!(files_under(&service.nas()), Vec::<PathBuf>::new());
    }
    service.stop().await;
}

/// The length of a refused upload's body: more than the buffers of a
/// loopback connection hold, and under `SERVICE_UNREAD_BODY_MAX`.
const UNREAD_BODY_LENGTH: usize = 16 * 1024 * 1024;

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_upload_still_being_sent_gets_its_whole_answer() {
    let service = nas_service().await;
    let (_, oid) = object_of(5, 11);
    let length = UNREAD_BODY_LENGTH;
    let body = Bytes::from(vec![7u8; length]);
    let prefix = service.prefix_url("lab-nas");
    let base = service.url("/s");
    let upper = oid.to_uppercase();
    let evil = "evil.example:80";
    let cases = [
        (
            format!("{prefix}/objects/{oid}?size={}", length + 1),
            Some(MACHINE_KEY),
            None,
            StatusCode::BAD_REQUEST,
            format!(
                "The upload of {oid} is not {} bytes long. Nothing was stored.",
                length + 1
            ),
        ),
        (
            format!("{prefix}/objects/{oid}?size={length}"),
            Some("wrong"),
            None,
            StatusCode::FORBIDDEN,
            "Gluono's service refused the machine key. gluono settings show prints the \
             credential helpers git uses for the service."
                .to_owned(),
        ),
        (
            format!("{prefix}/objects/{oid}?size={length}"),
            None,
            None,
            StatusCode::UNAUTHORIZED,
            "Gluono's service needs the machine key. Run gluono init on this machine.".to_owned(),
        ),
        (
            format!("{prefix}/objects/{oid}?size={length}"),
            Some(MACHINE_KEY),
            Some(evil),
            StatusCode::FORBIDDEN,
            "Gluono's service takes requests for 127.0.0.1 and localhost alone.".to_owned(),
        ),
        (
            format!("{prefix}/objects/{upper}?size={length}"),
            Some(MACHINE_KEY),
            None,
            StatusCode::BAD_REQUEST,
            format!("{upper} is no LFS object id. An id is 64 lowercase hex digits."),
        ),
        (
            format!("{base}/nope/sample-account/atlas-assets/objects/{oid}?size={length}"),
            Some(MACHINE_KEY),
            None,
            StatusCode::NOT_FOUND,
            "This machine has no storage named nope. gluono storage list shows the storages."
                .to_owned(),
        ),
        (
            format!("{base}/Lab_Nas/sample-account/atlas-assets/objects/{oid}?size={length}"),
            Some(MACHINE_KEY),
            None,
            StatusCode::BAD_REQUEST,
            "Lab_Nas is no storage name. Use lowercase letters, digits and hyphens, at most 63."
                .to_owned(),
        ),
        (
            format!("{base}/lab-nas/_gluono/atlas-assets/objects/{oid}?size={length}"),
            Some(MACHINE_KEY),
            None,
            StatusCode::BAD_REQUEST,
            "_gluono/atlas-assets is no prefix. An account and a repository use ASCII letters, \
             digits, -, _ and . alone."
                .to_owned(),
        ),
    ];
    for (url, key, host, status, message) in &cases {
        let mut request = service.client.put(url).body(body.clone());
        if let Some(key) = key {
            request = request.basic_auth("gluono", Some(key));
        }
        if let Some(host) = host {
            request = request.header(HOST, *host);
        }
        let response = request.send().await.unwrap();
        assert_eq!(response.status(), *status, "{url}");
        assert_eq!(
            response.json_value().await["message"],
            message.as_str(),
            "{url}"
        );
    }
    assert!(files_under(&service.nas()).is_empty());
    let log = service.stop().await;
    assert_eq!(
        log.matches(&format!(" in {length} out ")).count(),
        cases.len(),
        "{log}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_refused_after_part_of_its_body_gets_its_whole_answer() {
    let service = nas_service().await;
    let (data, oid) = object_of(1000, 13);
    let mut body = data;
    body.resize(UNREAD_BODY_LENGTH, 7);
    let (sender, receiver) = mpsc::unbounded_channel::<io::Result<Bytes>>();
    for chunk in body.chunks(64 * 1024) {
        sender.send(Ok(Bytes::copy_from_slice(chunk))).unwrap();
    }
    drop(sender);
    let response = service
        .with_key(service.client.put(format!(
            "{}/objects/{oid}?size=1000",
            service.prefix_url("lab-nas")
        )))
        .body(reqwest::Body::wrap_stream(ReceiverStream(receiver)))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        response.json_value().await["message"],
        format!("The upload of {oid} is not 1000 bytes long. Nothing was stored.")
    );
    assert!(files_under(&service.nas()).is_empty());
    let log = service.stop().await;
    assert!(
        log.contains(&format!(" 400 in {UNREAD_BODY_LENGTH} out ")),
        "{log}"
    );
}

/// Sends a PUT's head over a connection of its own, then its body in chunks
/// of 1 MiB until the body ends or the connection is cut. Returns the task
/// that sends and the connection's reading half.
async fn raw_upload(
    service: &Service,
    path: &str,
    extra_header: &str,
    body_length: u64,
    is_body_sent: bool,
) -> (JoinHandle<io::Result<u64>>, tokio::net::tcp::OwnedReadHalf) {
    use tokio::io::AsyncWriteExt;
    let stream = tokio::net::TcpStream::connect(("127.0.0.1", service.port))
        .await
        .unwrap();
    let (reader, mut writer) = stream.into_split();
    let head = format!(
        "PUT {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: {}\r\n{extra_header}\
         Content-Length: {body_length}\r\n\r\n",
        service.port,
        service.authorization()
    );
    let sending = tokio::spawn(async move {
        writer.write_all(head.as_bytes()).await?;
        let chunk = vec![7u8; 1024 * 1024];
        let mut sent: u64 = 0;
        while is_body_sent && sent < body_length {
            writer.write_all(&chunk).await?;
            sent += chunk.len() as u64;
        }
        Ok(sent)
    });
    (sending, reader)
}

/// Returns the bytes of the request line's `in <bytes>` in a log line.
fn bytes_in(line: &str) -> u64 {
    line.split(" in ")
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .and_then(|bytes| bytes.parse().ok())
        .unwrap_or_else(|| panic!("{line}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_upload_over_the_bound_is_answered_and_cut() {
    use tokio::io::AsyncReadExt;
    let bound = gluono::constants::SERVICE_UNREAD_BODY_MAX;
    let service = nas_service().await;
    let (_, oid) = object_of(5, 12);
    let declared: u64 = 4 * bound;
    let path = format!(
        "/s/lab-nas/sample-account/atlas-assets/objects/{oid}?size={}",
        declared + 1
    );
    let (sending, mut reader) = raw_upload(&service, &path, "", declared, true).await;
    let mut answer = Vec::new();
    // A connection cut with bytes unread can end in a reset.
    let _ = reader.read_to_end(&mut answer).await;
    assert!(sending.await.unwrap().is_err());
    let log = service.stop().await;
    let line = log.lines().find(|line| line.contains(" PUT ")).unwrap();
    assert!(line.contains(" 400 in "), "{line}");
    let received = bytes_in(line);
    assert!(
        received >= bound && received < bound + 1024 * 1024,
        "{line}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_upload_that_awaits_100_continue_is_answered_with_no_body_read() {
    use tokio::io::AsyncReadExt;
    let service = nas_service().await;
    let (_, oid) = object_of(5, 14);
    let declared: u64 = 1 << 30;
    let path = format!(
        "/s/lab-nas/sample-account/atlas-assets/objects/{oid}?size={}",
        declared + 1
    );
    let (sending, mut reader) =
        raw_upload(&service, &path, "Expect: 100-continue\r\n", declared, false).await;
    assert_eq!(sending.await.unwrap().unwrap(), 0);
    let mut answer = Vec::new();
    reader.read_to_end(&mut answer).await.unwrap();
    let answer = String::from_utf8(answer).unwrap();
    assert!(
        answer.starts_with("HTTP/1.1 400 Bad Request\r\n"),
        "{answer}"
    );
    assert!(
        answer.ends_with(&format!(
            "{{\"message\":\"The upload of {oid} is not {} bytes long. Nothing was stored.\"}}",
            declared + 1
        )),
        "{answer}"
    );
    let log = service.stop().await;
    let line = log.lines().find(|line| line.contains(" PUT ")).unwrap();
    assert_eq!(bytes_in(line), 0, "{line}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_content_is_422_on_a_batch_and_a_download_and_400_on_an_upload_and_a_verify() {
    let service = nas_service().await;
    let (_, oid) = object_of(5, 15);
    let upper = oid.to_uppercase();
    let prefix = service.prefix_url("lab-nas");
    let oid_message = format!("{upper} is no LFS object id. An id is 64 lowercase hex digits.");
    let batch_message = "The request is no request of the Git LFS Batch API.";
    for (request, status, message) in [
        (
            service
                .client
                .post(format!("{prefix}/objects/batch"))
                .body("{\"objects\": 1}"),
            StatusCode::UNPROCESSABLE_ENTITY,
            batch_message,
        ),
        (
            service.client.get(format!("{prefix}/objects/{upper}")),
            StatusCode::UNPROCESSABLE_ENTITY,
            oid_message.as_str(),
        ),
        (
            service
                .client
                .put(format!("{prefix}/objects/{upper}?size=5"))
                .body("abcde"),
            StatusCode::BAD_REQUEST,
            oid_message.as_str(),
        ),
        (
            service
                .client
                .post(format!("{prefix}/verify"))
                .body("{\"oid\": 1}"),
            StatusCode::BAD_REQUEST,
            batch_message,
        ),
    ] {
        let response = service.with_key(request).send().await.unwrap();
        assert_eq!(response.status(), status);
        assert_eq!(response.json_value().await["message"], message);
    }
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn names_oids_and_prefixes_are_checked() {
    let service = nas_service().await;
    let (_, oid) = object_of(5, 9);
    let key = |request: RequestBuilder| service.with_key(request);
    let base = service.url("/s");
    let body = json!({ "operation": "upload", "objects": [] }).to_string();
    for (url, status, message) in [
        (
            format!("{base}/nope/sample-account/atlas-assets/objects/batch"),
            StatusCode::NOT_FOUND,
            "This machine has no storage named nope. gluono storage list shows the storages."
                .to_owned(),
        ),
        (
            format!("{base}/Lab_Nas/sample-account/atlas-assets/objects/batch"),
            StatusCode::UNPROCESSABLE_ENTITY,
            "Lab_Nas is no storage name. Use lowercase letters, digits and hyphens, at most 63."
                .to_owned(),
        ),
        (
            format!("{base}/lab-nas/_gluono/atlas-assets/objects/batch"),
            StatusCode::UNPROCESSABLE_ENTITY,
            "_gluono/atlas-assets is no prefix. An account and a repository use ASCII letters, \
             digits, -, _ and . alone."
                .to_owned(),
        ),
        (
            format!("{base}/lab-nas/sample%20account/atlas-assets/objects/batch"),
            StatusCode::UNPROCESSABLE_ENTITY,
            "sample account/atlas-assets is no prefix. An account and a repository use ASCII \
             letters, digits, -, _ and . alone."
                .to_owned(),
        ),
    ] {
        let response = key(service.client.post(&url))
            .body(body.clone())
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), status, "{url}");
        assert_eq!(response.json_value().await["message"], message.as_str());
    }
    let upper = oid.to_uppercase();
    let response = key(service.client.put(format!(
        "{}/objects/{upper}?size=5",
        service.prefix_url("lab-nas")
    )))
    .body("abcde")
    .send()
    .await
    .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        response.json_value().await["message"],
        format!("{upper} is no LFS object id. An id is 64 lowercase hex digits.")
    );
    let response = key(service
        .client
        .post(format!("{}/objects/batch", service.prefix_url("lab-nas"))))
    .body("{\"objects\": 1}")
    .send()
    .await
    .unwrap();
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let response = key(service
        .client
        .post(format!("{}/locks/verify", service.prefix_url("lab-nas"))))
    .send()
    .await
    .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(files_under(&service.nas()).is_empty());
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn eight_transfers_run_at_once() {
    let service = nas_service().await;
    let objects: Vec<(Vec<u8>, String)> = (0..8).map(|n| object_of(400_000, n)).collect();
    let pairs: Vec<(&str, u64)> = objects
        .iter()
        .map(|(data, oid)| (oid.as_str(), data.len() as u64))
        .collect();
    let (_, answer) = service.batch("lab-nas", "upload", &pairs).await;
    let mut uploads = tokio::task::JoinSet::new();
    for (index, (data, _)) in objects.iter().enumerate() {
        let request = service
            .action(
                reqwest::Method::PUT,
                &answer["objects"][index]["actions"]["upload"],
            )
            .body(data.clone());
        uploads.spawn(async move { request.send().await.unwrap().status() });
    }
    while let Some(status) = uploads.join_next().await {
        assert_eq!(status.unwrap(), StatusCode::OK);
    }
    let (_, down) = service.batch("lab-nas", "download", &pairs).await;
    let mut downloads = tokio::task::JoinSet::new();
    for (index, (data, _)) in objects.iter().enumerate() {
        let request = service.action(
            reqwest::Method::GET,
            &down["objects"][index]["actions"]["download"],
        );
        let expected = data.clone();
        downloads.spawn(async move {
            let bytes = request.send().await.unwrap().bytes().await.unwrap();
            bytes == expected
        });
    }
    while let Some(is_equal) = downloads.join_next().await {
        assert!(is_equal.unwrap());
    }
    assert_eq!(files_under(&service.nas()).len(), 8);
    service.stop().await;
}

/// Starts an upload whose body the test sends in two halves, and returns
/// the sender of the second half and the upload's task.
fn half_sent_upload(
    service: &Service,
    data: &[u8],
    oid: &str,
) -> (
    mpsc::UnboundedSender<io::Result<Bytes>>,
    JoinHandle<reqwest::Result<reqwest::Response>>,
) {
    let (sender, receiver) = mpsc::unbounded_channel::<io::Result<Bytes>>();
    let (first, _) = data.split_at(data.len() / 2);
    sender.send(Ok(Bytes::copy_from_slice(first))).unwrap();
    let body = reqwest::Body::wrap_stream(ReceiverStream(receiver));
    let request = service
        .with_key(service.client.put(format!(
            "{}/objects/{oid}?size={}",
            service.prefix_url("lab-nas"),
            data.len()
        )))
        .body(body);
    (sender, tokio::spawn(request.send()))
}

/// The chunks a channel receives, as a stream.
struct ReceiverStream(mpsc::UnboundedReceiver<io::Result<Bytes>>);

impl futures_core::Stream for ReceiverStream {
    type Item = io::Result<Bytes>;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.0.poll_recv(context)
    }
}

/// Waits until the service's directory has the upload's temporary file.
async fn wait_for_partial_file(nas: &Path) {
    let mut ticks = tokio::time::interval(Duration::from_millis(5));
    for _ in 0..2000 {
        ticks.tick().await;
        if nas.exists() && !files_under(nas).is_empty() {
            return;
        }
    }
    panic!("the upload did not start");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_service_purges_an_object_trashed_31_days_ago_at_its_start() {
    let old_oid = "0".repeat(63) + "1";
    let young_oid = "0".repeat(63) + "2";
    let service = Service::start(|nas| {
        let trash = nas
            .join("_gluono")
            .join("trash")
            .join("sample-account")
            .join("atlas-assets");
        fs::create_dir_all(&trash).unwrap();
        fs::write(trash.join(&old_oid), b"old").unwrap();
        fs::write(trash.join(&young_oid), b"young").unwrap();
        let entered = std::time::SystemTime::now() - Duration::from_secs(31 * 86_400);
        fs::File::options()
            .write(true)
            .open(trash.join(&old_oid))
            .unwrap()
            .set_modified(entered)
            .unwrap();
        vec![directory_storage("lab-nas", nas)]
    })
    .await;
    let trash = service
        .nas()
        .join("_gluono")
        .join("trash")
        .join("sample-account")
        .join("atlas-assets");
    let log_file = service.scratch.path().join("state").join("service.log");
    let mut ticks = tokio::time::interval(Duration::from_millis(5));
    for _ in 0..2000 {
        if fs::read_to_string(&log_file).is_ok_and(|log| log.contains(" purge lab-nas ")) {
            break;
        }
        ticks.tick().await;
    }
    assert!(!trash.join(&old_oid).exists());
    assert!(trash.join(&young_oid).exists());
    let log = service.stop().await;
    assert!(log.contains(" purge lab-nas deleted 1 kept 1\n"), "{log}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_lets_a_running_upload_end() {
    let mut service = nas_service().await;
    let (data, oid) = object_of(200_000, 5);
    let (sender, upload) = half_sent_upload(&service, &data, &oid);
    wait_for_partial_file(&service.nas()).await;
    let _ = service.stop.take().unwrap().send(());
    service.stopped.recv().await.unwrap();
    let (_, second) = data.split_at(data.len() / 2);
    sender.send(Ok(Bytes::copy_from_slice(second))).unwrap();
    drop(sender);
    let response = upload.await.unwrap().unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    service.task.take().unwrap().await.unwrap().unwrap();
    let stored = files_under(&service.nas());
    assert_eq!(stored.len(), 1, "{stored:?}");
    assert_eq!(fs::read(&stored[0]).unwrap(), data);
    let log = fs::read_to_string(service.scratch.path().join("state").join("service.log")).unwrap();
    let stopping = log.find(" stopping").unwrap();
    let put = log.find(" PUT ").unwrap();
    assert!(stopping < put, "{log}");
    assert!(log.trim_end().ends_with(" stop"), "{log}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_cuts_an_upload_still_running_after_the_grace() {
    let mut service = Service::start_with(
        |nas| vec![directory_storage("lab-nas", nas)],
        LanguageSetting::English,
        Duration::from_millis(200),
    )
    .await;
    let nas = service.nas();
    let (data, oid) = object_of(200_000, 6);
    let (sender, upload) = half_sent_upload(&service, &data, &oid);
    wait_for_partial_file(&nas).await;
    let _ = service.stop.take().unwrap().send(());
    service.stopped.recv().await.unwrap();
    service.task.take().unwrap().await.unwrap().unwrap();
    drop(sender);
    assert!(upload.await.unwrap().is_err() || files_under(&nas).is_empty());
    let mut ticks = tokio::time::interval(Duration::from_millis(5));
    for _ in 0..2000 {
        if files_under(&nas).is_empty() {
            break;
        }
        ticks.tick().await;
    }
    assert_eq!(files_under(&nas), Vec::<PathBuf>::new());
    let log = fs::read_to_string(service.scratch.path().join("state").join("service.log")).unwrap();
    assert!(
        log.contains("requests still running after 0 s are cut"),
        "{log}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_storage_added_while_running_is_served() {
    let service = Service::start(|_| Vec::new()).await;
    let (status, _) = service.batch("later", "download", &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let nas = service.nas();
    write_config(
        &config_root(service.scratch.path()),
        vec![directory_storage("later", &nas)],
        LanguageSetting::English,
    );
    let (status, answer) = service.batch("later", "download", &[]).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_is_english_whatever_the_window_s_language() {
    let service = Service::start_with(
        |_| Vec::new(),
        LanguageSetting::Chinese,
        Duration::from_secs(10),
    )
    .await;
    let (status, answer) = service.batch("nope", "download", &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        answer["message"],
        "This machine has no storage named nope. gluono storage list shows the storages."
    );
    service.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signing_storage_gets_signed_addresses_and_the_log_keeps_no_credential() {
    let stored_oid = object_of(10, 2).1;
    let key = format!(
        "sample-account/atlas-assets/{}/{}/{stored_oid}",
        &stored_oid[..2],
        &stored_oid[2..4]
    );
    let fake = FakeS3::start(&[(&key, 10)], false);
    let service = Service::start(|_| vec![s3_storage("lab-s3", fake.address())]).await;
    let new_oid = object_of(20, 3).1;
    let missing_oid = object_of(30, 4).1;
    let (status, down) = service
        .batch(
            "lab-s3",
            "download",
            &[(&stored_oid, 10), (&missing_oid, 30)],
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{down}");
    let download = down["objects"][0]["actions"]["download"]["href"]
        .as_str()
        .unwrap();
    assert!(
        download.starts_with(&format!("{}/gluono/{key}?", fake.address())),
        "{download}"
    );
    assert!(download.contains("X-Amz-Expires=3600"), "{download}");
    assert!(
        down["objects"][0]["actions"]["download"]
            .get("header")
            .is_none()
    );
    assert_eq!(down["objects"][1]["error"]["code"], 404);
    let (_, up) = service.batch("lab-s3", "upload", &[(&new_oid, 20)]).await;
    let upload = up["objects"][0]["actions"]["upload"]["href"]
        .as_str()
        .unwrap();
    assert!(upload.contains("X-Amz-Signature="), "{upload}");
    let verify = &up["objects"][0]["actions"]["verify"];
    assert_eq!(verify["header"]["Authorization"], service.authorization());
    let signatures: Vec<String> = [download, upload]
        .iter()
        .map(|href| href.split("X-Amz-Signature=").nth(1).unwrap().to_owned())
        .collect();
    let authorization = service.authorization();
    let log = service.stop().await;
    assert!(
        log.contains("POST /s/lab-s3/sample-account/atlas-assets/objects/batch 200"),
        "{log}"
    );
    for secret in [
        MACHINE_KEY,
        S3_SECRET,
        authorization.as_str(),
        authorization.trim_start_matches("Basic "),
        signatures[0].as_str(),
        signatures[1].as_str(),
        "X-Amz",
    ] {
        assert!(!log.contains(secret), "{secret} in {log}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_storage_that_fails_fails_the_batch_with_its_words() {
    let closed = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let port = client.local_addr().unwrap().port();
        (format!("http://127.0.0.1:{port}"), client, listener)
    };
    let refusing = FakeS3::start(&[], true);
    let service = Service::start(|_| {
        vec![
            s3_storage("lab-closed", &closed.0),
            s3_storage("lab-refusing", refusing.address()),
        ]
    })
    .await;
    let oid = object_of(10, 8).1;
    for (storage, message) in [
        (
            "lab-closed",
            "Storage lab-closed cannot be reached. gluono storage list shows why.",
        ),
        (
            "lab-refusing",
            "Storage lab-refusing refused the request: 403 Forbidden.",
        ),
    ] {
        let (status, answer) = service.batch(storage, "download", &[(&oid, 10)]).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY, "{answer}");
        assert_eq!(answer["message"], message);
    }
    let log = service.stop().await;
    assert!(log.contains("failure storage_unreachable: "), "{log}");
    assert!(!log.contains(S3_SECRET));
    drop(closed);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_storage_of_an_unknown_kind_is_refused_and_the_others_are_served() {
    let service = Service::start(|nas| {
        let mut nas_storage = directory_storage("lab-nas", nas);
        nas_storage.unknown_fields =
            serde_json::from_value(json!({ "mount": "planted-mount-value" })).unwrap();
        let drive: Storage = serde_json::from_value(json!({
            "name": "drive",
            "address": { "kind": "google_drive", "folder": "planted-folder-value" },
        }))
        .unwrap();
        vec![nas_storage, drive]
    })
    .await;
    let (data, oid) = object_of(1000, 3);
    let (status, answer) = service
        .batch("drive", "upload", &[(&oid, data.len() as u64)])
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{answer}");
    assert_eq!(
        answer["message"],
        "Storage drive is of kind google_drive, which needs a newer Gluono."
    );
    let (status, answer) = service
        .batch("lab-nas", "upload", &[(&oid, data.len() as u64)])
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let log = service.stop().await;
    let unknown: Vec<&str> = log
        .lines()
        .filter_map(|line| line.split_once(" unknown ").map(|(_, path)| path))
        .collect();
    assert_eq!(
        unknown,
        [
            "config.json storages[0].mount",
            "config.json storages[1].address"
        ],
        "{log}"
    );
    assert!(!log.contains("planted"), "{log}");
}
