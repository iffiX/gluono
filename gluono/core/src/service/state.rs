//! The state document the page draws, `ControlState`: the machine, the
//! sites with their repositories, the storages and the sign-in in progress.
//! It is composed whole by a pure function of the configuration, the
//! secrets, the local clones' LFS states and what the service holds. No key,
//! no token and no signed address is in it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::backends::{bucket_address, google_drive_location, sftp_location};
use crate::config::{
    ConfigDocument, LanguageSetting, SecretsDocument, Storage, StorageAddress, Theme, UnknownKind,
};
use crate::constants::{
    GLUONO_VERSION, GOOGLE_DRIVE_LABEL, GOOGLE_SIGN_IN_HOST, LFS_COMMIT_EMAIL, LFS_COMMIT_NAME,
    STORAGE_KIND_GOOGLE_DRIVE,
};
use crate::errors::Refusal;
use crate::git_setup::PlanChange;
use crate::lfs::LfsVersionList;
use crate::lfs::{LfsPatternMatch, LfsPrefixFigures, LfsState, LfsSuggestion, TrackedPattern};
use crate::service::state_model::{
    ControlModel, HelperOwner, JobKind, JobStep, RepositoryModel, SignInModel, SignInTarget,
    StorageModel, repository_key,
};
use crate::sites::{
    SiteState, is_workflow_scope_missing, local_folder_of, site_kind_host, site_kind_label,
    site_kind_name, site_state,
};
use crate::system::{GitLfsProgress, GitProgram};

/// Returns the document of the configuration and of what the service
/// holds.
pub(super) fn compose_state(inputs: &ControlInputs<'_>) -> ControlState {
    let model = inputs.model;
    ControlState {
        revision: 0,
        machine: compose_machine(inputs),
        sites: inputs
            .document
            .sites
            .iter()
            .map(|site| {
                let held = model.sites.get(&site.host);
                ControlSite {
                    kind: site_kind_name(site.kind).to_owned(),
                    label: site_kind_label(site.kind).to_owned(),
                    is_kind_unknown: false,
                    host: site.host.clone(),
                    account: site.account.clone(),
                    state: site_state(inputs.secrets, site),
                    is_workflow_scope_missing: is_workflow_scope_missing(inputs.secrets, site),
                    is_used_by_git: site.is_used_by_git,
                    fetched_at: held.and_then(|held| held.fetched_at),
                    repositories: held
                        .map(|held| {
                            held.repositories
                                .iter()
                                .map(|repository| {
                                    compose_repository(
                                        inputs,
                                        &site.host,
                                        &repository.name,
                                        repository.is_public,
                                        repository.lfs_state.as_ref(),
                                    )
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                    job: held.and_then(|held| held.job).map(ControlJob::of),
                    failure: held
                        .and_then(|held| held.failure.as_ref())
                        .map(ControlFailure::of),
                }
            })
            .chain(
                inputs
                    .document
                    .unknown_sites
                    .iter()
                    .map(compose_unknown_site),
            )
            .collect(),
        storages: inputs
            .document
            .storages
            .iter()
            .map(|storage| {
                let key = inputs.secrets.storage_key(&storage.name);
                match storage.unknown_kind(key) {
                    Some(kind) => compose_unknown_storage(storage, kind),
                    None => compose_storage(storage, model.storages.get(&storage.name)),
                }
            })
            .collect(),
        sign_in: model.sign_in.as_ref().map(compose_sign_in),
    }
}

/// Returns the LFS state's word in the document: `none`, `site` or
/// `storage`, and `unknown` without a state.
fn lfs_word(state: Option<&LfsState>) -> &'static str {
    match state {
        Some(LfsState::NoLfs { .. }) => "none",
        Some(LfsState::SiteLfs { .. }) => "site",
        Some(LfsState::Storage { .. }) => "storage",
        None => "unknown",
    }
}

/// Returns the machine's part of the document.
fn compose_machine(inputs: &ControlInputs<'_>) -> ControlMachine {
    let held = &inputs.model.machine;
    let update = &inputs.model.update;
    ControlMachine {
        version: GLUONO_VERSION,
        git: held.git.clone(),
        git_lfs: held.git_lfs.clone(),
        credential_helper: held.credential_helper,
        port: inputs.port,
        config_dir: inputs.config_dir.display().to_string(),
        is_start_at_login: held.is_start_at_login,
        clone_parent: inputs
            .document
            .clone_parent
            .as_ref()
            .map(|parent| parent.display().to_string()),
        language: match &inputs.document.appearance.language {
            LanguageSetting::Unknown(_) => LanguageSetting::System,
            language => language.clone(),
        },
        theme: match &inputs.document.appearance.theme {
            Theme::Unknown(_) => Theme::System,
            theme => theme.clone(),
        },
        update: ControlUpdate {
            checked_at: update.checked_at,
            latest: update.latest.clone(),
            address: update.address.clone(),
            is_newer: update.is_newer,
            job: update.job.map(ControlJob::of),
            failure: update.failure.as_ref().map(ControlFailure::of),
        },
        failure: held.failure.as_ref().map(ControlFailure::of),
        init: held.init_plan.as_ref().map(|plan| ControlInit {
            is_done: plan.is_set_up,
            changes: plan.changes.clone(),
            missing: [
                (GitProgram::Git, held.git.is_none()),
                (GitProgram::GitLfs, held.git_lfs.is_none()),
            ]
            .into_iter()
            .filter(|(_, is_missing)| *is_missing)
            .map(|(program, _)| program.name())
            .collect(),
            job: held.init_job.map(ControlJob::of),
            failure: held.init_failure.as_ref().map(ControlFailure::of),
        }),
        commit_name: LFS_COMMIT_NAME,
        commit_email: LFS_COMMIT_EMAIL,
    }
}

/// Returns a repository of a site. A repository with a local folder takes
/// its LFS state from the folder, and any other the state the site gave. A
/// recorded folder that is not on disk, absent from the local states, has
/// the state the site gave and the failure `folder_missing`.
fn compose_repository(
    inputs: &ControlInputs<'_>,
    host: &str,
    full_name: &str,
    is_public: bool,
    listed_state: Option<&LfsState>,
) -> ControlRepository {
    let folder = local_folder_of(&inputs.document.repositories, host, full_name);
    let local_state = folder.and_then(|folder| inputs.local_states.get(folder));
    let missing = folder.filter(|_| local_state.is_none());
    let state = match local_state {
        Some(state) => state.as_ref(),
        None => listed_state,
    };
    let held = inputs
        .model
        .repositories
        .get(&repository_key(host, full_name));
    let local = held.filter(|_| local_state.is_some());
    let (storage, prefix) = match state {
        Some(LfsState::Storage {
            storage, prefix, ..
        }) => (Some(storage.clone()), Some(prefix.clone())),
        Some(LfsState::SiteLfs { .. } | LfsState::NoLfs { .. }) | None => (None, None),
    };
    let tracked = state.map(LfsState::tracked_patterns).unwrap_or_default();
    let usage = match (&storage, &prefix, local_state) {
        (Some(storage), Some(prefix), Some(_)) => usage_of(inputs.model, storage, prefix),
        _ => None,
    };
    ControlRepository {
        name: full_name.rsplit('/').next().unwrap_or(full_name).to_owned(),
        full_name: full_name.to_owned(),
        is_public,
        lfs: lfs_word(state),
        storage,
        prefix,
        folder: folder.map(|folder| folder.display().to_string()),
        patterns: tracked.iter().map(TrackedPattern::label).collect(),
        pattern_files: tracked
            .iter()
            .filter(|pattern| !pattern.is_top())
            .map(|pattern| (pattern.label(), pattern.file.clone()))
            .collect(),
        matches: local.map(|held| held.matches.clone()).unwrap_or_default(),
        usage,
        suggestions: local
            .map(|held| held.suggestions.clone())
            .unwrap_or_default(),
        is_gluono_identity: local.is_some_and(|held| held.is_gluono_identity),
        is_push_due: local.is_some_and(|held| held.is_push_due),
        lfs_settings: local
            .map(|held| {
                held.lfs_settings
                    .iter()
                    .map(|(key, value)| ControlLfsSetting {
                        key: key.clone(),
                        value: value.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        lfs_server: local.and_then(|held| held.lfs_server.clone()),
        leftover_files: local
            .map(|held| held.leftover_files.clone())
            .unwrap_or_default(),
        leftover_index_lock: local.and_then(|held| held.leftover_index_lock.clone()),
        job: held.and_then(repository_job),
        failure: match missing {
            Some(folder) => Some(ControlFailure::of(&Refusal::folder_missing(folder))),
            None => held
                .and_then(|held| held.failure.as_ref())
                .map(ControlFailure::of),
        },
    }
}

/// Returns the job running on a repository, with the step and the transfer
/// of a configure or a clone.
fn repository_job(held: &RepositoryModel) -> Option<ControlJob> {
    let (kind, percent) = held.job?;
    let (step, transfer) = held.job_step.unzip();
    Some(ControlJob {
        kind,
        percent,
        step,
        transfer: transfer.flatten().map(ControlTransfer::of),
    })
}

/// Returns a repository's usage from the figures of its storage, or `None`
/// when the storage's figures lack the prefix's sets.
fn usage_of(model: &ControlModel, storage: &str, prefix: &str) -> Option<ControlUsage> {
    let figures = model.storages.get(storage)?.figures.as_ref()?;
    let prefix = figures
        .prefixes
        .iter()
        .find(|figures| figures.prefix == prefix)?;
    Some(ControlUsage {
        in_use: prefix.in_use?,
        obsolete: prefix.obsolete?,
        trash: prefix.trash,
    })
}

/// Returns a site of a kind this Gluono does not know: its kind as the file
/// writes it, its host and account when it names them, and nothing else.
fn compose_unknown_site(entry: &UnknownKind) -> ControlSite {
    let text = |field: &str| entry.fields.text(field).unwrap_or_default().to_owned();
    ControlSite {
        kind: entry.kind.clone(),
        label: entry.kind.clone(),
        is_kind_unknown: true,
        host: text("host"),
        account: text("account"),
        state: SiteState::Ok,
        is_workflow_scope_missing: false,
        is_used_by_git: false,
        fetched_at: None,
        repositories: Vec::new(),
        job: None,
        failure: None,
    }
}

/// Returns a storage whose address or key is of a kind this Gluono does
/// not know: its name and that kind, and nothing else.
fn compose_unknown_storage(storage: &Storage, kind: &str) -> ControlStorage {
    ControlStorage {
        name: storage.name.clone(),
        kind: kind.to_owned(),
        is_kind_unknown: true,
        provider: None,
        state: None,
        address: String::new(),
        size: 0,
        objects: 0,
        trash: 0,
        obsolete: 0,
        prefixes: Vec::new(),
        clean: None,
        purge: None,
        job: None,
        failure: None,
    }
}

/// Returns a storage of a kind this Gluono knows.
fn compose_storage(storage: &Storage, held: Option<&StorageModel>) -> ControlStorage {
    let (kind, provider, address) = match &storage.address {
        StorageAddress::Unknown(entry) => return compose_unknown_storage(storage, &entry.kind),
        StorageAddress::S3(address) => (
            "s3",
            Some(address.provider.facts().key),
            bucket_address(address),
        ),
        StorageAddress::Directory(address) => {
            ("directory", None, address.path.display().to_string())
        }
        StorageAddress::Sftp(address) => ("sftp", None, sftp_location(address)),
        StorageAddress::GoogleDrive(address) => (
            STORAGE_KIND_GOOGLE_DRIVE,
            None,
            google_drive_location(address),
        ),
    };
    let figures = held.and_then(|held| held.figures.as_ref());
    let prefixes = figures
        .map(|figures| figures.prefixes.clone())
        .unwrap_or_default();
    ControlStorage {
        name: storage.name.clone(),
        kind: kind.to_owned(),
        is_kind_unknown: false,
        provider,
        state: held.and_then(|held| held.is_reachable).map(|is_reachable| {
            if is_reachable { "ok" } else { "unreachable" }
        }),
        address,
        size: figures.map_or(0, |figures| figures.size),
        objects: figures.map_or(0, |figures| figures.objects),
        trash: figures.map_or(0, |figures| figures.trash),
        obsolete: prefixes.iter().filter_map(|prefix| prefix.obsolete).sum(),
        prefixes,
        clean: held
            .and_then(|held| held.clean.as_ref())
            .map(|clean| ControlClean {
                repositories: compose_list(&clean.list),
                refused: clean
                    .refused
                    .iter()
                    .map(|(prefix, refusal)| ControlCleanRefusal {
                        prefix: prefix.clone(),
                        failure: ControlFailure::of(refusal),
                    })
                    .collect(),
                size: clean.list.bytes(),
                objects: clean.list.object_count(),
            }),
        purge: held
            .and_then(|held| held.purge.as_ref())
            .map(|purge| ControlPurge {
                repositories: compose_list(&purge.list),
                size: purge.list.bytes(),
                objects: purge.list.object_count(),
            }),
        job: held.and_then(|held| held.job).map(ControlJob::of),
        failure: held
            .and_then(|held| held.failure.as_ref())
            .map(ControlFailure::of),
    }
}

/// Returns the repositories of a dialog's list.
fn compose_list(list: &LfsVersionList) -> Vec<ControlListedRepository> {
    list.repositories
        .iter()
        .map(|repository| ControlListedRepository {
            prefix: repository.prefix.as_str().to_owned(),
            size: repository.bytes,
            objects: repository.objects,
            files: repository.files.as_ref().map(|files| {
                files
                    .iter()
                    .map(|file| ControlListedFile {
                        path: file.path.clone(),
                        count: file.versions.len(),
                        size: file.bytes,
                        versions: file
                            .versions
                            .iter()
                            .map(|version| ControlListedVersion {
                                commit: version.commit.as_ref().map(|commit| commit.commit.clone()),
                                committed_at: version
                                    .commit
                                    .as_ref()
                                    .map(|commit| commit.committed_at),
                                size: version.size,
                            })
                            .collect(),
                    })
                    .collect()
            }),
        })
        .collect()
}

/// Returns the sign-in in progress, or the one that failed.
fn compose_sign_in(held: &SignInModel) -> ControlSignIn {
    let (kind, label, host, account, storage) = match &held.target {
        SignInTarget::Site(kind) => (
            site_kind_name(*kind),
            site_kind_label(*kind),
            site_kind_host(*kind),
            None,
            None,
        ),
        SignInTarget::GoogleDrive { storage, signed } => (
            STORAGE_KIND_GOOGLE_DRIVE,
            GOOGLE_DRIVE_LABEL,
            GOOGLE_SIGN_IN_HOST,
            signed.as_ref().map(|(account, _)| account.clone()),
            storage.clone(),
        ),
    };
    ControlSignIn {
        kind,
        label,
        host,
        user_code: held.user_code.clone(),
        address: held.address.clone(),
        is_running: held.is_running,
        account,
        storage,
        failure: held.failure.as_ref().map(ControlFailure::of),
    }
}

/// What the document is composed of.
#[derive(Debug, Clone, Copy)]
pub(super) struct ControlInputs<'a> {
    /// The configuration document.
    pub(super) document: &'a ConfigDocument,
    /// The secrets. Only whether a site has a token is read.
    pub(super) secrets: &'a SecretsDocument,
    /// What the service holds.
    pub(super) model: &'a ControlModel,
    /// The LFS state of each local folder of `document` on disk, keyed by
    /// the folder as recorded, `None` for a folder that cannot be read. A
    /// recorded folder not on disk is absent.
    pub(super) local_states: &'a BTreeMap<PathBuf, Option<LfsState>>,
    /// The configuration root.
    pub(super) config_dir: &'a Path,
    /// The service's port.
    pub(super) port: u16,
}

/// The state document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlState {
    /// The document's number: each document sent has a greater one than the
    /// one before, so a page drops a document older than the one it drew.
    pub revision: u64,
    /// This machine.
    pub machine: ControlMachine,
    /// The sites, in the order of `config.json`.
    pub sites: Vec<ControlSite>,
    /// The storages, in the order of `config.json`.
    pub storages: Vec<ControlStorage>,
    /// The sign-in in progress, or the one that failed, or `None`.
    pub sign_in: Option<ControlSignIn>,
}

/// This machine: Gluono, git and the settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlMachine {
    /// Gluono's version.
    pub version: &'static str,
    /// git's version, or `None` when git does not run.
    pub git: Option<String>,
    /// git-lfs's version, or `None` when git-lfs does not run.
    pub git_lfs: Option<String>,
    /// Whose credential helper git runs for the service's address:
    /// Gluono's, another, or none. `None` before git was read.
    pub credential_helper: Option<HelperOwner>,
    /// The service's port.
    pub port: u16,
    /// The configuration root.
    pub config_dir: String,
    /// Whether the service manager starts the service when the person logs
    /// in, as its registration reads back. `false` under `--dev`.
    pub is_start_at_login: bool,
    /// The folder the last clone went into, where the clone's folder dialog
    /// opens.
    pub clone_parent: Option<String>,
    /// The language the person chose.
    pub language: LanguageSetting,
    /// The theme the person chose.
    pub theme: Theme,
    /// The last update check.
    pub update: ControlUpdate,
    /// The failure of the last change of a setting.
    pub failure: Option<ControlFailure>,
    /// What an init changes for this account, or `None` before the probe.
    pub init: Option<ControlInit>,
    /// The name a configure's commits carry when git has no identity the
    /// person configured.
    pub commit_name: &'static str,
    /// The email a configure's commits carry when git has no identity the
    /// person configured.
    pub commit_email: &'static str,
}

/// What an init changes for this account, and the init running.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlInit {
    /// Whether this account is set up, by the rule of
    /// [`InitPlan::is_set_up`](crate::git_setup::InitPlan::is_set_up).
    pub is_done: bool,
    /// Each place the init changes, with the lines it removes and adds.
    pub changes: Vec<PlanChange>,
    /// The programs git setup needs that do not run: `git`, `git-lfs`.
    pub missing: Vec<&'static str>,
    /// The init running.
    pub job: Option<ControlJob>,
    /// The failure of the last init.
    pub failure: Option<ControlFailure>,
}

/// The last update check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlUpdate {
    /// When the check ended, in seconds since the Unix epoch.
    pub checked_at: Option<u64>,
    /// The latest release's version.
    pub latest: Option<String>,
    /// The latest release's page.
    pub address: Option<String>,
    /// Whether the latest release is newer than this program.
    pub is_newer: bool,
    /// The check running.
    pub job: Option<ControlJob>,
    /// The failure of the last check.
    pub failure: Option<ControlFailure>,
}

/// A site and its repositories.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlSite {
    /// The kind's name, as `github`, or as the file writes a kind this
    /// Gluono does not know.
    pub kind: String,
    /// The kind's name the window shows, as `GitHub`, or the kind as the
    /// file writes it.
    pub label: String,
    /// Whether the site's kind is one this Gluono does not know. Such a
    /// site has no repository, no job and no failure.
    pub is_kind_unknown: bool,
    /// The host.
    pub host: String,
    /// The account.
    pub account: String,
    /// The state of the sign-in.
    pub state: SiteState,
    /// Whether the signed-in site's token lacks the scope a push of a
    /// workflow file needs.
    pub is_workflow_scope_missing: bool,
    /// Whether git uses the site's sign-in.
    pub is_used_by_git: bool,
    /// When the site answered last, in seconds since the Unix epoch.
    pub fetched_at: Option<u64>,
    /// The repositories, in the site's order.
    pub repositories: Vec<ControlRepository>,
    /// The refresh running.
    pub job: Option<ControlJob>,
    /// The failure of the last refresh.
    pub failure: Option<ControlFailure>,
}

/// A repository of a site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlRepository {
    /// The repository's name, without its owner.
    pub name: String,
    /// The repository, as `owner/name`.
    pub full_name: String,
    /// Whether anyone can read the repository.
    pub is_public: bool,
    /// The LFS state: `none`, `site`, `storage` or `unknown`.
    pub lfs: &'static str,
    /// The storage, for the state `storage`.
    pub storage: Option<String>,
    /// The prefix in the storage, for the state `storage`.
    pub prefix: Option<String>,
    /// The local folder, or `None`.
    pub folder: Option<String>,
    /// The tracked patterns of every attributes file, as
    /// [`TrackedPattern::label`] shows them, in git's order of the files.
    pub patterns: Vec<String>,
    /// The file of each pattern of `patterns` that is not in the top
    /// folder's `.gitattributes`, by its label.
    pub pattern_files: BTreeMap<String, String>,
    /// What each tracked pattern matches in the local clone.
    pub matches: Vec<LfsPatternMatch>,
    /// The bytes in use, obsolete and in the trash, for a repository on a
    /// storage with a local folder.
    pub usage: Option<ControlUsage>,
    /// The patterns the scan of the local clone's large files suggests.
    pub suggestions: Vec<LfsSuggestion>,
    /// Whether a configure's commits in the local clone carry Gluono's
    /// identity, `false` with no local clone.
    pub is_gluono_identity: bool,
    /// Whether a push of the local clone's branch has commits to send,
    /// `false` with no local clone.
    pub is_push_due: bool,
    /// The settings of the local clone's own git configuration that give
    /// git-lfs an LFS address, which a configure to a storage removes.
    pub lfs_settings: Vec<ControlLfsSetting>,
    /// The address of another LFS server that the local clone's
    /// `.lfsconfig` names, which a configure to a storage replaces.
    pub lfs_server: Option<String>,
    /// The files a configure run the system stopped left in the local
    /// clone, which the next configure puts back or removes.
    pub leftover_files: Vec<String>,
    /// git's lock of the index that the next configure removes with that
    /// leftover, as a path from the top folder, or `None`.
    pub leftover_index_lock: Option<String>,
    /// The job running on the repository.
    pub job: Option<ControlJob>,
    /// The failure of the last action on the repository.
    pub failure: Option<ControlFailure>,
}

/// A setting of a local clone's own git configuration that gives git-lfs an
/// LFS address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlLfsSetting {
    /// The setting, as `lfs.url`.
    pub key: String,
    /// The address, with its password masked.
    pub value: String,
}

/// A repository's bytes in its storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ControlUsage {
    /// The bytes in use.
    pub in_use: u64,
    /// The bytes obsolete.
    pub obsolete: u64,
    /// The bytes in the trash.
    pub trash: u64,
}

/// A storage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlStorage {
    /// The storage's name.
    pub name: String,
    /// The kind: `s3`, `directory` or `sftp`, or as the file writes a kind
    /// this Gluono does not know.
    pub kind: String,
    /// Whether the storage's address or key is of a kind this Gluono does
    /// not know. Such a storage has no address, no figures, no job and no
    /// failure.
    pub is_kind_unknown: bool,
    /// The provider of an S3 storage, as `r2`.
    pub provider: Option<&'static str>,
    /// `ok` or `unreachable`, or `None` before the first probe.
    pub state: Option<&'static str>,
    /// The address: the bucket's or the directory.
    pub address: String,
    /// The bytes of every object, the trash's among them.
    pub size: u64,
    /// The number of objects, the trash's among them.
    pub objects: u64,
    /// The bytes in the trash.
    pub trash: u64,
    /// The bytes obsolete of every prefix.
    pub obsolete: u64,
    /// Each prefix with an object or a trash entry, in prefix order.
    pub prefixes: Vec<LfsPrefixFigures>,
    /// The clean planned last, or `None`.
    pub clean: Option<ControlClean>,
    /// The trash read last to empty it, or `None`.
    pub purge: Option<ControlPurge>,
    /// The job running on the storage.
    pub job: Option<ControlJob>,
    /// The failure of the last action on the storage.
    pub failure: Option<ControlFailure>,
}

/// A planned clean of a storage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlClean {
    /// Each repository with objects to move, in prefix order.
    pub repositories: Vec<ControlListedRepository>,
    /// Each repository left out, with why.
    pub refused: Vec<ControlCleanRefusal>,
    /// The bytes the clean frees.
    pub size: u64,
    /// The number of objects the clean moves.
    pub objects: usize,
}

/// A storage's trash read to empty it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlPurge {
    /// Each repository with objects in the trash, in prefix order.
    pub repositories: Vec<ControlListedRepository>,
    /// The bytes the emptying deletes.
    pub size: u64,
    /// The number of objects it deletes.
    pub objects: usize,
}

/// A repository of a planned clean or of a trash read to empty it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlListedRepository {
    /// The prefix, as `<account>/<repository>`.
    pub prefix: String,
    /// The bytes of its objects.
    pub size: u64,
    /// The number of its objects.
    pub objects: usize,
    /// Each file, largest first, or `None` without a local folder here.
    pub files: Option<Vec<ControlListedFile>>,
}

/// A file of a repository of a list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlListedFile {
    /// The file's path from the top folder.
    pub path: String,
    /// The number of its versions.
    pub count: usize,
    /// Their bytes.
    pub size: u64,
    /// Each version, newest commit first.
    pub versions: Vec<ControlListedVersion>,
}

/// A version of a file of a list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlListedVersion {
    /// The id of the commit `gluono repo lfs versions` names it by, or
    /// `None` for no known commit.
    pub commit: Option<String>,
    /// That commit's time, or `None`.
    pub committed_at: Option<u64>,
    /// The version's bytes.
    pub size: u64,
}

/// A repository a planned clean left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlCleanRefusal {
    /// The prefix, as `<account>/<repository>`.
    pub prefix: String,
    /// Why it is left out.
    pub failure: ControlFailure,
}

/// A sign-in in progress, or one that failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlSignIn {
    /// The kind's name, as `github`.
    pub kind: &'static str,
    /// The kind's name the window shows.
    pub label: &'static str,
    /// The host.
    pub host: &'static str,
    /// The one-time code, once the site gave it.
    pub user_code: Option<String>,
    /// The page where the person enters the code.
    pub address: Option<String>,
    /// Whether the sign-in waits for the person.
    pub is_running: bool,
    /// The account a new Google Drive storage's sign-in named once it
    /// ended with a token, else `None`.
    pub account: Option<String>,
    /// The Google Drive storage a sign-in signs in again, else `None`.
    pub storage: Option<String>,
    /// Why the sign-in ended without a token.
    pub failure: Option<ControlFailure>,
}

/// A job running on a thing of the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ControlJob {
    /// The job's kind.
    pub kind: JobKind,
    /// How far the job is, from 0 to 100, for a job that tells.
    pub percent: Option<u8>,
    /// The step a configure or a clone is in.
    pub step: Option<JobStep>,
    /// How far the transfer of a configure's or a clone's step is, as
    /// git-lfs prints it.
    pub transfer: Option<ControlTransfer>,
}

impl ControlJob {
    /// Returns a job of a kind that tells no percentage.
    fn of(kind: JobKind) -> Self {
        Self {
            kind,
            percent: None,
            step: None,
            transfer: None,
        }
    }
}

/// How far a transfer of LFS objects is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ControlTransfer {
    /// The objects done.
    pub objects: u64,
    /// The objects counted so far.
    pub objects_total: u64,
    /// The bytes done.
    pub bytes: u64,
    /// The bytes a second, or `None` before one was measured.
    pub rate: Option<u64>,
}

impl ControlTransfer {
    fn of(progress: GitLfsProgress) -> Self {
        Self {
            objects: progress.objects,
            objects_total: progress.objects_total,
            bytes: progress.bytes,
            rate: progress.rate,
        }
    }
}

/// The code an action ended in, with its parameters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlFailure {
    /// The code, as `folder_remote_mismatch`.
    pub code: &'static str,
    /// The code's parameters, by name.
    pub parameters: BTreeMap<&'static str, String>,
}

impl ControlFailure {
    /// Returns the failure of a refusal.
    pub fn of(refusal: &Refusal) -> Self {
        Self {
            code: refusal.code().as_str(),
            parameters: refusal.parameters().iter().cloned().collect(),
        }
    }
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
    use super::*;
    use crate::backends::S3Provider;
    use crate::config::UnknownFields;
    use crate::config::{
        DirectoryAddress, Repository, S3Address, Secret, Site, SiteKind, SiteToken, StorageKey,
    };
    use crate::lfs::{LfsFileFigures, LfsStorageFigures};
    use crate::service::state_model::{SiteModel, StorageModel};
    use crate::sites::CachedRepository;

    const MACHINE_KEY: &str = "machine-key-planted-0123456789abcdef";
    const TOKEN: &str = "token-planted-0123456789";
    const REFRESH_TOKEN: &str = "refresh-planted-0123456789";
    const KEY_ID: &str = "key-id-planted-0123456789";
    const SECRET: &str = "secret-planted-0123456789";

    fn document() -> ConfigDocument {
        ConfigDocument {
            sites: vec![Site {
                kind: SiteKind::Github,
                host: "github.com".to_owned(),
                account: "sample-account".to_owned(),
                scopes: Some(vec!["repo".to_owned(), "workflow".to_owned()]),
                is_used_by_git: true,
                unknown_fields: UnknownFields::default(),
            }],
            storages: vec![
                Storage {
                    name: "r2-main".to_owned(),
                    address: StorageAddress::S3(S3Address {
                        provider: S3Provider::Aws,
                        endpoint: "https://s3.eu-west-1.amazonaws.com".to_owned(),
                        bucket: "gluono-main".to_owned(),
                        region: "eu-west-1".to_owned(),
                        is_path_style: false,
                        unknown_fields: UnknownFields::default(),
                    }),
                    unknown_fields: UnknownFields::default(),
                },
                Storage {
                    name: "lab-nas".to_owned(),
                    address: StorageAddress::Directory(DirectoryAddress {
                        path: PathBuf::from("/srv/nas"),
                        unknown_fields: UnknownFields::default(),
                    }),
                    unknown_fields: UnknownFields::default(),
                },
            ],
            repositories: vec![Repository {
                host: "github.com".to_owned(),
                name: "sample-account/atlas".to_owned(),
                folder: PathBuf::from("/work/atlas"),
                unknown_fields: UnknownFields::default(),
            }],
            ..ConfigDocument::default()
        }
    }

    fn secrets() -> SecretsDocument {
        SecretsDocument {
            gluono: GLUONO_VERSION.to_owned(),
            machine_key: Secret::new(MACHINE_KEY.to_owned()),
            sites: vec![SiteToken {
                host: "github.com".to_owned(),
                account: "sample-account".to_owned(),
                token: Secret::new(TOKEN.to_owned()),
                refresh_token: Some(Secret::new(REFRESH_TOKEN.to_owned())),
                expires_at: Some(1_800_000_000),
                unknown_fields: UnknownFields::default(),
            }],
            storages: vec![StorageKey::S3(crate::config::S3Key {
                name: "r2-main".to_owned(),
                access_key_id: KEY_ID.to_owned(),
                secret_access_key: Secret::new(SECRET.to_owned()),
                unknown_fields: UnknownFields::default(),
            })],
            unknown_fields: UnknownFields::default(),
        }
    }

    fn model() -> ControlModel {
        let mut model = ControlModel::default();
        model.sites.insert(
            "github.com".to_owned(),
            SiteModel {
                repositories: vec![
                    CachedRepository {
                        name: "sample-account/atlas".to_owned(),
                        is_public: false,
                        lfs_state: None,
                        revision: None,
                    },
                    CachedRepository {
                        name: "sample-account/lantern".to_owned(),
                        is_public: true,
                        lfs_state: Some(LfsState::SiteLfs {
                            tracked_patterns: vec![
                                TrackedPattern::top("*.png"),
                                TrackedPattern {
                                    pattern: "*.bin".to_owned(),
                                    file: "assets/.gitattributes".to_owned(),
                                },
                            ],
                        }),
                        revision: None,
                    },
                ],
                fetched_at: Some(1_700_000_000),
                job: None,
                failure: None,
            },
        );
        model.storages.insert(
            "lab-nas".to_owned(),
            StorageModel {
                is_reachable: Some(true),
                figures: Some(LfsStorageFigures {
                    size: 300,
                    objects: 3,
                    trash: 50,
                    prefixes: vec![LfsPrefixFigures {
                        prefix: "sample-account/atlas".to_owned(),
                        size: 250,
                        objects: 2,
                        trash: 50,
                        in_use: Some(100),
                        obsolete: Some(150),
                        files: vec![LfsFileFigures {
                            path: "a.bin".to_owned(),
                            pattern: Some("*.bin".to_owned()),
                            in_use: 100,
                            obsolete_count: 1,
                            obsolete: 150,
                        }],
                    }],
                }),
                ..StorageModel::default()
            },
        );
        model.storages.insert(
            "r2-main".to_owned(),
            StorageModel {
                is_reachable: Some(false),
                failure: Some(Refusal::storage_unreachable("r2-main")),
                job: Some(JobKind::Refresh),
                ..StorageModel::default()
            },
        );
        model
    }

    fn compose(model: &ControlModel, secrets: &SecretsDocument) -> ControlState {
        let document = document();
        let mut local_states = BTreeMap::new();
        local_states.insert(
            PathBuf::from("/work/atlas"),
            Some(LfsState::Storage {
                storage: "lab-nas".to_owned(),
                prefix: "sample-account/atlas".to_owned(),
                tracked_patterns: vec![TrackedPattern::top("*.bin")],
            }),
        );
        compose_state(&ControlInputs {
            document: &document,
            secrets,
            model,
            local_states: &local_states,
            config_dir: Path::new("/config"),
            port: 23246,
        })
    }

    #[test]
    fn a_site_and_storages_of_an_unknown_kind_show_their_kind_and_nothing_else() {
        let mut document = document();
        document.unknown_sites.push(
            serde_json::from_str(r#"{"kind": "gitlab", "host": "gitlab.com", "account": "b"}"#)
                .unwrap(),
        );
        document.storages.push(
            serde_json::from_str(r#"{"name": "drive", "address": {"kind": "onedrive"}}"#).unwrap(),
        );
        let mut secrets = secrets();
        secrets.storages = vec![
            serde_json::from_str(r#"{"kind": "s3_session", "name": "r2-main", "session": "s"}"#)
                .unwrap(),
        ];
        let state = compose_state(&ControlInputs {
            document: &document,
            secrets: &secrets,
            model: &model(),
            local_states: &BTreeMap::new(),
            config_dir: Path::new("/config"),
            port: 23246,
        });
        let gitlab = state.sites.last().unwrap();
        assert!(gitlab.is_kind_unknown);
        assert_eq!(
            (
                gitlab.label.as_str(),
                gitlab.host.as_str(),
                gitlab.account.as_str()
            ),
            ("gitlab", "gitlab.com", "b")
        );
        assert!(gitlab.repositories.is_empty());
        assert!(!state.sites[0].is_kind_unknown);
        let kinds: Vec<(&str, &str, bool)> = state
            .storages
            .iter()
            .map(|storage| {
                (
                    storage.name.as_str(),
                    storage.kind.as_str(),
                    storage.is_kind_unknown,
                )
            })
            .collect();
        assert_eq!(
            kinds,
            [
                ("r2-main", "s3_session", true),
                ("lab-nas", "directory", false),
                ("drive", "onedrive", true)
            ]
        );
        assert_eq!(state.storages[0].address, "");
        assert!(state.storages[0].prefixes.is_empty() && state.storages[0].job.is_none());
    }

    #[test]
    fn a_repository_with_a_local_folder_takes_its_state_and_usage_from_there() {
        let state = compose(&model(), &secrets());
        let site = &state.sites[0];
        assert_eq!(site.label, "GitHub");
        assert_eq!(site.state, SiteState::Ok);
        let atlas = &site.repositories[0];
        assert_eq!(atlas.name, "atlas");
        assert_eq!(atlas.full_name, "sample-account/atlas");
        assert_eq!(atlas.lfs, "storage");
        assert_eq!(atlas.storage.as_deref(), Some("lab-nas"));
        assert_eq!(atlas.folder.as_deref(), Some("/work/atlas"));
        assert_eq!(atlas.patterns, ["*.bin"]);
        assert_eq!(
            atlas.usage,
            Some(ControlUsage {
                in_use: 100,
                obsolete: 150,
                trash: 50
            })
        );
        let lantern = &site.repositories[1];
        assert_eq!(lantern.lfs, "site");
        assert_eq!(lantern.patterns, ["*.png", "*.bin (assets/)"]);
        assert_eq!(
            lantern.pattern_files,
            BTreeMap::from([(
                "*.bin (assets/)".to_owned(),
                "assets/.gitattributes".to_owned()
            )])
        );
        assert!(atlas.pattern_files.is_empty());
        assert_eq!(lantern.folder, None);
        assert_eq!(lantern.usage, None);
    }

    #[test]
    fn a_local_clone_with_patterns_and_no_lfs_shows_the_addresses_a_storage_replaces() {
        let document = document();
        let mut model = model();
        model.repositories.insert(
            repository_key("github.com", "sample-account/atlas"),
            RepositoryModel {
                lfs_settings: vec![(
                    "lfs.url".to_owned(),
                    "https://user:***@lfs.example.com/a".to_owned(),
                )],
                lfs_server: Some("https://lfs.example.com/b".to_owned()),
                ..RepositoryModel::default()
            },
        );
        let local_states = BTreeMap::from([(
            PathBuf::from("/work/atlas"),
            Some(LfsState::NoLfs {
                tracked_patterns: vec![TrackedPattern::top("*.bin")],
            }),
        )]);
        let state = compose_state(&ControlInputs {
            document: &document,
            secrets: &secrets(),
            model: &model,
            local_states: &local_states,
            config_dir: Path::new("/config"),
            port: 23246,
        });
        let atlas = &state.sites[0].repositories[0];
        assert_eq!(atlas.lfs, "none");
        assert_eq!(atlas.patterns, ["*.bin"]);
        assert_eq!(
            atlas.lfs_settings,
            [ControlLfsSetting {
                key: "lfs.url".to_owned(),
                value: "https://user:***@lfs.example.com/a".to_owned(),
            }]
        );
        assert_eq!(
            atlas.lfs_server.as_deref(),
            Some("https://lfs.example.com/b")
        );
        let lantern = &state.sites[0].repositories[1];
        assert!(lantern.lfs_settings.is_empty());
        assert_eq!(lantern.lfs_server, None);
    }

    #[test]
    fn a_recorded_folder_not_on_disk_takes_the_site_s_state_and_folder_missing() {
        let document = document();
        let mut model = model();
        if let Some(site) = model.sites.get_mut("github.com") {
            site.repositories[0].lfs_state = Some(LfsState::SiteLfs {
                tracked_patterns: vec![TrackedPattern::top("*.psd")],
            });
        }
        let state = compose_state(&ControlInputs {
            document: &document,
            secrets: &secrets(),
            model: &model,
            local_states: &BTreeMap::new(),
            config_dir: Path::new("/config"),
            port: 23246,
        });
        let atlas = &state.sites[0].repositories[0];
        assert_eq!(atlas.lfs, "site");
        assert_eq!(atlas.patterns, ["*.psd"]);
        assert_eq!(atlas.folder.as_deref(), Some("/work/atlas"));
        assert_eq!(atlas.usage, None);
        let failure = atlas.failure.as_ref().unwrap();
        assert_eq!(failure.code, "folder_missing");
        assert_eq!(failure.parameters["folder"], "/work/atlas");
    }

    #[test]
    fn a_storage_shows_its_address_figures_state_job_and_failure() {
        let state = compose(&model(), &secrets());
        let r2 = &state.storages[0];
        assert_eq!(r2.address, "https://gluono-main.s3.eu-west-1.amazonaws.com");
        assert_eq!(r2.provider, Some("aws"));
        assert_eq!(r2.state, Some("unreachable"));
        assert_eq!(r2.job.map(|job| job.kind), Some(JobKind::Refresh));
        assert_eq!(r2.failure.as_ref().unwrap().code, "storage_unreachable");
        assert_eq!(r2.failure.as_ref().unwrap().parameters["name"], "r2-main");
        let nas = &state.storages[1];
        assert_eq!(nas.kind, "directory");
        assert_eq!(nas.address, "/srv/nas");
        assert_eq!(
            (nas.size, nas.objects, nas.trash, nas.obsolete),
            (300, 3, 50, 150)
        );
        assert_eq!(nas.state, Some("ok"));
    }

    #[test]
    fn a_site_without_its_token_shows_an_expired_sign_in() {
        let mut secrets = secrets();
        secrets.sites.clear();
        let state = compose(&model(), &secrets);
        assert_eq!(state.sites[0].state, SiteState::SignInExpired);
        let text = serde_json::to_string(&state).unwrap();
        assert!(text.contains("\"state\":\"sign_in_expired\""), "{text}");
    }

    #[test]
    fn a_site_signed_in_without_the_workflow_scope_shows_it_missing() {
        assert!(!compose(&model(), &secrets()).sites[0].is_workflow_scope_missing);
        let mut document = document();
        let compose_of = |document: &ConfigDocument, secrets: &SecretsDocument| {
            compose_state(&ControlInputs {
                document,
                secrets,
                model: &model(),
                local_states: &BTreeMap::new(),
                config_dir: Path::new("/config"),
                port: 23246,
            })
        };
        document.sites[0].scopes = Some(vec!["repo".to_owned()]);
        let state = compose_of(&document, &secrets());
        assert_eq!(state.sites[0].state, SiteState::Ok);
        assert!(state.sites[0].is_workflow_scope_missing);
        document.sites[0].scopes = None;
        let text = serde_json::to_string(&compose_of(&document, &secrets())).unwrap();
        assert!(
            text.contains("\"is_workflow_scope_missing\":true"),
            "{text}"
        );
        let mut signed_out = secrets();
        signed_out.sites.clear();
        let state = compose_of(&document, &signed_out);
        assert_eq!(state.sites[0].state, SiteState::SignInExpired);
        assert!(!state.sites[0].is_workflow_scope_missing);
    }

    #[test]
    fn a_repository_and_a_storage_hold_the_fields_of_the_state_document_page() {
        let document = serde_json::to_value(compose(&model(), &secrets())).unwrap();
        let keys = |value: &serde_json::Value| {
            let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
            keys.sort();
            keys
        };
        let sorted = |names: &[&str]| {
            let mut names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
            names.sort();
            names
        };
        assert_eq!(
            keys(&document["sites"][0]["repositories"][0]),
            sorted(&[
                "name",
                "full_name",
                "is_public",
                "lfs",
                "storage",
                "prefix",
                "folder",
                "patterns",
                "pattern_files",
                "matches",
                "usage",
                "suggestions",
                "is_gluono_identity",
                "is_push_due",
                "lfs_settings",
                "lfs_server",
                "leftover_files",
                "leftover_index_lock",
                "job",
                "failure",
            ])
        );
        for storage in document["storages"].as_array().unwrap() {
            assert_eq!(
                keys(storage),
                sorted(&[
                    "name",
                    "kind",
                    "is_kind_unknown",
                    "provider",
                    "state",
                    "address",
                    "size",
                    "objects",
                    "trash",
                    "obsolete",
                    "prefixes",
                    "clean",
                    "purge",
                    "job",
                    "failure",
                ])
            );
        }
    }

    #[test]
    fn the_document_holds_no_key_and_no_token() {
        let text = serde_json::to_string(&compose(&model(), &secrets())).unwrap();
        for planted in [MACHINE_KEY, TOKEN, REFRESH_TOKEN, KEY_ID, SECRET] {
            assert!(!text.contains(planted), "{planted} in {text}");
        }
        assert!(text.contains("\"obsolete\":150"), "{text}");
        assert!(!text.contains("\"old\""), "{text}");
    }

    #[test]
    fn a_job_names_the_step_of_a_configure_or_a_clone_with_its_transfer() {
        let progress = GitLfsProgress {
            objects: 900,
            objects_total: 2000,
            bytes: 1_200_000_000,
            rate: Some(3_000_000),
        };
        let cloning = RepositoryModel {
            job: Some((JobKind::Clone, Some(45))),
            job_step: Some((
                JobStep::Clone(crate::sites::RepositoryCloneStep::Download),
                Some(progress),
            )),
            ..RepositoryModel::default()
        };
        assert_eq!(
            serde_json::to_value(repository_job(&cloning)).unwrap(),
            serde_json::json!({ "kind": "clone", "percent": 45, "step": "download",
                "transfer": { "objects": 900, "objects_total": 2000, "bytes": 1_200_000_000_u64,
                    "rate": 3_000_000 } })
        );
        let configuring = RepositoryModel {
            job: Some((JobKind::Configure, None)),
            job_step: Some((
                JobStep::Configure(crate::lfs::LfsConfigureStep::Convert),
                None,
            )),
            ..RepositoryModel::default()
        };
        assert_eq!(
            serde_json::to_value(repository_job(&configuring)).unwrap(),
            serde_json::json!({ "kind": "configure", "percent": null, "step": "convert",
                "transfer": null })
        );
    }
}
