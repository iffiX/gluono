//! `gluono repo`: each site's repositories. Each subcommand is a file of
//! its own, and this file has the parts they share.

use std::process::ExitCode;

use clap::Subcommand;

use crate::backends::RepositoryPrefix;
use crate::cli::entry::{Invocation, error_chain, print_error};
use crate::cli::repo_clone::{self, RepoCloneArguments};
use crate::cli::repo_folder::{self, RepoFolderArguments};
use crate::cli::repo_list;
use crate::cli::status::describe_config_error;
use crate::config::{ConfigDocument, Site};
use crate::errors::{LocalFolderError, Refusal};
use crate::sites::site_of_repository;
use crate::words::Words;

/// Runs a `repo` subcommand.
pub(super) fn run(invocation: &Invocation, command: &RepoCommand) -> ExitCode {
    match command {
        RepoCommand::List => repo_list::run(invocation),
        RepoCommand::Clone(arguments) => repo_clone::run(invocation, arguments),
        RepoCommand::Folder(arguments) => repo_folder::run(invocation, arguments),
    }
}

/// Returns the site of a repository the person named as `<account>/<name>`,
/// or prints why there is none.
pub(super) fn repository_site<'a>(
    document: &'a ConfigDocument,
    words: &Words,
    repository: &str,
) -> Result<&'a Site, ExitCode> {
    if RepositoryPrefix::parse(repository).is_none() {
        print_error(&words.refusal(&Refusal::prefix_invalid(repository)));
        return Err(ExitCode::FAILURE);
    }
    site_of_repository(&document.sites, repository).ok_or_else(|| {
        print_error(&words.word("site.none", &[]));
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
}
