//! `gluono repo clone`: clones a repository of a site over HTTPS into a new
//! folder under a parent folder, records the folder as the repository's
//! local folder, then downloads its LFS files, as the window's clone does.
//! Run again on a clone whose download did not end, it downloads the LFS
//! files the clone lacks. The progress is printed on a terminal alone.
//! Ctrl+C stops the clone and removes its folder, or stops the download and
//! keeps the folder.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use clap::Args;

use crate::cli::entry::{
    Invocation, confirm, error_chain, is_progress_shown, open_machine, print_error, print_lines,
};
use crate::cli::init::site_git;
use crate::cli::repo::{check_site_signed_in, repository_site};
use crate::cli::repo_lfs::{current_folder, print_git_error};
use crate::cli::repo_lfs_set::ProgressLine;
use crate::cli::settings::describe_config_error;
use crate::cli::storage::block_on;
use crate::errors::RepositoryCloneError;
use crate::lfs::is_download_unfinished;
use crate::platforms::StopSignal;
use crate::sites::{
    RepositoryCloneEvent, RepositoryCloneStep, RepositoryCloned, clone_folder, clone_repository,
    https_clone_address,
};
use crate::system::GitLfsProgress;
use crate::words::{Words, size_text};

/// Asks, then clones the repository and records its folder, or downloads
/// the LFS files of its clone whose download did not end. A site whose
/// sign-in expired is refused first.
pub(super) fn run(invocation: &Invocation, arguments: &RepoCloneArguments) -> ExitCode {
    let (machine, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let (site, repository) = match repository_site(&machine.document, &words, &arguments.repository)
    {
        Ok((site, repository)) => (site.clone(), repository),
        Err(code) => return code,
    };
    if let Err(code) = check_site_signed_in(&machine, &words, &site.host) {
        return code;
    }
    let parent = match &arguments.parent {
        Some(parent) => parent.clone(),
        None => match current_folder(&words) {
            Ok(folder) => folder,
            Err(code) => return code,
        },
    };
    let parent = std::path::absolute(&parent).unwrap_or(parent);
    let folder = match clone_folder(&parent, repository) {
        Ok(folder) => folder,
        Err(refusal) => {
            print_error(&words.refusal(&refusal));
            return ExitCode::FAILURE;
        }
    };
    let address = https_clone_address(&site.host, repository);
    let question_key = if is_download_unfinished(&folder) {
        "repo.clone_continue_question"
    } else {
        "repo.clone_question"
    };
    let question = words.word(
        question_key,
        &[
            ("address", &address),
            ("folder", &folder.display().to_string()),
        ],
    );
    if let Err(code) = confirm(&words, &question, arguments.is_yes) {
        return code;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let cloning = (
        invocation.roots.config_root.clone(),
        Arc::clone(&invocation.platform),
        site_git(invocation, &machine.document.sites),
        Arc::clone(&cancel),
        words.clone(),
        repository.to_owned(),
    );
    let cloned = block_on(async move {
        let (config_root, platform, git, cancel, words, repository) = cloning;
        let stopping = Arc::clone(&cancel);
        let mut task = tokio::task::spawn_blocking(move || {
            let mut line = ProgressLine::new(is_progress_shown());
            let mut on_event = |event: RepositoryCloneEvent| match event {
                RepositoryCloneEvent::Started(RepositoryCloneStep::Clone) => {}
                RepositoryCloneEvent::Started(RepositoryCloneStep::Download) => {
                    line.finish();
                    line.show(&words.word("repo.clone_download", &[]));
                }
                RepositoryCloneEvent::Percent(percent) => line.show(&words.word(
                    "repo.clone_progress",
                    &[
                        ("repository", &repository),
                        ("percent", &percent.to_string()),
                    ],
                )),
                RepositoryCloneEvent::Transfer(progress) => {
                    line.show(&download_text(&words, &progress));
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
                &mut on_event,
                &cancel,
            );
            line.finish();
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
        Ok(RepositoryCloned::Done(folder)) => {
            print_lines(&[words.word(
                "repo.cloned",
                &[
                    ("repository", repository),
                    ("folder", &folder.display().to_string()),
                ],
            )]);
            ExitCode::SUCCESS
        }
        Ok(RepositoryCloned::Cancelled) => {
            print_error(&words.word("repo.clone_stopped", &[]));
            ExitCode::FAILURE
        }
        Ok(RepositoryCloned::DownloadStopped { folder, failure }) => {
            if let Some(error) = &failure {
                print_git_error(&words, error);
            }
            print_error(&words.word(
                "repo.clone_unfinished",
                &[
                    ("folder", &folder.display().to_string()),
                    ("repository", repository),
                ],
            ));
            ExitCode::FAILURE
        }
        Err(error) => {
            print_clone_error(&words, &error);
            ExitCode::FAILURE
        }
    }
}

/// Returns the line of the download's progress: the percentage, the
/// objects, the bytes and the rate when git-lfs measured one.
fn download_text(words: &Words, progress: &GitLfsProgress) -> String {
    let key = match progress.rate {
        Some(_) => "repo.clone_transfer",
        None => "repo.clone_transfer_no_rate",
    };
    words.word(
        key,
        &[
            ("percent", &progress.percent().to_string()),
            ("objects", &progress.objects.to_string()),
            ("total", &progress.objects_total.to_string()),
            ("size", &size_text(progress.bytes)),
            ("rate", &size_text(progress.rate.unwrap_or(0))),
        ],
    )
}

/// Prints a failed clone: its words, and git's output after them.
fn print_clone_error(words: &Words, error: &RepositoryCloneError) {
    match error {
        RepositoryCloneError::Refused(refusal) => print_error(&words.refusal(refusal)),
        RepositoryCloneError::Git(error) => print_git_error(words, error),
        RepositoryCloneError::Record { path, source } => print_error(&words.word(
            "failure.write",
            &[
                ("file", &path.display().to_string()),
                ("error", &source.to_string()),
            ],
        )),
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
    /// The repository, as <account>/<name> or <group>/<subgroup>/<project>, with its site's host first when two sites hold the path.
    repository: String,
    /// The folder the clone's folder goes into. Default: the folder you are in.
    #[arg(long = "into", value_name = "PARENT")]
    parent: Option<PathBuf>,
    /// Clone without asking.
    #[arg(long = "yes")]
    is_yes: bool,
}
