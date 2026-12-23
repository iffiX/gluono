//! The holder of the state document: what the service holds behind a lock,
//! the document composed whole after each change and sent to every stream,
//! and the jobs, each an owned task that stops with the service.

use std::collections::BTreeMap;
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
use crate::control::service_log::ServiceLog;
use crate::control::state::{ControlInputs, compose_state};
use crate::control::state_model::ControlModel;
use crate::lfs::LfsState;
use crate::platforms::Platform;
use crate::sites::{SiteAddresses, SiteCache};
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
    /// The service's port.
    pub(super) port: u16,
    /// The platform, which creates the secrets file owner-only.
    pub(super) platform: Arc<dyn Platform>,
    /// The git Gluono runs.
    pub(super) git: GitOperator,
    /// The git-lfs Gluono runs.
    pub(super) git_lfs: GitLfsOperator,
    /// The base addresses of a test's fake site, under `--dev` alone.
    pub(super) site_addresses: Option<SiteAddresses>,
}

/// The state document's holder.
pub(super) struct ControlStore {
    /// What the actions and the jobs work with.
    pub(super) environment: ControlEnvironment,
    /// The log.
    pub(super) log: ServiceLog,
    model: Mutex<ControlModel>,
    published: watch::Sender<Option<Arc<str>>>,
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
                let state = LfsState::read_folder(&record.folder, environment.port).ok();
                (record.folder.clone(), state)
            })
            .collect();
        let text = {
            let model = locked(&self.model);
            let state = compose_state(&ControlInputs {
                document: &document,
                secrets: &secrets,
                model: &model,
                local_states: &local_states,
                config_dir: &environment.config_root,
                port: environment.port,
            });
            serde_json::to_string(&state)
        };
        let Ok(text) = text else {
            return;
        };
        self.published.send_if_modified(|current| {
            if current.as_deref() == Some(text.as_str()) {
                return false;
            }
            *current = Some(Arc::from(text));
            true
        });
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
