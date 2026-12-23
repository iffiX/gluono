//! The actions of the page, one per button. Each takes its parameters as a
//! JSON object and calls the library. An action that runs longer than a
//! request starts a job and returns at once. A refused action returns its
//! refusal, and one on a row records it on the row as well.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::backends::{
    RepositoryPrefix, S3Fields, S3Provider, check_backend, directory_address, open_backend,
    s3_address,
};
use crate::config::{
    ConfigReader, ConfigWriter, LanguageSetting, MachineConfig, Secret, Storage, StorageAddress,
    StorageKey, Theme,
};
use crate::control::failure_codes::{
    config_refusal, lfs_refusal, local_folder_refusal, registration_refusal, storage_refusal,
};
use crate::control::jobs::{
    cancel_sign_in, read_local_clone, read_machine, read_start_at_login, refresh_storage_of_folder,
    start_clean, start_clone, start_configure, start_plan_clean, start_refresh_repositories,
    start_refresh_storage, start_refresh_storages, start_sign_in, start_update_check,
};
use crate::control::state_model::repository_key;
use crate::control::state_store::{ControlEnvironment, ControlStore};
use crate::errors::Refusal;
use crate::lfs::{LfsConfigureApplier, LfsConfigureChoice, LfsConfigurePlan, LfsStorageChoice};
use crate::sites::{choose_local_folder, local_folder_of, site_kind_of};

/// Runs an action of the page with its parameters.
///
/// # Errors
///
/// Returns a [`Refusal`] with the code `action_unknown` for a name of no
/// action, `action_invalid` for parameters of another shape, or the refusal
/// the action ended in.
pub(super) async fn run_action(
    store: &Arc<ControlStore>,
    action: &str,
    parameters: Value,
) -> Result<(), Refusal> {
    match action {
        "refresh_repositories" => {
            let machine = read_machine(store).await?;
            start_refresh_repositories(store, &machine.document).await;
            Ok(())
        }
        "refresh_storages" => {
            let machine = read_machine(store).await?;
            start_refresh_storages(store, &machine).await;
            Ok(())
        }
        "choose_local_folder" => choose_folder(store, parse(action, parameters)?).await,
        "clone_repository" => clone(store, parse(action, parameters)?).await,
        "configure_lfs" => configure(store, parse(action, parameters)?).await,
        "sign_in" => {
            let SignInParameters { kind } = parse(action, parameters)?;
            let kind = site_kind_of(&kind).ok_or_else(|| Refusal::site_kind_unknown(&kind))?;
            start_sign_in(store, kind).await;
            Ok(())
        }
        "cancel_sign_in" => {
            cancel_sign_in(store).await;
            Ok(())
        }
        "plan_clean" => {
            let StorageParameters { storage } = parse(action, parameters)?;
            let (machine, storage) = storage_of(store, &storage).await?;
            start_plan_clean(store, machine, storage).await;
            Ok(())
        }
        "clean_storage" => {
            let StorageParameters { storage } = parse(action, parameters)?;
            let (machine, storage) = storage_of(store, &storage).await?;
            start_clean(store, machine, storage).await;
            Ok(())
        }
        "forget_storage" => forget(store, parse(action, parameters)?).await,
        "add_storage" => add(store, parse(action, parameters)?).await,
        "set_language" => {
            let LanguageParameters { language } = parse(action, parameters)?;
            change_appearance(store, move |appearance| appearance.language = language).await
        }
        "set_theme" => {
            let ThemeParameters { theme } = parse(action, parameters)?;
            change_appearance(store, move |appearance| appearance.theme = theme).await
        }
        "set_start_at_login" => {
            let StartAtLoginParameters { is_on } = parse(action, parameters)?;
            set_start_at_login(store, is_on).await
        }
        "check_update" => {
            start_update_check(store).await;
            Ok(())
        }
        _ => Err(Refusal::action_unknown(action)),
    }
}

/// Returns an action's parameters of their type.
fn parse<T: DeserializeOwned>(action: &str, parameters: Value) -> Result<T, Refusal> {
    serde_json::from_value(parameters).map_err(|_| Refusal::action_invalid(action))
}

/// Returns this machine's configuration and one of its storages.
async fn storage_of(
    store: &Arc<ControlStore>,
    name: &str,
) -> Result<(MachineConfig, Storage), Refusal> {
    let machine = read_machine(store).await?;
    let storage = machine
        .document
        .storage(name)
        .cloned()
        .ok_or_else(|| Refusal::storage_unknown(name))?;
    Ok((machine, storage))
}

/// Records a refusal on a repository's row and returns it.
fn refuse_on_repository(
    store: &ControlStore,
    host: &str,
    full_name: &str,
    refusal: Refusal,
) -> Refusal {
    store.change(|model| {
        let held = model
            .repositories
            .entry(repository_key(host, full_name))
            .or_default();
        held.failure = Some(refusal.clone());
    });
    refusal
}

/// Checks a folder the person picked and records it as a repository's
/// local folder.
async fn choose_folder(
    store: &Arc<ControlStore>,
    parameters: FolderParameters,
) -> Result<(), Refusal> {
    let FolderParameters {
        host,
        repository,
        folder,
    } = parameters;
    store.change(|model| {
        if let Some(held) = model
            .repositories
            .get_mut(&repository_key(&host, &repository))
        {
            held.failure = None;
        }
    });
    let choosing = Arc::clone(store);
    let (chosen_host, chosen_repository, chosen_folder) =
        (host.clone(), repository.clone(), folder.clone());
    let chosen = tokio::task::spawn_blocking(move || {
        let environment = &choosing.environment;
        choose_local_folder(
            &environment.config_root,
            environment.platform.as_ref(),
            &environment.git,
            &chosen_host,
            &chosen_repository,
            &chosen_folder,
        )
        .map_err(|error| local_folder_refusal(&environment.config_root, &error))
    })
    .await
    .map_err(|_| Refusal::folder_missing(&folder))?;
    if let Err(refusal) = chosen {
        return Err(refuse_on_repository(store, &host, &repository, refusal));
    }
    read_local_clone(store, &host, &repository, &folder).await;
    refresh_storage_of_folder(store, &folder).await;
    Ok(())
}

/// Starts a clone of a repository of a site of this machine.
async fn clone(store: &Arc<ControlStore>, parameters: CloneParameters) -> Result<(), Refusal> {
    let machine = read_machine(store).await?;
    if !machine
        .document
        .sites
        .iter()
        .any(|site| site.host == parameters.host)
    {
        return Err(Refusal::site_unknown(&parameters.host));
    }
    start_clone(
        store,
        &parameters.host,
        &parameters.repository,
        parameters.parent,
    )
    .await;
    Ok(())
}

/// Plans a repository's LFS from the person's choice, and starts its
/// commits, conversion and push. A plan that is refused starts nothing.
async fn configure(
    store: &Arc<ControlStore>,
    parameters: ConfigureParameters,
) -> Result<(), Refusal> {
    let machine = read_machine(store).await?;
    let folder = local_folder_of(
        &machine.document.repositories,
        &parameters.host,
        &parameters.repository,
    )
    .map(Path::to_path_buf)
    .ok_or_else(Refusal::repository_unknown)?;
    let choice = LfsConfigureChoice {
        storage: match (&parameters.storage, parameters.is_site_lfs) {
            (Some(name), _) => Some(LfsStorageChoice::Storage(name.clone())),
            (None, true) => Some(LfsStorageChoice::SiteLfs),
            (None, false) => None,
        },
        tracked_patterns: parameters.patterns.clone(),
        is_convert: parameters.is_convert,
        is_push: parameters.is_push,
        message: parameters
            .message
            .clone()
            .filter(|message| !message.trim().is_empty()),
    };
    let planning = Arc::clone(store);
    let (planned_folder, repository) = (folder.clone(), parameters.repository.clone());
    let plan = tokio::task::spawn_blocking(move || {
        plan_configure(&planning, &machine, &planned_folder, &repository, &choice)
    })
    .await
    .map_err(|_| Refusal::repository_unknown())??;
    start_configure(
        store,
        &parameters.host,
        &parameters.repository,
        folder,
        plan,
    )
    .await;
    Ok(())
}

/// Returns the plan of a configure in a local clone.
fn plan_configure(
    store: &ControlStore,
    machine: &MachineConfig,
    folder: &Path,
    repository: &str,
    choice: &LfsConfigureChoice,
) -> Result<LfsConfigurePlan, Refusal> {
    let environment = &store.environment;
    let applier =
        LfsConfigureApplier::new(&environment.git, folder).map_err(|error| lfs_refusal(&error))?;
    let committed = applier
        .committed_files()
        .map_err(|error| lfs_refusal(&error))?;
    let storages: Vec<String> = machine
        .document
        .storages
        .iter()
        .map(|storage| storage.name.clone())
        .collect();
    LfsConfigurePlan::new(
        &committed,
        choice,
        RepositoryPrefix::parse(repository).as_ref(),
        &storages,
        environment.port,
    )
}

/// Forgets a storage on this machine.
async fn forget(store: &Arc<ControlStore>, parameters: StorageParameters) -> Result<(), Refusal> {
    let name = parameters.storage;
    let forgetting = Arc::clone(store);
    let forgotten_name = name.clone();
    let forgotten = tokio::task::spawn_blocking(move || {
        let environment = &forgetting.environment;
        let reader = ConfigReader::new(&environment.config_root);
        let writer = ConfigWriter::new(&environment.config_root, environment.platform.as_ref());
        let mut machine =
            MachineConfig::open(&reader, &writer).map_err(|error| config_refusal(&error))?;
        machine
            .forget_storage(&forgotten_name, environment.port, &reader, &writer)
            .map_err(|error| config_refusal(&error))
    })
    .await
    .map_err(|_| Refusal::storage_unknown(&name))?;
    match forgotten {
        Ok(()) => {
            store.change(|model| model.storages.remove(&name));
            Ok(())
        }
        Err(refusal) => {
            store.change(|model| {
                model.storages.entry(name.clone()).or_default().failure = Some(refusal.clone());
            });
            Err(refusal)
        }
    }
}

/// Tests a storage with a small object of Gluono's own, and adds it when
/// the test passed.
async fn add(store: &Arc<ControlStore>, parameters: AddStorageParameters) -> Result<(), Refusal> {
    let (address, default_name) = match parameters.provider.as_str() {
        "directory" => directory_address(parameters.path.as_deref())?,
        key => {
            let provider = S3Provider::from_key(key)
                .ok_or_else(|| Refusal::storage_field_invalid("provider"))?;
            let given = |value: &Option<String>| value.clone().filter(|value| !value.is_empty());
            s3_address(
                provider,
                &S3Fields {
                    account: given(&parameters.account),
                    region: given(&parameters.region),
                    endpoint: given(&parameters.endpoint),
                    bucket: given(&parameters.bucket),
                    is_path_style: parameters.is_path_style,
                },
            )?
        }
    };
    let name = parameters
        .name
        .clone()
        .filter(|name| !name.is_empty())
        .unwrap_or(default_name);
    let mut machine = read_machine(store).await?;
    machine.check_new_storage_name(&name)?;
    let key = match &address {
        StorageAddress::Directory(_) => None,
        StorageAddress::S3(_) => {
            let access_key_id = parameters
                .access_key_id
                .clone()
                .filter(|id| !id.is_empty())
                .ok_or_else(|| Refusal::storage_field_missing("access-key-id"))?;
            let secret = parameters
                .secret
                .filter(|secret| !secret.expose().is_empty())
                .ok_or_else(|| Refusal::storage_field_missing("secret"))?;
            Some(StorageKey {
                name: name.clone(),
                access_key_id,
                secret_access_key: secret,
            })
        }
    };
    let storage = Storage {
        name: name.clone(),
        address,
    };
    let backend =
        open_backend(&storage, key.as_ref()).map_err(|error| storage_refusal(&name, error))?;
    check_backend(backend.as_ref())
        .await
        .map_err(|error| storage_refusal(&name, error.source))?;
    let adding = Arc::clone(store);
    tokio::task::spawn_blocking(move || {
        let environment = &adding.environment;
        let reader = ConfigReader::new(&environment.config_root);
        let writer = ConfigWriter::new(&environment.config_root, environment.platform.as_ref());
        machine
            .add_storage(storage, key, &reader, &writer)
            .map_err(|error| config_refusal(&error))
    })
    .await
    .map_err(|_| Refusal::storage_unknown(&name))??;
    store.change(|model| {
        model.storages.entry(name.clone()).or_default().is_reachable = Some(true);
    });
    start_refresh_storage(store, &name).await;
    Ok(())
}

/// Turns the service's start at login on or off: `config.json` first, then
/// the service manager. A manager that refuses puts the setting back. The
/// machine's `is_start_at_login` is what the registration reads back after.
async fn set_start_at_login(store: &Arc<ControlStore>, is_on: bool) -> Result<(), Refusal> {
    store.change(|model| model.machine.failure = None);
    let setting = Arc::clone(store);
    let applied =
        tokio::task::spawn_blocking(move || apply_start_at_login(&setting.environment, is_on))
            .await
            .map_err(|_| Refusal::service_not_registered())?;
    match applied {
        Ok(is_start_at_login) => {
            store.change(|model| model.machine.is_start_at_login = is_start_at_login);
            Ok(())
        }
        Err(refusal) => {
            store.change(|model| model.machine.failure = Some(refusal.clone()));
            Err(refusal)
        }
    }
}

/// Applies start at login on the calling thread and returns the setting the
/// registration reads back.
fn apply_start_at_login(environment: &ControlEnvironment, is_on: bool) -> Result<bool, Refusal> {
    let platform = environment.platform.as_ref();
    let is_registered = !environment.is_dev
        && platform
            .service_registration()
            .map_err(|error| registration_refusal(&error))?
            .is_registered;
    if !is_registered {
        return Err(Refusal::service_not_registered());
    }
    let reader = ConfigReader::new(&environment.config_root);
    let writer = ConfigWriter::new(&environment.config_root, platform);
    let mut machine =
        MachineConfig::open(&reader, &writer).map_err(|error| config_refusal(&error))?;
    let before = machine
        .change_start_at_login(is_on, &reader, &writer)
        .map_err(|error| config_refusal(&error))?;
    if let Err(error) = platform.set_service_start_at_login(is_on) {
        let _ = machine.change_start_at_login(before, &reader, &writer);
        return Err(registration_refusal(&error));
    }
    read_start_at_login(environment)
}

/// Changes the language or the theme in `config.json`.
async fn change_appearance(
    store: &Arc<ControlStore>,
    change: impl FnOnce(&mut crate::config::Appearance) + Send + 'static,
) -> Result<(), Refusal> {
    store.change(|model| model.machine.failure = None);
    let changing = Arc::clone(store);
    tokio::task::spawn_blocking(move || {
        let environment = &changing.environment;
        let reader = ConfigReader::new(&environment.config_root);
        let writer = ConfigWriter::new(&environment.config_root, environment.platform.as_ref());
        let mut machine =
            MachineConfig::open(&reader, &writer).map_err(|error| config_refusal(&error))?;
        machine
            .change_appearance(change, &reader, &writer)
            .map_err(|error| config_refusal(&error))
    })
    .await
    .map_err(|_| Refusal::service_config_unreadable())?
}

/// The parameters of an action on a repository's local folder.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FolderParameters {
    /// The site's host.
    host: String,
    /// The repository, as `owner/name`.
    repository: String,
    /// The folder the person picked.
    folder: PathBuf,
}

/// The parameters of a clone.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CloneParameters {
    /// The site's host.
    host: String,
    /// The repository, as `owner/name`.
    repository: String,
    /// The folder the clone's folder goes into.
    parent: PathBuf,
}

/// The parameters of a configure, as the dialog's draft holds them.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigureParameters {
    /// The site's host.
    host: String,
    /// The repository, as `owner/name`.
    repository: String,
    /// The storage chosen, or `None`.
    storage: Option<String>,
    /// Whether site LFS is chosen.
    is_site_lfs: bool,
    /// Every pattern the repository tracks after.
    patterns: Vec<String>,
    /// Whether the files already committed are converted.
    is_convert: bool,
    /// Whether the branch is pushed after the commits.
    is_push: bool,
    /// The first commit's message, or `None` for the default.
    message: Option<String>,
}

/// The parameters of a sign-in.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SignInParameters {
    /// The site kind's name, as `github`.
    kind: String,
}

/// The parameters of an action on a storage.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StorageParameters {
    /// The storage's name.
    storage: String,
}

/// The parameters of an added storage, as the dialog's fields hold them.
/// It holds the storage's key, so it derives no `Debug` that shows it:
/// [`Secret`] prints a mask.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AddStorageParameters {
    /// The provider's key, as `r2`, or `directory`.
    provider: String,
    /// The account ID of R2.
    #[serde(default)]
    account: Option<String>,
    /// The region.
    #[serde(default)]
    region: Option<String>,
    /// The endpoint of MinIO or another S3 service.
    #[serde(default)]
    endpoint: Option<String>,
    /// The bucket.
    #[serde(default)]
    bucket: Option<String>,
    /// Whether another S3 service's bucket is addressed by path.
    #[serde(default)]
    is_path_style: bool,
    /// The directory of a directory storage.
    #[serde(default)]
    path: Option<PathBuf>,
    /// The key's ID.
    #[serde(default)]
    access_key_id: Option<String>,
    /// The secret key.
    #[serde(default)]
    secret: Option<Secret>,
    /// The storage's name, or empty for the default.
    #[serde(default)]
    name: Option<String>,
}

/// The parameters of a change of the language.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LanguageParameters {
    /// The language.
    language: LanguageSetting,
}

/// The parameters of a change of the theme.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeParameters {
    /// The theme.
    theme: Theme,
}

/// The parameters of a change of start at login.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StartAtLoginParameters {
    /// Whether the service starts at login.
    is_on: bool,
}
