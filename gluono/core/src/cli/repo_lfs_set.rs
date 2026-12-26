//! `gluono repo lfs set`: chooses a repository's storage and tracked patterns,
//! prints the plan, and after a `[y/N]` question commits `.lfsconfig` and
//! the attributes files alone, converts the files already committed in a second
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
use crate::cli::repo::describe_local_folder_error;
use crate::cli::repo_lfs::{check_folder_signed_in, command_folder, print_lfs_error, table_lines};
use crate::constants::{
    LFS_ATTRIBUTES_FILE_NAME, LFS_COMMIT_EMAIL, LFS_COMMIT_NAME, LFS_CONFIG_FILE_NAME,
};
use crate::errors::{LfsConfigureError, Refusal, RepositoryLfsError};
use crate::lfs::{
    LfsAddressSetting, LfsConfigureApplier, LfsConfigureChoice, LfsConfigurePlan, LfsConfigureStep,
    LfsPlannedFile, LfsStorageChoice, LfsSuggestion, TrackedPattern, is_gluono_identity,
    scan_suggestions, shown_address, tracking_line,
};
use crate::sites::{
    FolderRepository, SiteObjectsRequest, choose_local_folder, site_objects_of_plan,
};
use crate::system::GitOperator;
use crate::words::{Words, size_text};

/// Plans the change, asks, and makes the commits and the push. A
/// repository of a site whose sign-in expired is refused first.
pub(super) fn run(invocation: &Invocation, arguments: &RepoLfsSetArguments) -> ExitCode {
    let (machine, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let folder = match command_folder(&machine, &words, arguments.repository.as_deref()) {
        Ok(folder) => folder,
        Err(code) => return code,
    };
    let folder = folder.as_path();
    let git = GitOperator::new(invocation.git_global_config.clone());
    let applier = match LfsConfigureApplier::new(&git, folder) {
        Ok(applier) => applier,
        Err(error) => return fail(&words, &error),
    };
    let repository = match check_folder_signed_in(&machine, &git, &words, applier.folder()) {
        Ok(repository) => repository,
        Err(code) => return code,
    };
    let committed = match applier.committed_files() {
        Ok(committed) => committed,
        Err(error) => return fail(&words, &error),
    };
    let mut tracked_patterns = match committed.labels_without(&arguments.untrack) {
        Ok(labels) => labels,
        Err(refusal) => {
            print_error(&words.refusal(&refusal));
            return ExitCode::FAILURE;
        }
    };
    if arguments.track.is_empty() && arguments.untrack.is_empty() {
        let suggestions = match scan_suggestions(&git, applier.folder()) {
            Ok(suggestions) => suggestions,
            Err(error) => return fail(&words, &error.into()),
        };
        print_suggestions(&words, &suggestions);
        tracked_patterns.extend(suggestions.into_iter().map(|suggestion| suggestion.pattern));
    }
    tracked_patterns.extend(arguments.track.iter().cloned());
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
    let site_repository = repository
        .as_ref()
        .map(|repository| (repository.host.as_str(), repository.name.as_str()));
    let is_site_holding =
        if LfsConfigurePlan::needs_site_objects(&committed, &choice, invocation.named_port) {
            let request = SiteObjectsRequest {
                git: &git,
                config_root: &invocation.roots.config_root,
                cache_root: &invocation.roots.cache_root,
                platform: invocation.platform.as_ref(),
                sites: &machine.document.sites,
                site_addresses: invocation.site_addresses.as_ref(),
                folder: applier.folder(),
                repository: site_repository,
                named_port: invocation.named_port,
            };
            let asked = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| words.word("failure.runtime", &[("error", &error.to_string())]))
                .and_then(|runtime| {
                    runtime
                        .block_on(site_objects_of_plan(&request, &committed, &choice))
                        .map_err(|refusal: Refusal| words.refusal(&refusal))
                });
            match asked {
                Ok(is_held) => is_held,
                Err(line) => {
                    print_error(&line);
                    return ExitCode::FAILURE;
                }
            }
        } else {
            None
        };
    let plan = match LfsConfigurePlan::new(
        &committed,
        &choice,
        prefix.as_ref(),
        &storages,
        invocation.named_port,
        is_site_holding,
    ) {
        Ok(plan) => plan,
        Err(refusal) => {
            print_error(&words.refusal(&refusal));
            return ExitCode::FAILURE;
        }
    };
    print_lines(&describe_plan(&words, repository.as_ref(), &plan));
    let is_committing = plan.is_convert || plan.files.iter().any(LfsPlannedFile::is_committed);
    if is_committing {
        match is_gluono_identity(&git, applier.folder()) {
            Ok(true) => print_lines(&[words.word(
                "lfs.plan_identity",
                &[("name", LFS_COMMIT_NAME), ("email", LFS_COMMIT_EMAIL)],
            )]),
            Ok(false) => {}
            Err(error) => return fail(&words, &error.into()),
        }
    }
    if arguments.is_dry_run {
        return ExitCode::SUCCESS;
    }
    if plan.files.is_empty() && !plan.is_convert {
        let is_push_due = plan.is_push
            && match applier.is_push_due(site_repository) {
                Ok(is_due) => is_due,
                Err(error) => return fail(&words, &error),
            };
        if !is_push_due {
            print_lines(&[words.word("lfs.nothing", &[])]);
            return ExitCode::SUCCESS;
        }
    }
    if let Err(code) = confirm(&words, &words.word("lfs.question", &[]), arguments.is_yes) {
        return code;
    }
    if let Err(code) = record_folder(invocation, &git, &words, folder, repository.as_ref(), &plan) {
        return code;
    }
    apply(&words, &applier, &plan, site_repository)
}

/// Makes the commits and the push of a plan, and prints each result and
/// what a failure left.
fn apply(
    words: &Words,
    applier: &LfsConfigureApplier<'_>,
    plan: &LfsConfigurePlan,
    repository: Option<(&str, &str)>,
) -> ExitCode {
    let is_shown = is_progress_shown();
    let mut stderr = io::stderr();
    let applied = applier.apply(plan, repository, &mut |step| match step {
        LfsConfigureStep::Committed => print_lines(&[words.word(
            "lfs.committed",
            &[("files", &file_names(plan)), ("message", &plan.message)],
        )]),
        LfsConfigureStep::SettingsRemoved(settings) => {
            print_lines(&[words.word("lfs.settings_removed", &[("keys", &setting_keys(settings))])])
        }
        LfsConfigureStep::Converted(converted) => print_lines(&[words.word(
            "lfs.converted",
            &[
                ("count", &converted.len().to_string()),
                ("message", &plan.convert_message),
            ],
        )]),
        LfsConfigureStep::PushProgress(piece) => {
            if is_shown {
                // A closed standard error drops git's progress.
                let _ = stderr.write_all(piece.as_bytes());
            }
        }
    });
    let outcome = match applied {
        Ok(outcome) => outcome,
        Err(error) => {
            print_lfs_error(words, error.cause());
            let key = match &error {
                LfsConfigureError::Commit(RepositoryLfsError::Git(_)) => Some("lfs.commit_failed"),
                LfsConfigureError::Commit(_) => None,
                LfsConfigureError::Settings {
                    is_committed: true, ..
                } => Some("lfs.settings_failed"),
                LfsConfigureError::Settings { .. } => Some("lfs.settings_failed_alone"),
                LfsConfigureError::Convert {
                    is_committed: true, ..
                } => Some("lfs.convert_failed"),
                LfsConfigureError::Convert { .. } => Some("lfs.convert_failed_alone"),
                LfsConfigureError::Push(_) => Some("lfs.push_failed"),
            };
            if let Some(key) = key {
                print_error(&words.word(key, &[]));
            }
            return ExitCode::FAILURE;
        }
    };
    if outcome.is_pushed {
        print_lines(&[words.word("lfs.pushed", &[])]);
    }
    if !outcome.missing_objects.is_empty() {
        print_error(&words.refusal(&Refusal::lfs_objects_missing(&outcome.missing_objects)));
    }
    let is_changed = outcome.is_committed || !outcome.converted.is_empty() || outcome.is_pushed;
    if !is_changed && plan.files.is_empty() {
        print_lines(&[words.word("lfs.nothing", &[])]);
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
    if let Some(address) = &plan.replaced_address {
        lines.push(words.word("lfs.plan_replace", &[("address", &shown_address(address))]));
    }
    for file in &plan.files {
        lines.push(words.word("lfs.plan_write", &[("file", &file.name)]));
        if file.name == LFS_CONFIG_FILE_NAME {
            for line in String::from_utf8_lossy(&file.bytes).lines() {
                lines.push(format!("    {line}"));
            }
            continue;
        }
        if file.name == LFS_ATTRIBUTES_FILE_NAME {
            for pattern in &plan.added_patterns {
                lines.push(format!("  + {}", tracking_line(pattern)));
            }
        }
        for removed in plan.removed_patterns.iter().filter(|p| p.file == file.name) {
            lines.push(format!("  - {}", removed.pattern));
        }
    }
    if !plan.files.iter().any(|file| file.is_committed()) {
        lines.push(words.word("lfs.plan_no_commit", &[]));
    } else {
        lines.push(words.word(
            "lfs.plan_commit",
            &[("files", &file_names(plan)), ("message", &plan.message)],
        ));
    }
    for setting in &plan.removed_settings {
        lines.push(words.word(
            "lfs.plan_setting",
            &[("key", &setting.key), ("value", &setting.shown_value())],
        ));
    }
    if plan.is_convert {
        lines.push(words.word("lfs.plan_convert", &[("message", &plan.convert_message)]));
    }
    if plan.is_push {
        lines.push(words.word("lfs.plan_push", &[]));
        if plan.is_upload_site_objects {
            lines.push(words.word("lfs.plan_upload", &[]));
        }
    }
    lines
}

/// Returns the keys of settings, each once, as `lfs.url, remote.origin.lfsurl`.
fn setting_keys(settings: &[LfsAddressSetting]) -> String {
    let mut keys: Vec<&str> = Vec::new();
    for setting in settings {
        if !keys.contains(&setting.key.as_str()) {
            keys.push(&setting.key);
        }
    }
    keys.join(", ")
}

/// Returns the names of the files a plan's first commit holds, as
/// `.lfsconfig, .gitattributes`.
fn file_names(plan: &LfsConfigurePlan) -> String {
    plan.files
        .iter()
        .filter(|file| file.is_committed())
        .map(|file| file.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The command line of `gluono repo lfs set`.
#[derive(Args)]
pub(super) struct RepoLfsSetArguments {
    /// The repository, as <account>/<name>, configured in its local folder. Default: the repository you are in.
    repository: Option<String>,
    /// The storage of a repository with no LFS yet. A repository's storage cannot change.
    #[arg(long = "storage", value_name = "NAME", conflicts_with = "is_site_lfs")]
    storage: Option<String>,
    /// Keep the large files of a repository with no LFS yet in its site's own LFS.
    #[arg(long = "site-lfs")]
    is_site_lfs: bool,
    /// A pattern to track, as '*.blend' or 'assets/**'. Repeat it for more. The plan then leaves the suggestion out.
    #[arg(long = "track", value_name = "PATTERN")]
    track: Vec<String>,
    /// A tracked pattern to stop tracking, as gluono repo lfs show prints it: '*.psd' or '*.psd (design/)'. Repeat it for more. The plan then leaves the suggestion out.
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
