//! Drives a clean, a restore and the purge of `lfs/trash.rs` through the
//! public API against an S3 storage, with the sets of E8's history on a
//! scratch clone. The test is ignored in a plain run:
//! `packaging/lab/trash_check.sh` runs it against the lab's MinIO.
//!
//! The storage is read from `GLUONO_TEST_S3_ENDPOINT`, `_BUCKET`, `_REGION`,
//! `_PATH_STYLE` (`true` or `false`), `_ACCESS_KEY_ID` and
//! `_SECRET_ACCESS_KEY`. Its trash must hold nothing of another prefix,
//! since the purge acts on the whole trash.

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

use std::time::{Duration, SystemTime};

use bytes::Bytes;
use fakes::{E8_IN_USE, E8_OBSOLETE, LfsScratch, build_e8_of};
use gluono::backends::{
    Backend, ObjectBody, ObjectKey, Oid, RepositoryPrefix, S3Backend, S3Provider,
    list_every_object, object_key, objects_list_prefix, trash_list_prefix,
};
use gluono::config::{S3Address, Secret, StorageKey};
use gluono::lfs::{LfsCleanupInput, LfsCleanupPlan, LfsObjectMove, LfsTrash, LfsUsage};
use gluono::system::GitOperator;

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
    };
    let key = StorageKey {
        name: "glu010-test".to_owned(),
        access_key_id: variable("ACCESS_KEY_ID"),
        secret_access_key: Secret::new(variable("SECRET_ACCESS_KEY")),
    };
    S3Backend::new(&address, &key).unwrap()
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
#[ignore = "needs an S3 storage: packaging/lab/trash_check.sh"]
fn a_clean_a_restore_and_the_purge_on_an_s3_storage() {
    let mut scratch = LfsScratch::new().expect("git is not on the PATH");
    let account = format!("glu010-{:08x}", getrandom::u32().unwrap());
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
        let backend = s3_backend();
        let foreign: Vec<ObjectKey> = list_every_object(&backend, "_trash/")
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
        let before = listing(&backend, &prefix).await;
        assert_eq!(before.len(), 12, "{before:?}");
        let objects = list_every_object(&backend, &objects_list_prefix(&prefix))
            .await
            .unwrap();
        let input = LfsCleanupInput {
            prefix: &prefix,
            listing: &objects,
            usage: &usage,
        };
        let now = SystemTime::now();
        let young = LfsCleanupPlan::new(&[input], now + Duration::from_secs(7 * DAY - 3600));
        assert!(young.is_empty(), "{young:?}");
        let plan = LfsCleanupPlan::new(&[input], now + Duration::from_secs(8 * DAY));
        let mut expected: Vec<Oid> = E8_OBSOLETE
            .iter()
            .map(|name| Oid::parse(&scratch.oid(name)).unwrap())
            .collect();
        expected.sort();
        assert_eq!(planned(&plan), expected);

        let trash = LfsTrash::new(&backend);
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
        let kept = trash
            .purge(entered_at + Duration::from_secs(29 * DAY))
            .await
            .unwrap();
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
        assert_eq!(listing(&backend, &prefix).await, before);

        let objects = list_every_object(&backend, &objects_list_prefix(&prefix))
            .await
            .unwrap();
        let input = LfsCleanupInput {
            prefix: &prefix,
            listing: &objects,
            usage: &usage,
        };
        let plan = LfsCleanupPlan::new(&[input], SystemTime::now() + Duration::from_secs(8 * DAY));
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
        let purged = trash
            .purge(entered_at + Duration::from_secs(30 * DAY))
            .await
            .unwrap();
        assert_eq!(purged.deleted.len(), 3, "{purged:?}");
        assert!(trash.entries(&prefix).await.unwrap().is_empty());
        let left = listing(&backend, &prefix).await;
        assert_eq!(left.len(), 9, "{left:?}");
        for (key, _) in left {
            backend
                .delete(&ObjectKey::parse(&key).unwrap())
                .await
                .unwrap();
        }
        assert!(listing(&backend, &prefix).await.is_empty());
    });
}
