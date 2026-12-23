//! `gluono storage clean`: cleans every repository of a storage that has a
//! local folder on this machine, in one plan and one `[y/N]` question.

use std::process::ExitCode;

use clap::Args;

use crate::cli::entry::{Invocation, print_error, print_lines};
use crate::cli::lfs_clean::clean_storage;
use crate::cli::storage::open_machine;
use crate::errors::Refusal;
use crate::lfs::local_clones_of;
use crate::system::GitOperator;

/// Plans the clean of the storage's repositories, asks, then moves.
pub(super) fn run(invocation: &Invocation, arguments: &StorageCleanArguments) -> ExitCode {
    let (machine, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let Some(storage) = machine.document.storage(&arguments.name).cloned() else {
        print_error(&words.refusal(&Refusal::storage_unknown(&arguments.name)));
        return ExitCode::FAILURE;
    };
    let clones = local_clones_of(&machine.document, invocation.service_port, &storage.name);
    if clones.is_empty() {
        print_lines(&[words.word("clean.no_folder", &[("name", &storage.name)])]);
        return ExitCode::SUCCESS;
    }
    let git = GitOperator::new(invocation.git_global_config.clone());
    clean_storage(
        &words,
        &machine,
        &git,
        &storage,
        &clones,
        arguments.is_yes,
        arguments.is_dry_run,
    )
}

/// The command line of `gluono storage clean`.
#[derive(Args)]
pub(super) struct StorageCleanArguments {
    /// The storage's name.
    name: String,
    /// Move without asking.
    #[arg(long = "yes")]
    is_yes: bool,
    /// Print what would move, and move nothing.
    #[arg(long = "dry-run")]
    is_dry_run: bool,
}
