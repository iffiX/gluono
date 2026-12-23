//! `gluono lfs clean`: fetches every remote of the local clone, prints by
//! file what a clean moves to the trash, and moves it after a `[y/N]`
//! question. Another local folder of the same prefix joins the plan.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::SystemTime;

use clap::Args;

use crate::backends::{
    ObjectInfo, RepositoryPrefix, list_every_object, objects_list_prefix, open_backend,
};
use crate::cli::entry::{Invocation, ask_yes, print_error, print_lines};
use crate::cli::lfs::{
    describe_move_error, describe_program_error, open_local_clone, parse_prefix, size_text,
};
use crate::cli::storage::{block_on, describe_request_error, open_machine};
use crate::config::{MachineConfig, Storage};
use crate::errors::UsageReadError;
use crate::lfs::{LfsCleanupInput, LfsCleanupPlan, LfsObjectMove, LfsState, LfsTrash, LfsUsage};
use crate::system::GitOperator;
use crate::words::Words;

/// Plans the clean of the clone's repository, asks, then moves.
pub(super) fn run(invocation: &Invocation, arguments: &LfsCleanArguments) -> ExitCode {
    let (machine, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let git = GitOperator::new(invocation.git_global_config.clone());
    let clone = match open_local_clone(invocation, &machine, &git, &words) {
        Ok(clone) => clone,
        Err(code) => return code,
    };
    let canonical = |folder: &PathBuf| std::fs::canonicalize(folder).unwrap_or(folder.clone());
    let this_folder = canonical(&clone.folder);
    let mut clones = vec![(clone.folder.clone(), clone.prefix.clone())];
    clones.extend(
        local_clones_of(&machine, invocation.service_port, &clone.storage.name)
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

/// Returns each repository with a local folder on this machine whose
/// `.lfsconfig` names a storage, with its folder and its prefix, in the
/// order of `config.json`. A folder that cannot be read is left out.
pub(super) fn local_clones_of(
    machine: &MachineConfig,
    service_port: u16,
    storage: &str,
) -> Vec<(PathBuf, RepositoryPrefix)> {
    machine
        .document
        .repositories
        .iter()
        .filter(|record| record.folder.is_dir())
        .filter_map(
            |record| match LfsState::read_folder(&record.folder, service_port).ok()? {
                LfsState::Storage {
                    storage: name,
                    prefix,
                    ..
                } if name == storage => Some((record.folder.clone(), parse_prefix(&prefix).ok()?)),
                _ => None,
            },
        )
        .collect()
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
    let mut refused: BTreeSet<String> = BTreeSet::new();
    let mut usages: Vec<(RepositoryPrefix, LfsUsage)> = Vec::new();
    for (folder, prefix) in clones {
        print_lines(&[words.word(
            "clean.fetching",
            &[("folder", &folder.display().to_string())],
        )]);
        match LfsUsage::read_for_clean(git, folder, prefix) {
            Ok(usage) => usages.push((prefix.clone(), usage)),
            Err(UsageReadError::Refused(refusal)) => {
                print_error(&words.refusal(&refusal));
                refused.insert(prefix.as_str().to_owned());
            }
            Err(UsageReadError::Git(error)) => {
                print_error(&describe_program_error(words, &error));
                refused.insert(prefix.as_str().to_owned());
            }
        }
    }
    usages.retain(|(prefix, _)| !refused.contains(prefix.as_str()));
    let failed = if refused.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    };
    if usages.is_empty() {
        return failed;
    }
    let backend = match open_backend(storage, machine.secrets.storage_key(&storage.name)) {
        Ok(backend) => backend,
        Err(error) => {
            print_error(&describe_request_error(words, &error));
            return ExitCode::FAILURE;
        }
    };
    let prefixes: BTreeMap<&str, &RepositoryPrefix> = usages
        .iter()
        .map(|(prefix, _)| (prefix.as_str(), prefix))
        .collect();
    let listed = block_on(async {
        let mut listings: BTreeMap<String, Vec<ObjectInfo>> = BTreeMap::new();
        for prefix in prefixes.into_values() {
            let listing = list_every_object(backend.as_ref(), &objects_list_prefix(prefix)).await?;
            listings.insert(prefix.as_str().to_owned(), listing);
        }
        Ok(listings)
    });
    let listings = match listed {
        Ok(Ok(listings)) => listings,
        Ok(Err(error)) => {
            print_error(&describe_request_error(words, &error));
            return ExitCode::FAILURE;
        }
        Err(error) => {
            print_error(&words.word("failure.runtime", &[("error", &error.to_string())]));
            return ExitCode::FAILURE;
        }
    };
    let inputs: Vec<LfsCleanupInput<'_>> = usages
        .iter()
        .filter_map(|(prefix, usage)| {
            Some(LfsCleanupInput {
                prefix,
                listing: listings.get(prefix.as_str())?,
                usage,
            })
        })
        .collect();
    let plan = LfsCleanupPlan::new(&inputs, SystemTime::now());
    if plan.is_empty() {
        print_lines(&[words.word("clean.nothing", &[("name", &storage.name)])]);
        return failed;
    }
    print_lines(&describe_plan(words, &plan));
    if is_dry_run {
        print_lines(&[words.word("clean.dry_run", &[])]);
        return failed;
    }
    if !is_yes && !ask_yes(&words.word("clean.question", &[("name", &storage.name)])) {
        print_lines(&[words.word("answer.cancelled", &[])]);
        return ExitCode::FAILURE;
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

/// Describes a plan: each repository, each file with its versions and
/// bytes, largest first, then the total.
fn describe_plan(words: &Words, plan: &LfsCleanupPlan) -> Vec<String> {
    let mut lines = Vec::new();
    for cleanup in plan.repositories() {
        lines.push(words.word(
            "clean.repository",
            &[
                ("prefix", cleanup.prefix().as_str()),
                ("count", &cleanup.objects().len().to_string()),
                ("size", &size_text(cleanup.bytes())),
            ],
        ));
        let mut files: BTreeMap<&str, (usize, u64)> = BTreeMap::new();
        for object in cleanup.objects() {
            let path = object
                .paths
                .first()
                .map_or(object.oid.as_str(), String::as_str);
            let file = files.entry(path).or_default();
            file.0 += 1;
            file.1 += object.size;
        }
        let mut files: Vec<(&str, (usize, u64))> = files.into_iter().collect();
        files.sort_by(|a, b| b.1.1.cmp(&a.1.1).then_with(|| a.0.cmp(b.0)));
        for (path, (count, bytes)) in files {
            lines.push(words.word(
                "clean.file",
                &[
                    ("path", path),
                    ("count", &count.to_string()),
                    ("size", &size_text(bytes)),
                ],
            ));
        }
    }
    lines.push(words.word(
        "clean.total",
        &[
            ("count", &plan.object_count().to_string()),
            ("size", &size_text(plan.bytes())),
        ],
    ));
    lines
}

/// The command line of `gluono lfs clean`.
#[derive(Args)]
pub(super) struct LfsCleanArguments {
    /// Move without asking.
    #[arg(long = "yes")]
    is_yes: bool,
    /// Print what would move, and move nothing.
    #[arg(long = "dry-run")]
    is_dry_run: bool,
}
