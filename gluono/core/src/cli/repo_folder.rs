//! `gluono repo folder`: records a clone of a repository as its local
//! folder, as the window's choice of a local folder does. The folder is the
//! top folder of a git working tree with a remote of the repository. A
//! repository of a site whose sign-in expired is refused first.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;

use crate::cli::entry::{Invocation, confirm, open_machine, print_error, print_lines};
use crate::cli::repo::{check_site_signed_in, describe_local_folder_error, repository_site};
use crate::sites::choose_local_folder;
use crate::system::GitOperator;

/// Asks, then checks the folder and records it.
pub(super) fn run(invocation: &Invocation, arguments: &RepoFolderArguments) -> ExitCode {
    let (machine, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let (site, repository) = match repository_site(&machine.document, &words, &arguments.repository)
    {
        Ok(found) => found,
        Err(code) => return code,
    };
    if let Err(code) = check_site_signed_in(&machine, &words, &site.host) {
        return code;
    }
    let folder = std::path::absolute(&arguments.folder).unwrap_or(arguments.folder.clone());
    let folder_text = folder.display().to_string();
    let question = words.word(
        "repo.folder_question",
        &[("folder", &folder_text), ("repository", repository)],
    );
    if let Err(code) = confirm(&words, &question, arguments.is_yes) {
        return code;
    }
    let git = GitOperator::new(invocation.git_global_config.clone());
    let chosen = choose_local_folder(
        &invocation.roots.config_root,
        invocation.platform.as_ref(),
        &git,
        &site.host,
        repository,
        &folder,
    );
    match chosen {
        Ok(()) => {
            print_lines(&[words.word(
                "repo.folder_chosen",
                &[("folder", &folder_text), ("repository", repository)],
            )]);
            ExitCode::SUCCESS
        }
        Err(error) => {
            print_error(&describe_local_folder_error(&words, &error));
            ExitCode::FAILURE
        }
    }
}

/// The command line of `gluono repo folder`.
#[derive(Args)]
pub(super) struct RepoFolderArguments {
    /// The repository, as <account>/<name> or <group>/<subgroup>/<project>, with its site's host first when two sites hold the path.
    repository: String,
    /// The top folder of a clone of the repository.
    folder: PathBuf,
    /// Record without asking.
    #[arg(long = "yes")]
    is_yes: bool,
}
