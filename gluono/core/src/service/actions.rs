//! The actions of the page, one per button. Each takes its parameters as a
//! JSON object and calls the library. An action that runs longer than a
//! request starts a job and returns at once. A refused action returns its
//! refusal, and one on a row records it on the row as well. Export and
//! import answer with their own result in place of the document.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use tokio::task::JoinSet;

use crate::backends::{
    GoogleClient, GoogleDriveBackend, GoogleEndpoints, S3Fields, S3Provider, SftpSignInFields,
    check_backend, directory_address, google_drive_address, google_drive_default_name,
    google_drive_folder_name, google_drive_key, open_backend, s3_address, sftp_address,
    sftp_host_key, sftp_storage_key, trusted_sftp_host_key,
};
use crate::config::{
    ConfigExport, ConfigImport, ConfigReader, ConfigWriter, ExportPassphrase, LanguageSetting,
    MachineConfig, S3Key, Secret, SftpSignInKind, Storage, StorageAddress, StorageKey, Theme,
};
use crate::constants::STORAGE_KIND_GOOGLE_DRIVE;
use crate::errors::{Refusal, SiteTokenError};
use crate::lfs::{LfsConfigureApplier, LfsConfigureChoice, LfsConfigurePlan, LfsStorageChoice};
use crate::service::failure_codes::{
    config_refusal, lfs_refusal, local_folder_refusal, storage_refusal,
};
use crate::service::jobs::{CloneStart, start_init};
use crate::service::jobs::{
    cancel_sign_in, read_local_clone, read_machine, read_push_due, refresh_storage_of_folder,
    rewrite_git_setup, start_clean, start_clone, start_configure, start_google_sign_in,
    start_plan_clean, start_refresh_repositories, start_refresh_storage, start_refresh_storages,
    start_sign_in, start_update_check,
};
use crate::service::jobs::{start_plan_purge, start_purge};
use crate::service::service_log::error_chain;
use crate::service::start_at_login::apply_start_at_login;
use crate::service::state_model::{SignInModel, SignInTarget, repository_key};
use crate::service::state_store::ControlStore;
use crate::sites::{
    SiteObjectsRequest, check_signed_in, choose_local_folder, local_folder_of, repository_prefix,
    set_site_used_by_git, site_kind_of, site_lfs_check_of_plan, site_objects_of_plan,
    turn_off_site_lfs,
};

/// What an action answers.
pub(super) enum ActionAnswer {
    /// The new state document.
    Document,
    /// The action's own answer, as JSON text, which only the page reads.
    Own(String),
}

/// Runs an action of the page with the body of its request, a JSON object
/// of its parameters. The parameters are read from the body into their
/// types once, so a passphrase is a [`Secret`] from the first.
///
/// # Errors
///
/// Returns a [`Refusal`] with the code `action_unknown` for a name of no
/// action, `action_invalid` for parameters of another shape, or the refusal
/// the action ended in.
pub(super) async fn run_action(
    store: &Arc<ControlStore>,
    action: &str,
    body: &[u8],
) -> Result<ActionAnswer, Refusal> {
    match action {
        "export" => export(store, parse(action, body)?)
            .await
            .map(ActionAnswer::Own),
        "import" => import(store, parse(action, body)?)
            .await
            .map(ActionAnswer::Own),
        _ => run_document_action(store, action, body)
            .await
            .map(|()| ActionAnswer::Document),
    }
}

/// Runs an action whose answer is the new state document.
async fn run_document_action(
    store: &Arc<ControlStore>,
    action: &str,
    body: &[u8],
) -> Result<(), Refusal> {
    match action {
        "refresh_repositories" => {
            let machine = read_machine(store).await?;
            start_refresh_repositories(store, &machine).await;
            Ok(())
        }
        "refresh_storages" => {
            let machine = read_machine(store).await?;
            start_refresh_storages(store, &machine).await;
            Ok(())
        }
        "choose_local_folder" => choose_folder(store, parse(action, body)?).await,
        "clone_repository" => clone(store, parse(action, body)?).await,
        "continue_clone" => continue_download(store, parse(action, body)?).await,
        "configure_lfs" => configure(store, parse(action, body)?).await,
        "read_push_due" => push_due(store, parse(action, body)?).await,
        "sign_in" => {
            let SignInParameters { kind, storage } = parse(action, body)?;
            if kind == STORAGE_KIND_GOOGLE_DRIVE {
                return start_google_sign_in(store, storage).await;
            }
            if storage.is_some() {
                return Err(Refusal::action_invalid(action));
            }
            let kind = site_kind_of(&kind).ok_or_else(|| Refusal::site_kind_unknown(&kind))?;
            start_sign_in(store, kind).await;
            Ok(())
        }
        "cancel_sign_in" => {
            cancel_sign_in(store).await;
            Ok(())
        }
        "plan_clean" => {
            let StorageParameters { storage } = parse(action, body)?;
            let (machine, storage) = storage_of(store, &storage).await?;
            start_plan_clean(store, machine, storage).await;
            Ok(())
        }
        "clean_storage" => {
            let StorageParameters { storage } = parse(action, body)?;
            let (machine, storage) = storage_of(store, &storage).await?;
            start_clean(store, machine, storage).await;
            Ok(())
        }
        "plan_purge" => {
            let StorageParameters { storage } = parse(action, body)?;
            let (machine, storage) = storage_of(store, &storage).await?;
            start_plan_purge(store, machine, storage).await;
            Ok(())
        }
        "purge_storage" => {
            let StorageParameters { storage } = parse(action, body)?;
            let (machine, storage) = storage_of(store, &storage).await?;
            start_purge(store, machine, storage).await;
            Ok(())
        }
        "forget_storage" => forget(store, parse(action, body)?).await,
        "add_storage" => add(store, parse(action, body)?).await,
        "trust_host_key" => trust_host_key(store, parse(action, body)?).await,
        "set_language" => {
            let LanguageParameters { language } = parse(action, body)?;
            change_appearance(store, move |appearance| appearance.language = language).await
        }
        "set_theme" => {
            let ThemeParameters { theme } = parse(action, body)?;
            change_appearance(store, move |appearance| appearance.theme = theme).await
        }
        "set_start_at_login" => {
            let StartAtLoginParameters { is_on } = parse(action, body)?;
            set_start_at_login(store, is_on).await
        }
        "set_site_used_by_git" => {
            let SiteGitParameters { host, is_on } = parse(action, body)?;
            set_site_git(store, host, is_on).await
        }
        "check_update" => {
            start_update_check(store).await;
            Ok(())
        }
        "init" => start_init(store).await,
        _ => Err(Refusal::action_unknown(action)),
    }
}

/// Returns an action's parameters of their type, read from the request's
/// body. An empty body is `{}`.
fn parse<T: DeserializeOwned>(action: &str, body: &[u8]) -> Result<T, Refusal> {
    let body = if body.iter().all(u8::is_ascii_whitespace) {
        b"{}".as_slice()
    } else {
        body
    };
    serde_json::from_slice(body).map_err(|_| Refusal::action_invalid(action))
}

/// Returns this machine's configuration and one of its storages.
async fn storage_of(
    store: &Arc<ControlStore>,
    name: &str,
) -> Result<(MachineConfig, Storage), Refusal> {
    let machine = read_machine(store).await?;
    let storage = machine.storage(name)?.clone();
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

/// Starts a clone of a repository of a site of this machine that is
/// signed in.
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
    check_signed_in(&machine.document, &machine.secrets, &parameters.host)?;
    start_clone(
        store,
        &parameters.host,
        &parameters.repository,
        CloneStart::New(parameters.parent),
    )
    .await;
    Ok(())
}

/// Starts the download of the LFS files a repository's local folder lacks,
/// of a site of this machine that is signed in.
async fn continue_download(
    store: &Arc<ControlStore>,
    parameters: RepositoryParameters,
) -> Result<(), Refusal> {
    let machine = read_machine(store).await?;
    if !machine
        .document
        .sites
        .iter()
        .any(|site| site.host == parameters.host)
    {
        return Err(Refusal::site_unknown(&parameters.host));
    }
    let folder = local_folder_of(
        &machine.document.repositories,
        &parameters.host,
        &parameters.repository,
    )
    .map(Path::to_path_buf)
    .ok_or_else(Refusal::repository_unknown)?;
    if !folder.is_dir() {
        return Err(Refusal::folder_missing(&folder));
    }
    check_signed_in(&machine.document, &machine.secrets, &parameters.host)?;
    start_clone(
        store,
        &parameters.host,
        &parameters.repository,
        CloneStart::Continue(folder),
    )
    .await;
    Ok(())
}

/// Reads again whether a push of a repository's local folder has commits to
/// send.
async fn push_due(
    store: &Arc<ControlStore>,
    parameters: RepositoryParameters,
) -> Result<(), Refusal> {
    let machine = read_machine(store).await?;
    let folder = local_folder_of(
        &machine.document.repositories,
        &parameters.host,
        &parameters.repository,
    )
    .map(Path::to_path_buf)
    .ok_or_else(Refusal::repository_unknown)?;
    if !folder.is_dir() {
        return Err(Refusal::folder_missing(&folder));
    }
    read_push_due(store, &parameters.host, &parameters.repository, &folder).await;
    Ok(())
}

/// Plans a repository's LFS from the person's choice, and starts its
/// commits, conversion and push. A plan that is refused starts nothing, and
/// so does a push to a site whose sign-in expired.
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
    if !folder.is_dir() {
        return Err(Refusal::folder_missing(&folder));
    }
    if parameters.is_push {
        check_signed_in(&machine.document, &machine.secrets, &parameters.host)?;
    }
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
    let plan = plan_configure(
        store,
        &machine,
        &folder,
        (&parameters.host, &parameters.repository),
        &choice,
    )
    .await?;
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

/// Returns the plan of a configure in a local clone. A storage chosen for
/// a repository whose state depends on the site's LFS asks the site first,
/// and so does a repository on a storage after the plan, whether its site
/// refuses a push of a pointer its own LFS lacks. A plan that turns that
/// check off turns it off before it returns.
async fn plan_configure(
    store: &Arc<ControlStore>,
    machine: &MachineConfig,
    folder: &Path,
    repository: (&str, &str),
    choice: &LfsConfigureChoice,
) -> Result<LfsConfigurePlan, Refusal> {
    let environment = &store.environment;
    let reading = Arc::clone(store);
    let read_folder = folder.to_path_buf();
    let committed = tokio::task::spawn_blocking(move || {
        LfsConfigureApplier::new(&reading.environment.git, &read_folder)
            .and_then(|applier| applier.committed_files())
            .map_err(|error| lfs_refusal(&error))
    })
    .await
    .map_err(|_| Refusal::repository_unknown())??;
    let request = SiteObjectsRequest {
        git: &environment.git,
        config_root: &environment.config_root,
        cache_root: &environment.cache_root,
        platform: environment.platform.as_ref(),
        sites: &machine.document.sites,
        site_addresses: environment.site_addresses.as_ref(),
        folder,
        repository: Some(repository),
        named_port: environment.named_port,
    };
    let is_site_holding = site_objects_of_plan(&request, &committed, choice).await?;
    let is_site_lfs_check_on = site_lfs_check_of_plan(&request, &committed, choice).await?;
    let storages: Vec<String> = machine
        .document
        .storages
        .iter()
        .map(|storage| storage.name.clone())
        .collect();
    let plan = LfsConfigurePlan::new(
        &committed,
        choice,
        repository_prefix(repository.0, repository.1).as_ref(),
        &storages,
        environment.named_port,
        is_site_holding,
    )?
    .with_site_lfs_check(is_site_lfs_check_on);
    if plan.is_site_lfs_off {
        turn_off_site_lfs(&request).await?;
    }
    Ok(plan)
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
            .forget_storage(&forgotten_name, environment.named_port, &reader, &writer)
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
    if parameters.provider == STORAGE_KIND_GOOGLE_DRIVE {
        return add_google_drive(store, parameters).await;
    }
    if parameters.folder.is_some() {
        return Err(Refusal::storage_field_invalid("folder"));
    }
    let (address, default_name) = match parameters.provider.as_str() {
        "directory" => directory_address(parameters.path.as_deref())?,
        "sftp" => {
            let given = |value: &Option<String>| value.clone().filter(|value| !value.is_empty());
            let path = parameters.path.as_ref().map(|path| path.to_string_lossy());
            let port = match given(&parameters.port) {
                None => None,
                Some(port) => Some(
                    port.parse::<u16>()
                        .map_err(|_| Refusal::storage_field_invalid("port"))?,
                ),
            };
            let sign_in = match parameters.sign_in.as_deref() {
                Some("key") => SftpSignInKind::Key,
                Some("password") | None => SftpSignInKind::Password,
                Some(_) => return Err(Refusal::storage_field_invalid("sign_in")),
            };
            sftp_address(
                given(&parameters.host).as_deref(),
                given(&parameters.user).as_deref(),
                port,
                path.as_deref(),
                sign_in,
            )?
        }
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
        StorageAddress::GoogleDrive(_) => return Err(Refusal::storage_field_invalid("provider")),
        StorageAddress::Sftp(address) => Some(sftp_storage_key(
            &name,
            address.sign_in,
            SftpSignInFields {
                password: parameters.password.clone(),
                key_file: parameters.key_file.clone(),
                passphrase: parameters.passphrase.clone(),
            },
        )?),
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
            Some(StorageKey::S3(S3Key {
                name: name.clone(),
                access_key_id,
                secret_access_key: secret,
            }))
        }
    };
    let mut storage = Storage {
        name: name.clone(),
        address,
    };
    if let StorageAddress::Sftp(address) = &mut storage.address {
        let known_hosts = store.environment.known_hosts.as_deref();
        address.host_key = sftp_host_key(address, known_hosts, parameters.host_key.as_deref())
            .await
            .map_err(|error| storage_refusal(&name, error))?;
    }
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

/// Adds a Google Drive storage with the account and the tokens of the
/// sign-in that ended: finds or makes its folder in My Drive, tests it with
/// a small object, and writes it. The sign-in is dropped after.
async fn add_google_drive(
    store: &Arc<ControlStore>,
    parameters: AddStorageParameters,
) -> Result<(), Refusal> {
    let other_fields = [
        ("account", parameters.account.is_some()),
        ("region", parameters.region.is_some()),
        ("endpoint", parameters.endpoint.is_some()),
        ("bucket", parameters.bucket.is_some()),
        ("path", parameters.path.is_some()),
        ("host", parameters.host.is_some()),
        ("user", parameters.user.is_some()),
        ("port", parameters.port.is_some()),
        ("sign_in", parameters.sign_in.is_some()),
        ("password", parameters.password.is_some()),
        ("key_file", parameters.key_file.is_some()),
        ("passphrase", parameters.passphrase.is_some()),
        ("host_key", parameters.host_key.is_some()),
        ("access_key_id", parameters.access_key_id.is_some()),
        ("secret", parameters.secret.is_some()),
    ];
    if let Some((field, _)) = other_fields.iter().find(|(_, is_given)| *is_given) {
        return Err(Refusal::storage_field_invalid(field));
    }
    let folder = google_drive_folder_name(parameters.folder.as_deref())?;
    let signed = store.change(|model| match &model.sign_in {
        Some(SignInModel {
            target:
                SignInTarget::GoogleDrive {
                    storage: None,
                    signed: Some(signed),
                },
            ..
        }) => Some(signed.clone()),
        _ => None,
    });
    let (account, grant) = signed.ok_or_else(Refusal::drive_sign_in_missing)?;
    let client = GoogleClient::compiled_or_refused()?;
    let endpoints = GoogleEndpoints::google();
    let name = parameters
        .name
        .clone()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| google_drive_default_name(&account));
    let mut machine = read_machine(store).await?;
    machine.check_new_storage_name(&name)?;
    let address =
        google_drive_address(&name, &account, &folder, &grant, client.clone(), &endpoints)
            .await
            .map_err(|error| storage_refusal(&name, error))?;
    let key = google_drive_key(&name, &grant);
    let backend = GoogleDriveBackend::new(&name, &address, &key, Some(&grant), client, &endpoints)
        .map_err(|error| storage_refusal(&name, error))?;
    check_backend(&backend)
        .await
        .map_err(|error| storage_refusal(&name, error.source))?;
    let storage = Storage {
        name: name.clone(),
        address: StorageAddress::GoogleDrive(address),
    };
    let adding = Arc::clone(store);
    tokio::task::spawn_blocking(move || {
        let environment = &adding.environment;
        let reader = ConfigReader::new(&environment.config_root);
        let writer = ConfigWriter::new(&environment.config_root, environment.platform.as_ref());
        machine
            .add_storage(
                storage,
                Some(StorageKey::GoogleDrive(key)),
                &reader,
                &writer,
            )
            .map_err(|error| config_refusal(&error))
    })
    .await
    .map_err(|_| Refusal::storage_unknown(&name))??;
    store.change(|model| {
        model.sign_in = None;
        model.storages.entry(name.clone()).or_default().is_reachable = Some(true);
    });
    start_refresh_storage(store, &name).await;
    Ok(())
}

/// Trusts the new host key of an SFTP storage whose host shows another key,
/// when the key's fingerprint is the one the person was shown.
async fn trust_host_key(
    store: &Arc<ControlStore>,
    parameters: TrustHostKeyParameters,
) -> Result<(), Refusal> {
    let TrustHostKeyParameters {
        storage: name,
        fingerprint,
    } = parameters;
    let (_, storage) = storage_of(store, &name).await?;
    let StorageAddress::Sftp(address) = &storage.address else {
        return Err(Refusal::storage_field_invalid("kind"));
    };
    let host_key = trusted_sftp_host_key(address, &fingerprint)
        .await
        .map_err(|error| storage_refusal(&name, error))?;
    let trusting = Arc::clone(store);
    let trusted_name = name.clone();
    tokio::task::spawn_blocking(move || {
        let environment = &trusting.environment;
        let reader = ConfigReader::new(&environment.config_root);
        let writer = ConfigWriter::new(&environment.config_root, environment.platform.as_ref());
        let mut machine =
            MachineConfig::open(&reader, &writer).map_err(|error| config_refusal(&error))?;
        machine
            .set_sftp_host_key(&trusted_name, host_key, &reader, &writer)
            .map_err(|error| config_refusal(&error))
    })
    .await
    .map_err(|_| Refusal::storage_unknown(&name))??;
    store.change(|model| {
        let storage = model.storages.entry(name.clone()).or_default();
        storage.failure = None;
    });
    start_refresh_storage(store, &name).await;
    Ok(())
}

/// Encrypts this machine's sites and storages, with their tokens and keys,
/// with the passphrase, and answers `{"text", "sites", "storages"}`: the
/// armored text and the two counts.
async fn export(
    store: &Arc<ControlStore>,
    parameters: ExportParameters,
) -> Result<String, Refusal> {
    let machine = read_machine(store).await?;
    let export = ConfigExport::of_machine(&machine);
    if export.is_empty() {
        return Err(Refusal::export_empty());
    }
    let passphrase = ExportPassphrase::new(parameters.passphrase)?;
    let (sites, storages) = (export.sites.len(), export.storages.len());
    let sealed = tokio::task::spawn_blocking(move || export.seal(&passphrase, None))
        .await
        .map_err(|_| Refusal::service_config_unreadable())?;
    let text = sealed.map_err(|error| {
        store
            .log
            .write(&format!("failure export {}", error_chain(&error)));
        Refusal::service_config_unreadable()
    })?;
    Ok(json!({ "text": text, "sites": sites, "storages": storages }).to_string())
}

/// Opens an export with its passphrase and imports it as `gluono settings import`
/// does: inside the configuration lock, then Gluono's git configuration
/// file again, then a check of each storage it wrote, all at once. It
/// answers what it added, replaced and skipped, and the names of the
/// storages that failed their check, which stay imported.
async fn import(
    store: &Arc<ControlStore>,
    parameters: ImportParameters,
) -> Result<String, Refusal> {
    let ImportParameters {
        text,
        passphrase,
        is_replace,
    } = parameters;
    let export = tokio::task::spawn_blocking(move || ConfigExport::open(&text, &passphrase))
        .await
        .map_err(|_| Refusal::export_damaged())??;
    let importing = Arc::clone(store);
    let (machine, import) = tokio::task::spawn_blocking(move || {
        let environment = &importing.environment;
        let reader = ConfigReader::new(&environment.config_root);
        let writer = ConfigWriter::new(&environment.config_root, environment.platform.as_ref());
        let mut machine =
            MachineConfig::open(&reader, &writer).map_err(|error| config_refusal(&error))?;
        let import = machine
            .import(&export, is_replace, &reader, &writer)
            .map_err(|error| config_refusal(&error))?;
        if !(import.added_sites.is_empty() && import.replaced_sites.is_empty()) {
            rewrite_git_setup(&importing);
        }
        Ok::<_, Refusal>((machine, import))
    })
    .await
    .map_err(|_| Refusal::service_config_unreadable())??;
    let unreachable = check_imported_storages(store, &machine, &import).await;
    if !(import.added_sites.is_empty() && import.replaced_sites.is_empty()) {
        start_refresh_repositories(store, &machine).await;
    }
    for storage in import.written_storages() {
        start_refresh_storage(store, &storage.name).await;
    }
    let names = |storages: &[Storage]| {
        storages
            .iter()
            .map(|storage| json!({ "name": storage.name }))
            .collect::<Vec<_>>()
    };
    Ok(json!({
        "added_sites": import.added_sites,
        "replaced_sites": import.replaced_sites,
        "skipped_sites": import.skipped_sites,
        "added_storages": names(&import.added_storages),
        "replaced_storages": names(&import.replaced_storages),
        "skipped_storages": names(&import.skipped_storages),
        "unreachable": unreachable,
    })
    .to_string())
}

/// Checks each storage an import wrote, all at once, as `add_storage`
/// checks one, records whether each answers, and returns the names of the
/// ones that failed.
async fn check_imported_storages(
    store: &Arc<ControlStore>,
    machine: &MachineConfig,
    import: &ConfigImport,
) -> Vec<String> {
    let mut checks = JoinSet::new();
    for storage in import.written_storages() {
        let backend = open_backend(storage, machine.secrets.storage_key(&storage.name));
        let name = storage.name.clone();
        checks.spawn(async move {
            let is_reachable = match backend {
                Ok(backend) => check_backend(backend.as_ref()).await.is_ok(),
                Err(_) => false,
            };
            (name, is_reachable)
        });
    }
    let mut unreachable = Vec::new();
    while let Some(checked) = checks.join_next().await {
        let Ok((name, is_reachable)) = checked else {
            continue;
        };
        store.change(|model| {
            model.storages.entry(name.clone()).or_default().is_reachable = Some(is_reachable);
        });
        if !is_reachable {
            unreachable.push(name);
        }
    }
    let order: Vec<&str> = import
        .written_storages()
        .map(|storage| storage.name.as_str())
        .collect();
    unreachable.sort_by_key(|name| order.iter().position(|known| known == name));
    unreachable
}

/// Turns the service's start at login on or off: `config.json` first, then
/// the service manager. A manager that refuses puts the setting back. The
/// machine's `is_start_at_login` is what the registration reads back after.
async fn set_start_at_login(store: &Arc<ControlStore>, is_on: bool) -> Result<(), Refusal> {
    store.change(|model| model.machine.failure = None);
    let setting = Arc::clone(store);
    let applied = tokio::task::spawn_blocking(move || {
        let environment = &setting.environment;
        apply_start_at_login(
            &environment.config_root,
            environment.platform.as_ref(),
            environment.is_dev,
            is_on,
        )
    })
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

/// Sets whether git uses a site's sign-in in `config.json`, then writes
/// Gluono's git configuration file again from the sites.
async fn set_site_git(store: &Arc<ControlStore>, host: String, is_on: bool) -> Result<(), Refusal> {
    let setting = Arc::clone(store);
    tokio::task::spawn_blocking(move || {
        let environment = &setting.environment;
        let config_root = &environment.config_root;
        match set_site_used_by_git(config_root, environment.platform.as_ref(), &host, is_on) {
            Ok(true) => {
                rewrite_git_setup(&setting);
                Ok(())
            }
            Ok(false) => Err(Refusal::site_unknown(&host)),
            Err(SiteTokenError::Config(error)) => Err(config_refusal(&error)),
            Err(_) => Err(Refusal::config_file_failed(config_root)),
        }
    })
    .await
    .map_err(|_| Refusal::action_invalid("set_site_used_by_git"))?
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

/// The parameters of an action on a repository.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RepositoryParameters {
    /// The site's host.
    host: String,
    /// The repository, as `owner/name`.
    repository: String,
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
    /// The site kind's name, as `github`, or `google_drive` for a Google
    /// Drive storage.
    kind: String,
    /// The Google Drive storage signed in again, or `None` for a new one.
    #[serde(default)]
    storage: Option<String>,
}

/// The parameters of an action on a storage.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StorageParameters {
    /// The storage's name.
    storage: String,
}

/// The parameters of a trusted host key.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TrustHostKeyParameters {
    /// The storage's name.
    storage: String,
    /// The fingerprint of the key the person was shown, as `SHA256:<Base64>`.
    fingerprint: String,
}

/// The parameters of an added storage, as the dialog's fields hold them.
/// It holds the storage's key, so it derives no `Debug` that shows it:
/// [`Secret`] prints a mask.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AddStorageParameters {
    /// The provider's key, as `r2`, or `directory`, `sftp` or
    /// `google_drive`.
    provider: String,
    /// The folder of a Google Drive storage, or empty for `Gluono`.
    #[serde(default)]
    folder: Option<String>,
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
    /// The directory of a directory storage, or of an SFTP storage on its
    /// server.
    #[serde(default)]
    path: Option<PathBuf>,
    /// The host of an SFTP storage.
    #[serde(default)]
    host: Option<String>,
    /// The account on an SFTP server.
    #[serde(default)]
    user: Option<String>,
    /// The port of an SFTP server, as the field holds it.
    #[serde(default)]
    port: Option<String>,
    /// How an SFTP storage's account signs in: `password` or `key`.
    #[serde(default)]
    sign_in: Option<String>,
    /// The password of an SFTP storage's account.
    #[serde(default)]
    password: Option<Secret>,
    /// The private key file of an SFTP storage's account.
    #[serde(default)]
    key_file: Option<PathBuf>,
    /// The private key's passphrase.
    #[serde(default)]
    passphrase: Option<Secret>,
    /// The fingerprint of the SFTP server's host key the person trusted.
    #[serde(default)]
    host_key: Option<String>,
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

/// The parameters of an export. The passphrase is a [`Secret`], which
/// prints a mask.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportParameters {
    /// The passphrase the text is encrypted with.
    passphrase: Secret,
}

/// The parameters of an import, as the dialog's fields hold them. The
/// passphrase is a [`Secret`], which prints a mask.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportParameters {
    /// The export's armored text.
    text: String,
    /// The passphrase that opens it.
    passphrase: Secret,
    /// Whether a site or a storage this machine has already is replaced.
    is_replace: bool,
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

/// The parameters of a change of whether git uses a site's sign-in.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SiteGitParameters {
    /// The site's host.
    host: String,
    /// Whether git uses the sign-in.
    is_on: bool,
}

/// The parameters of a change of start at login.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StartAtLoginParameters {
    /// Whether the service starts at login.
    is_on: bool,
}
