//! `gluono repo`: each site's repositories, the sites under `repo site` and
//! a repository's LFS under `repo lfs`. Each subcommand is a file of its
//! own, and this file has the parts they share.

use std::process::ExitCode;

use clap::Subcommand;

use crate::cli::entry::{Invocation, error_chain, print_error};
use crate::cli::repo_clone::{self, RepoCloneArguments};
use crate::cli::repo_folder::{self, RepoFolderArguments};
use crate::cli::repo_lfs::{self, RepoLfsCommand};
use crate::cli::repo_list;
use crate::cli::repo_site::{self, RepoSiteArguments};
use crate::cli::settings::describe_config_error;
use crate::config::{ConfigDocument, MachineConfig, Site};
use crate::errors::{LocalFolderError, Refusal};
use crate::sites::{check_signed_in, repository_prefix, site_of_repository};
use crate::words::Words;

/// Runs a `repo` subcommand.
pub(super) fn run(invocation: &Invocation, command: &RepoCommand) -> ExitCode {
    match command {
        RepoCommand::List => repo_list::run(invocation),
        RepoCommand::Clone(arguments) => repo_clone::run(invocation, arguments),
        RepoCommand::Folder(arguments) => repo_folder::run(invocation, arguments),
        RepoCommand::Site(arguments) => repo_site::run(invocation, arguments),
        RepoCommand::Lfs { command } => repo_lfs::run(invocation, command),
    }
}

/// Returns the site of a repository the person named, as its path on the
/// site or with the site's host first, and the repository's path there, or
/// prints why there is none.
pub(super) fn repository_site<'a, 'b>(
    document: &'a ConfigDocument,
    words: &Words,
    repository: &'b str,
) -> Result<(&'a Site, &'b str), ExitCode> {
    if document.sites.is_empty() {
        print_error(&words.word("site.none", &[]));
        return Err(ExitCode::FAILURE);
    }
    site_of_repository(&document.sites, repository)
        .filter(|(site, path)| repository_prefix(&site.host, path).is_some())
        .ok_or_else(|| {
            print_error(&words.refusal(&Refusal::prefix_invalid(repository)));
            ExitCode::FAILURE
        })
}

/// Refuses a repository of a site whose sign-in expired, and prints why.
pub(super) fn check_site_signed_in(
    machine: &MachineConfig,
    words: &Words,
    host: &str,
) -> Result<(), ExitCode> {
    check_signed_in(&machine.document, &machine.secrets, host).map_err(|refusal| {
        print_error(&words.refusal(&refusal));
        ExitCode::FAILURE
    })
}

/// Describes a failure to check or record a repository's local folder.
pub(super) fn describe_local_folder_error(words: &Words, error: &LocalFolderError) -> String {
    match error {
        LocalFolderError::Refused(refusal) => words.refusal(refusal),
        LocalFolderError::Git(error) => words.word(
            "failure.program",
            &[("command", "git"), ("error", &error.to_string())],
        ),
        LocalFolderError::Config(error) => describe_config_error(words, error),
        LocalFolderError::Lock(error) => {
            words.word("failure.lock", &[("error", &error_chain(error))])
        }
    }
}

/// The subcommands of `gluono repo`, one file of `cli/` each.
#[derive(Subcommand)]
pub(super) enum RepoCommand {
    /// List each site's repositories with their LFS state and local folder.
    List,
    /// Clone a repository of a site over HTTPS into a new folder, and record it as the repository's local folder.
    Clone(RepoCloneArguments),
    /// Record a clone of a repository as its local folder.
    Folder(RepoFolderArguments),
    /// Sign in to sites, list them and remove them.
    Site(RepoSiteArguments),
    /// Configure a repository's LFS, and clean, list and restore its large files.
    Lfs {
        #[command(subcommand)]
        command: RepoLfsCommand,
    },
}
