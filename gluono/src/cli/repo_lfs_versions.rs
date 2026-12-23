//! `gluono repo lfs versions`: each version of a file in every ref's history,
//! after the versions its commit descends from, with the commit that brought
//! it, its size, and whether it is in use, obsolete, in the trash or not in
//! the storage.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;

use crate::backends::{Oid, object_key, open_backend, trash_key};
use crate::cli::entry::{Invocation, open_machine, print_error, print_lines};
use crate::cli::repo_lfs::{
    current_folder, describe_program_error, open_local_clone, repository_path,
};
use crate::cli::storage::{block_on, describe_request_error};
use crate::constants::WORDS_COMMIT_ID_LENGTH;
use crate::errors::StorageRequestError;
use crate::lfs::{LfsPointer, LfsUsage};
use crate::system::GitOperator;
use crate::words::size_text;

/// Prints the versions of the file the arguments name.
pub(super) fn run(invocation: &Invocation, arguments: &RepoLfsVersionsArguments) -> ExitCode {
    let (machine, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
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
    let path = match repository_path(&git, &clone, &arguments.path) {
        Ok(path) => path,
        Err(refusal) => {
            print_error(&words.refusal(&refusal));
            return ExitCode::FAILURE;
        }
    };
    let read = git.path_commits(&clone.folder, &path).and_then(|commits| {
        let names: Vec<String> = commits
            .iter()
            .map(|(commit, _)| format!("{commit}:{path}"))
            .collect();
        let contents = git.blob_contents(&clone.folder, &names)?;
        let usage = LfsUsage::read(&git, &clone.folder)?;
        Ok((commits, contents, usage))
    });
    let (commits, contents, usage) = match read {
        Ok(read) => read,
        Err(error) => {
            print_error(&describe_program_error(&words, &error));
            return ExitCode::FAILURE;
        }
    };
    let mut versions: Vec<(String, String, LfsPointer)> = Vec::new();
    for ((commit, date), bytes) in commits.into_iter().zip(contents).rev() {
        let Some(pointer) = bytes.as_deref().and_then(LfsPointer::parse) else {
            continue;
        };
        if !versions.iter().any(|(_, _, seen)| seen.oid == pointer.oid) {
            versions.push((commit, date, pointer));
        }
    }
    if versions.is_empty() {
        print_lines(&[words.word("versions.none", &[("path", &path)])]);
        return ExitCode::FAILURE;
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
    let oids: Vec<Oid> = versions
        .iter()
        .map(|(_, _, pointer)| pointer.oid.clone())
        .collect();
    let places = block_on(async {
        let mut places = Vec::new();
        for oid in &oids {
            let is_stored = is_present(backend.stat(&object_key(&clone.prefix, oid)).await)?;
            let is_trashed = is_present(backend.stat(&trash_key(&clone.prefix, oid)).await)?;
            places.push((is_stored, is_trashed));
        }
        Ok::<_, StorageRequestError>(places)
    });
    let places = match places {
        Ok(Ok(places)) => places,
        Ok(Err(error)) => {
            print_error(&describe_request_error(&words, &error));
            return ExitCode::FAILURE;
        }
        Err(error) => {
            print_error(&words.word("failure.runtime", &[("error", &error.to_string())]));
            return ExitCode::FAILURE;
        }
    };
    let lines: Vec<String> = versions
        .iter()
        .zip(places)
        .map(|((commit, date, pointer), (is_stored, is_trashed))| {
            let state = match (is_stored, is_trashed) {
                (true, _) if usage.in_use.contains_key(&pointer.oid) => "versions.in_use",
                (true, _) => "versions.obsolete",
                (false, true) => "versions.trash",
                (false, false) => "versions.not_stored",
            };
            words.word(
                "versions.line",
                &[
                    (
                        "commit",
                        commit.get(..WORDS_COMMIT_ID_LENGTH).unwrap_or(commit),
                    ),
                    ("date", date),
                    ("size", &size_text(pointer.size)),
                    ("state", &words.word(state, &[])),
                    ("oid", pointer.oid.as_str()),
                ],
            )
        })
        .collect();
    print_lines(&lines);
    ExitCode::SUCCESS
}

/// Returns whether a stat found the object. A missing object is no failure.
fn is_present<T>(stat: Result<T, StorageRequestError>) -> Result<bool, StorageRequestError> {
    match stat {
        Ok(_) => Ok(true),
        Err(StorageRequestError::ObjectMissing { .. }) => Ok(false),
        Err(error) => Err(error),
    }
}

/// The command line of `gluono repo lfs versions`.
#[derive(Args)]
pub(super) struct RepoLfsVersionsArguments {
    /// The file, from this folder or as an absolute path.
    path: PathBuf,
}
