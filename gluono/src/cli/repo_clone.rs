//! `gluono repo clone`: clones a repository of a site over HTTPS into a new
//! folder under a parent folder, as the window's clone does, and records
//! the folder as the repository's local folder. The progress is printed on
//! a terminal alone, and Ctrl+C stops the clone and removes its folder.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use clap::Args;

use crate::cli::entry::{
    Invocation, confirm, error_chain, is_progress_shown, open_machine, print_error, print_lines,
};
use crate::cli::lfs::{current_folder, print_git_error};
use crate::cli::repo::repository_site;
use crate::cli::status::describe_config_error;
use crate::cli::storage::block_on;
use crate::errors::RepositoryCloneError;
use crate::platforms::StopSignal;
use crate::sites::{check_signed_in, clone_repository, https_clone_address};
use crate::system::GitOperator;
use crate::words::Words;

/// Asks, then clones the repository and records its folder. A site whose
/// sign-in expired is refused first.
pub(super) fn run(invocation: &Invocation, arguments: &RepoCloneArguments) -> ExitCode {
    let (machine, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let repository = arguments.repository.as_str();
    let site = match repository_site(&machine.document, &words, repository) {
        Ok(site) => site.clone(),
        Err(code) => return code,
    };
    if let Err(refusal) = check_signed_in(&machine.document, &machine.secrets, &site.host) {
        print_error(&words.refusal(&refusal));
        return ExitCode::FAILURE;
    }
    let parent = match &arguments.parent {
        Some(parent) => parent.clone(),
        None => match current_folder(&words) {
            Ok(folder) => folder,
            Err(code) => return code,
        },
    };
    let parent = std::path::absolute(&parent).unwrap_or(parent);
    let name = repository.rsplit('/').next().unwrap_or(repository);
    let address = https_clone_address(&site.host, repository);
    let question = words.word(
        "repo.clone_question",
        &[
            ("address", &address),
            ("folder", &parent.join(name).display().to_string()),
        ],
    );
    if let Err(code) = confirm(&words, &question, arguments.is_yes) {
        return code;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let cloning = (
        invocation.roots.config_root.clone(),
        Arc::clone(&invocation.platform),
        GitOperator::new(invocation.git_global_config.clone()),
        Arc::clone(&cancel),
        words.clone(),
        repository.to_owned(),
    );
    let cloned = block_on(async move {
        let (config_root, platform, git, cancel, words, repository) = cloning;
        let stopping = Arc::clone(&cancel);
        let mut task = tokio::task::spawn_blocking(move || {
            let is_shown = is_progress_shown();
            let mut on_percent = |percent: u8| {
                if is_shown {
                    let line = words.word(
                        "repo.clone_progress",
                        &[
                            ("repository", &repository),
                            ("percent", &percent.to_string()),
                        ],
                    );
                    // A closed standard error drops the progress.
                    let _ = write!(io::stderr().lock(), "\r{line}");
                }
            };
            let cloned = clone_repository(
                &config_root,
                platform.as_ref(),
                &git,
                &site.host,
                &repository,
                &address,
                &parent,
                &mut on_percent,
                &cancel,
            );
            if is_shown {
                let _ = writeln!(io::stderr().lock());
            }
            cloned
        });
        let Ok(stop) = StopSignal::install() else {
            return task.await;
        };
        tokio::select! {
            joined = &mut task => joined,
            () = stop.received() => {
                stopping.store(true, Ordering::SeqCst);
                task.await
            }
        }
    });
    let cloned = match cloned {
        Ok(Ok(cloned)) => cloned,
        Ok(Err(error)) => {
            print_error(&words.word("failure.runtime", &[("error", &error.to_string())]));
            return ExitCode::FAILURE;
        }
        Err(error) => {
            print_error(&words.word("failure.runtime", &[("error", &error.to_string())]));
            return ExitCode::FAILURE;
        }
    };
    match cloned {
        Ok(Some(folder)) => {
            print_lines(&[words.word(
                "repo.cloned",
                &[
                    ("repository", repository),
                    ("folder", &folder.display().to_string()),
                ],
            )]);
            ExitCode::SUCCESS
        }
        Ok(None) => {
            print_error(&words.word("repo.clone_stopped", &[]));
            ExitCode::FAILURE
        }
        Err(error) => {
            print_clone_error(&words, &error);
            ExitCode::FAILURE
        }
    }
}

/// Prints a failed clone: its words, and git's output after them.
fn print_clone_error(words: &Words, error: &RepositoryCloneError) {
    match error {
        RepositoryCloneError::Refused(refusal) => print_error(&words.refusal(refusal)),
        RepositoryCloneError::Git(error) => print_git_error(words, error),
        RepositoryCloneError::Remove { path, source } => print_error(&words.word(
            "failure.remove",
            &[
                ("file", &path.display().to_string()),
                ("error", &source.to_string()),
            ],
        )),
        RepositoryCloneError::Config(error) => print_error(&describe_config_error(words, error)),
        RepositoryCloneError::Lock(error) => {
            print_error(&words.word("failure.lock", &[("error", &error_chain(error))]));
        }
    }
}

/// The command line of `gluono repo clone`.
#[derive(Args)]
pub(super) struct RepoCloneArguments {
    /// The repository, as <account>/<name>.
    repository: String,
    /// The folder the clone's folder goes into. Default: the folder you are in.
    #[arg(long = "into", value_name = "PARENT")]
    parent: Option<PathBuf>,
    /// Clone without asking.
    #[arg(long = "yes")]
    is_yes: bool,
}
