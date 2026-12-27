//! Drives the S3 kind through the public API against a real storage. Every
//! test is ignored in a plain run: `packaging/lab/storage_check.sh` runs
//! them against the lab's MinIO or a storage the environment describes.
//!
//! The storage is read from `GLUONO_TEST_S3_ENDPOINT`, `_BUCKET`, `_REGION`,
//! `_PATH_STYLE` (`true` or `false`), `_ACCESS_KEY_ID` and
//! `_SECRET_ACCESS_KEY`. `_SIGNED_DIR` is a directory a second machine
//! reads and writes, and `_BIG_BYTES` the size of the one large upload.

// A test fails by panicking.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]

use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures_core::Stream;
use gluono::backends::{
    Backend, BackendFuture, ListPosition, ObjectBody, ObjectInfo, ObjectKey, ObjectListPage,
    ObjectRange, S3Backend, S3Provider, SignedMethod, check_backend, list_every_object,
    open_backend,
};
use gluono::config::{
    S3Address, S3Key, Secret, Storage, StorageAddress, StorageKey, UnknownFields,
};
use gluono::errors::StorageRequestError;
use sha2::{Digest, Sha256};
use tokio::task::JoinSet;

const MIB: u64 = 1024 * 1024;

/// Returns an environment variable the suite needs.
fn variable(name: &str) -> String {
    std::env::var(format!("GLUONO_TEST_S3_{name}"))
        .unwrap_or_else(|_| panic!("GLUONO_TEST_S3_{name} is not set"))
}

fn address() -> S3Address {
    S3Address {
        provider: S3Provider::Generic,
        endpoint: variable("ENDPOINT"),
        bucket: variable("BUCKET"),
        region: variable("REGION"),
        is_path_style: variable("PATH_STYLE") == "true",
        unknown_fields: UnknownFields::default(),
    }
}

fn key_with(secret: &str) -> S3Key {
    S3Key {
        name: "gluono-lab-test".to_owned(),
        access_key_id: variable("ACCESS_KEY_ID"),
        secret_access_key: Secret::new(secret.to_owned()),
        unknown_fields: UnknownFields::default(),
    }
}

fn storage() -> Box<dyn Backend> {
    let storage = Storage {
        name: "gluono-lab-test".to_owned(),
        address: StorageAddress::S3(address()),
        unknown_fields: UnknownFields::default(),
    };
    open_backend(
        &storage,
        Some(&StorageKey::S3(key_with(&variable("SECRET_ACCESS_KEY")))),
    )
    .unwrap()
}

/// Returns a new key prefix of the suite, `gluono-lab-<test>-<random>/`.
fn new_prefix(test: &str) -> String {
    format!("gluono-lab-{test}-{:08x}/", getrandom::u32().unwrap())
}

fn key(text: &str) -> ObjectKey {
    ObjectKey::parse(text).unwrap()
}

/// A body of pseudo-random bytes generated as it is read, its SHA-256
/// computed on the way.
struct GeneratedBytes {
    state: u64,
    remaining: u64,
    hasher: Arc<Mutex<Sha256>>,
}

impl GeneratedBytes {
    fn body(seed: u64, length: u64) -> (ObjectBody, Arc<Mutex<Sha256>>) {
        let hasher = Arc::new(Mutex::new(Sha256::new()));
        let stream = Self {
            state: seed | 1,
            remaining: length,
            hasher: Arc::clone(&hasher),
        };
        (ObjectBody::new(stream, length), hasher)
    }
}

impl Stream for GeneratedBytes {
    type Item = io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.remaining == 0 {
            return Poll::Ready(None);
        }
        let size = self.remaining.min(MIB) as usize;
        let mut chunk = Vec::with_capacity(size + 8);
        while chunk.len() < size {
            self.state ^= self.state << 13;
            self.state ^= self.state >> 7;
            self.state ^= self.state << 17;
            chunk.extend_from_slice(&self.state.to_le_bytes());
        }
        chunk.truncate(size);
        self.remaining -= size as u64;
        self.hasher.lock().unwrap().update(&chunk);
        Poll::Ready(Some(Ok(Bytes::from(chunk))))
    }
}

fn hex_of(hasher: &Arc<Mutex<Sha256>>) -> String {
    hex(&hasher.lock().unwrap().clone().finalize())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Returns the SHA-256 and the length of a body, read chunk by chunk.
async fn digest(mut body: ObjectBody) -> (String, u64) {
    let mut hasher = Sha256::new();
    let mut length = 0;
    while let Some(chunk) = body.next_chunk().await {
        let chunk = chunk.unwrap();
        length += chunk.len() as u64;
        hasher.update(&chunk);
    }
    (hex(&hasher.finalize()), length)
}

async fn read_all(storage: &dyn Backend, text: &str, range: Option<ObjectRange>) -> Vec<u8> {
    let mut body = storage.get(&key(text), range).await.unwrap();
    let mut bytes = Vec::new();
    while let Some(chunk) = body.next_chunk().await {
        bytes.extend_from_slice(&chunk.unwrap());
    }
    bytes
}

/// Returns the peak resident memory of this process, from
/// `/proc/self/status`, in MiB.
fn peak_memory_mib() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib / 1024)
}

#[tokio::test]
#[ignore = "needs a real S3 storage; run by packaging/lab/storage_check.sh"]
async fn every_operation_of_an_object() {
    let storage = storage();
    storage.probe().await.unwrap();
    let prefix = new_prefix("ops");
    let a = format!("{prefix}a b/c+d&é");
    storage
        .put(
            &key(&a),
            ObjectBody::from_bytes(Bytes::from_static(b"0123456789")),
        )
        .await
        .unwrap();
    let info = storage.stat(&key(&a)).await.unwrap();
    assert_eq!(info.size, 10);
    let age = info.stored_at.elapsed().unwrap_or_default();
    assert!(age < Duration::from_secs(300), "{age:?}");
    assert_eq!(read_all(storage.as_ref(), &a, None).await, b"0123456789");
    let range = ObjectRange {
        start: 2,
        end: Some(5),
    };
    assert_eq!(read_all(storage.as_ref(), &a, Some(range)).await, b"234");
    let tail = ObjectRange {
        start: 7,
        end: None,
    };
    assert_eq!(read_all(storage.as_ref(), &a, Some(tail)).await, b"789");
    let past = ObjectRange {
        start: 10,
        end: None,
    };
    let error = storage.get(&key(&a), Some(past)).await.err().unwrap();
    assert!(
        matches!(error, StorageRequestError::RangeInvalid { .. }),
        "{error:?}"
    );

    let b = format!("{prefix}trash/b");
    storage.copy(&key(&a), &key(&b)).await.unwrap();
    assert_eq!(read_all(storage.as_ref(), &b, None).await, b"0123456789");
    let copied = storage.stat(&key(&b)).await.unwrap();
    assert!(copied.stored_at >= info.stored_at);

    let page = storage.list(&prefix, None).await.unwrap();
    let mut keys: Vec<&str> = page.objects.iter().map(|o| o.key.as_str()).collect();
    keys.sort_unstable();
    let mut expected = [a.as_str(), b.as_str()];
    expected.sort_unstable();
    assert_eq!(keys, expected);
    assert_eq!(page.next, None);

    storage.delete(&key(&a)).await.unwrap();
    storage.delete(&key(&a)).await.unwrap();
    let missing = format!("{prefix}missing");
    for error in [
        storage.stat(&key(&a)).await.err().unwrap(),
        storage.get(&key(&missing), None).await.err().unwrap(),
        storage.copy(&key(&missing), &key(&b)).await.err().unwrap(),
    ] {
        assert!(
            matches!(error, StorageRequestError::ObjectMissing { .. }),
            "{error:?}"
        );
    }
    storage.delete(&key(&b)).await.unwrap();
    assert!(
        storage
            .list(&prefix, None)
            .await
            .unwrap()
            .objects
            .is_empty()
    );
}

/// Checks that a refused key is a provider's 4xx answer with its code, and
/// that no secret is in its text. MinIO answers an unknown key id with 403,
/// and R2 with 400 or 401.
#[tokio::test]
#[ignore = "needs a real S3 storage; run by packaging/lab/storage_check.sh"]
async fn the_check_leaves_nothing_in_gluono_s_check_folder() {
    let storage = storage();
    check_backend(storage.as_ref()).await.unwrap();
    let left = list_every_object(storage.as_ref(), "_gluono/check/")
        .await
        .unwrap();
    assert!(left.is_empty(), "{left:?}");
}

/// A storage that lists the objects of some keys as stored 25 hours before
/// the storage says.
struct Aged {
    inner: Box<dyn Backend>,
    aged: Vec<String>,
}

impl Backend for Aged {
    fn put<'a>(&'a self, key: &'a ObjectKey, body: ObjectBody) -> BackendFuture<'a, ()> {
        self.inner.put(key, body)
    }

    fn get<'a>(
        &'a self,
        key: &'a ObjectKey,
        range: Option<ObjectRange>,
    ) -> BackendFuture<'a, ObjectBody> {
        self.inner.get(key, range)
    }

    fn stat<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ObjectInfo> {
        self.inner.stat(key)
    }

    fn list<'a>(
        &'a self,
        prefix: &'a str,
        position: Option<&'a ListPosition>,
    ) -> BackendFuture<'a, ObjectListPage> {
        Box::pin(async move {
            let mut page = self.inner.list(prefix, position).await?;
            for object in &mut page.objects {
                if self.aged.iter().any(|key| key == object.key.as_str()) {
                    object.stored_at -= Duration::from_secs(25 * 3600);
                }
            }
            Ok(page)
        })
    }

    fn delete<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ()> {
        self.inner.delete(key)
    }

    fn copy<'a>(&'a self, source: &'a ObjectKey, target: &'a ObjectKey) -> BackendFuture<'a, ()> {
        self.inner.copy(source, target)
    }

    fn probe(&self) -> BackendFuture<'_, ()> {
        self.inner.probe()
    }

    fn signed_address(
        &self,
        method: SignedMethod,
        key: &ObjectKey,
        lifetime: Duration,
    ) -> Result<String, StorageRequestError> {
        self.inner.signed_address(method, key, lifetime)
    }
}

#[tokio::test]
#[ignore = "needs a real S3 storage; run by packaging/lab/storage_check.sh"]
async fn the_check_deletes_a_check_object_a_day_older_than_its_own() {
    let number = getrandom::u32().unwrap();
    let old = format!("_gluono/check/0000000{number:08x}a");
    let young = format!("_gluono/check/0000000{number:08x}b");
    let stray = format!("_gluono/check/gluono-lab-{number:08x}");
    let storage = Aged {
        inner: storage(),
        aged: vec![old.clone(), stray.clone()],
    };
    for text in [&old, &young, &stray] {
        let body = ObjectBody::from_bytes(Bytes::from_static(b"gluono-lab\n"));
        storage.put(&key(text), body).await.unwrap();
    }
    check_backend(&storage).await.unwrap();
    let mut left: Vec<String> = list_every_object(&storage, "_gluono/check/")
        .await
        .unwrap()
        .into_iter()
        .map(|object| object.key.as_str().to_owned())
        .collect();
    left.sort();
    let mut expected = vec![young.clone(), stray.clone()];
    expected.sort();
    assert_eq!(left, expected);
    for text in [&young, &stray] {
        storage.delete(&key(text)).await.unwrap();
    }
    println!("check: deleted {old}, kept {young} and {stray}");
}

fn assert_provider_refusal(error: &StorageRequestError, secret: &str) {
    match error {
        StorageRequestError::Provider { status, code, .. } => {
            assert!((400..500).contains(status), "{error:?}");
            assert!(!code.is_empty(), "{error:?}");
        }
        other => panic!("not a provider error: {other:?}"),
    }
    assert!(!format!("{error:?} {error}").contains(secret));
}

#[tokio::test]
#[ignore = "needs a real S3 storage; run by packaging/lab/storage_check.sh"]
async fn a_wrong_key_keeps_the_provider_code_and_no_secret() {
    let storage = Storage {
        name: "gluono-lab-test".to_owned(),
        address: StorageAddress::S3(address()),
        unknown_fields: UnknownFields::default(),
    };
    let wrong_secret = "gluono-lab-wrong-secret-value";
    let wrong = open_backend(&storage, Some(&StorageKey::S3(key_with(wrong_secret)))).unwrap();
    let error = wrong
        .put(
            &key("gluono-lab-wrong/a"),
            ObjectBody::from_bytes(Bytes::from_static(b"x")),
        )
        .await
        .unwrap_err();
    assert_provider_refusal(&error, wrong_secret);
    let real_secret = variable("SECRET_ACCESS_KEY");
    let mut wrong_id = key_with(&real_secret);
    wrong_id.access_key_id = "gluono-lab-no-such-key".to_owned();
    let error = open_backend(&storage, Some(&StorageKey::S3(wrong_id)))
        .unwrap()
        .probe()
        .await
        .unwrap_err();
    assert_provider_refusal(&error, &real_secret);
    println!("wrong key: {error}");
}

#[tokio::test]
#[ignore = "needs a real S3 storage; run by packaging/lab/storage_check.sh"]
async fn small_objects_go_in_parts_below_a_lowered_threshold() {
    let key_material = key_with(&variable("SECRET_ACCESS_KEY"));
    let storage = S3Backend::new(&address(), &key_material)
        .unwrap()
        .with_part_sizes(12 * MIB, 5 * MIB);
    let prefix = new_prefix("parts");
    let source = format!("{prefix}source");
    let length = 23 * MIB + 7;
    let (body, hasher) = GeneratedBytes::body(5, length);
    storage.put(&key(&source), body).await.unwrap();
    let sent = hex_of(&hasher);
    let (received, received_length) = digest(storage.get(&key(&source), None).await.unwrap()).await;
    assert_eq!((received, received_length), (sent.clone(), length));
    let target = format!("{prefix}copy");
    storage.copy(&key(&source), &key(&target)).await.unwrap();
    let (copied, copied_length) = digest(storage.get(&key(&target), None).await.unwrap()).await;
    assert_eq!((copied, copied_length), (sent, length));
    let tail = ObjectRange {
        start: length - 3,
        end: None,
    };
    let (_, tail_length) = digest(storage.get(&key(&target), Some(tail)).await.unwrap()).await;
    assert_eq!(tail_length, 3);

    let (short, _) = GeneratedBytes::body(6, 20 * MIB);
    let failed = format!("{prefix}failed");
    let truncated = ObjectBody::new(TakeFirst(Some(short), 8 * MIB), 20 * MIB);
    assert!(storage.put(&key(&failed), truncated).await.is_err());
    let error = storage.stat(&key(&failed)).await.unwrap_err();
    assert!(
        matches!(error, StorageRequestError::ObjectMissing { .. }),
        "{error:?}"
    );
    for text in [&source, &target] {
        storage.delete(&key(text)).await.unwrap();
    }
}

/// The first bytes of a body, then the end of the stream.
struct TakeFirst(Option<ObjectBody>, u64);

impl Stream for TakeFirst {
    type Item = io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.1 == 0 {
            return Poll::Ready(None);
        }
        let Some(body) = self.0.as_mut() else {
            return Poll::Ready(None);
        };
        match Pin::new(body).poll_next(context) {
            Poll::Ready(Some(Ok(chunk))) => {
                self.1 = self.1.saturating_sub(chunk.len() as u64);
                Poll::Ready(Some(Ok(chunk)))
            }
            other => other,
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a real S3 storage; run by packaging/lab/storage_check.sh"]
async fn a_list_of_2500_objects_pages_through_them_all() {
    let storage: Arc<dyn Backend> = Arc::from(storage());
    let prefix = new_prefix("list");
    let started = Instant::now();
    let mut expected: Vec<String> = (0..2_500).map(|n| format!("{prefix}{n:05}")).collect();
    let mut tasks = JoinSet::new();
    for chunk in expected.chunks(100) {
        let storage = Arc::clone(&storage);
        let chunk = chunk.to_vec();
        tasks.spawn(async move {
            for text in chunk {
                storage
                    .put(
                        &key(&text),
                        ObjectBody::from_bytes(Bytes::from_static(b"o")),
                    )
                    .await
                    .unwrap();
            }
        });
    }
    while let Some(joined) = tasks.join_next().await {
        joined.unwrap();
    }
    let put_time = started.elapsed();
    let mut listed = Vec::new();
    let mut pages = 0;
    let mut position = None;
    loop {
        let page = storage.list(&prefix, position.as_ref()).await.unwrap();
        pages += 1;
        assert!(page.objects.len() <= 1000);
        listed.extend(page.objects.into_iter().map(|o| o.key.as_str().to_owned()));
        match page.next {
            Some(next) => position = Some(next),
            None => break,
        }
    }
    expected.sort();
    listed.sort();
    assert_eq!(listed, expected);
    assert_eq!(pages, 3);
    let mut tasks = JoinSet::new();
    for chunk in expected.chunks(100) {
        let storage = Arc::clone(&storage);
        let chunk = chunk.to_vec();
        tasks.spawn(async move {
            for text in chunk {
                storage.delete(&key(&text)).await.unwrap();
            }
        });
    }
    while let Some(joined) = tasks.join_next().await {
        joined.unwrap();
    }
    println!(
        "list: 2500 puts in {put_time:?}, 3 pages, all in {:?}",
        started.elapsed()
    );
}

#[tokio::test]
#[ignore = "needs a real S3 storage; run by packaging/lab/storage_check.sh"]
async fn an_expired_signed_address_is_refused() {
    let storage = storage();
    let text = format!("{}a", new_prefix("expired"));
    storage
        .put(
            &key(&text),
            ObjectBody::from_bytes(Bytes::from_static(b"x")),
        )
        .await
        .unwrap();
    let address = storage
        .signed_address(SignedMethod::Get, &key(&text), Duration::from_secs(1))
        .unwrap();
    let client = reqwest::Client::new();
    let deadline = Instant::now() + Duration::from_secs(8);
    let status = loop {
        let status = client.get(&address).send().await.unwrap().status();
        if status.as_u16() == 403 || Instant::now() > deadline {
            break status;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    assert_eq!(status.as_u16(), 403);
    storage.delete(&key(&text)).await.unwrap();
}

/// Writes a signed GET of an object of known bytes and a signed PUT into
/// the shared directory, for `curl` on a second machine.
#[tokio::test]
#[ignore = "needs a real S3 storage; run by packaging/lab/storage_check.sh"]
async fn signed_addresses_prepare() {
    let storage = storage();
    let directory = PathBuf::from(variable("SIGNED_DIR"));
    let prefix = new_prefix("signed");
    let get_key = format!("{prefix}get");
    let (body, hasher) = GeneratedBytes::body(11, 3 * MIB + 1);
    storage.put(&key(&get_key), body).await.unwrap();
    let lifetime = Duration::from_secs(3600);
    let get = storage
        .signed_address(SignedMethod::Get, &key(&get_key), lifetime)
        .unwrap();
    let put_key = format!("{prefix}put");
    let put = storage
        .signed_address(SignedMethod::Put, &key(&put_key), lifetime)
        .unwrap();
    std::fs::write(directory.join("get_address"), get).unwrap();
    std::fs::write(directory.join("get_sha256"), hex_of(&hasher)).unwrap();
    std::fs::write(directory.join("get_key"), get_key).unwrap();
    std::fs::write(directory.join("put_address"), put).unwrap();
    std::fs::write(directory.join("put_key"), put_key).unwrap();
}

/// Reads the object a second machine wrote through the signed PUT, and
/// compares its SHA-256 with the one that machine wrote.
#[tokio::test]
#[ignore = "needs a real S3 storage; run by packaging/lab/storage_check.sh"]
async fn signed_addresses_verify() {
    let storage = storage();
    let directory = PathBuf::from(variable("SIGNED_DIR"));
    let read = |name: &str| {
        std::fs::read_to_string(directory.join(name))
            .unwrap()
            .trim()
            .to_owned()
    };
    let put_key = read("put_key");
    let started = Instant::now();
    let (received, length) = digest(storage.get(&key(&put_key), None).await.unwrap()).await;
    println!(
        "signed put: {length} bytes read back in {:?}",
        started.elapsed()
    );
    assert_eq!(received, read("put_sha256"));
    storage.delete(&key(&put_key)).await.unwrap();
    storage.delete(&key(&read("get_key"))).await.unwrap();
}

/// Puts one object over the single PUT limit with the real part sizes,
/// reads it back, and prints the times and the peak memory.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a real S3 storage and room for the object; run by packaging/lab/storage_check.sh"]
async fn one_object_over_the_put_limit() {
    let length: u64 = variable("BIG_BYTES").parse().unwrap();
    let storage = storage();
    let text = format!("{}big", new_prefix("big"));
    let (body, hasher) = GeneratedBytes::body(17, length);
    let started = Instant::now();
    storage.put(&key(&text), body).await.unwrap();
    let put_time = started.elapsed();
    let info = storage.stat(&key(&text)).await.unwrap();
    assert_eq!(info.size, length);
    let started = Instant::now();
    let (received, received_length) = digest(storage.get(&key(&text), None).await.unwrap()).await;
    let get_time = started.elapsed();
    assert_eq!((received, received_length), (hex_of(&hasher), length));
    storage.delete(&key(&text)).await.unwrap();
    println!(
        "big: {length} bytes, put in parts {put_time:?}, get {get_time:?}, peak memory {:?} MiB",
        peak_memory_mib()
    );
}
