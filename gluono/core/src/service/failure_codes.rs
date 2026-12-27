//! The refusal the page words for each error an action or a job ends in.
//! A refusal passes as it is, and every other error becomes the code of
//! what failed, with no path of a key and no signed address.

use std::path::Path;

use crate::config::SiteKind;
use crate::constants::{CONFIG_LOCK_FILE_NAME, SECRETS_FILE_NAME};
use crate::errors::{
    AccountSetupError, ConfigFileError, GitCommandError, GitConfigFileError, GitLfsRequestError,
    LocalFolderError, ProgramRunError, Refusal, RepositoryCloneError, RepositoryLfsError,
    ServiceRegistrationError, SiteRequestError, SiteTokenError, StorageRequestError,
    UsageReadError,
};
use crate::sites::{site_kind_host, site_kind_name};

/// Returns the refusal of a failed request to a site.
pub(super) fn site_request_refusal(kind: SiteKind, error: &SiteRequestError) -> Refusal {
    let host = site_kind_host(kind);
    match error {
        SiteRequestError::Refused(refusal) => refusal.clone(),
        SiteRequestError::TokenRejected => Refusal::sign_in_expired(host, site_kind_name(kind)),
        SiteRequestError::Oauth { .. }
        | SiteRequestError::UnexpectedAnswer { .. }
        | SiteRequestError::Request(_) => Refusal::site_unreachable(host),
    }
}

/// Returns the refusal of a failure to keep a site's token or to reach the
/// site.
pub(super) fn site_token_refusal(
    kind: SiteKind,
    config_root: &Path,
    error: &SiteTokenError,
) -> Refusal {
    match error {
        SiteTokenError::Refused(refusal) => refusal.clone(),
        SiteTokenError::Request(error) => site_request_refusal(kind, error),
        SiteTokenError::Config(error) => config_refusal(error),
        SiteTokenError::Lock(_) => lock_refusal(config_root),
        SiteTokenError::Runtime(_) => Refusal::site_unreachable(site_kind_host(kind)),
    }
}

/// Returns the refusal of a configuration file that failed.
pub(super) fn config_refusal(error: &ConfigFileError) -> Refusal {
    match error {
        ConfigFileError::Refused(refusal) => refusal.clone(),
        ConfigFileError::Read { path, .. } | ConfigFileError::Write { path, .. } => {
            Refusal::config_file_failed(path)
        }
        ConfigFileError::MachineKey(_) => Refusal::config_file_failed(Path::new(SECRETS_FILE_NAME)),
    }
}

/// Returns the refusal of an init's plan that could not be read or applied.
pub(super) fn setup_refusal(error: &AccountSetupError) -> Refusal {
    match error {
        AccountSetupError::Refused(refusal) => refusal.clone(),
        AccountSetupError::GitConfig(
            GitConfigFileError::Read { path, .. } | GitConfigFileError::Write { path, .. },
        ) => Refusal::config_file_failed(path),
        AccountSetupError::Registration(error) => registration_refusal(error),
    }
}

/// Returns the refusal of the configuration lock that could not be taken.
pub(super) fn lock_refusal(config_root: &Path) -> Refusal {
    Refusal::config_file_failed(&config_root.join(CONFIG_LOCK_FILE_NAME))
}

/// Returns the refusal of a program that failed to run.
pub(super) fn program_refusal(error: &ProgramRunError) -> Refusal {
    let program = match error {
        ProgramRunError::NotInstalled { program }
        | ProgramRunError::Start { program, .. }
        | ProgramRunError::Wait { program, .. }
        | ProgramRunError::TimedOut { program }
        | ProgramRunError::Failed { program, .. }
        | ProgramRunError::UnexpectedOutput { program } => program.as_str(),
    };
    Refusal::program_unavailable(program)
}

/// Returns the refusal of a git command that failed, with the last line git
/// or its hooks printed.
pub(super) fn git_refusal(error: &GitCommandError) -> Refusal {
    match error {
        GitCommandError::Run(error) => program_refusal(error),
        GitCommandError::Failed {
            command, output, ..
        } => {
            let detail = output
                .lines()
                .map(str::trim)
                .rfind(|line| !line.is_empty())
                .unwrap_or_default();
            Refusal::git_failed(command, detail)
        }
    }
}

/// Returns the refusal of a failure to read or configure a repository's
/// LFS.
pub(super) fn lfs_refusal(error: &RepositoryLfsError) -> Refusal {
    match error {
        RepositoryLfsError::Refused(refusal) => refusal.clone(),
        RepositoryLfsError::Git(error) => git_refusal(error),
        RepositoryLfsError::File { path, .. } => Refusal::config_file_failed(path),
        RepositoryLfsError::NotRestored { failure, .. } => lfs_refusal(failure),
    }
}

/// Returns the refusal of a failed clone.
pub(super) fn clone_refusal(config_root: &Path, error: &RepositoryCloneError) -> Refusal {
    match error {
        RepositoryCloneError::Refused(refusal) => refusal.clone(),
        RepositoryCloneError::Git(error) => git_refusal(error),
        RepositoryCloneError::Remove { path, .. } => Refusal::folder_exists(path),
        RepositoryCloneError::Record { path, .. } => Refusal::config_file_failed(path),
        RepositoryCloneError::Config(error) => config_refusal(error),
        RepositoryCloneError::Lock(_) => lock_refusal(config_root),
    }
}

/// Returns the refusal of a local folder that could not be chosen.
pub(super) fn local_folder_refusal(config_root: &Path, error: &LocalFolderError) -> Refusal {
    match error {
        LocalFolderError::Refused(refusal) => refusal.clone(),
        LocalFolderError::Git(error) => program_refusal(error),
        LocalFolderError::Config(error) => config_refusal(error),
        LocalFolderError::Lock(_) => lock_refusal(config_root),
    }
}

/// Returns the refusal of a local clone whose sets could not be read for a
/// clean.
pub(super) fn usage_refusal(error: &UsageReadError) -> Refusal {
    match error {
        UsageReadError::Refused(refusal) => refusal.clone(),
        UsageReadError::Git(error) => program_refusal(error),
    }
}

/// Returns the refusal of a failed request to a storage.
pub(super) fn storage_refusal(name: &str, error: StorageRequestError) -> Refusal {
    GitLfsRequestError::of_storage(name, "", error).refusal
}

/// Returns the refusal of a service registration that failed.
pub(super) fn registration_refusal(error: &ServiceRegistrationError) -> Refusal {
    match error {
        ServiceRegistrationError::Refused(refusal) => refusal.clone(),
        ServiceRegistrationError::Program(error) | ServiceRegistrationError::Stop(error) => {
            program_refusal(error)
        }
        ServiceRegistrationError::File { path, .. } => Refusal::config_file_failed(path),
    }
}
