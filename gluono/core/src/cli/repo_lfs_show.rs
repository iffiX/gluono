//! `gluono repo lfs show`: prints a repository's site repository, its folder,
//! its LFS state, what it holds in its storage in use, obsolete and in the
//! trash, and for each tracked pattern the files of the working tree it
//! matches and their size.

use std::process::ExitCode;

use clap::Args;

use crate::backends::{
    RepositoryPrefix, list_every_object, objects_list_prefix, open_backend, trash_list_prefix,
};
use crate::cli::entry::{Invocation, open_machine, print_lines};
use crate::cli::repo_lfs::{check_folder_signed_in, command_folder, print_lfs_error, table_lines};
use crate::cli::storage::{block_on, describe_request_error, describe_usage};
use crate::config::MachineConfig;
use crate::errors::{Refusal, StorageRequestError};
use crate::lfs::{
    LfsAttributeFiles, LfsState, count_pattern_matches, read_storage_figures, top_folder,
};
use crate::sites::read_folder_lfs_state;
use crate::system::GitOperator;
use crate::words::{Words, size_text};

/// Prints the repository's LFS. A repository of a site whose sign-in
/// expired is refused before its folder is read.
pub(super) fn run(invocation: &Invocation, arguments: &RepoLfsShowArguments) -> ExitCode {
    let (machine, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let folder = match command_folder(&machine, &words, arguments.repository.as_deref()) {
        Ok(folder) => folder,
        Err(code) => return code,
    };
    let git = GitOperator::new(invocation.git_global_config.clone());
    let top = match top_folder(&git, &folder) {
        Ok(top) => top,
        Err(error) => {
            print_lfs_error(&words, &error);
            return ExitCode::FAILURE;
        }
    };
    let repository = match check_folder_signed_in(&machine, &git, &words, &top) {
        Ok(repository) => repository,
        Err(code) => return code,
    };
    let site_repository = repository
        .as_ref()
        .map(|repository| (repository.host.as_str(), repository.name.as_str()));
    let shown = read_folder_lfs_state(
        &git,
        &invocation.roots.cache_root,
        &top,
        site_repository,
        invocation.named_port,
    )
    .and_then(|state| {
        let files = LfsAttributeFiles::read(&git, &top)?;
        let matches = count_pattern_matches(&git, &top, &files)?;
        Ok((state, matches))
    });
    let (state, matches) = match shown {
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
        Some(LfsState::NoLfs { .. }) => words.word("repo.lfs_none", &[]),
        Some(LfsState::SiteLfs { .. }) => words.word("repo.lfs_site", &[]),
        Some(LfsState::Storage { storage, .. }) => {
            words.word("repo.lfs_storage", &[("name", storage)])
        }
        None => words.word("repo.lfs_unknown", &[]),
    };
    lines.push(words.word("lfs.lfs", &[("lfs", &lfs)]));
    if let Some(LfsState::Storage {
        storage, prefix, ..
    }) = &state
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
    let entry = match machine.storage(storage) {
        Ok(entry) => entry,
        Err(refusal) => return unknown(words.refusal(&refusal)),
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
        invocation.named_port,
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

/// The command line of `gluono repo lfs show`.
#[derive(Args)]
pub(super) struct RepoLfsShowArguments {
    /// The repository, as <account>/<name> or <group>/<subgroup>/<project>, read from its local folder. Default: the repository you are in.
    repository: Option<String>,
}
