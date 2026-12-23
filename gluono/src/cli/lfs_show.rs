//! `gluono lfs show`: prints a repository's site repository, its folder,
//! its LFS state, what it holds in its storage in use, obsolete and in the
//! trash, and for each tracked pattern the files of the working tree it
//! matches and their size.

use std::process::ExitCode;

use crate::backends::{
    RepositoryPrefix, list_every_object, objects_list_prefix, open_backend, trash_list_prefix,
};
use crate::cli::entry::{Invocation, open_machine, print_lines};
use crate::cli::lfs::{current_folder, print_lfs_error, table_lines};
use crate::cli::storage::{block_on, describe_request_error, describe_usage};
use crate::config::MachineConfig;
use crate::errors::{GitCommandError, Refusal, RepositoryLfsError, StorageRequestError};
use crate::lfs::{LfsState, count_pattern_matches, read_storage_figures, top_folder};
use crate::sites::repository_of_folder;
use crate::system::GitOperator;
use crate::words::{Words, size_text};

/// Prints the repository's LFS.
pub(super) fn run(invocation: &Invocation) -> ExitCode {
    let (machine, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let folder = match current_folder(&words) {
        Ok(folder) => folder,
        Err(code) => return code,
    };
    let git = GitOperator::new(invocation.git_global_config.clone());
    let shown = top_folder(&git, &folder).and_then(|top| {
        let repository =
            repository_of_folder(&machine.document, &git, &top).map_err(GitCommandError::from)?;
        let state = LfsState::read_folder(&top, invocation.service_port).map_err(|source| {
            RepositoryLfsError::File {
                path: top.clone(),
                source,
            }
        })?;
        let patterns = match &state {
            LfsState::NoLfs => Vec::new(),
            LfsState::SiteLfs { tracked_patterns }
            | LfsState::Storage {
                tracked_patterns, ..
            } => tracked_patterns.clone(),
        };
        let matches = count_pattern_matches(&git, &top, &patterns)?;
        Ok((repository, state, matches))
    });
    let (repository, state, matches) = match shown {
        Ok(shown) => shown,
        Err(error) => {
            print_lfs_error(&words, &error);
            return ExitCode::FAILURE;
        }
    };
    let mut lines = vec![match &repository {
        Some(repository) => words.word(
            "lfs.repository",
            &[("repository", &repository.name), ("host", &repository.host)],
        ),
        None => words.word("lfs.repository_unknown", &[]),
    }];
    lines.push(words.word("lfs.folder", &[("folder", &folder.display().to_string())]));
    let lfs = match &state {
        LfsState::NoLfs => words.word("repo.lfs_none", &[]),
        LfsState::SiteLfs { .. } => words.word("repo.lfs_site", &[]),
        LfsState::Storage { storage, .. } => words.word("repo.lfs_storage", &[("name", storage)]),
    };
    lines.push(words.word("lfs.lfs", &[("lfs", &lfs)]));
    if let LfsState::Storage {
        storage, prefix, ..
    } = &state
    {
        lines.extend(describe_storage_usage(
            invocation, &machine, &git, &words, storage, prefix,
        ));
    }
    if matches.is_empty() {
        lines.push(words.word(
            "lfs.patterns",
            &[("patterns", &words.word("lfs.patterns_none", &[]))],
        ));
    } else {
        lines.push(words.word("lfs.patterns_title", &[]));
        let rows: Vec<Vec<String>> = matches
            .iter()
            .map(|found| {
                vec![
                    found.pattern.clone(),
                    words.word("lfs.files", &[("count", &found.files.to_string())]),
                    size_text(found.size),
                ]
            })
            .collect();
        lines.extend(table_lines(&rows));
    }
    print_lines(&lines);
    ExitCode::SUCCESS
}

/// Returns the lines of what the repository holds in its storage, as the
/// window's repository details shows it: none while the storage holds
/// nothing of the prefix, and why when the storage cannot be listed.
fn describe_storage_usage(
    invocation: &Invocation,
    machine: &MachineConfig,
    git: &GitOperator,
    words: &Words,
    storage: &str,
    prefix: &str,
) -> Vec<String> {
    let unknown = |reason: String| vec![words.word("usage.unknown", &[("reason", &reason)])];
    let Some(entry) = machine.document.storage(storage) else {
        return unknown(words.refusal(&Refusal::storage_unknown(storage)));
    };
    let Some(prefix) = RepositoryPrefix::parse(prefix) else {
        return unknown(words.refusal(&Refusal::prefix_invalid(prefix)));
    };
    let listed = block_on(async {
        let backend = open_backend(entry, machine.secrets.storage_key(storage))?;
        let mut listing =
            list_every_object(backend.as_ref(), &objects_list_prefix(&prefix)).await?;
        listing.extend(list_every_object(backend.as_ref(), &trash_list_prefix(&prefix)).await?);
        Ok::<_, StorageRequestError>(listing)
    });
    let listing = match listed {
        Ok(Ok(listing)) => listing,
        Ok(Err(error)) => return unknown(describe_request_error(words, &error)),
        Err(error) => return unknown(error.to_string()),
    };
    let figures = read_storage_figures(
        git,
        &machine.document,
        invocation.service_port,
        storage,
        &listing,
    );
    figures
        .prefixes
        .iter()
        .find(|figures| figures.prefix == prefix.as_str())
        .map(|figures| describe_usage(words, figures))
        .unwrap_or_default()
}
