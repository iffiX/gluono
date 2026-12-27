//! `gluono storage purge`: reads a storage's trash, prints by repository,
//! by file and by version what it holds, and deletes it for good after a
//! `[y/N]` question.

use std::process::ExitCode;

use clap::Args;

use crate::backends::open_backend;
use crate::cli::entry::{Invocation, confirm, open_machine, print_error, print_lines};
use crate::cli::repo_lfs::describe_move_error;
use crate::cli::repo_lfs_clean::describe_list;
use crate::cli::storage::{block_on, describe_request_error};
use crate::lfs::{LfsTrash, list_trash, local_clones_of, read_in_use};
use crate::system::GitOperator;
use crate::words::size_text;

/// Lists the storage's trash, asks, then deletes it.
pub(super) fn run(invocation: &Invocation, arguments: &StoragePurgeArguments) -> ExitCode {
    let (machine, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let storage = match machine.usable_storage(&arguments.name) {
        Ok(storage) => storage.clone(),
        Err(refusal) => {
            print_error(&words.refusal(&refusal));
            return ExitCode::FAILURE;
        }
    };
    let backend = match open_backend(&storage, machine.secrets.storage_key(&storage.name)) {
        Ok(backend) => backend,
        Err(error) => {
            print_error(&describe_request_error(&words, &error));
            return ExitCode::FAILURE;
        }
    };
    let trash = LfsTrash::new(backend.as_ref());
    let listing = match block_on(trash.listing()) {
        Ok(Ok(listing)) => listing,
        Ok(Err(error)) => {
            print_error(&describe_request_error(&words, &error));
            return ExitCode::FAILURE;
        }
        Err(error) => {
            print_error(&words.word("failure.runtime", &[("error", &error.to_string())]));
            return ExitCode::FAILURE;
        }
    };
    if listing.entries().is_empty() {
        print_lines(&[words.word("purge.nothing", &[("name", &storage.name)])]);
        return ExitCode::SUCCESS;
    }
    let git = GitOperator::new(invocation.git_global_config.clone());
    let clones = local_clones_of(&machine.document, invocation.named_port, &storage.name);
    let list = list_trash(&git, &clones, &listing);
    print_lines(&describe_list(&words, &list, "purge.repository"));
    if arguments.is_dry_run {
        print_lines(&[words.word("purge.dry_run", &[])]);
        return ExitCode::SUCCESS;
    }
    let question = words.word("purge.question", &[("name", &storage.name)]);
    if let Err(code) = confirm(&words, &question, arguments.is_yes) {
        return code;
    }
    let in_use = read_in_use(&git, &clones);
    let report = match block_on(trash.empty(&listing, &in_use)) {
        Ok(report) => report,
        Err(error) => {
            print_error(&words.word("failure.runtime", &[("error", &error.to_string())]));
            return ExitCode::FAILURE;
        }
    };
    for (entry, error) in &report.failed {
        print_error(&words.word(
            "purge.not_deleted",
            &[
                ("oid", entry.oid.as_str()),
                ("error", &describe_request_error(&words, error)),
            ],
        ));
    }
    for (entry, error) in &report.take_back_failed {
        print_error(&words.word(
            "purge.not_deleted",
            &[
                ("oid", entry.oid.as_str()),
                ("error", &describe_move_error(&words, error)),
            ],
        ));
    }
    let mut lines = vec![words.word(
        "purge.deleted",
        &[
            ("count", &report.deleted.len().to_string()),
            (
                "size",
                &size_text(report.deleted.iter().map(|entry| entry.size).sum()),
            ),
            ("name", &storage.name),
        ],
    )];
    if report.kept > 0 {
        lines.push(words.word("purge.kept", &[("count", &report.kept.to_string())]));
    }
    if report.unread > 0 {
        lines.push(words.word("purge.unread", &[("count", &report.unread.to_string())]));
    }
    print_lines(&lines);
    if report.failure_count() == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// The command line of `gluono storage purge`.
#[derive(Args)]
pub(super) struct StoragePurgeArguments {
    /// The storage's name.
    name: String,
    /// Delete without asking.
    #[arg(long = "yes")]
    is_yes: bool,
    /// Print what the trash holds, and delete nothing.
    #[arg(long = "dry-run")]
    is_dry_run: bool,
}
