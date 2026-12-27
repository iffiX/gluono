//! Drives a clean, a restore, the purge, the emptying of the trash and the
//! take-back of a batch download through the public API against a real
//! storage, with the sets of E8's history on a scratch clone. The tests are
//! ignored in a plain run: `packaging/lab/trash_check.sh` runs them against
//! the lab's MinIO and the lab's OpenSSH server.
//!
//! An SFTP storage is read from `GLUONO_TEST_SFTP_HOST`, `_USER` and
//! `_PATH`. Without `GLUONO_TEST_SFTP_HOST`, an S3 storage is read from
//! `GLUONO_TEST_S3_ENDPOINT`, `_BUCKET`, `_REGION`, `_PATH_STYLE` (`true` or
//! `false`), `_ACCESS_KEY_ID` and `_SECRET_ACCESS_KEY`. A Google Drive
//! storage is read from `GLUONO_TEST_DRIVE_CLIENT_ID`, `_CLIENT_SECRET` and
//! `_REFRESH_TOKEN` before both, in a folder named `gluono-test-` and a
//! random part that `packaging/lab/trash_check.sh drive` deletes. The trash
//! must hold nothing of another prefix, since the purge acts on the whole
//! trash.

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

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use bytes::Bytes;
use fakes::{E8_IN_USE, E8_OBSOLETE, LfsScratch, build_e8_of};
use gluono::backends::{
    Backend, GoogleClient, GoogleDriveBackend, GoogleEndpoints, GoogleGrant, GoogleOauth,
    ObjectBody, ObjectKey, Oid, RepositoryPrefix, S3Backend, S3Provider, google_drive_account,
    google_drive_address, google_drive_key, list_every_object, object_key, objects_list_prefix,
    open_backend, trash_key, trash_list_prefix,
};
use gluono::config::{
    S3Address, S3Key, Secret, SftpAddress, SftpPassword, SftpSignInKind, Storage, StorageAddress,
    StorageKey, UnknownFields,
};
use gluono::lfs::{
    LfsBatchRequest, LfsCleanupInput, LfsCleanupPlan, LfsEndpoint, LfsInUse, LfsObjectMove,
    LfsTrash, LfsUsage, list_clean, list_trash,
};
use gluono::system::GitOperator;
use tokio::task::JoinSet;

const DAY: u64 = 86_400;

/// Returns an environment variable the test needs.
fn variable(name: &str) -> String {
    std::env::var(format!("GLUONO_TEST_S3_{name}"))
        .unwrap_or_else(|_| panic!("GLUONO_TEST_S3_{name} is not set"))
}

fn s3_backend() -> S3Backend {
    let address = S3Address {
        provider: S3Provider::Generic,
        endpoint: variable("ENDPOINT"),
        bucket: variable("BUCKET"),
        region: variable("REGION"),
        is_path_style: variable("PATH_STYLE") == "true",
        unknown_fields: UnknownFields::default(),
    };
    let key = S3Key {
        name: "gluono-trash-test".to_owned(),
        access_key_id: variable("ACCESS_KEY_ID"),
        secret_access_key: Secret::new(variable("SECRET_ACCESS_KEY")),
        unknown_fields: UnknownFields::default(),
    };
    S3Backend::new(&address, &key).unwrap()
}

/// Returns a Google Drive storage in a new folder of the real account when
/// `GLUONO_TEST_DRIVE_REFRESH_TOKEN` is set. The folder is made on a thread
/// of its own, since a test calls this from inside its runtime.
fn drive_backend() -> Option<GoogleDriveBackend> {
    let refresh_token = std::env::var("GLUONO_TEST_DRIVE_REFRESH_TOKEN").ok()?;
    fn drive(name: &str) -> String {
        std::env::var(format!("GLUONO_TEST_DRIVE_{name}"))
            .unwrap_or_else(|_| panic!("GLUONO_TEST_DRIVE_{name} is not set"))
    }
    fn client() -> GoogleClient {
        GoogleClient::new(drive("CLIENT_ID"), Secret::new(drive("CLIENT_SECRET")))
    }
    let made = std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let endpoints = GoogleEndpoints::google();
            let refresh_token = Secret::new(refresh_token);
            let oauth = GoogleOauth::new(client(), &endpoints).unwrap();
            let token = oauth.refresh(&refresh_token).await.unwrap();
            let grant = GoogleGrant {
                access_token: token.token,
                refresh_token,
                expires_in: Duration::from_secs(1800),
            };
            let account = google_drive_account(&grant, client(), &endpoints)
                .await
                .unwrap();
            let folder = format!("gluono-test-{:08x}", getrandom::u32().unwrap());
            println!("folder {folder}");
            let address = google_drive_address(
                "gluono-drive-test",
                &account,
                &folder,
                &grant,
                client(),
                &endpoints,
            )
            .await
            .unwrap();
            (address, google_drive_key("gluono-drive-test", &grant))
        })
    });
    let (address, key) = made.join().unwrap();
    Some(
        GoogleDriveBackend::new(
            "gluono-drive-test",
            &address,
            &key,
            None,
            client(),
            &GoogleEndpoints::google(),
        )
        .unwrap(),
    )
}

/// Returns the storage the environment names: a Google Drive storage when
/// `GLUONO_TEST_DRIVE_REFRESH_TOKEN` is set, an SFTP storage when
/// `GLUONO_TEST_SFTP_HOST` is set, with `_USER`, `_PASSWORD`, `_PATH` and
/// `_HOST_KEY`, else the S3 storage.
fn storage() -> Box<dyn Backend> {
    if let Some(drive) = drive_backend() {
        return Box::new(drive);
    }
    let Ok(host) = std::env::var("GLUONO_TEST_SFTP_HOST") else {
        return Box::new(s3_backend());
    };
    let sftp = |name: &str| {
        std::env::var(format!("GLUONO_TEST_SFTP_{name}"))
            .unwrap_or_else(|_| panic!("GLUONO_TEST_SFTP_{name} is not set"))
    };
    let address = SftpAddress {
        host,
        user: sftp("USER"),
        port: 22,
        path: sftp("PATH"),
        sign_in: SftpSignInKind::Password,
        host_key: sftp("HOST_KEY"),
        unknown_fields: UnknownFields::default(),
    };
    let key = StorageKey::SftpPassword(SftpPassword {
        name: "gluono-sftp-test".to_owned(),
        password: Secret::new(sftp("PASSWORD")),
        unknown_fields: UnknownFields::default(),
    });
    let storage = Storage {
        name: "gluono-sftp-test".to_owned(),
        address: StorageAddress::Sftp(address),
        unknown_fields: UnknownFields::default(),
    };
    open_backend(&storage, Some(&key)).unwrap()
}

/// Returns every key and size under the prefix and its trash, in key order.
async fn listing(backend: &dyn Backend, prefix: &RepositoryPrefix) -> Vec<(String, u64)> {
    let mut all = Vec::new();
    for list_prefix in [objects_list_prefix(prefix), trash_list_prefix(prefix)] {
        for object in list_every_object(backend, &list_prefix).await.unwrap() {
            all.push((object.key.as_str().to_owned(), object.size));
        }
    }
    all.sort();
    all
}

/// Returns the oids a plan moves.
fn planned(plan: &LfsCleanupPlan) -> Vec<Oid> {
    plan.repositories()
        .iter()
        .flat_map(|cleanup| cleanup.objects().iter().map(|object| object.oid.clone()))
        .collect()
}

#[test]
#[ignore = "needs a real storage: packaging/lab/trash_check.sh"]
fn a_clean_a_restore_and_the_purge_on_a_real_storage() {
    let mut scratch = LfsScratch::new().expect("git is not on the PATH");
    let account = format!("gluono-trash-{:08x}", getrandom::u32().unwrap());
    let repository = format!("{account}/atlas");
    let history = build_e8_of(&mut scratch, &repository);
    let prefix = RepositoryPrefix::new(&account, "atlas").unwrap();
    let git = GitOperator::new(Some(scratch.path().join("gitconfig")));
    let usage = LfsUsage::read_for_clean(&git, &history.work, &prefix).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let backend = storage();
        let backend = backend.as_ref();
        let foreign: Vec<ObjectKey> = list_every_object(backend, "_gluono/trash/")
            .await
            .unwrap()
            .into_iter()
            .map(|object| object.key)
            .collect();
        assert!(foreign.is_empty(), "the trash is not empty: {foreign:?}");
        for name in E8_IN_USE.iter().chain(&E8_OBSOLETE).chain(&["U1"]) {
            let oid = Oid::parse(&scratch.oid(name)).unwrap();
            let contents = scratch.contents[*name].clone();
            backend
                .put(
                    &object_key(&prefix, &oid),
                    ObjectBody::from_bytes(Bytes::from(contents)),
                )
                .await
                .unwrap();
        }
        let before = listing(backend, &prefix).await;
        assert_eq!(before.len(), 12, "{before:?}");
        let objects = list_every_object(backend, &objects_list_prefix(&prefix))
            .await
            .unwrap();
        let input = LfsCleanupInput {
            prefix: &prefix,
            listing: &objects,
            usage: &usage,
        };
        let plan = LfsCleanupPlan::new(&[input]);
        let mut expected: Vec<Oid> = E8_OBSOLETE
            .iter()
            .map(|name| Oid::parse(&scratch.oid(name)).unwrap())
            .collect();
        expected.sort();
        assert_eq!(planned(&plan), expected);

        let trash = LfsTrash::new(backend);
        for cleanup in plan.repositories() {
            for (oid, moved) in trash.move_cleanup(cleanup).await {
                assert!(
                    matches!(moved, Ok(LfsObjectMove::Moved { .. })),
                    "{oid:?} {moved:?}"
                );
            }
        }
        let entries = trash.entries(&prefix).await.unwrap();
        assert_eq!(entries.len(), 3, "{entries:?}");
        let entered_at = entries.iter().map(|entry| entry.entered_at).max().unwrap();
        let trash_listing = trash.listing().await.unwrap();
        let kept = trash
            .purge(
                &trash_listing,
                &LfsInUse::default(),
                entered_at + Duration::from_secs(29 * DAY),
            )
            .await;
        assert!(
            kept.deleted.is_empty() && kept.failed.is_empty(),
            "{kept:?}"
        );
        for oid in &expected {
            let restored = trash.restore(&prefix, oid).await.unwrap();
            assert!(
                matches!(restored, LfsObjectMove::Moved { .. }),
                "{restored:?}"
            );
        }
        assert_eq!(listing(backend, &prefix).await, before);

        let objects = list_every_object(backend, &objects_list_prefix(&prefix))
            .await
            .unwrap();
        let input = LfsCleanupInput {
            prefix: &prefix,
            listing: &objects,
            usage: &usage,
        };
        let plan = LfsCleanupPlan::new(&[input]);
        for cleanup in plan.repositories() {
            trash.move_cleanup(cleanup).await;
        }
        let entered_at = trash
            .entries(&prefix)
            .await
            .unwrap()
            .iter()
            .map(|entry| entry.entered_at)
            .max()
            .unwrap();
        let trash_listing = trash.listing().await.unwrap();
        let purged = trash
            .purge(
                &trash_listing,
                &LfsInUse::default(),
                entered_at + Duration::from_secs(30 * DAY),
            )
            .await;
        assert_eq!(purged.deleted.len(), 3, "{purged:?}");
        assert!(trash.entries(&prefix).await.unwrap().is_empty());
        let left = listing(backend, &prefix).await;
        assert_eq!(left.len(), 9, "{left:?}");
        for (key, _) in left {
            backend
                .delete(&ObjectKey::parse(&key).unwrap())
                .await
                .unwrap();
        }
        assert!(listing(backend, &prefix).await.is_empty());
    });
}

#[test]
#[ignore = "needs a real storage: packaging/lab/trash_check.sh"]
fn a_clean_s_list_and_the_emptying_of_the_trash_on_a_real_storage() {
    let mut scratch = LfsScratch::new().expect("git is not on the PATH");
    let account = format!("gluono-purge-{:08x}", getrandom::u32().unwrap());
    let repository = format!("{account}/atlas");
    let history = build_e8_of(&mut scratch, &repository);
    let prefix = RepositoryPrefix::new(&account, "atlas").unwrap();
    let git = GitOperator::new(Some(scratch.path().join("gitconfig")));
    let usage = LfsUsage::read_for_clean(&git, &history.work, &prefix).unwrap();
    let clones = [(history.work.clone(), prefix.clone())];
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let backend = storage();
        let backend = backend.as_ref();
        let trash = LfsTrash::new(backend);
        assert!(
            trash.listing().await.unwrap().entries().is_empty(),
            "the trash is not empty"
        );
        for name in E8_IN_USE.iter().chain(&E8_OBSOLETE) {
            let oid = Oid::parse(&scratch.oid(name)).unwrap();
            let contents = scratch.contents[*name].clone();
            backend
                .put(
                    &object_key(&prefix, &oid),
                    ObjectBody::from_bytes(Bytes::from(contents)),
                )
                .await
                .unwrap();
        }
        let objects = list_every_object(backend, &objects_list_prefix(&prefix))
            .await
            .unwrap();
        let input = LfsCleanupInput {
            prefix: &prefix,
            listing: &objects,
            usage: &usage,
        };
        let plan = LfsCleanupPlan::new(&[input]);
        let list = list_clean(&git, &clones, &plan);
        let files = list.repositories[0].files.clone().unwrap();
        let named: Vec<(&str, &str)> = files
            .iter()
            .map(|file| {
                let commit = file.versions[0].commit.as_ref().unwrap();
                (file.path.as_str(), commit.commit.as_str())
            })
            .collect();
        assert_eq!(
            named,
            [
                ("model.bin", history.commits["C1"].as_str()),
                ("old.bin", history.commits["C1"].as_str()),
                ("only.bin", history.commits["R1"].as_str()),
            ],
            "{files:?}"
        );
        for cleanup in plan.repositories() {
            for (oid, moved) in trash.move_cleanup(cleanup).await {
                assert!(
                    matches!(moved, Ok(LfsObjectMove::Moved { .. })),
                    "{oid:?} {moved:?}"
                );
            }
        }
        let stray = ObjectKey::parse(&format!("_gluono/trash/{account}/atlas/notes.txt")).unwrap();
        backend
            .put(&stray, ObjectBody::from_bytes(Bytes::from_static(b"notes")))
            .await
            .unwrap();
        let trash_listing = trash.listing().await.unwrap();
        assert_eq!(trash_listing.entries().len(), 3, "{trash_listing:?}");
        let trashed = list_trash(&git, &clones, &trash_listing);
        assert_eq!(trashed, list, "the trash lists what the clean moved");
        // R1 enters the trash again: its copy is written until its stored
        // second differs from the listing's.
        let again = Oid::parse(&scratch.oid("R1")).unwrap();
        let again_key = gluono::backends::trash_key(&prefix, &again);
        let listed_at = trash_listing
            .entries()
            .iter()
            .find(|entry| entry.oid == again)
            .unwrap()
            .entered_at;
        let seconds = |moment: SystemTime| {
            moment
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_secs()
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let contents = scratch.contents["R1"].clone();
            backend
                .put(&again_key, ObjectBody::from_bytes(Bytes::from(contents)))
                .await
                .unwrap();
            let stored = backend.stat(&again_key).await.unwrap().stored_at;
            if seconds(stored) != seconds(listed_at) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the stored moment did not move"
            );
        }
        let report = trash.empty(&trash_listing, &LfsInUse::default()).await;
        assert_eq!(report.deleted.len(), 2, "{report:?}");
        assert_eq!(report.kept, 1, "{report:?}");
        assert!(report.failed.is_empty(), "{report:?}");
        let left: Vec<String> = list_every_object(backend, "_gluono/trash/")
            .await
            .unwrap()
            .into_iter()
            .map(|object| object.key.as_str().to_owned())
            .collect();
        let mut expected = vec![again_key.as_str().to_owned(), stray.as_str().to_owned()];
        expected.sort();
        let mut left_sorted = left.clone();
        left_sorted.sort();
        assert_eq!(left_sorted, expected);
        for key in left {
            backend
                .delete(&ObjectKey::parse(&key).unwrap())
                .await
                .unwrap();
        }
        for (key, _) in listing(backend, &prefix).await {
            backend
                .delete(&ObjectKey::parse(&key).unwrap())
                .await
                .unwrap();
        }
        assert!(listing(backend, &prefix).await.is_empty());
    });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a real storage: packaging/lab/trash_check.sh"]
async fn downloads_take_1000_objects_back_from_the_trash_in_batches_of_100() {
    let random = getrandom::u32().unwrap();
    let account = format!("gluono-takeback-{random:08x}");
    let prefix = RepositoryPrefix::new(&account, "atlas").unwrap();
    let backend: Arc<dyn Backend> = Arc::from(storage());
    let oids: Vec<Oid> = (0..1000u32)
        .map(|n| Oid::parse(&format!("{random:032x}{n:032x}")).unwrap())
        .collect();
    let mut puts = JoinSet::new();
    for oid in &oids {
        while puts.len() >= 16 {
            puts.join_next().await.unwrap().unwrap();
        }
        let (backend, key) = (Arc::clone(&backend), trash_key(&prefix, oid));
        puts.spawn(async move {
            let body = ObjectBody::from_bytes(Bytes::from(vec![b'x'; 1024]));
            backend.put(&key, body).await.unwrap();
        });
    }
    while let Some(put) = puts.join_next().await {
        put.unwrap();
    }
    let endpoint = LfsEndpoint::new(
        "gluono-takeback-test",
        prefix.clone(),
        Arc::clone(&backend),
        23245,
    );
    let started = Instant::now();
    let mut taken_back = Vec::new();
    for batch in oids.chunks(100) {
        let objects: Vec<serde_json::Value> = batch
            .iter()
            .map(|oid| serde_json::json!({ "oid": oid.as_str(), "size": 1024 }))
            .collect();
        let body = serde_json::json!({ "operation": "download", "objects": objects });
        let request = LfsBatchRequest::parse(body.to_string().as_bytes()).unwrap();
        let response = endpoint
            .answer_batch(&request, &Secret::new("Basic x".to_owned()), &|_| {
                String::new()
            })
            .await
            .unwrap();
        taken_back.extend(response.taken_back);
    }
    let elapsed = started.elapsed();
    assert_eq!(taken_back, oids);
    let listed = listing(backend.as_ref(), &prefix).await;
    assert_eq!(listed.len(), 1000);
    assert!(
        listed
            .iter()
            .all(|(key, size)| !key.starts_with("_gluono/") && *size == 1024)
    );
    for oid in &oids {
        backend.delete(&object_key(&prefix, oid)).await.unwrap();
    }
    assert!(listing(backend.as_ref(), &prefix).await.is_empty());
    println!(
        "take back: 1000 objects in 10 batches of 100 in {} ms",
        elapsed.as_millis()
    );
}
