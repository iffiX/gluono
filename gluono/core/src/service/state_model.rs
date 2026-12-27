//! What the service holds of its own beyond `config.json`: what it read
//! and fetched, each job that runs and the failure each last action ended
//! in. The state document is composed from it and from the configuration.

use std::collections::BTreeMap;

use crate::backends::GoogleGrant;
use crate::config::SiteKind;
use crate::errors::Refusal;
use crate::git_setup::InitPlan;
use crate::lfs::{
    LfsCleanupPlan, LfsConfigureStep, LfsPatternMatch, LfsStorageFigures, LfsSuggestion,
};
use crate::lfs::{LfsTrashListing, LfsVersionList};
use crate::sites::{CachedRepository, RepositoryCloneStep};
use crate::system::GitLfsProgress;

/// Returns the key of a repository of a host: the host and `owner/name`,
/// the name in lowercase.
pub(super) fn repository_key(host: &str, full_name: &str) -> (String, String) {
    (host.to_owned(), full_name.to_ascii_lowercase())
}

/// What the service holds beyond the configuration.
#[derive(Debug, Default)]
pub(super) struct ControlModel {
    /// The programs and the setup of this machine.
    pub(super) machine: MachineModel,
    /// The last update check.
    pub(super) update: UpdateModel,
    /// What each site answered, keyed by host.
    pub(super) sites: BTreeMap<String, SiteModel>,
    /// What was read of each repository's local clone, keyed by
    /// [`repository_key`].
    pub(super) repositories: BTreeMap<(String, String), RepositoryModel>,
    /// What was read of each storage, keyed by storage name.
    pub(super) storages: BTreeMap<String, StorageModel>,
    /// The sign-in in progress, or the failure of the last one.
    pub(super) sign_in: Option<SignInModel>,
}

/// The programs and the setup of this machine.
#[derive(Debug, Default)]
pub(super) struct MachineModel {
    /// git's version, or `None` when git does not run.
    pub(super) git: Option<String>,
    /// git-lfs's version, or `None` when git-lfs does not run.
    pub(super) git_lfs: Option<String>,
    /// Whose credential helper git runs for the service's address, or
    /// `None` before the probe or when git's configuration cannot be read.
    pub(super) credential_helper: Option<HelperOwner>,
    /// Whether the service manager starts the service at login, as the
    /// registration reads back.
    pub(super) is_start_at_login: bool,
    /// The failure of the last change of a setting.
    pub(super) failure: Option<Refusal>,
    /// What an init changes for this account, or `None` before the probe
    /// or when it cannot be read.
    pub(super) init_plan: Option<InitPlan>,
    /// The init running.
    pub(super) init_job: Option<JobKind>,
    /// The failure of the last init.
    pub(super) init_failure: Option<Refusal>,
}

/// Whose credential helper git runs for the service's address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HelperOwner {
    /// Gluono's own helper alone, from Gluono's git configuration file.
    Gluono,
    /// Another helper, alone or beside Gluono's.
    Other,
    /// No helper.
    Unset,
}

/// The last update check.
#[derive(Debug, Default)]
pub(super) struct UpdateModel {
    /// When the check ended, in seconds since the Unix epoch.
    pub(super) checked_at: Option<u64>,
    /// The latest release's version, or `None` when there is no release.
    pub(super) latest: Option<String>,
    /// The latest release's page.
    pub(super) address: Option<String>,
    /// Whether the latest release is newer than this program.
    pub(super) is_newer: bool,
    /// The check running.
    pub(super) job: Option<JobKind>,
    /// The failure of the last check.
    pub(super) failure: Option<Refusal>,
}

/// What a site answered.
#[derive(Debug, Default)]
pub(super) struct SiteModel {
    /// The repositories, in the site's order, each with the LFS state read
    /// when it was listed.
    pub(super) repositories: Vec<CachedRepository>,
    /// When the site answered, in seconds since the Unix epoch.
    pub(super) fetched_at: Option<u64>,
    /// The refresh running.
    pub(super) job: Option<JobKind>,
    /// The failure of the last refresh.
    pub(super) failure: Option<Refusal>,
}

/// What was read of a repository's local clone.
#[derive(Debug, Default)]
pub(super) struct RepositoryModel {
    /// What each tracked pattern matches.
    pub(super) matches: Vec<LfsPatternMatch>,
    /// The patterns the scan of large files suggests.
    pub(super) suggestions: Vec<LfsSuggestion>,
    /// Whether a configure's commits in the clone carry Gluono's identity.
    pub(super) is_gluono_identity: bool,
    /// Whether a push of the clone's branch has commits to send.
    pub(super) is_push_due: bool,
    /// The settings of the clone's own git configuration that give git-lfs
    /// an LFS address, each as its key and the address with its password
    /// masked.
    pub(super) lfs_settings: Vec<(String, String)>,
    /// The address of another LFS server that `.lfsconfig` names, with its
    /// password masked.
    pub(super) lfs_server: Option<String>,
    /// The files a configure run the system stopped left, which the next
    /// configure puts back or removes.
    pub(super) leftover_files: Vec<String>,
    /// git's lock of the index that the next configure removes with that
    /// leftover, as a path from the top folder, or `None`.
    pub(super) leftover_index_lock: Option<String>,
    /// The job running on the repository, with its percentage.
    pub(super) job: Option<(JobKind, Option<u8>)>,
    /// The step of a running configure or clone, with the progress of its
    /// transfer.
    pub(super) job_step: Option<(JobStep, Option<GitLfsProgress>)>,
    /// The failure of the last action on the repository.
    pub(super) failure: Option<Refusal>,
}

/// What was read of a storage.
#[derive(Debug, Default)]
pub(super) struct StorageModel {
    /// Whether the storage answered its last probe, or `None` before one.
    pub(super) is_reachable: Option<bool>,
    /// The figures of the last listing.
    pub(super) figures: Option<LfsStorageFigures>,
    /// The plan of the last clean planned, with the clones it left out.
    pub(super) clean: Option<CleanModel>,
    /// The last listing of the trash read to empty it.
    pub(super) purge: Option<PurgeModel>,
    /// The job running on the storage.
    pub(super) job: Option<JobKind>,
    /// The failure of the last action on the storage.
    pub(super) failure: Option<Refusal>,
    /// The failure the last refresh wrote, which a refresh that succeeds
    /// removes.
    pub(super) refresh_failure: Option<Refusal>,
}

/// A planned clean of a storage.
#[derive(Debug)]
pub(super) struct CleanModel {
    /// What the clean moves.
    pub(super) plan: LfsCleanupPlan,
    /// What the clean moves, by repository, by file and by version.
    pub(super) list: LfsVersionList,
    /// Each prefix left out, with its refusal.
    pub(super) refused: Vec<(String, Refusal)>,
}

/// A storage's trash read to empty it.
#[derive(Debug)]
pub(super) struct PurgeModel {
    /// The objects the emptying deletes.
    pub(super) listing: LfsTrashListing,
    /// The same objects, by repository, by file and by version.
    pub(super) list: LfsVersionList,
}

/// A sign-in in progress, or one that failed.
#[derive(Debug)]
pub(super) struct SignInModel {
    /// What signs in: a site, or a Google Drive storage.
    pub(super) target: SignInTarget,
    /// The one-time code, once the site gave it.
    pub(super) user_code: Option<String>,
    /// The page where the person enters the code.
    pub(super) address: Option<String>,
    /// Whether the sign-in waits for the person.
    pub(super) is_running: bool,
    /// Why the sign-in ended without a token.
    pub(super) failure: Option<Refusal>,
}

/// What a sign-in signs in.
#[derive(Debug)]
pub(super) enum SignInTarget {
    /// A site of a kind.
    Site(SiteKind),
    /// A Google Drive storage: a new one, or the storage of a name signed in
    /// again.
    GoogleDrive {
        /// The storage signed in again, or `None` for a new one.
        storage: Option<String>,
        /// The account and the tokens of a new storage's sign-in that ended,
        /// held until the storage is added or the sign-in cancelled.
        signed: Option<(String, GoogleGrant)>,
    },
}

/// A kind of job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    /// Fetching what lies outside this machine again.
    Refresh,
    /// Cloning a repository.
    Clone,
    /// Configuring a repository's LFS, its conversion and its push.
    Configure,
    /// Fetching the local clones of a storage and planning its clean.
    PlanClean,
    /// Moving the objects of a clean's plan to the trash.
    Clean,
    /// Reading a storage's trash to empty it.
    PlanPurge,
    /// Deleting the objects of a storage's trash for good.
    Purge,
    /// Checking for a newer release.
    CheckUpdate,
    /// Applying the plan of an init to this account.
    Init,
}

/// The step a running configure or clone is in, written as the step's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(untagged)]
pub enum JobStep {
    /// A step of a configure.
    Configure(LfsConfigureStep),
    /// A step of a clone.
    Clone(RepositoryCloneStep),
}
