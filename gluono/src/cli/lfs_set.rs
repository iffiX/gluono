//! `gluono lfs set`: chooses a repository's storage and tracked patterns,
//! prints the plan, and after a `[y/N]` question commits `.lfsconfig` and
//! `.gitattributes` alone, converts the files already committed in a second
//! commit, and pushes. Without `--track` and `--untrack`, the plan takes the
//! suggestion, as the window's dialog does.

use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use clap::Args;

use crate::backends::RepositoryPrefix;
use crate::cli::entry::{
    Invocation, confirm, is_progress_shown, open_machine, print_error, print_lines,
};
use crate::cli::lfs::{current_folder, print_lfs_error, table_lines};
use crate::cli::repo::describe_local_folder_error;
use crate::constants::LFS_ATTRIBUTES_FILE_NAME;
use crate::errors::{GitCommandError, Refusal, RepositoryLfsError};
use crate::lfs::{
    LfsConfigureApplier, LfsConfigureChoice, LfsConfigurePlan, LfsStorageChoice, LfsSuggestion,
    TrackedPattern, parse_tracked_patterns, scan_suggestions, tracking_line,
};
use crate::sites::{FolderRepository, check_signed_in, choose_local_folder, repository_of_folder};
use crate::system::GitOperator;
use crate::words::{Words, size_text};

/// Plans the change, asks, and makes the commits and the push. A push to a
/// site whose sign-in expired is refused first.
pub(super) fn run(invocation: &Invocation, arguments: &LfsSetArguments) -> ExitCode {
    let (machine, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let folder = match current_folder(&words) {
        Ok(folder) => folder,
        Err(code) => return code,
    };
    let folder = folder.as_path();
    let git = GitOperator::new(invocation.git_global_config.clone());
    let applier = match LfsConfigureApplier::new(&git, folder) {
        Ok(applier) => applier,
        Err(error) => return fail(&words, &error),
    };
    let committed = match applier.committed_files() {
        Ok(committed) => committed,
        Err(error) => return fail(&words, &error),
    };
    let repository = match repository_of_folder(&machine.document, &git, applier.folder()) {
        Ok(repository) => repository,
        Err(error) => return fail(&words, &GitCommandError::from(error).into()),
    };
    if arguments.is_push
        && let Some(repository) = &repository
        && let Err(refusal) = check_signed_in(&machine.document, &machine.secrets, &repository.host)
    {
        print_error(&words.refusal(&refusal));
        return ExitCode::FAILURE;
    }
    let current = committed
        .git_attributes
        .as_deref()
        .map(|bytes| parse_tracked_patterns(&String::from_utf8_lossy(bytes)))
        .unwrap_or_default();
    let fixed = arguments.untrack.iter().find_map(|pattern| {
        let other = committed
            .other_patterns
            .iter()
            .find(|other| other.pattern == *pattern)?;
        (!current.contains(pattern)).then(|| Refusal::pattern_fixed(pattern, &other.file))
    });
    if let Some(refusal) = fixed {
        print_error(&words.refusal(&refusal));
        return ExitCode::FAILURE;
    }
    let mut tracked_patterns = current.clone();
    if arguments.track.is_empty() && arguments.untrack.is_empty() {
        let suggestions = match scan_suggestions(&git, applier.folder()) {
            Ok(suggestions) => suggestions,
            Err(error) => return fail(&words, &error.into()),
        };
        print_suggestions(&words, &suggestions);
        tracked_patterns.extend(suggestions.into_iter().map(|suggestion| suggestion.pattern));
    }
    tracked_patterns.extend(arguments.track.iter().cloned());
    tracked_patterns.retain(|pattern| !arguments.untrack.contains(pattern));
    let choice = LfsConfigureChoice {
        storage: match (&arguments.storage, arguments.is_site_lfs) {
            (Some(name), _) => Some(LfsStorageChoice::Storage(name.clone())),
            (None, true) => Some(LfsStorageChoice::SiteLfs),
            (None, false) => None,
        },
        tracked_patterns,
        is_convert: !arguments.is_convert_skipped,
        is_push: arguments.is_push,
        message: arguments.message.clone(),
    };
    let prefix = repository.as_ref().and_then(prefix_of);
    let storages: Vec<String> = machine
        .document
        .storages
        .iter()
        .map(|storage| storage.name.clone())
        .collect();
    let plan = match LfsConfigurePlan::new(
        &committed,
        &choice,
        prefix.as_ref(),
        &storages,
        invocation.service_port,
    ) {
        Ok(plan) => plan,
        Err(refusal) => {
            print_error(&words.refusal(&refusal));
            return ExitCode::FAILURE;
        }
    };
    print_lines(&describe_plan(&words, repository.as_ref(), &plan));
    if arguments.is_dry_run {
        return ExitCode::SUCCESS;
    }
    if plan.files.is_empty() && !plan.is_convert {
        print_lines(&[words.word("lfs.nothing", &[])]);
        return ExitCode::SUCCESS;
    }
    if let Err(code) = confirm(&words, &words.word("lfs.question", &[]), arguments.is_yes) {
        return code;
    }
    if let Err(code) = record_folder(invocation, &git, &words, folder, repository.as_ref(), &plan) {
        return code;
    }
    apply(&words, &applier, &plan)
}

/// Makes the commits and the push of a plan, and prints each result and
/// what a failure left.
fn apply(words: &Words, applier: &LfsConfigureApplier<'_>, plan: &LfsConfigurePlan) -> ExitCode {
    let is_committed = match applier.commit_files(plan) {
        Ok(is_committed) => is_committed,
        Err(error) => {
            print_lfs_error(words, &error);
            if matches!(error, RepositoryLfsError::Git(_)) {
                print_error(&words.word("lfs.commit_failed", &[]));
            }
            return ExitCode::FAILURE;
        }
    };
    if is_committed {
        print_lines(&[words.word(
            "lfs.committed",
            &[("files", &file_names(plan)), ("message", &plan.message)],
        )]);
    }
    let mut converted = Vec::new();
    if plan.is_convert {
        converted = match applier.convert(plan) {
            Ok(converted) => converted,
            Err(error) => {
                print_lfs_error(words, &error);
                let key = if is_committed {
                    "lfs.convert_failed"
                } else {
                    "lfs.convert_failed_alone"
                };
                print_error(&words.word(key, &[]));
                return ExitCode::FAILURE;
            }
        };
        if !converted.is_empty() {
            print_lines(&[words.word(
                "lfs.converted",
                &[
                    ("count", &converted.len().to_string()),
                    ("message", &plan.convert_message),
                ],
            )]);
        }
    }
    if !is_committed && converted.is_empty() {
        print_lines(&[words.word("lfs.nothing", &[])]);
        return ExitCode::SUCCESS;
    }
    if plan.is_push {
        let is_shown = is_progress_shown();
        let mut stderr = io::stderr();
        let pushed = applier.push(&mut |piece| {
            if is_shown {
                // A closed standard error drops git's progress.
                let _ = stderr.write_all(piece.as_bytes());
            }
        });
        if let Err(error) = pushed {
            print_lfs_error(words, &error);
            print_error(&words.word("lfs.push_failed", &[]));
            return ExitCode::FAILURE;
        }
        print_lines(&[words.word("lfs.pushed", &[])]);
    }
    ExitCode::SUCCESS
}

/// Records the folder as the repository's local folder when a remote named
/// the repository and the plan puts it on a storage.
fn record_folder(
    invocation: &Invocation,
    git: &GitOperator,
    words: &Words,
    folder: &Path,
    repository: Option<&FolderRepository>,
    plan: &LfsConfigurePlan,
) -> Result<(), ExitCode> {
    let Some(repository) = repository.filter(|repository| !repository.is_recorded) else {
        return Ok(());
    };
    if !matches!(plan.storage, Some(LfsStorageChoice::Storage(_))) {
        return Ok(());
    }
    let chosen = choose_local_folder(
        &invocation.roots.config_root,
        invocation.platform.as_ref(),
        git,
        &repository.host,
        &repository.name,
        folder,
    );
    chosen.map_err(|error| {
        print_error(&describe_local_folder_error(words, &error));
        ExitCode::FAILURE
    })
}

/// Prints a failure and returns the failure's exit code.
fn fail(words: &Words, error: &RepositoryLfsError) -> ExitCode {
    print_lfs_error(words, error);
    ExitCode::FAILURE
}

/// Returns the prefix of a site's repository, `<owner>/<name>`.
fn prefix_of(repository: &FolderRepository) -> Option<RepositoryPrefix> {
    let (owner, name) = repository.name.split_once('/')?;
    RepositoryPrefix::new(owner, name)
}

/// Prints the suggestion: one line per pattern with its files and size.
fn print_suggestions(words: &Words, suggestions: &[LfsSuggestion]) {
    if suggestions.is_empty() {
        print_lines(&[words.word("lfs.suggestion_none", &[])]);
        return;
    }
    let rows: Vec<Vec<String>> = suggestions
        .iter()
        .map(|suggestion| {
            vec![
                suggestion.pattern.clone(),
                words.word("lfs.files", &[("count", &suggestion.count.to_string())]),
                size_text(suggestion.size),
            ]
        })
        .collect();
    let mut lines = vec![words.word("lfs.suggestion_title", &[])];
    lines.extend(table_lines(&rows));
    print_lines(&lines);
}

/// Describes a plan: the repository, the storage, the patterns, each file
/// with its new lines, and each commit with its message.
fn describe_plan(
    words: &Words,
    repository: Option<&FolderRepository>,
    plan: &LfsConfigurePlan,
) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(repository) = repository {
        lines.push(words.word(
            "lfs.repository",
            &[("repository", &repository.name), ("host", &repository.host)],
        ));
    }
    let storage = match &plan.storage {
        Some(LfsStorageChoice::Storage(name)) => words.word("repo.lfs_storage", &[("name", name)]),
        Some(LfsStorageChoice::SiteLfs) => words.word("repo.lfs_site", &[]),
        None => words.word("repo.lfs_none", &[]),
    };
    lines.push(words.word("lfs.lfs", &[("lfs", &storage)]));
    let patterns: Vec<String> = plan
        .tracked_patterns
        .iter()
        .cloned()
        .chain(plan.other_patterns.iter().map(TrackedPattern::label))
        .collect();
    let patterns = if patterns.is_empty() {
        words.word("lfs.patterns_none", &[])
    } else {
        patterns.join(", ")
    };
    lines.push(words.word("lfs.patterns", &[("patterns", &patterns)]));
    for file in &plan.files {
        lines.push(words.word("lfs.plan_write", &[("file", file.name)]));
        if file.name == LFS_ATTRIBUTES_FILE_NAME {
            for pattern in &plan.added_patterns {
                lines.push(format!("  + {}", tracking_line(pattern)));
            }
            for pattern in &plan.removed_patterns {
                lines.push(format!("  - {pattern}"));
            }
        } else {
            for line in String::from_utf8_lossy(&file.bytes).lines() {
                lines.push(format!("    {line}"));
            }
        }
    }
    if plan.files.is_empty() {
        lines.push(words.word("lfs.plan_no_commit", &[]));
    } else {
        lines.push(words.word(
            "lfs.plan_commit",
            &[("files", &file_names(plan)), ("message", &plan.message)],
        ));
    }
    if plan.is_convert {
        lines.push(words.word("lfs.plan_convert", &[("message", &plan.convert_message)]));
    }
    if plan.is_push {
        lines.push(words.word("lfs.plan_push", &[]));
    }
    lines
}

/// Returns the names of a plan's files, as `.lfsconfig, .gitattributes`.
fn file_names(plan: &LfsConfigurePlan) -> String {
    plan.files
        .iter()
        .map(|file| file.name)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The command line of `gluono lfs set`.
#[derive(Args)]
pub(super) struct LfsSetArguments {
    /// The storage of a repository with no LFS yet. A repository's storage cannot change.
    #[arg(long = "storage", value_name = "NAME", conflicts_with = "is_site_lfs")]
    storage: Option<String>,
    /// Keep the large files of a repository with no LFS yet in its site's own LFS.
    #[arg(long = "site-lfs")]
    is_site_lfs: bool,
    /// A pattern to track, as '*.blend' or 'assets/**'. Repeat it for more. The plan then leaves the suggestion out.
    #[arg(long = "track", value_name = "PATTERN")]
    track: Vec<String>,
    /// A tracked pattern to stop tracking. Repeat it for more. The plan then leaves the suggestion out.
    #[arg(long = "untrack", value_name = "PATTERN")]
    untrack: Vec<String>,
    /// Leave the files already committed as they are.
    #[arg(long = "no-convert")]
    is_convert_skipped: bool,
    /// Push the current branch after the commits.
    #[arg(long = "push")]
    is_push: bool,
    /// The message of the commit of .lfsconfig and .gitattributes.
    #[arg(long = "message", value_name = "TEXT")]
    message: Option<String>,
    /// Print the plan, and change nothing.
    #[arg(long = "dry-run")]
    is_dry_run: bool,
    /// Make the commits without asking. The plan takes the suggestion unless --track or --untrack is given.
    #[arg(long = "yes")]
    is_yes: bool,
}
