//! `gluono storage show`: prints a storage's kind, address, state and
//! objects, then each repository in it with its in-use, obsolete and trash
//! sizes, and its files by tracked pattern or by file, largest first, as
//! the window's storage details shows them.

use std::process::ExitCode;

use clap::{Args, ValueEnum};

use crate::backends::{list_every_object, open_backend};
use crate::cli::entry::{Invocation, open_machine, print_error, print_lines};
use crate::cli::repo_lfs::table_lines;
use crate::cli::storage::{
    address_text, block_on, describe_request_error, describe_usage, kind_text,
};
use crate::constants::STORAGE_PROBE_TIMEOUT;
use crate::errors::{Refusal, StorageRequestError};
use crate::lfs::{LfsFileFigures, LfsPrefixFigures, read_storage_figures};
use crate::system::GitOperator;
use crate::words::{Words, size_text};

/// Lists the storage and prints its figures.
pub(super) fn run(invocation: &Invocation, arguments: &StorageShowArguments) -> ExitCode {
    let (machine, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let Some(storage) = machine.document.storage(&arguments.name) else {
        print_error(&words.refusal(&Refusal::storage_unknown(&arguments.name)));
        return ExitCode::FAILURE;
    };
    if let Some(kind) = machine.storage_kind_unknown(storage) {
        print_lines(&[
            words.word("storage.show_name", &[("name", &storage.name)]),
            words.word("storage.show_kind", &[("kind", kind)]),
            words.word("storage.show_kind_unknown", &[]),
        ]);
        return ExitCode::SUCCESS;
    }
    let listed = block_on(async {
        let backend =
            open_backend(storage, machine.secrets.storage_key(&storage.name)).map_err(Some)?;
        match tokio::time::timeout(STORAGE_PROBE_TIMEOUT, backend.probe()).await {
            Err(_) => return Err(None),
            Ok(Err(error)) => return Err(Some(error)),
            Ok(Ok(())) => {}
        }
        list_every_object(backend.as_ref(), "").await.map_err(Some)
    });
    let listed: Result<_, Option<StorageRequestError>> = match listed {
        Ok(listed) => listed,
        Err(error) => {
            print_error(&error.to_string());
            return ExitCode::FAILURE;
        }
    };
    let mut lines = vec![
        words.word("storage.show_name", &[("name", &storage.name)]),
        words.word(
            "storage.show_kind",
            &[("kind", &kind_text(&storage.address))],
        ),
        words.word(
            "storage.show_address",
            &[("address", &address_text(&storage.address))],
        ),
    ];
    let listing = match listed {
        Ok(listing) => listing,
        Err(error) => {
            let state = match error {
                Some(error) => words.word(
                    "storage.unreachable",
                    &[("error", &describe_request_error(&words, &error))],
                ),
                None => words.word("storage.probe_timed_out", &[]),
            };
            lines.push(words.word("storage.show_state", &[("state", &state)]));
            print_lines(&lines);
            return ExitCode::FAILURE;
        }
    };
    let git = GitOperator::new(invocation.git_global_config.clone());
    let figures = read_storage_figures(
        &git,
        &machine.document,
        invocation.named_port,
        &storage.name,
        &listing,
    );
    lines.push(words.word(
        "storage.show_state",
        &[("state", &words.word("storage.reachable", &[]))],
    ));
    lines.push(words.word(
        "storage.show_objects",
        &[("count", &figures.objects.to_string())],
    ));
    for prefix in &figures.prefixes {
        lines.push(String::new());
        lines.extend(describe_prefix(&words, prefix, arguments.by));
    }
    print_lines(&lines);
    ExitCode::SUCCESS
}

/// Returns the lines of one repository in the storage: its name, its usage,
/// and its files grouped as asked, when it has a local folder.
fn describe_prefix(words: &Words, prefix: &LfsPrefixFigures, by: Grouping) -> Vec<String> {
    let mut lines = vec![words.word("storage.show_repository", &[("prefix", &prefix.prefix)])];
    lines.extend(describe_usage(words, prefix));
    if prefix.files.is_empty() {
        return lines;
    }
    let rows: Vec<Vec<String>> = match by {
        Grouping::Pattern => {
            lines.push(words.word("storage.show_by_pattern", &[]));
            pattern_groups(&prefix.files)
                .iter()
                .map(|group| {
                    vec![
                        group
                            .pattern
                            .clone()
                            .unwrap_or_else(|| words.word("storage.show_pattern_none", &[])),
                        words.word(
                            "storage.show_files",
                            &[
                                ("count", &group.files.to_string()),
                                ("size", &size_text(group.in_use + group.obsolete)),
                            ],
                        ),
                        describe_in_use(words, group.in_use),
                        describe_obsolete(words, group.obsolete_count, group.obsolete),
                    ]
                })
                .collect()
        }
        Grouping::File => {
            lines.push(words.word("storage.show_by_file", &[]));
            prefix
                .files
                .iter()
                .map(|file| {
                    vec![
                        file.path.clone(),
                        size_text(file.in_use + file.obsolete),
                        describe_in_use(words, file.in_use),
                        describe_obsolete(words, file.obsolete_count, file.obsolete),
                    ]
                })
                .collect()
        }
    };
    lines.extend(table_lines(&rows));
    lines
}

/// Returns the cell of an in-use size.
fn describe_in_use(words: &Words, size: u64) -> String {
    words.word("storage.show_in_use", &[("size", &size_text(size))])
}

/// Returns the cell of the obsolete versions' count and size.
fn describe_obsolete(words: &Words, count: u64, size: u64) -> String {
    words.word(
        "storage.show_obsolete",
        &[("count", &count.to_string()), ("size", &size_text(size))],
    )
}

/// Returns the files summed by tracked pattern, largest first. Groups of
/// one size keep the order of their first file, as the page's chart does.
fn pattern_groups(files: &[LfsFileFigures]) -> Vec<PatternGroup> {
    let mut groups: Vec<PatternGroup> = Vec::new();
    for file in files {
        let index = match groups
            .iter()
            .position(|group| group.pattern == file.pattern)
        {
            Some(index) => index,
            None => {
                groups.push(PatternGroup {
                    pattern: file.pattern.clone(),
                    files: 0,
                    in_use: 0,
                    obsolete_count: 0,
                    obsolete: 0,
                });
                groups.len() - 1
            }
        };
        if let Some(group) = groups.get_mut(index) {
            group.files += 1;
            group.in_use += file.in_use;
            group.obsolete_count += file.obsolete_count;
            group.obsolete += file.obsolete;
        }
    }
    groups.sort_by_key(|group| std::cmp::Reverse(group.in_use + group.obsolete));
    groups
}

/// The files of one tracked pattern in a storage, summed.
struct PatternGroup {
    /// The pattern, or `None` for the files no pattern matches.
    pattern: Option<String>,
    /// The number of files.
    files: u64,
    /// The bytes of their versions in use.
    in_use: u64,
    /// The number of their obsolete versions.
    obsolete_count: u64,
    /// The bytes of their obsolete versions.
    obsolete: u64,
}

/// How the files of a repository are grouped.
#[derive(Clone, Copy, ValueEnum)]
pub(super) enum Grouping {
    /// One row per tracked pattern.
    Pattern,
    /// One row per file.
    File,
}

/// The arguments of `gluono storage show`.
#[derive(Args)]
pub(super) struct StorageShowArguments {
    /// The storage's name.
    name: String,
    /// The rows of each repository's files: one per tracked pattern or one per file.
    #[arg(long = "by", value_enum, default_value = "pattern")]
    by: Grouping,
}

#[cfg(test)]
// A test fails by panicking.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    fn file(path: &str, pattern: Option<&str>, in_use: u64, obsolete: u64) -> LfsFileFigures {
        LfsFileFigures {
            path: path.to_owned(),
            pattern: pattern.map(str::to_owned),
            in_use,
            obsolete_count: u64::from(obsolete > 0),
            obsolete,
        }
    }

    #[test]
    fn files_are_summed_by_pattern_largest_first() {
        let files = [
            file("a.psd", Some("*.psd"), 30, 0),
            file("b.bin", Some("*.bin"), 20, 5),
            file("c.bin", Some("*.bin"), 10, 0),
            file("notes.dat", None, 0, 40),
        ];
        let groups = pattern_groups(&files);
        let summed: Vec<(Option<&str>, u64, u64, u64, u64)> = groups
            .iter()
            .map(|group| {
                (
                    group.pattern.as_deref(),
                    group.files,
                    group.in_use,
                    group.obsolete_count,
                    group.obsolete,
                )
            })
            .collect();
        assert_eq!(
            summed,
            [
                (None, 1, 0, 1, 40),
                (Some("*.bin"), 2, 30, 1, 5),
                (Some("*.psd"), 1, 30, 0, 0),
            ]
        );
    }
}
