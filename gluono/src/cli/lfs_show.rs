//! `gluono lfs show`: prints a repository's site repository, its folder,
//! its LFS state, and for each tracked pattern the files of the working tree
//! it matches and their size.

use std::process::ExitCode;

use crate::cli::entry::Invocation;
use crate::cli::entry::print_lines;
use crate::cli::lfs::{current_folder, describe_files, print_lfs_error, size_text, table_lines};
use crate::cli::site::open_machine;
use crate::errors::{GitCommandError, RepositoryLfsError};
use crate::lfs::{LfsState, count_pattern_matches, top_folder};
use crate::sites::repository_of_folder;
use crate::system::GitOperator;

/// Prints the repository's LFS.
pub(super) fn run(invocation: &Invocation) -> ExitCode {
    let (machine, words) = match open_machine(invocation) {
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
                    describe_files(&words, found.files),
                    size_text(found.size),
                ]
            })
            .collect();
        lines.extend(table_lines(&rows));
    }
    print_lines(&lines);
    ExitCode::SUCCESS
}
