//! Drives the Google Drive kind through the public API: Google's device
//! sign-in, the folder of a new storage, and every operation of the kind,
//! against the fake Drive of `fakes/google_drive.rs` on a loopback port.
//!
//! The tests marked ignored run against a real Google account, from
//! `packaging/lab/storage_check.sh drive`. They read the client from
//! `GLUONO_TEST_DRIVE_CLIENT_ID` and `_CLIENT_SECRET`, and the sign-in from
//! `_REFRESH_TOKEN`. Each one works in a folder of its own at the top of My
//! Drive, named `gluono-test-` and a random part, and deletes it at its end.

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

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use bytes::{Bytes, BytesMut};
use fakes::google_drive::{
    FAKE_DRIVE_ROOT, FAKE_GOOGLE_ACCOUNT, FAKE_GOOGLE_CLIENT_ID, FAKE_GOOGLE_CLIENT_SECRET,
    FAKE_GOOGLE_USER_CODE, FakeDrive, GooglePoll,
};
use futures_core::Stream;
use gluono::backends::{
    Backend, GoogleClient, GoogleDriveBackend, GoogleEndpoints, GoogleGrant, GoogleOauth,
    ObjectBody, ObjectKey, ObjectRange, check_backend, google_drive_account, google_drive_address,
    google_drive_key, google_drive_key_again, list_every_object, open_backend,
};
use gluono::config::{
    GoogleDriveAddress, GoogleDriveKey, Secret, Storage, StorageAddress, StorageKey, UnknownFields,
};
use gluono::errors::{RefusalCode, StorageRequestError};
use sha2::{Digest, Sha256};

const MIB: u64 = 1024 * 1024;

fn block_on<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

fn fake_client() -> GoogleClient {
    GoogleClient::new(
        FAKE_GOOGLE_CLIENT_ID.to_owned(),
        Secret::new(FAKE_GOOGLE_CLIENT_SECRET.to_owned()),
    )
}

fn endpoints_of(fake: &FakeDrive) -> GoogleEndpoints {
    GoogleEndpoints {
        oauth: fake.address().to_owned(),
        api: fake.address().to_owned(),
    }
}

/// Signs in to the fake and returns the tokens.
fn signed_in(fake: &FakeDrive) -> GoogleGrant {
    let oauth = GoogleOauth::new(fake_client(), &endpoints_of(fake)).unwrap();
    block_on(async {
        let login = oauth.start_sign_in().await.unwrap();
        oauth.finish_sign_in(&login).await.unwrap()
    })
}

/// A storage of the fake: its folder `Gluono` in My Drive, and its backend
/// with no access token yet.
struct FakeStorage {
    fake: FakeDrive,
    address: GoogleDriveAddress,
    backend: GoogleDriveBackend,
}

impl FakeStorage {
    fn new() -> Self {
        let fake = FakeDrive::start();
        let grant = signed_in(&fake);
        let endpoints = endpoints_of(&fake);
        let address = block_on(google_drive_address(
            "drive-iris",
            FAKE_GOOGLE_ACCOUNT,
            "Gluono",
            &grant,
            fake_client(),
            &endpoints,
        ))
        .unwrap();
        let backend = backend_of(&fake, &address);
        Self {
            fake,
            address,
            backend,
        }
    }

    fn folder(&self) -> String {
        self.address.folder_id.clone()
    }
}

fn backend_of(fake: &FakeDrive, address: &GoogleDriveAddress) -> GoogleDriveBackend {
    let key = GoogleDriveKey {
        name: "drive-iris".to_owned(),
        refresh_token: Secret::new("fake-refresh-token".to_owned()),
        unknown_fields: UnknownFields::default(),
    };
    GoogleDriveBackend::new(
        "drive-iris",
        address,
        &key,
        None,
        fake_client(),
        &endpoints_of(fake),
    )
    .unwrap()
}

fn key(text: &str) -> ObjectKey {
    ObjectKey::parse(text).unwrap()
}

async fn read_all(storage: &dyn Backend, text: &str, range: Option<ObjectRange>) -> Vec<u8> {
    let mut body = storage.get(&key(text), range).await.unwrap();
    let mut bytes = BytesMut::new();
    while let Some(chunk) = body.next_chunk().await {
        bytes.extend_from_slice(&chunk.unwrap());
    }
    bytes.to_vec()
}

fn refusal_code(error: StorageRequestError) -> RefusalCode {
    match error {
        StorageRequestError::Refused(refusal) => refusal.code(),
        other => panic!("not a refusal: {other:?}"),
    }
}

#[test]
fn a_sign_in_polls_through_pending_and_slow_down_to_its_tokens() {
    let fake = FakeDrive::start();
    fake.state().polls.extend([
        GooglePoll::Pending,
        GooglePoll::SlowDown,
        GooglePoll::Pending,
    ]);
    let oauth = GoogleOauth::new(fake_client(), &endpoints_of(&fake)).unwrap();
    let started = Instant::now();
    let (login, grant) = block_on(async {
        let login = oauth.start_sign_in().await.unwrap();
        let grant = oauth.finish_sign_in(&login).await.unwrap();
        (login, grant)
    });
    assert_eq!(login.user_code, FAKE_GOOGLE_USER_CODE);
    assert_eq!(
        login.verification_address,
        format!("{}/device", fake.address())
    );
    assert_eq!(grant.refresh_token.expose(), "fake-refresh-token");
    assert_eq!(grant.expires_in, Duration::from_secs(3599));
    assert!(
        started.elapsed() >= Duration::from_secs(5),
        "slow_down adds 5 s"
    );
    let account = block_on(google_drive_account(
        &grant,
        fake_client(),
        &endpoints_of(&fake),
    ));
    assert_eq!(account.unwrap(), FAKE_GOOGLE_ACCOUNT);
    assert_eq!(fake.state().count_of("POST /token"), 4);
}

#[test]
fn a_refused_or_expired_sign_in_ends_with_its_code() {
    for (poll, code) in [
        (GooglePoll::Denied, RefusalCode::SignInDenied),
        (GooglePoll::Expired, RefusalCode::SignInCodeExpired),
    ] {
        let fake = FakeDrive::start();
        fake.state().polls.push_back(poll);
        let oauth = GoogleOauth::new(fake_client(), &endpoints_of(&fake)).unwrap();
        let error = block_on(async {
            let login = oauth.start_sign_in().await.unwrap();
            oauth.finish_sign_in(&login).await.unwrap_err()
        });
        assert_eq!(refusal_code(error), code);
    }
}

#[test]
fn a_new_storage_finds_the_folder_made_first_or_makes_one() {
    let fake = FakeDrive::start();
    let grant = signed_in(&fake);
    let endpoints = endpoints_of(&fake);
    let address = |folder: &str| {
        block_on(google_drive_address(
            "drive-iris",
            FAKE_GOOGLE_ACCOUNT,
            folder,
            &grant,
            fake_client(),
            &endpoints,
        ))
        .unwrap()
    };
    let first = address("Gluono");
    assert_eq!(first.account, FAKE_GOOGLE_ACCOUNT);
    assert_eq!(first.folder, "Gluono");
    assert_eq!(
        fake.state().named(FAKE_DRIVE_ROOT, "Gluono"),
        std::slice::from_ref(&first.folder_id)
    );
    let later = fake.state().add("Gluono", FAKE_DRIVE_ROOT, true, &[]);
    assert_eq!(address("Gluono").folder_id, first.folder_id);
    assert_ne!(later, first.folder_id);
    let other = address("it's \"LFS\"");
    assert_ne!(other.folder_id, first.folder_id);
    assert_eq!(
        fake.state().named(FAKE_DRIVE_ROOT, "it's \"LFS\""),
        [other.folder_id]
    );
    assert_eq!(
        fake.state().count_of("POST /token"),
        1,
        "the grant's token serves"
    );
}

#[test]
fn a_sign_in_again_takes_the_storage_s_own_account_alone() {
    let fake = FakeDrive::start();
    let grant = signed_in(&fake);
    let endpoints = endpoints_of(&fake);
    let address = GoogleDriveAddress {
        account: "IRIS@example.com".to_owned(),
        folder: "Gluono".to_owned(),
        folder_id: "x".to_owned(),
        unknown_fields: UnknownFields::default(),
    };
    let key = block_on(google_drive_key_again(
        "drive-iris",
        &address,
        &grant,
        fake_client(),
        &endpoints,
    ))
    .unwrap();
    assert_eq!(key.refresh_token.expose(), "fake-refresh-token");
    let other = GoogleDriveAddress {
        account: "other@example.com".to_owned(),
        ..address
    };
    let error = block_on(google_drive_key_again(
        "drive-iris",
        &other,
        &grant,
        fake_client(),
        &endpoints,
    ))
    .unwrap_err();
    assert_eq!(refusal_code(error), RefusalCode::DriveAccountMismatch);
}

#[test]
fn every_operation_of_an_object() {
    let storage = FakeStorage::new();
    let backend = &storage.backend;
    block_on(async {
        check_backend(backend).await.unwrap();
        let text = "atlas/assets/ab/cd/abcd";
        let bytes = Bytes::from_static(b"0123456789 Gluono on Google Drive");
        backend
            .put(&key(text), ObjectBody::from_bytes(bytes.clone()))
            .await
            .unwrap();
        let info = backend.stat(&key(text)).await.unwrap();
        assert_eq!(info.size, bytes.len() as u64);
        assert_eq!(read_all(backend, text, None).await, bytes);
        let range = ObjectRange {
            start: 11,
            end: Some(17),
        };
        assert_eq!(read_all(backend, text, Some(range)).await, b"Gluono");
        let tail = ObjectRange {
            start: 28,
            end: None,
        };
        assert_eq!(read_all(backend, text, Some(tail)).await, b"Drive");
        let past = backend
            .get(
                &key(text),
                Some(ObjectRange {
                    start: 99,
                    end: None,
                }),
            )
            .await;
        assert!(matches!(
            past,
            Err(StorageRequestError::RangeInvalid { .. })
        ));
        backend
            .copy(&key(text), &key("_gluono/trash/atlas/assets/abcd"))
            .await
            .unwrap();
        let copied = backend
            .stat(&key("_gluono/trash/atlas/assets/abcd"))
            .await
            .unwrap();
        assert!(copied.stored_at > info.stored_at, "a copy is stored anew");
        let listed = list_every_object(backend, "").await.unwrap();
        let keys: Vec<&str> = listed.iter().map(|info| info.key.as_str()).collect();
        assert_eq!(keys, ["_gluono/trash/atlas/assets/abcd", text]);
        let listed = list_every_object(backend, "atlas/assets/").await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].size, bytes.len() as u64);
        backend
            .put(
                &key(text),
                ObjectBody::from_bytes(Bytes::from_static(b"new")),
            )
            .await
            .unwrap();
        assert_eq!(read_all(backend, text, None).await, b"new");
        backend
            .put(&key("empty/one"), ObjectBody::from_bytes(Bytes::new()))
            .await
            .unwrap();
        assert_eq!(read_all(backend, "empty/one", None).await, b"");
        backend.delete(&key(text)).await.unwrap();
        backend.delete(&key(text)).await.unwrap();
        backend.delete(&key("no/such/folder/x")).await.unwrap();
        for missing in [text, "no/such/x"] {
            let stat = backend.stat(&key(missing)).await;
            assert!(
                matches!(stat, Err(StorageRequestError::ObjectMissing { .. })),
                "{missing}"
            );
        }
        let copy = backend.copy(&key(text), &key("elsewhere/x")).await;
        assert!(matches!(
            copy,
            Err(StorageRequestError::ObjectMissing { .. })
        ));
        backend.probe().await.unwrap();
    });
    let state = storage.fake.state();
    let folder = storage.folder();
    let check = state.at(&folder, "_gluono/check").unwrap();
    assert_eq!(state.count_under(&check), 0, "the check leaves no object");
    assert_eq!(
        state
            .named(&state.at(&folder, "atlas/assets/ab/cd").unwrap(), "abcd")
            .len(),
        0
    );
}

#[test]
fn two_files_of_one_name_read_as_the_first_and_a_write_keeps_one() {
    let storage = FakeStorage::new();
    let folder = storage.folder();
    let (first, second) = {
        let mut state = storage.fake.state();
        let first = state.plant(&folder, "a/b/x", b"first");
        let second = state.plant(&folder, "a/b/x", b"second, later");
        (first, second)
    };
    let backend = &storage.backend;
    block_on(async {
        assert_eq!(read_all(backend, "a/b/x", None).await, b"first");
        assert_eq!(backend.stat(&key("a/b/x")).await.unwrap().size, 5);
        let listed = list_every_object(backend, "a/").await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].size, 5);
        backend
            .put(
                &key("a/b/x"),
                ObjectBody::from_bytes(Bytes::from_static(b"third")),
            )
            .await
            .unwrap();
    });
    let state = storage.fake.state();
    let parent = state.at(&folder, "a/b").unwrap();
    assert_eq!(
        state.named(&parent, "x"),
        std::slice::from_ref(&first),
        "the first is written in place"
    );
    assert!(!state.files.contains_key(&second));
    assert_eq!(state.files[&first].bytes, b"third");
    drop(state);
    let target = storage.fake.state().plant(&folder, "t/x", b"old");
    let target_late = storage.fake.state().plant(&folder, "t/x", b"old too");
    block_on(storage.backend.copy(&key("a/b/x"), &key("t/x"))).unwrap();
    let state = storage.fake.state();
    let copies = state.named(&state.at(&folder, "t").unwrap(), "x");
    assert_eq!(copies.len(), 1);
    assert!(!copies.contains(&target) && !copies.contains(&target_late));
    assert_eq!(state.files[&copies[0]].bytes, b"third");
}

#[test]
fn two_folders_of_one_name_read_as_the_first_and_a_write_joins_them() {
    let storage = FakeStorage::new();
    let folder = storage.folder();
    let (first, second) = {
        let mut state = storage.fake.state();
        let first = state.add("acct", &folder, true, &[]);
        let second = state.add("acct", &folder, true, &[]);
        let repo_first = state.add("repo", &first, true, &[]);
        state.add("one", &repo_first, false, b"1");
        let repo_second = state.add("repo", &second, true, &[]);
        state.add("two", &repo_second, false, b"22");
        state.add("three", &second, false, b"333");
        (first, second)
    };
    let backend = &storage.backend;
    block_on(async {
        assert_eq!(read_all(backend, "acct/repo/one", None).await, b"1");
        let stat = backend.stat(&key("acct/repo/two")).await;
        assert!(matches!(
            stat,
            Err(StorageRequestError::ObjectMissing { .. })
        ));
        let keys: Vec<String> = list_every_object(backend, "acct/")
            .await
            .unwrap()
            .into_iter()
            .map(|info| info.key.as_str().to_owned())
            .collect();
        assert_eq!(keys, ["acct/repo/one"]);
    });
    let fresh = backend_of(&storage.fake, &storage.address);
    block_on(async {
        fresh
            .put(
                &key("acct/new"),
                ObjectBody::from_bytes(Bytes::from_static(b"n")),
            )
            .await
            .unwrap();
        let keys: Vec<String> = list_every_object(&fresh, "acct/")
            .await
            .unwrap()
            .into_iter()
            .map(|info| info.key.as_str().to_owned())
            .collect();
        assert_eq!(keys, ["acct/new", "acct/repo/one", "acct/three"]);
    });
    let state = storage.fake.state();
    assert_eq!(state.named(&folder, "acct"), std::slice::from_ref(&first));
    assert!(
        !state.files.contains_key(&second),
        "the later folder is gone once empty"
    );
    assert_eq!(
        state.named(&first, "repo").len(),
        2,
        "a nested pair joins at its own write"
    );
}

#[test]
fn a_rejected_access_token_refreshes_once_and_repeats_the_request() {
    let storage = FakeStorage::new();
    let backend = &storage.backend;
    block_on(async {
        backend
            .put(
                &key("a/x"),
                ObjectBody::from_bytes(Bytes::from_static(b"x")),
            )
            .await
            .unwrap();
    });
    assert_eq!(
        storage.fake.state().refreshes,
        1,
        "the first request refreshes"
    );
    storage.fake.state().access_tokens.clear();
    block_on(async {
        assert_eq!(read_all(backend, "a/x", None).await, b"x");
        backend.stat(&key("a/x")).await.unwrap();
    });
    let state = storage.fake.state();
    assert_eq!(state.refreshes, 2, "one refresh after the 401");
}

#[test]
fn a_refused_refresh_ends_the_sign_in_and_is_not_tried_again() {
    let storage = FakeStorage::new();
    storage.fake.state().is_refresh_refused = true;
    let backend = &storage.backend;
    block_on(async {
        for _ in 0..3 {
            let error = backend.stat(&key("a/x")).await.unwrap_err();
            assert_eq!(refusal_code(error), RefusalCode::DriveSignInExpired);
        }
        let error = backend.probe().await.unwrap_err();
        assert_eq!(refusal_code(error), RefusalCode::DriveSignInExpired);
    });
    assert_eq!(storage.fake.state().refreshes, 1);
}

#[test]
fn a_rate_limit_is_repeated_and_a_full_account_is_refused() {
    let storage = FakeStorage::new();
    let backend = &storage.backend;
    storage
        .fake
        .state()
        .failures
        .extend([(403, "userRateLimitExceeded"), (429, "rateLimitExceeded")]);
    block_on(async {
        backend
            .put(
                &key("a/x"),
                ObjectBody::from_bytes(Bytes::from_static(b"x")),
            )
            .await
            .unwrap();
    });
    storage.fake.state().failures.extend([
        (500, "backendError"),
        (503, "backendError"),
        (503, "backendError"),
    ]);
    let error = block_on(backend.stat(&key("a/x"))).unwrap_err();
    assert!(
        matches!(error, StorageRequestError::Provider { status: 503, .. }),
        "{error:?}"
    );
    storage
        .fake
        .state()
        .failures
        .push_back((403, "insufficientPermissions"));
    let error = block_on(backend.stat(&key("a/x"))).unwrap_err();
    assert!(
        matches!(&error, StorageRequestError::Provider { status: 403, code, .. } if code == "insufficientPermissions"),
        "{error:?}"
    );
    storage.fake.state().room = Some(3);
    let error = block_on(backend.put(
        &key("a/y"),
        ObjectBody::from_bytes(Bytes::from_static(b"four")),
    ))
    .unwrap_err();
    assert_eq!(refusal_code(error), RefusalCode::DriveQuotaExceeded);
}

#[test]
fn a_list_of_2500_objects_pages_through_them_all_in_key_order() {
    let storage = FakeStorage::new();
    let folder = storage.folder();
    let mut planted = Vec::new();
    {
        let mut state = storage.fake.state();
        state.page_size = 7;
        for index in 0..2500_u32 {
            let digest = Sha256::digest(index.to_le_bytes());
            let oid: String = digest.iter().map(|b| format!("{b:02x}")).collect();
            let text = format!("acct/repo/{}/{}/{oid}", &oid[..2], &oid[2..4]);
            state.plant(&folder, &text, b"");
            planted.push(text);
        }
        state.plant(&folder, "acct/other/x", b"");
        state.plant(&folder, "acct/repository/x", b"");
    }
    planted.sort_by(|a, b| key(a).cmp_by_component(&key(b)));
    let backend = &storage.backend;
    let (pages, listed) = block_on(async {
        let mut pages = 0;
        let mut listed = Vec::new();
        let mut position = None;
        loop {
            let page = backend.list("acct/repo/", position.as_ref()).await.unwrap();
            pages += 1;
            listed.extend(
                page.objects
                    .into_iter()
                    .map(|info| info.key.as_str().to_owned()),
            );
            match page.next {
                Some(next) => position = Some(next),
                None => return (pages, listed),
            }
        }
    });
    assert_eq!(pages, 3);
    assert_eq!(listed, planted);
}

#[test]
fn a_folder_another_machine_deleted_is_read_again() {
    let storage = FakeStorage::new();
    let folder = storage.folder();
    let backend = &storage.backend;
    block_on(async {
        backend
            .put(
                &key("a/b/x"),
                ObjectBody::from_bytes(Bytes::from_static(b"x")),
            )
            .await
            .unwrap();
    });
    {
        let mut state = storage.fake.state();
        let gone = [
            state.at(&folder, "a/b/x").unwrap(),
            state.at(&folder, "a/b").unwrap(),
            state.at(&folder, "a").unwrap(),
        ];
        for id in gone {
            state.files.remove(&id);
        }
    }
    block_on(async {
        backend
            .put(
                &key("a/b/y"),
                ObjectBody::from_bytes(Bytes::from_static(b"y")),
            )
            .await
            .unwrap();
        assert_eq!(read_all(backend, "a/b/y", None).await, b"y");
    });
}

#[test]
fn a_gone_folder_fails_the_probe_with_its_code() {
    let storage = FakeStorage::new();
    let folder = storage.folder();
    storage.fake.state().files.remove(&folder);
    let error = block_on(storage.backend.probe()).unwrap_err();
    assert_eq!(refusal_code(error), RefusalCode::DriveFolderMissing);
}

#[test]
fn a_build_without_the_google_client_opens_no_google_drive_storage() {
    let storage = Storage {
        name: "drive-iris".to_owned(),
        address: StorageAddress::GoogleDrive(GoogleDriveAddress {
            account: FAKE_GOOGLE_ACCOUNT.to_owned(),
            folder: "Gluono".to_owned(),
            folder_id: "x".to_owned(),
            unknown_fields: UnknownFields::default(),
        }),
        unknown_fields: UnknownFields::default(),
    };
    let key = StorageKey::GoogleDrive(GoogleDriveKey {
        name: "drive-iris".to_owned(),
        refresh_token: Secret::new("fake-refresh-token".to_owned()),
        unknown_fields: UnknownFields::default(),
    });
    let missing = open_backend(&storage, None).err().unwrap();
    assert_eq!(refusal_code(missing), RefusalCode::StorageKeyMissing);
    let opened = open_backend(&storage, Some(&key));
    if GoogleClient::compiled().is_none() {
        assert_eq!(
            refusal_code(opened.err().unwrap()),
            RefusalCode::DriveClientMissing
        );
    } else {
        assert!(opened.is_ok());
    }
}

// --- the real account ---

/// Returns an environment variable the real suite needs.
fn variable(name: &str) -> String {
    std::env::var(format!("GLUONO_TEST_DRIVE_{name}"))
        .unwrap_or_else(|_| panic!("GLUONO_TEST_DRIVE_{name} is not set"))
}

fn real_client() -> GoogleClient {
    GoogleClient::new(
        variable("CLIENT_ID"),
        Secret::new(variable("CLIENT_SECRET")),
    )
}

/// A folder of the real account at the top of My Drive, named
/// `gluono-test-` and a random part, deleted when the value is dropped.
struct RealStorage {
    address: GoogleDriveAddress,
    backend: GoogleDriveBackend,
    grant: GoogleGrant,
}

impl RealStorage {
    async fn new() -> Self {
        let endpoints = GoogleEndpoints::google();
        let oauth = GoogleOauth::new(real_client(), &endpoints).unwrap();
        let refresh_token = Secret::new(variable("REFRESH_TOKEN"));
        let token = oauth.refresh(&refresh_token).await.unwrap();
        let grant = GoogleGrant {
            access_token: token.token,
            refresh_token,
            expires_in: Duration::from_secs(1800),
        };
        let account = google_drive_account(&grant, real_client(), &endpoints)
            .await
            .unwrap();
        let folder = format!("gluono-test-{:08x}", getrandom::u32().unwrap());
        let address = google_drive_address(
            "gluono-test",
            &account,
            &folder,
            &grant,
            real_client(),
            &endpoints,
        )
        .await
        .unwrap();
        let key = google_drive_key("gluono-test", &grant);
        let backend = GoogleDriveBackend::new(
            "gluono-test",
            &address,
            &key,
            None,
            real_client(),
            &endpoints,
        )
        .unwrap();
        println!("folder {folder}");
        Self {
            address,
            backend,
            grant,
        }
    }

    /// Deletes the folder and every object under it.
    async fn remove(self) {
        let endpoints = GoogleEndpoints::google();
        let http = reqwest::Client::new();
        let oauth = GoogleOauth::new(real_client(), &endpoints).unwrap();
        let token = oauth.refresh(&self.grant.refresh_token).await.unwrap();
        delete_tree(&http, token.token.expose(), &self.address.folder_id).await;
        println!("folder {} deleted", self.address.folder);
    }
}

/// Returns the ids of the files the real account's query `q` finds, over
/// every page.
async fn real_files(http: &reqwest::Client, token: &str, q: &str) -> Vec<String> {
    let mut page_token: Option<String> = None;
    let mut found = Vec::new();
    loop {
        let mut query = vec![
            ("q", q.to_owned()),
            ("fields", "nextPageToken,files(id)".to_owned()),
            ("pageSize", "1000".to_owned()),
        ];
        if let Some(page) = &page_token {
            query.push(("pageToken", page.clone()));
        }
        let address =
            reqwest::Url::parse_with_params("https://www.googleapis.com/drive/v3/files", &query)
                .unwrap();
        let answer = http.get(address).bearer_auth(token).send().await.unwrap();
        assert!(answer.status().is_success(), "{}", answer.status());
        let page: serde_json::Value =
            serde_json::from_slice(&answer.bytes().await.unwrap()).unwrap();
        for file in page["files"].as_array().unwrap() {
            found.push(file["id"].as_str().unwrap().to_owned());
        }
        page_token = page["nextPageToken"].as_str().map(str::to_owned);
        if page_token.is_none() {
            return found;
        }
    }
}

/// Deletes a file or a folder of the real account. Drive refuses a folder
/// of many descendants to a `drive.file` sign-in with
/// `appNotAuthorizedToChild`, and its children are then deleted first.
fn delete_tree<'a>(
    http: &'a reqwest::Client,
    token: &'a str,
    id: &'a str,
) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
    Box::pin(async move {
        let address = format!("https://www.googleapis.com/drive/v3/files/{id}");
        let answer = http
            .delete(&address)
            .bearer_auth(token)
            .send()
            .await
            .unwrap();
        if answer.status().is_success() {
            return;
        }
        let status = answer.status();
        let body = answer.bytes().await.unwrap();
        assert!(
            status == reqwest::StatusCode::FORBIDDEN
                && String::from_utf8_lossy(&body).contains("appNotAuthorizedToChild"),
            "{status}"
        );
        let q = format!("'{id}' in parents and trashed = false");
        for child in real_files(http, token, &q).await {
            delete_tree(http, token, &child).await;
        }
        let answer = http
            .delete(&address)
            .bearer_auth(token)
            .send()
            .await
            .unwrap();
        assert!(answer.status().is_success(), "{}", answer.status());
    })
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
    let digest = hasher.lock().unwrap().clone().finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a real Google account; run by packaging/lab/storage_check.sh drive"]
async fn real_every_operation_of_an_object() {
    let storage = RealStorage::new().await;
    let backend = &storage.backend;
    let started = Instant::now();
    check_backend(backend).await.unwrap();
    println!("check: {} ms", started.elapsed().as_millis());
    let text = "atlas/assets/ab/cd/abcd";
    let (body, hasher) = GeneratedBytes::body(7, 3 * MIB + 5);
    backend.put(&key(text), body).await.unwrap();
    let info = backend.stat(&key(text)).await.unwrap();
    assert_eq!(info.size, 3 * MIB + 5);
    let mut whole = backend.get(&key(text), None).await.unwrap();
    let mut digest = Sha256::new();
    while let Some(chunk) = whole.next_chunk().await {
        digest.update(chunk.unwrap());
    }
    let read: String = digest
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(read, hex_of(&hasher));
    let part = read_all(
        backend,
        text,
        Some(ObjectRange {
            start: MIB,
            end: Some(MIB + 100),
        }),
    )
    .await;
    assert_eq!(part.len(), 100);
    let past = backend
        .get(
            &key(text),
            Some(ObjectRange {
                start: 4 * MIB,
                end: None,
            }),
        )
        .await;
    assert!(matches!(
        past,
        Err(StorageRequestError::RangeInvalid { .. })
    ));
    backend
        .copy(&key(text), &key("_gluono/trash/atlas/assets/abcd"))
        .await
        .unwrap();
    let copied = backend
        .stat(&key("_gluono/trash/atlas/assets/abcd"))
        .await
        .unwrap();
    assert_eq!(copied.size, info.size);
    assert!(copied.stored_at >= info.stored_at);
    backend
        .put(&key("empty/x"), ObjectBody::from_bytes(Bytes::new()))
        .await
        .unwrap();
    assert_eq!(backend.stat(&key("empty/x")).await.unwrap().size, 0);
    assert_eq!(read_all(backend, "empty/x", None).await, b"");
    let keys: Vec<String> = list_every_object(backend, "")
        .await
        .unwrap()
        .into_iter()
        .map(|info| info.key.as_str().to_owned())
        .collect();
    assert_eq!(keys, ["_gluono/trash/atlas/assets/abcd", text, "empty/x"]);
    backend.delete(&key(text)).await.unwrap();
    backend.delete(&key(text)).await.unwrap();
    let stat = backend.stat(&key(text)).await;
    assert!(matches!(
        stat,
        Err(StorageRequestError::ObjectMissing { .. })
    ));
    backend.probe().await.unwrap();
    storage.remove().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a real Google account; run by packaging/lab/storage_check.sh drive"]
async fn real_two_files_and_two_folders_of_one_name() {
    let storage = RealStorage::new().await;
    let backend = &storage.backend;
    let at_once = (0..2).map(|index| {
        let body = ObjectBody::from_bytes(Bytes::from(format!("writer {index}")));
        let other = backend_of_real(&storage.address);
        async move { other.put(&key("same/x"), body).await }
    });
    let mut written = Vec::new();
    for put in at_once {
        written.push(tokio::spawn(put));
    }
    for put in written {
        put.await.unwrap().unwrap();
    }
    let listed = list_every_object(backend, "same/").await.unwrap();
    println!(
        "two writers of one new path at once: {} key(s) listed",
        listed.len()
    );
    assert_eq!(listed.len(), 1);
    backend
        .put(
            &key("same/x"),
            ObjectBody::from_bytes(Bytes::from_static(b"last")),
        )
        .await
        .unwrap();
    assert_eq!(read_all(backend, "same/x", None).await, b"last");
    storage.remove().await;
}

fn backend_of_real(address: &GoogleDriveAddress) -> GoogleDriveBackend {
    let key = GoogleDriveKey {
        name: "gluono-test".to_owned(),
        refresh_token: Secret::new(variable("REFRESH_TOKEN")),
        unknown_fields: UnknownFields::default(),
    };
    GoogleDriveBackend::new(
        "gluono-test",
        address,
        &key,
        None,
        real_client(),
        &GoogleEndpoints::google(),
    )
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a real Google account; run by packaging/lab/storage_check.sh drive"]
async fn real_a_list_of_1100_objects_pages_through_them_all() {
    let storage = RealStorage::new().await;
    let backend = Arc::new(backend_of_real(&storage.address));
    let started = Instant::now();
    let mut tasks = tokio::task::JoinSet::new();
    let mut expected = Vec::new();
    for index in 0..1100_u32 {
        let digest = Sha256::digest(index.to_le_bytes());
        let oid: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        let text = format!(
            "acct/repo/{}/{}/{oid}",
            oid[..1].repeat(2),
            oid[2..3].repeat(2)
        );
        expected.push(text.clone());
        let backend = Arc::clone(&backend);
        tasks.spawn(async move {
            backend
                .put(&key(&text), ObjectBody::from_bytes(Bytes::new()))
                .await
        });
        while tasks.len() >= 16 {
            tasks.join_next().await.unwrap().unwrap().unwrap();
        }
    }
    while let Some(done) = tasks.join_next().await {
        done.unwrap().unwrap();
    }
    println!(
        "1100 empty objects put, 16 at once: {} s",
        started.elapsed().as_secs()
    );
    expected.sort_by(|a, b| key(a).cmp_by_component(&key(b)));
    let started = Instant::now();
    let mut pages = 0;
    let mut listed = Vec::new();
    let mut position = None;
    loop {
        let page = backend.list("acct/repo/", position.as_ref()).await.unwrap();
        pages += 1;
        listed.extend(
            page.objects
                .into_iter()
                .map(|info| info.key.as_str().to_owned()),
        );
        match page.next {
            Some(next) => position = Some(next),
            None => break,
        }
    }
    println!(
        "listed {} objects in {pages} pages: {} ms",
        listed.len(),
        started.elapsed().as_millis()
    );
    assert_eq!(pages, 2);
    assert_eq!(listed, expected);
    storage.remove().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a real Google account; run by packaging/lab/storage_check.sh drive"]
async fn real_a_wrong_refresh_token_ends_the_sign_in() {
    let storage = RealStorage::new().await;
    let key = GoogleDriveKey {
        name: "gluono-test".to_owned(),
        refresh_token: Secret::new("1//gluono-test-not-a-token".to_owned()),
        unknown_fields: UnknownFields::default(),
    };
    let wrong = GoogleDriveBackend::new(
        "gluono-test",
        &storage.address,
        &key,
        None,
        real_client(),
        &GoogleEndpoints::google(),
    )
    .unwrap();
    let error = wrong.probe().await.unwrap_err();
    assert_eq!(refusal_code(error), RefusalCode::DriveSignInExpired);
    storage.remove().await;
}

/// Deletes every folder named `gluono-test-` and a random part the app sees,
/// and shows that none is left. It runs alone, after the other tests of the
/// real account and of `lfs_trash.rs`, as the lab scripts run it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a real Google account; run alone by packaging/lab/storage_check.sh drive"]
async fn real_no_test_folder_is_left() {
    let endpoints = GoogleEndpoints::google();
    let oauth = GoogleOauth::new(real_client(), &endpoints).unwrap();
    let token = oauth
        .refresh(&Secret::new(variable("REFRESH_TOKEN")))
        .await
        .unwrap();
    let http = reqwest::Client::new();
    let q = format!(
        "name contains 'gluono-test-' and mimeType = '{}' and trashed = false",
        "application/vnd.google-apps.folder"
    );
    let left = real_files(&http, token.token.expose(), &q).await;
    println!("test folders left by earlier runs: {}", left.len());
    for id in &left {
        delete_tree(&http, token.token.expose(), id).await;
    }
    let after = real_files(&http, token.token.expose(), &q).await;
    println!("test folders the app sees: {}", after.len());
    assert!(after.is_empty());
}
