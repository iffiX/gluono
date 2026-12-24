//! `gluono repo lfs clean`: fetches every remote of the local clone, prints
//! by file and by version what a clean moves to the trash, and moves it
//! after a `[y/N]` question. Another local folder of the same prefix joins
//! the plan.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::SystemTime;

use clap::Args;

use crate::backends::{RepositoryPrefix, open_backend};
use crate::cli::entry::{Invocation, confirm, open_machine, print_error, print_lines};
use crate::cli::repo_lfs::{
    command_folder, describe_move_error, describe_program_error, open_local_clone,
};
use crate::cli::storage::{block_on, describe_request_error};
use crate::config::{MachineConfig, Storage};
use crate::constants::{WORDS_COMMIT_ID_LENGTH, WORDS_UNKNOWN};
use crate::errors::UsageReadError;
use crate::lfs::{
    LfsObjectMove, LfsTrash, LfsVersionList, list_clean, local_clones_of, plan_storage_clean,
    read_clean_usages,
};
use crate::system::GitOperator;
use crate::words::{Words, size_text, utc_moment_text};

/// Plans the clean of the clone's repository, asks, then moves.
pub(super) fn run(invocation: &Invocation, arguments: &RepoLfsCleanArguments) -> ExitCode {
    let (machine, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let git = GitOperator::new(invocation.git_global_config.clone());
    let current = match command_folder(&machine, &words, arguments.repository.as_deref()) {
        Ok(folder) => folder,
        Err(code) => return code,
    };
    let clone = match open_local_clone(invocation, &machine, &git, &words, current) {
        Ok(clone) => clone,
        Err(code) => return code,
    };
    let canonical = |folder: &PathBuf| std::fs::canonicalize(folder).unwrap_or(folder.clone());
    let this_folder = canonical(&clone.folder);
    let mut clones = vec![(clone.folder.clone(), clone.prefix.clone())];
    clones.extend(
        local_clones_of(
            &machine.document,
            invocation.named_port,
            &clone.storage.name,
        )
        .into_iter()
        .filter(|(folder, prefix)| *prefix == clone.prefix && canonical(folder) != this_folder),
    );
    clean_storage(
        &words,
        &machine,
        &git,
        &clone.storage,
        &clones,
        arguments.is_yes,
        arguments.is_dry_run,
    )
}

/// Fetches and reads each local clone, plans one clean of their prefixes in
/// a storage, prints it, asks, and moves. A prefix with a clone that cannot
/// be read is left out of the plan.
///
/// # Arguments
///
/// * `clones` - Each local clone's top folder and its prefix.
/// * `is_yes` - Moves without asking.
/// * `is_dry_run` - Prints the plan and moves nothing.
pub(super) fn clean_storage(
    words: &Words,
    machine: &MachineConfig,
    git: &GitOperator,
    storage: &Storage,
    clones: &[(PathBuf, RepositoryPrefix)],
    is_yes: bool,
    is_dry_run: bool,
) -> ExitCode {
    let read = read_clean_usages(git, clones, &mut |folder| {
        print_lines(&[words.word(
            "clean.fetching",
            &[("folder", &folder.display().to_string())],
        )]);
    });
    for (_, _, error) in &read.refused {
        match error {
            UsageReadError::Refused(refusal) => print_error(&words.refusal(refusal)),
            UsageReadError::Git(error) => print_error(&describe_program_error(words, error)),
        }
    }
    let failed = if read.refused.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    };
    if read.usages.is_empty() {
        return failed;
    }
    let backend = match open_backend(storage, machine.secrets.storage_key(&storage.name)) {
        Ok(backend) => backend,
        Err(error) => {
            print_error(&describe_request_error(words, &error));
            return ExitCode::FAILURE;
        }
    };
    let planned = block_on(plan_storage_clean(
        backend.as_ref(),
        &read.usages,
        SystemTime::now(),
    ));
    let plan = match planned {
        Ok(Ok(plan)) => plan,
        Ok(Err(error)) => {
            print_error(&describe_request_error(words, &error));
            return ExitCode::FAILURE;
        }
        Err(error) => {
            print_error(&words.word("failure.runtime", &[("error", &error.to_string())]));
            return ExitCode::FAILURE;
        }
    };
    if plan.is_empty() {
        let line = match plan.next_move_at() {
            Some(moment) => words.word(
                "clean.too_recent",
                &[("name", &storage.name), ("time", &utc_moment_text(moment))],
            ),
            None => words.word("clean.nothing", &[("name", &storage.name)]),
        };
        print_lines(&[line]);
        return failed;
    }
    let list = list_clean(git, clones, &plan);
    print_lines(&describe_list(words, &list, "clean.repository"));
    if is_dry_run {
        print_lines(&[words.word("clean.dry_run", &[])]);
        return failed;
    }
    let question = words.word("clean.question", &[("name", &storage.name)]);
    if let Err(code) = confirm(words, &question, is_yes) {
        return code;
    }
    let trash = LfsTrash::new(backend.as_ref());
    let moves = block_on(async {
        let mut moves = Vec::new();
        for cleanup in plan.repositories() {
            moves.extend(trash.move_cleanup(cleanup).await);
        }
        moves
    });
    let moves = match moves {
        Ok(moves) => moves,
        Err(error) => {
            print_error(&words.word("failure.runtime", &[("error", &error.to_string())]));
            return ExitCode::FAILURE;
        }
    };
    let planned = plan
        .repositories()
        .iter()
        .flat_map(|cleanup| cleanup.objects());
    let (mut moved_count, mut moved_bytes, mut is_failed) = (0_usize, 0_u64, false);
    for ((oid, result), object) in moves.iter().zip(planned) {
        match result {
            Ok(LfsObjectMove::Moved { .. } | LfsObjectMove::AlreadyMoved) => {
                moved_count += 1;
                moved_bytes += object.size;
            }
            Err(error) => {
                is_failed = true;
                print_error(&words.word(
                    "clean.not_moved",
                    &[
                        ("oid", oid.as_str()),
                        ("error", &describe_move_error(words, error)),
                    ],
                ));
            }
        }
    }
    print_lines(&[words.word(
        "clean.moved",
        &[
            ("count", &moved_count.to_string()),
            ("size", &size_text(moved_bytes)),
            ("name", &storage.name),
        ],
    )]);
    if is_failed { ExitCode::FAILURE } else { failed }
}

/// Describes a list of a clean or of a trash: each repository, each file
/// with its versions' count and bytes, largest first, each version under it
/// newest commit first, then the total. A repository with no local folder
/// here has its line alone.
///
/// # Arguments
///
/// * `repository_key` - The words of a repository's line.
pub(super) fn describe_list(
    words: &Words,
    list: &LfsVersionList,
    repository_key: &str,
) -> Vec<String> {
    let mut lines = Vec::new();
    for repository in &list.repositories {
        lines.push(words.word(
            repository_key,
            &[
                ("prefix", repository.prefix.as_str()),
                ("count", &repository.objects.to_string()),
                ("size", &size_text(repository.bytes)),
            ],
        ));
        for file in repository.files.iter().flatten() {
            lines.push(words.word(
                "clean.file",
                &[
                    ("path", &file.path),
                    ("count", &file.versions.len().to_string()),
                    ("size", &size_text(file.bytes)),
                ],
            ));
            for version in &file.versions {
                let (commit, time) =
                    version
                        .commit
                        .as_ref()
                        .map_or((WORDS_UNKNOWN, WORDS_UNKNOWN), |commit| {
                            (
                                commit
                                    .commit
                                    .get(..WORDS_COMMIT_ID_LENGTH)
                                    .unwrap_or(&commit.commit),
                                commit.time.as_str(),
                            )
                        });
                lines.push(words.word(
                    "clean.version",
                    &[
                        ("commit", commit),
                        ("time", time),
                        ("size", &size_text(version.size)),
                    ],
                ));
            }
        }
    }
    lines.push(words.word(
        "clean.total",
        &[
            ("count", &list.object_count().to_string()),
            ("size", &size_text(list.bytes())),
        ],
    ));
    lines
}

/// The command line of `gluono repo lfs clean`.
#[derive(Args)]
pub(super) struct RepoLfsCleanArguments {
    /// The repository, as <account>/<name>, cleaned from its local folder. Default: the repository you are in.
    repository: Option<String>,
    /// Move without asking.
    #[arg(long = "yes")]
    is_yes: bool,
    /// Print what would move, and move nothing.
    #[arg(long = "dry-run")]
    is_dry_run: bool,
}
