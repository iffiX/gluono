//! Drives the SFTP kind through the public API against a real server,
//! through the system's `ssh`. Every test is ignored in a plain run:
//! `packaging/lab/storage_check.sh` runs them against the lab's OpenSSH
//! server, and `packaging/ci/sftp_check.sh` against a server of the runner.
//!
//! The storage is read from `GLUONO_TEST_SFTP_HOST`, `_USER`, `_PORT` and
//! `_PATH`; `_USER` and `_PORT` may be empty. `_BIG_BYTES` is the size of
//! the one large object, and `_AT_ONCE_BYTES` the size of each of 16
//! objects sent at once.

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
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures_core::Stream;
use gluono::backends::{
    Backend, ObjectBody, ObjectKey, ObjectRange, check_backend, list_every_object, open_backend,
};
use gluono::config::{SftpAddress, Storage, StorageAddress};
use gluono::errors::{SshFailure, StorageRequestError};
use sha2::{Digest, Sha256};
use tokio::task::JoinSet;

const MIB: u64 = 1024 * 1024;

/// Returns an environment variable the suite needs, or `None` when it is
/// empty.
fn variable(name: &str) -> Option<String> {
    let value = std::env::var(format!("GLUONO_TEST_SFTP_{name}"))
        .unwrap_or_else(|_| panic!("GLUONO_TEST_SFTP_{name} is not set"));
    (!value.is_empty()).then_some(value)
}

fn address() -> SftpAddress {
    SftpAddress {
        host: variable("HOST").unwrap(),
        user: variable("USER"),
        port: variable("PORT").map(|port| port.parse().unwrap()),
        path: variable("PATH").unwrap(),
    }
}

fn storage_of(address: SftpAddress) -> Box<dyn Backend> {
    let storage = Storage {
        name: "glu032-test".to_owned(),
        address: StorageAddress::Sftp(address),
    };
    open_backend(&storage, None).unwrap()
}

fn storage() -> Box<dyn Backend> {
    storage_of(address())
}

/// Returns a new key prefix of the suite, `glu032-<test>-<random>/`.
fn new_prefix(test: &str) -> String {
    format!("glu032-{test}-{:08x}/", getrandom::u32().unwrap())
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

fn rate(length: u64, time: Duration) -> String {
    format!(
        "{:.1} MiB/s",
        length as f64 / MIB as f64 / time.as_secs_f64()
    )
}

#[tokio::test]
#[ignore = "needs a real SFTP server; run by packaging/lab/storage_check.sh"]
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

    storage
        .put(
            &key(&a),
            ObjectBody::from_bytes(Bytes::from_static(b"replaced")),
        )
        .await
        .unwrap();
    assert_eq!(read_all(storage.as_ref(), &a, None).await, b"replaced");

    let b = format!("{prefix}trash/b");
    storage.copy(&key(&a), &key(&b)).await.unwrap();
    storage.copy(&key(&a), &key(&b)).await.unwrap();
    assert_eq!(read_all(storage.as_ref(), &b, None).await, b"replaced");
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
        list_every_object(storage.as_ref(), &prefix)
            .await
            .unwrap()
            .is_empty()
    );
    println!("ops: put, stat, get, range, replace, copy, list, delete all passed");
}

#[tokio::test]
#[ignore = "needs a real SFTP server; run by packaging/lab/storage_check.sh"]
async fn the_check_leaves_nothing_in_gluono_s_check_folder() {
    let storage = storage();
    check_backend(storage.as_ref()).await.unwrap();
    let left = list_every_object(storage.as_ref(), "_gluono/")
        .await
        .unwrap();
    assert!(left.is_empty(), "{left:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a real SFTP server; run by packaging/lab/storage_check.sh"]
async fn a_put_creates_its_folder_again_when_a_delete_on_another_connection_removed_it() {
    // Two storages, so the put and the delete reach the server through two
    // connections and two server processes.
    let (writer, deleter) = (storage(), storage());
    let prefix = new_prefix("race");
    let mut failed = Vec::new();
    for n in 0..200 {
        let other = key(&format!("{prefix}a/b/other-{n}"));
        let new = key(&format!("{prefix}a/b/x-{n}"));
        writer
            .put(&other, ObjectBody::from_bytes(Bytes::from_static(b"o")))
            .await
            .unwrap();
        let (put, deleted) = tokio::join!(
            writer.put(&new, ObjectBody::from_bytes(Bytes::from_static(b"x"))),
            deleter.delete(&other)
        );
        deleted.unwrap();
        match put {
            Ok(()) => {
                assert_eq!(read_all(&*writer, new.as_str(), None).await, b"x");
                writer.delete(&new).await.unwrap();
            }
            Err(error) => failed.push(format!("{n}: {error:?}")),
        }
    }
    assert!(
        failed.is_empty(),
        "{} of 200 puts failed: {failed:#?}",
        failed.len()
    );
}

#[tokio::test]
#[ignore = "needs a real SFTP server; run by packaging/lab/storage_check.sh"]
async fn a_refused_account_and_an_unknown_host_are_named() {
    let mut refused = address();
    refused.user = Some("glu032-nobody".to_owned());
    let error = storage_of(refused).probe().await.unwrap_err();
    assert!(
        matches!(
            error,
            StorageRequestError::SshFailed {
                failure: SshFailure::KeyRefused,
                ..
            }
        ),
        "{error:?}"
    );
    let mut unknown = address();
    unknown.host = "glu032-no-such-host.invalid".to_owned();
    let error = storage_of(unknown).probe().await.unwrap_err();
    assert!(
        matches!(
            error,
            StorageRequestError::SshFailed {
                failure: SshFailure::HostUnknown,
                ..
            }
        ),
        "{error:?}"
    );
    let mut missing = address();
    missing.path = format!("{}/glu032-not-there", missing.path.trim_end_matches('/'));
    let error = storage_of(missing).probe().await.unwrap_err();
    assert!(
        matches!(error, StorageRequestError::RootMissing { .. }),
        "{error:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a real SFTP server; run by packaging/lab/storage_check.sh"]
async fn a_list_of_2500_objects_pages_through_them_all() {
    let storage: Arc<dyn Backend> = Arc::from(storage());
    let prefix = new_prefix("list");
    let started = Instant::now();
    let mut expected: Vec<String> = (0..2_500_u32)
        .map(|n| format!("{prefix}{:02x}/{:02x}/{n:05}", n % 251, n % 241))
        .collect();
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
    let listed_at = Instant::now();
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
    let list_time = listed_at.elapsed();
    expected.sort();
    listed.sort();
    assert_eq!(listed, expected);
    assert_eq!(pages, 3);
    let deleted_at = Instant::now();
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
    assert!(
        list_every_object(storage.as_ref(), &prefix)
            .await
            .unwrap()
            .is_empty()
    );
    println!(
        "list: 2500 puts in {put_time:?}, 3 pages in {list_time:?}, 2500 deletes in {:?}",
        deleted_at.elapsed()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a real SFTP server; run by packaging/lab/storage_check.sh"]
async fn sixteen_transfers_at_once() {
    let length: u64 = variable("AT_ONCE_BYTES").unwrap().parse().unwrap();
    let storage: Arc<dyn Backend> = Arc::from(storage());
    let prefix = new_prefix("at-once");
    storage.probe().await.unwrap();
    let started = Instant::now();
    let mut tasks = JoinSet::new();
    for n in 0..16_u64 {
        let storage = Arc::clone(&storage);
        let text = format!("{prefix}{n:02}");
        tasks.spawn(async move {
            let (body, hasher) = GeneratedBytes::body(n + 1, length);
            storage.put(&key(&text), body).await.unwrap();
            (text, hex_of(&hasher))
        });
    }
    let mut written = Vec::new();
    while let Some(joined) = tasks.join_next().await {
        written.push(joined.unwrap());
    }
    let put_time = started.elapsed();
    let started = Instant::now();
    let mut tasks = JoinSet::new();
    for (text, sha) in written.clone() {
        let storage = Arc::clone(&storage);
        tasks.spawn(async move {
            let (received, received_length) =
                digest(storage.get(&key(&text), None).await.unwrap()).await;
            assert_eq!((received, received_length), (sha, length));
        });
    }
    while let Some(joined) = tasks.join_next().await {
        joined.unwrap();
    }
    let get_time = started.elapsed();
    let started = Instant::now();
    let mut tasks = JoinSet::new();
    for (text, _) in written.clone() {
        let storage = Arc::clone(&storage);
        tasks.spawn(async move { storage.stat(&key(&text)).await.unwrap().size });
    }
    while let Some(joined) = tasks.join_next().await {
        assert_eq!(joined.unwrap(), length);
    }
    let stat_time = started.elapsed();
    for (text, _) in written {
        storage.delete(&key(&text)).await.unwrap();
    }
    println!(
        "at once: 16 x {length} bytes, puts {put_time:?} ({}), gets {get_time:?} ({}), 16 stats {stat_time:?}, peak memory {:?} MiB",
        rate(16 * length, put_time),
        rate(16 * length, get_time),
        peak_memory_mib()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a real SFTP server and room for the object; run by packaging/lab/storage_check.sh"]
async fn one_large_object() {
    let length: u64 = variable("BIG_BYTES").unwrap().parse().unwrap();
    let storage = storage();
    storage.probe().await.unwrap();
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
    let copy = format!("{text}-copy");
    let started = Instant::now();
    storage.copy(&key(&text), &key(&copy)).await.unwrap();
    let copy_time = started.elapsed();
    assert_eq!(storage.stat(&key(&copy)).await.unwrap().size, length);
    storage.delete(&key(&text)).await.unwrap();
    storage.delete(&key(&copy)).await.unwrap();
    println!(
        "big: {length} bytes, put {put_time:?} ({}), get {get_time:?} ({}), copy {copy_time:?}, peak memory {:?} MiB",
        rate(length, put_time),
        rate(length, get_time),
        peak_memory_mib()
    );
}
