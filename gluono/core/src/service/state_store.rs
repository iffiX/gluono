//! The holder of the state document: what the service holds behind a lock,
//! the document composed whole after each change and sent to every stream,
//! and the jobs, each an owned task that stops with the service.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use tokio::sync::watch;
use tokio::task::{AbortHandle, JoinSet};

use crate::config::ConfigReader;
use crate::constants::{CONFIG_FILE_NAME, CONTROL_CONFIG_POLL_INTERVAL, SECRETS_FILE_NAME};
use crate::git_setup::AccountSetup;
use crate::lfs::{LfsState, is_download_unfinished};
use crate::platforms::Platform;
use crate::service::service_log::ServiceLog;
use crate::service::state::{ControlInputs, ControlState, compose_state};
use crate::service::state_model::ControlModel;
use crate::sites::{SiteAddressBook, SiteCache, read_folder_lfs_state};
use crate::system::{GitLfsOperator, GitOperator};

/// Returns a lock's guard, the guard of a poisoned lock among them. No code
/// that holds the model panics.
pub(super) fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The modification time and the size of a file, `None` for a missing one.
type FileStamp = Option<(SystemTime, u64)>;

/// Returns a file's modification time and size.
fn file_stamp(path: &Path) -> FileStamp {
    let metadata = fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

/// What the actions and the jobs of the page work with.
pub(super) struct ControlEnvironment {
    /// The configuration root.
    pub(super) config_root: PathBuf,
    /// The cache root.
    pub(super) cache_root: PathBuf,
    /// The port the service listens on.
    pub(super) port: u16,
    /// The port repositories name. A repository's address is Gluono's by it.
    pub(super) named_port: u16,
    /// The platform, which creates the secrets file owner-only.
    pub(super) platform: Arc<dyn Platform>,
    /// The git Gluono runs.
    pub(super) git: GitOperator,
    /// The git-lfs Gluono runs.
    pub(super) git_lfs: GitLfsOperator,
    /// The base addresses of a test's fake site, under `--dev` alone.
    pub(super) site_addresses: Option<SiteAddressBook>,
    /// Whether the service runs under `--dev`, which registers nothing.
    pub(super) is_dev: bool,
    /// What an init sets up for this account, and what writes Gluono's git
    /// configuration file again after a site is added.
    pub(super) account_setup: Option<AccountSetup>,
    /// The person's `known_hosts`, read when an SFTP storage is added.
    pub(super) known_hosts: Option<PathBuf>,
}

/// The state document's holder.
pub(super) struct ControlStore {
    /// What the actions and the jobs work with.
    pub(super) environment: ControlEnvironment,
    /// The log.
    pub(super) log: ServiceLog,
    model: Mutex<ControlModel>,
    published: watch::Sender<Option<Arc<str>>>,
    /// The last document composed, with its revision 0, and its revision.
    /// It is held from a compose to its send, so documents are sent in the
    /// order they were composed.
    last: Mutex<(String, u64)>,
    stamps: Mutex<[FileStamp; 2]>,
    jobs: Mutex<JoinSet<()>>,
    sign_in: Mutex<Option<AbortHandle>>,
    is_stopping: Arc<AtomicBool>,
    is_refreshed: AtomicBool,
}

impl ControlStore {
    /// Returns the store with the cached answers of the sites, composes the
    /// first document, and starts the watch of the configuration files.
    pub(super) async fn start(environment: ControlEnvironment, log: ServiceLog) -> Arc<Self> {
        let (published, _) = watch::channel(None);
        let store = Arc::new(Self {
            environment,
            log,
            model: Mutex::new(ControlModel::default()),
            published,
            last: Mutex::new((String::new(), 0)),
            stamps: Mutex::new([None, None]),
            jobs: Mutex::new(JoinSet::new()),
            sign_in: Mutex::new(None),
            is_stopping: Arc::new(AtomicBool::new(false)),
            is_refreshed: AtomicBool::new(false),
        });
        let seeding = Arc::clone(&store);
        // A failed seed leaves the sites empty until a refresh.
        let _ = tokio::task::spawn_blocking(move || {
            seeding.seed_from_cache();
            seeding.publish_blocking();
        })
        .await;
        let watching = Arc::clone(&store);
        store.spawn(async move { watching.watch_config().await });
        store
    }

    /// Changes what the service holds. The change is published by
    /// [`ControlStore::publish`].
    pub(super) fn change<R>(&self, change: impl FnOnce(&mut ControlModel) -> R) -> R {
        change(&mut locked(&self.model))
    }

    /// Composes the document and sends it to every stream when it differs
    /// from the last one.
    pub(super) async fn publish(self: &Arc<Self>) {
        let store = Arc::clone(self);
        // A compose that could not run keeps the last document.
        let _ = tokio::task::spawn_blocking(move || store.publish_blocking()).await;
    }

    /// Composes the document on the calling thread and sends it to every
    /// stream when it differs from the last one. A configuration that
    /// cannot be read keeps the last document.
    pub(super) fn publish_blocking(&self) {
        if self.is_stopping.load(Ordering::SeqCst) {
            return;
        }
        let environment = &self.environment;
        *locked(&self.stamps) = self.current_stamps();
        let reader = ConfigReader::new(&environment.config_root);
        let (Ok(Some(document)), Ok(Some(secrets))) =
            (reader.read_document(), reader.read_secrets())
        else {
            return;
        };
        let local_states: BTreeMap<PathBuf, Option<LfsState>> = document
            .repositories
            .iter()
            .filter(|record| record.folder.is_dir())
            .map(|record| {
                let state = read_folder_lfs_state(
                    &environment.git,
                    &environment.cache_root,
                    &record.folder,
                    Some((&record.host, &record.name)),
                    environment.named_port,
                )
                .ok()
                .flatten();
                (record.folder.clone(), state)
            })
            .collect();
        let unfinished_folders: BTreeSet<PathBuf> = local_states
            .keys()
            .filter(|folder| is_download_unfinished(folder))
            .cloned()
            .collect();
        let mut last = locked(&self.last);
        let state = {
            let model = locked(&self.model);
            compose_state(&ControlInputs {
                document: &document,
                secrets: &secrets,
                model: &model,
                local_states: &local_states,
                unfinished_folders: &unfinished_folders,
                config_dir: &environment.config_root,
                port: environment.port,
            })
        };
        let Ok(body) = serde_json::to_string(&state) else {
            return;
        };
        if body == last.0 {
            return;
        }
        let revision = last.1 + 1;
        let Ok(text) = serde_json::to_string(&ControlState { revision, ..state }) else {
            return;
        };
        *last = (body, revision);
        self.published.send_replace(Some(Arc::from(text)));
    }

    /// Returns the last document, as JSON text.
    pub(super) fn document(&self) -> Option<Arc<str>> {
        self.published.borrow().clone()
    }

    /// Returns a receiver of every document from now on. `None` ends the
    /// stream.
    pub(super) fn subscribe(&self) -> watch::Receiver<Option<Arc<str>>> {
        self.published.subscribe()
    }

    /// Returns whether this is the first call. The first request of the page
    /// starts the first refresh.
    pub(super) fn is_first_request(&self) -> bool {
        !self.is_refreshed.swap(true, Ordering::SeqCst)
    }

    /// Returns the flag that is set when the service stops. A clone in
    /// progress stops on it.
    pub(super) fn stopping_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.is_stopping)
    }

    /// Runs a job as an owned task. Jobs that ended are reaped first.
    pub(super) fn spawn(&self, job: impl Future<Output = ()> + Send + 'static) -> AbortHandle {
        let mut jobs = locked(&self.jobs);
        while jobs.try_join_next().is_some() {}
        jobs.spawn(job)
    }

    /// Records the sign-in job, so a cancel stops it.
    pub(super) fn set_sign_in_job(&self, job: Option<AbortHandle>) {
        if let Some(old) = std::mem::replace(&mut *locked(&self.sign_in), job) {
            old.abort();
        }
    }

    /// Ends every stream, so a stopping server has no open answer.
    pub(super) fn end_streams(&self) {
        self.is_stopping.store(true, Ordering::SeqCst);
        self.published.send_replace(None);
    }

    /// Stops every job and waits for each one to end.
    pub(super) async fn stop_jobs(&self) {
        self.is_stopping.store(true, Ordering::SeqCst);
        let mut jobs = std::mem::take(&mut *locked(&self.jobs));
        jobs.abort_all();
        while jobs.join_next().await.is_some() {}
    }

    /// Reads the cached answer of each site into what the service holds.
    fn seed_from_cache(&self) {
        let reader = ConfigReader::new(&self.environment.config_root);
        let Ok(Some(document)) = reader.read_document() else {
            return;
        };
        let cache = SiteCache::new(&self.environment.cache_root);
        let mut model = locked(&self.model);
        for site in &document.sites {
            if let Some(cached) = cache
                .read(&site.host)
                .filter(|cached| cached.account == site.account)
            {
                let held = model.sites.entry(site.host.clone()).or_default();
                held.repositories = cached.repositories;
                held.fetched_at = Some(cached.fetched_at);
            }
        }
    }

    /// Returns the stamps of `config.json` and `secrets.json`.
    fn current_stamps(&self) -> [FileStamp; 2] {
        let root = &self.environment.config_root;
        [
            file_stamp(&root.join(CONFIG_FILE_NAME)),
            file_stamp(&root.join(SECRETS_FILE_NAME)),
        ]
    }

    /// Publishes the document again each time a configuration file changes.
    async fn watch_config(self: Arc<Self>) {
        loop {
            tokio::time::sleep(CONTROL_CONFIG_POLL_INTERVAL).await;
            let store = Arc::clone(&self);
            let is_changed = tokio::task::spawn_blocking(move || {
                store.current_stamps() != *locked(&store.stamps)
            })
            .await
            .unwrap_or(false);
            if is_changed {
                self.publish().await;
            }
        }
    }
}
