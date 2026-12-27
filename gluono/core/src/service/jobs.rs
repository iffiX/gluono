//! The jobs of the page: the two refreshes, the probe of this machine's
//! programs, a sign-in, a clone, a configure with its conversion and push,
//! the plan of a clean and its moves, the reading of a trash and its
//! emptying, and the update check. A `start_`
//! function writes its job into what the service holds and publishes it
//! before the job runs, and drops a request for a job that runs.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use tokio::task::JoinSet;

use crate::backends::{
    GoogleClient, GoogleEndpoints, GoogleOauth, google_drive_account, google_drive_key_again,
    list_every_object, open_backend,
};
use crate::config::{
    ConfigDocument, MachineConfig, ServicePorts, Site as SiteEntry, SiteKind, Storage,
    StorageAddress, StorageKey,
};
use crate::config::{ConfigReader, ConfigWriter};
use crate::constants::{
    CONTROL_PROGRESS_INTERVAL, GIT_SETUP_FILE_NAME, GITHUB_API_ADDRESS, GLUONO_VERSION,
    STORAGE_PROBE_TIMEOUT,
};
use crate::errors::{
    LfsConfigureError, Refusal, RepositoryLfsError, SiteRequestError, SiteTokenError,
};
use crate::git_setup::{GitConfigApplier, InitPlan, credential_helpers_for, site_helper_settings};
use crate::lfs::{
    LfsAttributeFiles, LfsConfigureApplier, LfsConfigureLeftover, LfsConfigurePlan, LfsObjectMove,
    LfsTrash, count_pattern_matches, is_gluono_identity, local_clones_of, plan_storage_clean,
    read_clean_usages, read_folder_storage, read_storage_figures, scan_suggestions, shown_address,
};
use crate::lfs::{list_clean, list_trash, read_in_use};
use crate::service::configure_progress::ConfigureProgress;
use crate::service::failure_codes::{
    clone_refusal, config_refusal, git_refusal, lfs_refusal, setup_refusal, site_request_refusal,
    site_token_refusal, storage_refusal, usage_refusal,
};
use crate::service::service_log::error_chain;
use crate::service::start_at_login::read_start_at_login;
use crate::service::state_model::PurgeModel;
use crate::service::state_model::{
    CleanModel, HelperOwner, JobKind, JobStep, RepositoryModel, SignInModel, SignInTarget,
    repository_key,
};
use crate::service::state_store::{ControlEnvironment, ControlStore};
use crate::service::trash_purge::take_back_line;
use crate::service::update_check::{is_newer_version, latest_release};
use crate::sites::{
    RepositoryCloneEvent, RepositoryCloneStep, RepositoryCloned, SiteState, add_site,
    clone_repository, continue_clone, fetch_site, https_clone_address, list_repositories,
    site_kind_host, site_of, site_of_sign_in, site_state,
};
use crate::system::GitProgram;

/// Returns the seconds since the Unix epoch.
fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Writes a job's failure to the log, and returns it.
fn logged(store: &ControlStore, refusal: Refusal) -> Refusal {
    store
        .log
        .write(&format!("failure {}", refusal.code().as_str()));
    refusal
}

/// Reads this machine's two files on a blocking thread, creating the ones a
/// new machine lacks.
///
/// # Errors
///
/// Returns the [`Refusal`] of a file that cannot be read or written.
pub(super) async fn read_machine(store: &Arc<ControlStore>) -> Result<MachineConfig, Refusal> {
    let store = Arc::clone(store);
    tokio::task::spawn_blocking(move || {
        let environment = &store.environment;
        let reader = ConfigReader::new(&environment.config_root);
        let writer = ConfigWriter::new(&environment.config_root, environment.platform.as_ref());
        MachineConfig::open(&reader, &writer).map_err(|error| config_refusal(&error))
    })
    .await
    .map_err(|_| Refusal::service_config_unreadable())?
}

/// Starts the first refresh of the page: this machine's programs, the
/// sites and the storages.
pub(super) async fn start_first_refresh(store: &Arc<ControlStore>) {
    start_machine_probe(store);
    if let Ok(machine) = read_machine(store).await {
        start_refresh_repositories(store, &machine).await;
        start_refresh_storages(store, &machine).await;
    }
}

/// Starts the probe of git, git-lfs and the credential helper git runs for
/// the service.
pub(super) fn start_machine_probe(store: &Arc<ControlStore>) {
    let probing = Arc::clone(store);
    store.spawn(async move {
        let reading = Arc::clone(&probing);
        let probed = tokio::task::spawn_blocking(move || {
            let environment = &reading.environment;
            (
                environment.git.version().ok(),
                environment.git_lfs.version().ok(),
                helper_owner(environment),
                read_start_at_login(environment.platform.as_ref(), environment.is_dev)
                    .unwrap_or(false),
                read_init_plan(&reading),
            )
        })
        .await;
        if let Ok((git, git_lfs, helper, is_start_at_login, plan)) = probed {
            probing.change(|model| {
                model.machine.git = git;
                model.machine.git_lfs = git_lfs;
                model.machine.credential_helper = helper;
                model.machine.is_start_at_login = is_start_at_login;
                model.machine.init_plan = plan.ok().flatten();
            });
            probing.publish().await;
        }
    });
}

/// Reads what an init changes for this account, with the sites, the ports
/// and the start at login of `config.json`. `Ok(None)` when the service has
/// no setup. A failure is logged as well.
///
/// # Errors
///
/// Returns the refusal of a configuration or a place that cannot be read.
fn read_init_plan(store: &ControlStore) -> Result<Option<InitPlan>, Refusal> {
    let environment = &store.environment;
    let Some(setup) = &environment.account_setup else {
        return Ok(None);
    };
    let read = ConfigReader::new(&environment.config_root)
        .read_document()
        .map_err(|error| config_refusal(&error))
        .and_then(|document| {
            let document = document.unwrap_or_default();
            setup
                .read_init_plan(
                    environment.platform.as_ref(),
                    &document.sites,
                    ServicePorts {
                        named: environment.named_port,
                        own: environment.port,
                    },
                    document.is_start_at_login,
                )
                .map_err(|error| {
                    store.log.write(&format!("failure {}", error_chain(&error)));
                    setup_refusal(&error)
                })
        });
    read.map(Some)
}

/// Starts the init of this account: it reads the plan again and applies it
/// when it is the plan of the document, then reads the machine again. A
/// plan that changed since the document is put in the document, and
/// nothing is applied. It is dropped while an init runs.
///
/// # Errors
///
/// * A [`Refusal`] with the code `program_unavailable` when git or git-lfs
///   does not run, which the machine's init records as well.
/// * A [`Refusal`] with the code `action_invalid` when the service has no
///   setup to apply.
pub(super) async fn start_init(store: &Arc<ControlStore>) -> Result<(), Refusal> {
    let Some(setup) = store.environment.account_setup.clone() else {
        return Err(Refusal::action_invalid("init"));
    };
    let started = store.change(|model| {
        let machine = &mut model.machine;
        if machine.init_job.is_some() {
            return Ok(false);
        }
        machine.init_failure = None;
        let missing = [
            (GitProgram::Git, machine.git.is_none()),
            (GitProgram::GitLfs, machine.git_lfs.is_none()),
        ]
        .into_iter()
        .find(|(_, is_missing)| *is_missing);
        if let Some((program, _)) = missing {
            let refusal = Refusal::program_unavailable(program.name());
            machine.init_failure = Some(refusal.clone());
            return Err(refusal);
        }
        machine.init_job = Some(JobKind::Init);
        Ok(true)
    });
    let is_started = match started {
        Ok(is_started) => is_started,
        Err(refusal) => {
            store.publish().await;
            return Err(refusal);
        }
    };
    if !is_started {
        return Ok(());
    }
    store.publish().await;
    let initializing = Arc::clone(store);
    store.spawn(async move {
        let applying = Arc::clone(&initializing);
        let applied = tokio::task::spawn_blocking(move || {
            let read = read_init_plan(&applying)?;
            let shown = applying.change(|model| model.machine.init_plan.clone());
            let (Some(plan), Some(shown)) = (read, shown) else {
                return Ok(None);
            };
            if plan.changes != shown.changes {
                return Ok(Some(plan));
            }
            setup
                .apply_init(applying.environment.platform.as_ref(), &plan)
                .map_err(|error| {
                    applying
                        .log
                        .write(&format!("failure {}", error_chain(&error)));
                    setup_refusal(&error)
                })?;
            read_init_plan(&applying)
        })
        .await
        .unwrap_or_else(|_| Err(Refusal::action_invalid("init")));
        initializing.change(|model| {
            let machine = &mut model.machine;
            machine.init_job = None;
            match applied {
                Ok(plan) => {
                    if plan.is_some() {
                        machine.init_plan = plan;
                    }
                }
                Err(refusal) => machine.init_failure = Some(refusal),
            }
        });
        initializing.publish().await;
        start_machine_probe(&initializing);
    });
    Ok(())
}

/// Returns whose credential helper git runs for the service's address:
/// Gluono's when the one helper left is from Gluono's git configuration
/// file, as `gluono settings show` tells it. `None` when git's configuration cannot
/// be read.
fn helper_owner(environment: &ControlEnvironment) -> Option<HelperOwner> {
    let url = format!("http://127.0.0.1:{}", environment.port);
    let gluono_config = environment.config_root.join(GIT_SETUP_FILE_NAME);
    let gluono_config_text = environment.platform.git_path_text(&gluono_config)?;
    let origin =
        GitConfigApplier::new(PathBuf::new(), gluono_config, &gluono_config_text).gluono_origin();
    if environment.git.credential_helpers(&url).ok()?.is_empty() {
        return Some(HelperOwner::Unset);
    }
    let entries = environment.git.global_config_entries().ok()?;
    Some(match credential_helpers_for(&entries, &url).as_slice() {
        [] => HelperOwner::Unset,
        [helper] if helper.origin == origin => HelperOwner::Gluono,
        _ => HelperOwner::Other,
    })
}

/// Starts the refresh of every site: its repositories fetched again, and
/// each local clone's files read again. A site whose sign-in expired is
/// skipped: it keeps the list it last read and gets no request. It is
/// dropped while one runs.
pub(super) async fn start_refresh_repositories(store: &Arc<ControlStore>, machine: &MachineConfig) {
    let document = &machine.document;
    let signed_in: Vec<SiteEntry> = document
        .sites
        .iter()
        .filter(|site| site_state(&machine.secrets, site) == SiteState::Ok)
        .cloned()
        .collect();
    let is_started = store.change(|model| {
        if model.sites.values().any(|site| site.job.is_some()) {
            return false;
        }
        for site in &document.sites {
            let held = model.sites.entry(site.host.clone()).or_default();
            held.failure = None;
        }
        for site in &signed_in {
            let held = model.sites.entry(site.host.clone()).or_default();
            held.job = Some(JobKind::Refresh);
        }
        for held in model.repositories.values_mut() {
            held.failure = None;
        }
        true
    });
    if !is_started {
        return;
    }
    store.publish().await;
    let refreshing = Arc::clone(store);
    let document = document.clone();
    store.spawn(async move {
        refresh_sites(&refreshing, &document, &signed_in).await;
        read_local_clones(&refreshing, &document).await;
        refreshing.publish().await;
    });
}

/// Fetches each signed-in site again, one after another. A site whose
/// sign-in expires in its fetch keeps the list it last read.
async fn refresh_sites(store: &Arc<ControlStore>, document: &ConfigDocument, sites: &[SiteEntry]) {
    let environment = &store.environment;
    for site in sites {
        let local_folders: Vec<(String, PathBuf)> = document
            .repositories
            .iter()
            .filter(|record| record.host == site.host && record.folder.is_dir())
            .map(|record| (record.name.clone(), record.folder.clone()))
            .collect();
        let fetched = match site_of(site.kind, environment.site_addresses.as_ref()) {
            Ok(implementation) => {
                fetch_site(
                    &environment.git,
                    &environment.config_root,
                    &environment.cache_root,
                    environment.platform.as_ref(),
                    site,
                    implementation,
                    &local_folders,
                    environment.named_port,
                )
                .await
            }
            Err(error) => Err(SiteTokenError::from(SiteRequestError::from(error))),
        };
        let listing = {
            let cache_root = environment.cache_root.clone();
            let site = site.clone();
            let folders = document.repositories.clone();
            let port = environment.named_port;
            let git = environment.git.clone();
            tokio::task::spawn_blocking(move || {
                list_repositories(&git, &cache_root, &site, fetched, &folders, port)
            })
            .await
        };
        store.change(|model| {
            let held = model.sites.entry(site.host.clone()).or_default();
            held.job = None;
            match listing {
                Ok(listing) if listing.state == SiteState::SignInExpired => {
                    if let Some(failure) = &listing.failure {
                        logged(
                            store,
                            site_token_refusal(site.kind, &environment.config_root, failure),
                        );
                    }
                }
                Ok(listing) => {
                    held.failure = listing.failure.as_ref().map(|failure| {
                        logged(
                            store,
                            site_token_refusal(site.kind, &environment.config_root, failure),
                        )
                    });
                    held.fetched_at = listing.fetched_at;
                    held.repositories = listing
                        .repositories
                        .into_iter()
                        .map(|repository| crate::sites::CachedRepository {
                            name: repository.name,
                            is_public: repository.is_public,
                            is_lfs_check_on: repository.is_lfs_check_on,
                            lfs_state: repository.lfs_state,
                            revision: None,
                        })
                        .collect();
                }
                Err(_) => held.failure = Some(Refusal::site_unreachable(&site.host)),
            }
        });
        store.publish().await;
    }
}

/// Reads again what each tracked pattern of each local clone matches, and
/// the suggestion of a clone with no LFS.
pub(super) async fn read_local_clones(store: &Arc<ControlStore>, document: &ConfigDocument) {
    for record in &document.repositories {
        read_local_clone(store, &record.host, &record.name, &record.folder).await;
    }
}

/// Reads again what each tracked pattern of a local clone matches, its
/// suggestion, whose identity a configure's commits carry, and the LFS
/// addresses a configure to a storage removes or replaces.
pub(super) async fn read_local_clone(
    store: &Arc<ControlStore>,
    host: &str,
    full_name: &str,
    folder: &Path,
) {
    let reading = Arc::clone(store);
    let folder = folder.to_path_buf();
    let read = tokio::task::spawn_blocking(move || {
        let environment = &reading.environment;
        if !folder.is_dir() {
            return None;
        }
        let git = &environment.git;
        let files = LfsAttributeFiles::read(git, &folder).ok()?;
        let committed = LfsConfigureApplier::new(git, &folder)
            .ok()
            .and_then(|applier| applier.committed_files().ok());
        Some(RepositoryModel {
            matches: count_pattern_matches(git, &folder, &files).unwrap_or_default(),
            suggestions: scan_suggestions(git, &folder).unwrap_or_default(),
            is_gluono_identity: is_gluono_identity(git, &folder).unwrap_or(false),
            lfs_settings: committed
                .iter()
                .flat_map(|committed| &committed.address_settings)
                .filter(|setting| setting.is_local())
                .map(|setting| (setting.key.clone(), setting.shown_value()))
                .collect(),
            leftover_files: committed
                .iter()
                .flat_map(|committed| &committed.leftover)
                .flat_map(LfsConfigureLeftover::named_files)
                .collect(),
            leftover_index_lock: committed
                .iter()
                .flat_map(|committed| &committed.leftover)
                .find_map(|leftover| leftover.index_lock_name().map(str::to_owned)),
            lfs_server: committed
                .and_then(|committed| committed.other_server_address(environment.named_port))
                .map(|address| shown_address(&address)),
            ..RepositoryModel::default()
        })
    })
    .await;
    if let Ok(Some(read)) = read {
        store.change(|model| {
            let held = model
                .repositories
                .entry(repository_key(host, full_name))
                .or_default();
            held.matches = read.matches;
            held.suggestions = read.suggestions;
            held.is_gluono_identity = read.is_gluono_identity;
            held.lfs_settings = read.lfs_settings;
            held.lfs_server = read.lfs_server;
            held.leftover_files = read.leftover_files;
            held.leftover_index_lock = read.leftover_index_lock;
        });
    }
}

/// Reads again whether a push of a local clone's branch has commits to
/// send. A folder that is gone or no clone has none.
pub(super) async fn read_push_due(
    store: &Arc<ControlStore>,
    host: &str,
    full_name: &str,
    folder: &Path,
) {
    let reading = Arc::clone(store);
    let folder = folder.to_path_buf();
    let repository = (host.to_owned(), full_name.to_owned());
    let is_push_due = tokio::task::spawn_blocking(move || {
        folder.is_dir()
            && LfsConfigureApplier::new(&reading.environment.git, &folder)
                .and_then(|applier| applier.is_push_due(Some((&repository.0, &repository.1))))
                .unwrap_or(false)
    })
    .await
    .unwrap_or(false);
    store.change(|model| {
        model
            .repositories
            .entry(repository_key(host, full_name))
            .or_default()
            .is_push_due = is_push_due;
    });
}

/// Starts the refresh of every storage: each probed and listed again, with
/// the sets of its local clones. It is dropped while one runs.
pub(super) async fn start_refresh_storages(store: &Arc<ControlStore>, machine: &MachineConfig) {
    let is_started = store.change(|model| {
        if model.storages.values().any(|storage| storage.job.is_some()) {
            return false;
        }
        for storage in &machine.document.storages {
            let held = model.storages.entry(storage.name.clone()).or_default();
            held.job = Some(JobKind::Refresh);
            held.failure = None;
        }
        true
    });
    if !is_started {
        return;
    }
    store.publish().await;
    let refreshing = Arc::clone(store);
    let machine = machine.clone();
    store.spawn(async move {
        let mut storages = JoinSet::new();
        for storage in machine.document.storages.clone() {
            let store = Arc::clone(&refreshing);
            let machine = machine.clone();
            storages.spawn(async move { refresh_storage(&store, &machine, &storage).await });
        }
        while storages.join_next().await.is_some() {}
    });
}

/// Starts the refresh of one storage, unless a job runs on it.
pub(super) async fn start_refresh_storage(store: &Arc<ControlStore>, name: &str) {
    let Ok(machine) = read_machine(store).await else {
        return;
    };
    let Ok(storage) = machine.storage(name).cloned() else {
        return;
    };
    let is_started = store.change(|model| {
        let held = model.storages.entry(storage.name.clone()).or_default();
        if held.job.is_some() {
            return false;
        }
        held.job = Some(JobKind::Refresh);
        true
    });
    if !is_started {
        return;
    }
    store.publish().await;
    let refreshing = Arc::clone(store);
    store.spawn(async move { refresh_storage(&refreshing, &machine, &storage).await });
}

/// Probes a storage, lists every object and reads the sets of its local
/// clones, then records its figures or its failure. A refresh that succeeds
/// removes the failure the last refresh wrote and no other. The refusal of a
/// press made while it ran stays.
async fn refresh_storage(store: &Arc<ControlStore>, machine: &MachineConfig, storage: &Storage) {
    let name = storage.name.as_str();
    let mut is_reachable = false;
    let probed: Result<(), Refusal> = async {
        let backend = open_backend(storage, machine.secrets.storage_key(name))
            .map_err(|error| storage_refusal(name, error))?;
        match tokio::time::timeout(STORAGE_PROBE_TIMEOUT, backend.probe()).await {
            Err(_) => return Err(Refusal::storage_unreachable(name)),
            Ok(Err(error)) => return Err(storage_refusal(name, error)),
            Ok(Ok(())) => is_reachable = true,
        }
        let listing = list_every_object(backend.as_ref(), "")
            .await
            .map_err(|error| storage_refusal(name, error))?;
        let reading = Arc::clone(store);
        let document = machine.document.clone();
        let storage_name = name.to_owned();
        let figures = tokio::task::spawn_blocking(move || {
            let environment = &reading.environment;
            read_storage_figures(
                &environment.git,
                &document,
                environment.named_port,
                &storage_name,
                &listing,
            )
        })
        .await
        .map_err(|_| Refusal::storage_unreachable(name))?;
        store.change(|model| {
            model.storages.entry(name.to_owned()).or_default().figures = Some(figures);
        });
        Ok(())
    }
    .await;
    store.change(|model| {
        let held = model.storages.entry(name.to_owned()).or_default();
        held.job = None;
        held.is_reachable = Some(is_reachable);
        match probed {
            Ok(()) => {
                if held.failure == held.refresh_failure.take() {
                    held.failure = None;
                }
            }
            Err(refusal) => {
                let refusal = logged(store, refusal);
                held.refresh_failure = Some(refusal.clone());
                held.failure = Some(refusal);
            }
        }
    });
    store.publish().await;
}

/// Starts a sign-in to a site of a kind, unless one runs.
pub(super) async fn start_sign_in(store: &Arc<ControlStore>, kind: SiteKind) {
    let is_started = store.change(|model| {
        if model
            .sign_in
            .as_ref()
            .is_some_and(|sign_in| sign_in.is_running)
        {
            return false;
        }
        model.sign_in = Some(SignInModel {
            target: SignInTarget::Site(kind),
            user_code: None,
            address: None,
            is_running: true,
            failure: None,
        });
        true
    });
    if !is_started {
        return;
    }
    store.publish().await;
    let signing = Arc::clone(store);
    let handle = store.spawn(async move {
        let signed = sign_in(&signing, kind).await;
        match signed {
            Ok(()) => {
                signing.change(|model| model.sign_in = None);
                signing.publish().await;
                if let Ok(machine) = read_machine(&signing).await {
                    start_refresh_repositories(&signing, &machine).await;
                }
            }
            Err(refusal) => {
                signing.change(|model| {
                    if let Some(sign_in) = &mut model.sign_in {
                        sign_in.is_running = false;
                        sign_in.failure = Some(logged(&signing, refusal));
                    }
                });
                signing.publish().await;
            }
        }
    });
    store.set_sign_in_job(Some(handle));
}

/// Runs a sign-in: the one-time code, the wait for the person, the account
/// and the record of the site with its token.
async fn sign_in(store: &Arc<ControlStore>, kind: SiteKind) -> Result<(), Refusal> {
    let environment = &store.environment;
    let host = site_kind_host(kind);
    let implementation = site_of(kind, environment.site_addresses.as_ref())
        .map_err(|_| Refusal::site_unreachable(host))?;
    let login = implementation
        .start_sign_in()
        .await
        .map_err(|error| site_request_refusal(kind, &error))?;
    store.change(|model| {
        if let Some(sign_in) = &mut model.sign_in {
            sign_in.user_code = Some(login.user_code.clone());
            sign_in.address = Some(login.verification_address.clone());
        }
    });
    store.publish().await;
    let grant = implementation
        .finish_sign_in(&login)
        .await
        .map_err(|error| site_request_refusal(kind, &error))?;
    let account = implementation
        .account(&grant.access_token)
        .await
        .map_err(|error| site_request_refusal(kind, &error))?;
    let recording = Arc::clone(store);
    let site = site_of_sign_in(kind, account, &grant);
    tokio::task::spawn_blocking(move || {
        let environment = &recording.environment;
        add_site(
            &environment.config_root,
            environment.platform.as_ref(),
            site,
            grant,
        )
        .map_err(|error| site_token_refusal(kind, &environment.config_root, &error))?;
        rewrite_git_setup(&recording);
        Ok(())
    })
    .await
    .map_err(|_| Refusal::site_unreachable(host))?
}

/// Writes Gluono's git configuration file again from this machine's sites,
/// when `gluono init` wrote it, and gives the service's own git Gluono's
/// credential helper for every site's HTTPS address. A file that cannot be
/// read or written is logged, and the change of the sites stands.
pub(super) fn rewrite_git_setup(store: &ControlStore) {
    let environment = &store.environment;
    let Some(setup) = &environment.account_setup else {
        return;
    };
    let rewriter = &setup.rewriter;
    let rewritten = ConfigReader::new(&environment.config_root)
        .read_document()
        .map_err(|error| error_chain(&error))
        .and_then(|document| {
            let sites = document.map(|document| document.sites).unwrap_or_default();
            environment
                .git
                .set_settings(&site_helper_settings(&sites, &rewriter.helper_command));
            rewriter
                .rewrite(
                    &sites,
                    ServicePorts {
                        named: environment.named_port,
                        own: environment.port,
                    },
                )
                .map_err(|error| error_chain(&error))
        });
    if let Err(failure) = rewritten {
        store.log.write(&format!("failure {failure}"));
    }
}

/// Starts the sign-in of a new Google Drive storage, or of the storage of a
/// name again, unless a sign-in runs.
///
/// # Errors
///
/// Returns a [`Refusal`] with the code `drive_client_missing` in a build
/// without the Google app's client, `storage_unknown` for a name of no
/// storage, or `storage_field_invalid` for a storage of another kind.
pub(super) async fn start_google_sign_in(
    store: &Arc<ControlStore>,
    storage: Option<String>,
) -> Result<(), Refusal> {
    let client = GoogleClient::compiled_or_refused()?;
    if let Some(name) = &storage {
        let machine = read_machine(store).await?;
        let stored = machine.storage(name)?;
        if !matches!(stored.address, StorageAddress::GoogleDrive(_)) {
            return Err(Refusal::storage_field_invalid("kind"));
        }
    }
    let is_started = store.change(|model| {
        if model
            .sign_in
            .as_ref()
            .is_some_and(|sign_in| sign_in.is_running)
        {
            return false;
        }
        model.sign_in = Some(SignInModel {
            target: SignInTarget::GoogleDrive {
                storage: storage.clone(),
                signed: None,
            },
            user_code: None,
            address: None,
            is_running: true,
            failure: None,
        });
        true
    });
    if !is_started {
        return Ok(());
    }
    store.publish().await;
    let signing = Arc::clone(store);
    let handle = store.spawn(async move {
        let signed = google_sign_in(&signing, client, storage.as_deref()).await;
        let refreshed = match signed {
            Ok(refreshed) => refreshed,
            Err(refusal) => {
                signing.change(|model| {
                    if let Some(sign_in) = &mut model.sign_in {
                        sign_in.is_running = false;
                        sign_in.failure = Some(logged(&signing, refusal));
                    }
                });
                None
            }
        };
        signing.publish().await;
        if let Some(name) = refreshed {
            start_refresh_storage(&signing, &name).await;
        }
    });
    store.set_sign_in_job(Some(handle));
    Ok(())
}

/// Runs a Google sign-in: the one-time code, the wait for the person and
/// the account. A new storage's sign-in holds its account and tokens for
/// the add. A storage signed in again gets its new key, its failure is
/// cleared, and its name is returned for its refresh.
async fn google_sign_in(
    store: &Arc<ControlStore>,
    client: GoogleClient,
    storage: Option<&str>,
) -> Result<Option<String>, Refusal> {
    let name = storage.unwrap_or_default();
    let endpoints = GoogleEndpoints::google();
    let failed = |error| storage_refusal(name, error);
    let oauth =
        GoogleOauth::new(client.clone(), &endpoints).map_err(|error| failed(error.into()))?;
    let login = oauth.start_sign_in().await.map_err(failed)?;
    store.change(|model| {
        if let Some(sign_in) = &mut model.sign_in {
            sign_in.user_code = Some(login.user_code.clone());
            sign_in.address = Some(login.verification_address.clone());
        }
    });
    store.publish().await;
    let grant = oauth.finish_sign_in(&login).await.map_err(failed)?;
    let Some(name) = storage else {
        let account = google_drive_account(&grant, client, &endpoints)
            .await
            .map_err(failed)?;
        store.change(|model| {
            if let Some(sign_in) = &mut model.sign_in
                && let SignInTarget::GoogleDrive { signed, .. } = &mut sign_in.target
            {
                *signed = Some((account, grant));
                sign_in.is_running = false;
            }
        });
        return Ok(None);
    };
    let machine = read_machine(store).await?;
    let stored = machine.storage(name)?.clone();
    let StorageAddress::GoogleDrive(address) = &stored.address else {
        return Err(Refusal::storage_field_invalid("kind"));
    };
    let key = google_drive_key_again(name, address, &grant, client, &endpoints)
        .await
        .map_err(failed)?;
    let writing = Arc::clone(store);
    tokio::task::spawn_blocking(move || {
        let environment = &writing.environment;
        let reader = ConfigReader::new(&environment.config_root);
        let writer = ConfigWriter::new(&environment.config_root, environment.platform.as_ref());
        let mut machine =
            MachineConfig::open(&reader, &writer).map_err(|error| config_refusal(&error))?;
        machine
            .set_storage_key(StorageKey::GoogleDrive(key), &reader, &writer)
            .map_err(|error| config_refusal(&error))
    })
    .await
    .map_err(|_| Refusal::storage_unknown(name))??;
    store.change(|model| {
        model.sign_in = None;
        if let Some(held) = model.storages.get_mut(name) {
            held.failure = None;
        }
    });
    Ok(Some(name.to_owned()))
}

/// Cancels the sign-in in progress, and drops a failed one.
pub(super) async fn cancel_sign_in(store: &Arc<ControlStore>) {
    store.set_sign_in_job(None);
    store.change(|model| model.sign_in = None);
    store.publish().await;
}

/// Where a clone job starts: a new clone under a parent folder, or the
/// continue of the download of a clone's folder.
#[derive(Debug, Clone)]
pub(super) enum CloneStart {
    /// A new clone under this parent folder.
    New(PathBuf),
    /// The download of the LFS files this clone's folder lacks.
    Continue(PathBuf),
}

/// Starts a clone of a repository, or the continue of its download, unless
/// a job runs on the repository.
pub(super) async fn start_clone(
    store: &Arc<ControlStore>,
    host: &str,
    full_name: &str,
    start: CloneStart,
) {
    let key = repository_key(host, full_name);
    let is_started = store.change(|model| {
        let held = model.repositories.entry(key.clone()).or_default();
        if held.job.is_some() {
            return false;
        }
        held.job = Some((JobKind::Clone, Some(0)));
        held.failure = None;
        true
    });
    if !is_started {
        return;
    }
    store.publish().await;
    let cloning = Arc::clone(store);
    let host = host.to_owned();
    let full_name = full_name.to_owned();
    store.spawn(async move {
        let running = Arc::clone(&cloning);
        let (host_name, repository) = (host.clone(), full_name.clone());
        let cloned = tokio::task::spawn_blocking(move || {
            let environment = &running.environment;
            let cancel = running.stopping_flag();
            let key = repository_key(&host_name, &repository);
            let mut published_at: Option<Instant> = None;
            let mut on_event = |event: RepositoryCloneEvent| {
                let (step, percent, transfer) = match event {
                    RepositoryCloneEvent::Started(step) => (step, None, None),
                    RepositoryCloneEvent::Percent(percent) => {
                        (RepositoryCloneStep::Clone, Some(percent), None)
                    }
                    RepositoryCloneEvent::Transfer(progress) => (
                        RepositoryCloneStep::Download,
                        Some(progress.percent()),
                        Some(progress),
                    ),
                };
                running.change(|model| {
                    if let Some(held) = model.repositories.get_mut(&key) {
                        held.job = Some((JobKind::Clone, percent.or(Some(0))));
                        held.job_step = Some((JobStep::Clone(step), transfer));
                    }
                });
                let is_due = transfer.is_none()
                    || published_at
                        .is_none_or(|published| published.elapsed() >= CONTROL_PROGRESS_INTERVAL);
                if is_due {
                    running.publish_blocking();
                    published_at = Some(Instant::now());
                }
            };
            match &start {
                CloneStart::New(parent) => clone_repository(
                    &environment.config_root,
                    environment.platform.as_ref(),
                    &environment.git,
                    &host_name,
                    &repository,
                    &https_clone_address(&host_name, &repository),
                    parent,
                    &mut on_event,
                    &cancel,
                ),
                CloneStart::Continue(folder) => continue_clone(
                    environment.platform.as_ref(),
                    &environment.git,
                    folder,
                    &mut on_event,
                    &cancel,
                ),
            }
            .map_err(|error| clone_refusal(&environment.config_root, &error))
        })
        .await
        .unwrap_or(Ok(RepositoryCloned::Cancelled));
        let (folder, failure) = match cloned {
            Ok(RepositoryCloned::Done(folder)) => (Some(folder), None),
            Ok(RepositoryCloned::Cancelled) => (None, None),
            Ok(RepositoryCloned::DownloadStopped { folder, failure }) => {
                (Some(folder), failure.as_ref().map(git_refusal))
            }
            Err(refusal) => (None, Some(refusal)),
        };
        if let Some(refusal) = failure {
            cloning.change(|model| {
                let held = model.repositories.entry(key.clone()).or_default();
                held.failure = Some(logged(&cloning, refusal));
            });
        }
        if let Some(folder) = &folder {
            read_local_clone(&cloning, &host, &full_name, folder).await;
            read_push_due(&cloning, &host, &full_name, folder).await;
        }
        cloning.change(|model| {
            let held = model.repositories.entry(key).or_default();
            held.job = None;
            held.job_step = None;
        });
        cloning.publish().await;
        if let Some(folder) = folder {
            refresh_storage_of_folder(&cloning, &folder).await;
        }
    });
}

/// Starts the refresh of the storage a local clone's `.lfsconfig` names.
pub(super) async fn refresh_storage_of_folder(store: &Arc<ControlStore>, folder: &Path) {
    let port = store.environment.named_port;
    let folder = folder.to_path_buf();
    let address = tokio::task::spawn_blocking(move || read_folder_storage(&folder, port).ok())
        .await
        .ok()
        .flatten()
        .flatten();
    if let Some(address) = address {
        start_refresh_storage(store, &address.storage).await;
    }
}

/// Starts the commits, the conversion and the push of a configure's plan,
/// unless a job runs on the repository.
pub(super) async fn start_configure(
    store: &Arc<ControlStore>,
    host: &str,
    full_name: &str,
    folder: PathBuf,
    plan: LfsConfigurePlan,
) {
    let key = repository_key(host, full_name);
    let is_started = store.change(|model| {
        let held = model.repositories.entry(key.clone()).or_default();
        if held.job.is_some() {
            return false;
        }
        held.job = Some((JobKind::Configure, None));
        held.failure = None;
        true
    });
    if !is_started {
        return;
    }
    store.publish().await;
    let configuring = Arc::clone(store);
    let host = host.to_owned();
    let full_name = full_name.to_owned();
    store.spawn(async move {
        let running = Arc::clone(&configuring);
        let applying = folder.clone();
        let (applied_host, applied_name) = (host.clone(), full_name.clone());
        let applied = tokio::task::spawn_blocking(move || {
            let git = &running.environment.git;
            let applier = LfsConfigureApplier::new(git, &applying)?;
            let repository = Some((applied_host.as_str(), applied_name.as_str()));
            let mut progress = ConfigureProgress::new(&running, &applied_host, &applied_name);
            let outcome = applier
                .apply(&plan, repository, &mut |event| progress.record(event))
                .map_err(LfsConfigureError::into_cause)?;
            Ok(outcome.missing_objects)
        })
        .await
        .unwrap_or(Ok(Vec::new()));
        read_local_clone(&configuring, &host, &full_name, &folder).await;
        read_push_due(&configuring, &host, &full_name, &folder).await;
        configuring.change(|model| {
            let held = model.repositories.entry(key).or_default();
            held.job = None;
            held.job_step = None;
            held.failure = match applied {
                Ok(missing) if missing.is_empty() => None,
                Ok(missing) => Some(logged(&configuring, Refusal::lfs_objects_missing(&missing))),
                Err(error) => {
                    if let RepositoryLfsError::NotRestored { restore, .. } = &error {
                        logged(&configuring, lfs_refusal(restore));
                    }
                    Some(logged(&configuring, lfs_refusal(&error)))
                }
            };
        });
        configuring.publish().await;
        refresh_storage_of_folder(&configuring, &folder).await;
    });
}

/// Starts the plan of a storage's clean: each local clone fetched and read,
/// and the storage listed under each prefix. It is dropped while a job
/// runs on the storage.
pub(super) async fn start_plan_clean(
    store: &Arc<ControlStore>,
    machine: MachineConfig,
    storage: Storage,
) {
    let name = storage.name.clone();
    let is_started = store.change(|model| {
        let held = model.storages.entry(name.clone()).or_default();
        if held.job.is_some() {
            return false;
        }
        held.job = Some(JobKind::PlanClean);
        held.failure = None;
        held.clean = None;
        true
    });
    if !is_started {
        return;
    }
    store.publish().await;
    let planning = Arc::clone(store);
    store.spawn(async move {
        let planned = plan_clean(&planning, &machine, &storage).await;
        planning.change(|model| {
            let held = model.storages.entry(name).or_default();
            held.job = None;
            match planned {
                Ok(clean) => held.clean = Some(clean),
                Err(refusal) => held.failure = Some(logged(&planning, refusal)),
            }
        });
        planning.publish().await;
    });
}

/// Fetches and reads each local clone of a storage, and plans its clean.
async fn plan_clean(
    store: &Arc<ControlStore>,
    machine: &MachineConfig,
    storage: &Storage,
) -> Result<CleanModel, Refusal> {
    let name = storage.name.as_str();
    let reading = Arc::clone(store);
    let document = machine.document.clone();
    let storage_name = name.to_owned();
    let (clones, read) = tokio::task::spawn_blocking(move || {
        let environment = &reading.environment;
        let clones = local_clones_of(&document, environment.named_port, &storage_name);
        let read = read_clean_usages(&environment.git, &clones, &mut |_| {});
        (clones, read)
    })
    .await
    .map_err(|_| Refusal::storage_unreachable(name))?;
    let backend = open_backend(storage, machine.secrets.storage_key(name))
        .map_err(|error| storage_refusal(name, error))?;
    let plan = plan_storage_clean(backend.as_ref(), &read.usages)
        .await
        .map_err(|error| storage_refusal(name, error))?;
    let listing = Arc::clone(store);
    let (plan, list) = tokio::task::spawn_blocking(move || {
        let list = list_clean(&listing.environment.git, &clones, &plan);
        (plan, list)
    })
    .await
    .map_err(|_| Refusal::storage_unreachable(name))?;
    Ok(CleanModel {
        plan,
        list,
        refused: read
            .refused
            .iter()
            .map(|(_, prefix, error)| (prefix.as_str().to_owned(), usage_refusal(error)))
            .collect(),
    })
}

/// Starts the moves of a storage's planned clean into its trash. It is
/// dropped while a job runs on the storage or with no plan.
pub(super) async fn start_clean(
    store: &Arc<ControlStore>,
    machine: MachineConfig,
    storage: Storage,
) {
    let name = storage.name.clone();
    let plan = store.change(|model| {
        let held = model.storages.entry(name.clone()).or_default();
        if held.job.is_some() {
            return None;
        }
        let clean = held.clean.take()?;
        held.job = Some(JobKind::Clean);
        held.failure = None;
        Some(clean.plan)
    });
    let Some(plan) = plan else {
        return;
    };
    store.publish().await;
    let cleaning = Arc::clone(store);
    store.spawn(async move {
        let moved: Result<usize, Refusal> = async {
            let backend = open_backend(&storage, machine.secrets.storage_key(&name))
                .map_err(|error| storage_refusal(&name, error))?;
            let trash = LfsTrash::new(backend.as_ref());
            let mut failed = 0;
            for cleanup in plan.repositories() {
                for (_, result) in trash.move_cleanup(cleanup).await {
                    if !matches!(
                        result,
                        Ok(LfsObjectMove::Moved { .. } | LfsObjectMove::AlreadyMoved)
                    ) {
                        failed += 1;
                    }
                }
            }
            Ok(failed)
        }
        .await;
        cleaning.change(|model| {
            let held = model.storages.entry(name.clone()).or_default();
            held.job = None;
            held.failure = match moved {
                Ok(0) => None,
                Ok(failed) => Some(logged(&cleaning, Refusal::clean_incomplete(&name, failed))),
                Err(refusal) => Some(logged(&cleaning, refusal)),
            };
        });
        cleaning.publish().await;
        start_refresh_storage(&cleaning, &name).await;
    });
}

/// Starts the reading of a storage's trash to empty it: its listing, and
/// the sets and the versions of each local clone of a prefix in it. It is
/// dropped while a job runs on the storage.
pub(super) async fn start_plan_purge(
    store: &Arc<ControlStore>,
    machine: MachineConfig,
    storage: Storage,
) {
    let name = storage.name.clone();
    let is_started = store.change(|model| {
        let held = model.storages.entry(name.clone()).or_default();
        if held.job.is_some() {
            return false;
        }
        held.job = Some(JobKind::PlanPurge);
        held.failure = None;
        held.purge = None;
        true
    });
    if !is_started {
        return;
    }
    store.publish().await;
    let reading = Arc::clone(store);
    store.spawn(async move {
        let read = read_purge(&reading, &machine, &storage).await;
        reading.change(|model| {
            let held = model.storages.entry(name).or_default();
            held.job = None;
            match read {
                Ok(purge) => held.purge = Some(purge),
                Err(refusal) => held.failure = Some(logged(&reading, refusal)),
            }
        });
        reading.publish().await;
    });
}

/// Lists a storage's trash, and the versions of what it holds.
async fn read_purge(
    store: &Arc<ControlStore>,
    machine: &MachineConfig,
    storage: &Storage,
) -> Result<PurgeModel, Refusal> {
    let name = storage.name.as_str();
    let backend = open_backend(storage, machine.secrets.storage_key(name))
        .map_err(|error| storage_refusal(name, error))?;
    let listing = LfsTrash::new(backend.as_ref())
        .listing()
        .await
        .map_err(|error| storage_refusal(name, error))?;
    let reading = Arc::clone(store);
    let document = machine.document.clone();
    let storage_name = name.to_owned();
    tokio::task::spawn_blocking(move || {
        let environment = &reading.environment;
        let clones = local_clones_of(&document, environment.named_port, &storage_name);
        let list = list_trash(&environment.git, &clones, &listing);
        PurgeModel { listing, list }
    })
    .await
    .map_err(|_| Refusal::storage_unreachable(name))
}

/// Starts deleting for good the objects of a storage's trash its last
/// reading listed. It is dropped while a job runs on the storage or with
/// no reading.
pub(super) async fn start_purge(
    store: &Arc<ControlStore>,
    machine: MachineConfig,
    storage: Storage,
) {
    let name = storage.name.clone();
    let listing = store.change(|model| {
        let held = model.storages.entry(name.clone()).or_default();
        if held.job.is_some() {
            return None;
        }
        let purge = held.purge.take()?;
        held.job = Some(JobKind::Purge);
        held.failure = None;
        Some(purge.listing)
    });
    let Some(listing) = listing else {
        return;
    };
    store.publish().await;
    let purging = Arc::clone(store);
    store.spawn(async move {
        let emptied: Result<usize, Refusal> = async {
            let backend = open_backend(&storage, machine.secrets.storage_key(&name))
                .map_err(|error| storage_refusal(&name, error))?;
            let reading = Arc::clone(&purging);
            let document = machine.document.clone();
            let storage_name = name.clone();
            let in_use = tokio::task::spawn_blocking(move || {
                let environment = &reading.environment;
                let clones = local_clones_of(&document, environment.named_port, &storage_name);
                read_in_use(&environment.git, &clones)
            })
            .await
            .map_err(|_| Refusal::storage_unreachable(&name))?;
            let report = LfsTrash::new(backend.as_ref())
                .empty(&listing, &in_use)
                .await;
            for entry in &report.taken_back {
                purging
                    .log
                    .write(&take_back_line(&name, &entry.prefix, &entry.oid));
            }
            Ok(report.failure_count())
        }
        .await;
        purging.change(|model| {
            let held = model.storages.entry(name.clone()).or_default();
            held.job = None;
            held.failure = match emptied {
                Ok(0) => None,
                Ok(failed) => Some(logged(&purging, Refusal::purge_incomplete(&name, failed))),
                Err(refusal) => Some(logged(&purging, refusal)),
            };
        });
        purging.publish().await;
        start_refresh_storage(&purging, &name).await;
    });
}

/// Starts the update check, unless one runs.
pub(super) async fn start_update_check(store: &Arc<ControlStore>) {
    let is_started = store.change(|model| {
        if model.update.job.is_some() {
            return false;
        }
        model.update.job = Some(JobKind::CheckUpdate);
        model.update.failure = None;
        true
    });
    if !is_started {
        return;
    }
    store.publish().await;
    let checking = Arc::clone(store);
    store.spawn(async move {
        let api = checking
            .environment
            .site_addresses
            .as_ref()
            .and_then(|book| book.of(SiteKind::Github))
            .map_or(GITHUB_API_ADDRESS, |addresses| addresses.api.as_str())
            .to_owned();
        let checked = latest_release(&api).await;
        checking.change(|model| {
            let update = &mut model.update;
            update.job = None;
            match checked {
                Ok(release) => {
                    update.checked_at = Some(unix_now());
                    update.is_newer = release
                        .as_ref()
                        .is_some_and(|release| is_newer_version(&release.version, GLUONO_VERSION));
                    update.latest = release.as_ref().map(|release| release.version.clone());
                    update.address = release.map(|release| release.address);
                }
                Err(_) => {
                    let refusal = Refusal::site_unreachable(site_kind_host(SiteKind::Github));
                    update.failure = Some(logged(&checking, refusal));
                }
            }
        });
        checking.publish().await;
    });
}
