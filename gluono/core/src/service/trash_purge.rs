//! The purge of each storage's trash, run by the service at its start and
//! every 24 hours on the storages of the configuration at that moment.
//! Each object of the trash a local clone of this machine uses goes back to
//! its key first. A purge cut by the stop leaves the objects it did not
//! reach for the next pass.

use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use crate::backends::{Backend, Oid, RepositoryPrefix};
use crate::config::ConfigDocument;
use crate::constants::SERVICE_LOG_OID_LENGTH;
use crate::errors::RefusalCode;
use crate::lfs::{LfsPurgeReport, LfsTrash, local_clones_of, read_in_use};
use crate::service::server::ServiceContext;
use crate::service::service_log::error_chain;

/// Returns the log line of an object moved back out of the trash.
pub(super) fn take_back_line(storage: &str, prefix: &RepositoryPrefix, oid: &Oid) -> String {
    let short = oid
        .as_str()
        .get(..SERVICE_LOG_OID_LENGTH)
        .unwrap_or_default();
    format!("take back {storage} {} {short}", prefix.as_str())
}

/// Purges each storage's trash at once and after each interval, until the
/// stop future ends. A purge still running at the stop is cut.
///
/// # Arguments
///
/// * `interval` - The time between the end of a pass and the next one.
/// * `clock` - Returns the moment each pass counts the 30 days to.
pub(super) async fn run_trash_purges<C, F>(
    context: &ServiceContext,
    interval: Duration,
    clock: C,
    stop: F,
) where
    C: Fn() -> SystemTime,
    F: Future<Output = ()>,
{
    tokio::select! {
        () = purge_every_interval(context, interval, clock) => {}
        () = stop => {}
    }
}

/// Runs a pass, waits the interval, and runs the next, without end.
async fn purge_every_interval<C>(context: &ServiceContext, interval: Duration, clock: C)
where
    C: Fn() -> SystemTime,
{
    loop {
        purge_each_storage(context, clock()).await;
        tokio::time::sleep(interval).await;
    }
}

/// Purges the trash of each storage of the configuration, one after
/// another, and writes one log line for each. A storage that fails leaves
/// the others to go on.
async fn purge_each_storage(context: &ServiceContext, now: SystemTime) {
    let config = context.config.current().await;
    if let Err(failure) = config.machine_key() {
        context.log.write(&format!("purge failure {failure}"));
        return;
    }
    for (name, backend) in config.storages() {
        let line = match backend {
            Err(refusal) if refusal.code() == RefusalCode::StorageKindUnknown => continue,
            Err(refusal) => format!("purge {name} failure {}", refusal.code().as_str()),
            Ok(backend) => purge_storage(context, &config.document, name, backend, now).await,
        };
        context.log.write(&line);
    }
}

/// Reads what the local clones of a storage use, lists its trash once,
/// moves back what they use, and purges the rest. Returns the storage's log
/// line, after one line for each object moved back.
async fn purge_storage(
    context: &ServiceContext,
    document: &Arc<ConfigDocument>,
    name: &str,
    backend: &Arc<dyn Backend>,
    now: SystemTime,
) -> String {
    let git = context.git.clone();
    let named_port = context.named_port;
    let reading = Arc::clone(document);
    let storage = name.to_owned();
    let in_use = match tokio::task::spawn_blocking(move || {
        read_in_use(&git, &local_clones_of(&reading, named_port, &storage))
    })
    .await
    {
        Ok(in_use) => in_use,
        Err(error) => return format!("purge {name} failure {}", error_chain(&error)),
    };
    let trash = LfsTrash::new(backend.as_ref());
    let listing = match trash.listing().await {
        Ok(listing) => listing,
        Err(error) => return format!("purge {name} failure {}", error_chain(&error)),
    };
    let report = trash.purge(&listing, &in_use, now).await;
    for entry in &report.taken_back {
        context
            .log
            .write(&take_back_line(name, &entry.prefix, &entry.oid));
    }
    report_line(name, &report)
}

/// Returns the log line of a storage's purge: the objects deleted and
/// kept, and the first failed delete's cause.
fn report_line(name: &str, report: &LfsPurgeReport) -> String {
    let mut line = format!(
        "purge {name} deleted {} kept {}",
        report.deleted.len(),
        report.kept + report.unread
    );
    let first_failure = report
        .failed
        .first()
        .map(|(_, error)| error_chain(error))
        .or_else(|| {
            report
                .take_back_failed
                .first()
                .map(|(_, error)| error_chain(error))
        });
    if let Some(cause) = first_failure {
        line.push_str(&format!(" failed {}: {cause}", report.failure_count()));
    }
    line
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
    use std::path::Path;
    use std::sync::atomic::{AtomicU32, Ordering};

    use bytes::Bytes;
    use tokio::sync::oneshot;

    use super::*;

    use crate::backends::{
        Backend, DirectoryBackend, ObjectBody, ObjectKey, Oid, RepositoryPrefix, trash_key,
    };
    use crate::config::UnknownFields;
    use crate::config::{
        ConfigDocument, DirectoryAddress, SecretsDocument, Storage, StorageAddress,
    };
    use crate::service::service_config::ServiceConfigSource;
    use crate::service::service_log::ServiceLog;
    use crate::system::GitOperator;

    const DAY: u64 = 86_400;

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

    fn write_config(config_root: &Path, storages: Vec<Storage>) {
        std::fs::create_dir_all(config_root).unwrap();
        let document = ConfigDocument {
            storages,
            ..ConfigDocument::default()
        };
        let secrets = SecretsDocument::for_new_machine().unwrap();
        std::fs::write(
            config_root.join("config.json"),
            serde_json::to_string_pretty(&document).unwrap(),
        )
        .unwrap();
        std::fs::write(
            config_root.join("secrets.json"),
            serde_json::to_string_pretty(&secrets).unwrap(),
        )
        .unwrap();
    }

    fn trashed(n: u8) -> ObjectKey {
        let prefix = RepositoryPrefix::new("acme", "atlas").unwrap();
        trash_key(&prefix, &Oid::parse(&format!("{n:064x}")).unwrap())
    }

    /// Returns a directory storage under the scratch directory with one
    /// object in its trash, and the moment the object entered it.
    async fn storage_with_trash(root: &Path) -> (DirectoryBackend, SystemTime) {
        std::fs::create_dir_all(root).unwrap();
        let storage = DirectoryBackend::new(root);
        storage
            .put(
                &trashed(1),
                ObjectBody::from_bytes(Bytes::from_static(b"one")),
            )
            .await
            .unwrap();
        let entered_at = storage.stat(&trashed(1)).await.unwrap().stored_at;
        (storage, entered_at)
    }

    #[tokio::test]
    async fn each_pass_purges_the_storages_of_its_moment_at_its_clock_until_the_stop() {
        let scratch = tempfile::tempdir().unwrap();
        let (nas, entered_at) = storage_with_trash(&scratch.path().join("nas")).await;
        let (later, _) = storage_with_trash(&scratch.path().join("later")).await;
        let config_root = scratch.path().join("config");
        let gone = directory_storage("lab-gone", &scratch.path().join("gone"));
        let first = vec![
            gone.clone(),
            directory_storage("lab-nas", &scratch.path().join("nas")),
        ];
        write_config(&config_root, first.clone());
        let (log, mut lines) = ServiceLog::to_channel();
        let context = ServiceContext {
            port: 0,
            named_port: 0,
            git: GitOperator::new(None),
            config: ServiceConfigSource::new(&config_root),
            log,
        };
        // Each pass reads the clock before the configuration, so the second
        // pass is the first to see the storage added here.
        let passes = AtomicU32::new(0);
        let clock = || {
            let pass = passes.fetch_add(1, Ordering::SeqCst);
            if pass == 1 {
                let mut second = first.clone();
                second.push(directory_storage(
                    "lab-later",
                    &scratch.path().join("later"),
                ));
                write_config(&config_root, second);
            }
            let days = if pass == 0 { 29 } else { 31 };
            entered_at + Duration::from_secs(days * DAY)
        };
        let (stop, stopped) = oneshot::channel::<()>();
        let purging = run_trash_purges(&context, Duration::ZERO, clock, async {
            let _ = stopped.await;
        });
        let watched = async {
            let mut seen = Vec::new();
            for _ in 0..5 {
                seen.push(lines.next().await.unwrap());
            }
            let _ = stop.send(());
            seen
        };
        let ((), seen) = tokio::join!(purging, watched);
        assert!(seen[0].starts_with("purge lab-gone failure "), "{seen:?}");
        assert_eq!(seen[1], "purge lab-nas deleted 0 kept 1", "{seen:?}");
        assert!(seen[2].starts_with("purge lab-gone failure "), "{seen:?}");
        assert_eq!(seen[3], "purge lab-later deleted 1 kept 0", "{seen:?}");
        assert_eq!(seen[4], "purge lab-nas deleted 1 kept 0", "{seen:?}");
        assert!(nas.stat(&trashed(1)).await.is_err());
        assert!(later.stat(&trashed(1)).await.is_err());
    }
}
