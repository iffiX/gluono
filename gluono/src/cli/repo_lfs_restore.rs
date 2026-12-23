//! `gluono repo lfs restore`: moves an object of the local clone's repository
//! out of the trash, back to its key. The object is named by its oid, or by
//! a file's path and a commit.

use std::path::Path;
use std::process::ExitCode;

use clap::Args;

use crate::backends::{Oid, open_backend};
use crate::cli::entry::{Invocation, confirm, open_machine, print_error, print_lines};
use crate::cli::repo_lfs::{
    current_folder, describe_move_error, describe_program_error, open_local_clone, repository_path,
};
use crate::cli::storage::{block_on, describe_request_error};
use crate::errors::Refusal;
use crate::lfs::{LfsObjectMove, LfsPointer, LfsTrash};
use crate::system::GitOperator;

/// Restores the object the arguments name.
pub(super) fn run(invocation: &Invocation, arguments: &RepoLfsRestoreArguments) -> ExitCode {
    let (machine, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let refuse = |refusal: Refusal| {
        print_error(&words.refusal(&refusal));
        ExitCode::FAILURE
    };
    let git = GitOperator::new(invocation.git_global_config.clone());
    let current = match current_folder(&words) {
        Ok(folder) => folder,
        Err(code) => return code,
    };
    let clone = match open_local_clone(invocation, &machine, &git, &words, current) {
        Ok(clone) => clone,
        Err(code) => return code,
    };
    let oid = match &arguments.commit {
        None => match Oid::parse(&arguments.object) {
            Some(oid) => oid,
            None => return refuse(Refusal::oid_invalid(&arguments.object)),
        },
        Some(commit) => {
            let path = match repository_path(&git, &clone, Path::new(&arguments.object)) {
                Ok(path) => path,
                Err(refusal) => return refuse(refusal),
            };
            let name = format!("{commit}:{path}");
            let contents = match git.blob_contents(&clone.folder, &[name]) {
                Ok(contents) => contents,
                Err(error) => {
                    print_error(&describe_program_error(&words, &error));
                    return ExitCode::FAILURE;
                }
            };
            let pointer = contents
                .into_iter()
                .next()
                .flatten()
                .and_then(|bytes| LfsPointer::parse(&bytes));
            match pointer {
                Some(pointer) => pointer.oid,
                None => return refuse(Refusal::lfs_version_missing(&path, commit)),
            }
        }
    };
    let question = words.word(
        "restore.question",
        &[("oid", oid.as_str()), ("name", clone.storage.name.as_str())],
    );
    if let Err(code) = confirm(&words, &question, arguments.is_yes) {
        return code;
    }
    let backend = match open_backend(
        &clone.storage,
        machine.secrets.storage_key(&clone.storage.name),
    ) {
        Ok(backend) => backend,
        Err(error) => {
            print_error(&describe_request_error(&words, &error));
            return ExitCode::FAILURE;
        }
    };
    let restored = block_on(LfsTrash::new(backend.as_ref()).restore(&clone.prefix, &oid));
    let parameters = [("oid", oid.as_str()), ("name", clone.storage.name.as_str())];
    match restored {
        Ok(Ok(LfsObjectMove::Moved { .. })) => {
            print_lines(&[words.word("restore.done", &parameters)]);
            ExitCode::SUCCESS
        }
        Ok(Ok(LfsObjectMove::AlreadyMoved)) => {
            print_lines(&[words.word("restore.in_place", &parameters)]);
            ExitCode::SUCCESS
        }
        Ok(Err(error)) => {
            print_error(&describe_move_error(&words, &error));
            ExitCode::FAILURE
        }
        Err(error) => {
            print_error(&words.word("failure.runtime", &[("error", &error.to_string())]));
            ExitCode::FAILURE
        }
    }
}

/// The command line of `gluono repo lfs restore`.
#[derive(Args)]
pub(super) struct RepoLfsRestoreArguments {
    /// The object's oid, or a file's path when a commit follows.
    object: String,
    /// The commit whose version of the file is restored.
    commit: Option<String>,
    /// Restore without asking.
    #[arg(long = "yes")]
    is_yes: bool,
}
