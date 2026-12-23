//! `gluono lfs`: the LFS of the repository the command runs in, and the
//! large files of its local clone. Each subcommand is a file of its own, and
//! this file has the parts they share.

use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use clap::Subcommand;

use crate::backends::RepositoryPrefix;
use crate::cli::entry::{Invocation, print_error};
use crate::cli::lfs_clean::{self, LfsCleanArguments};
use crate::cli::lfs_restore::{self, LfsRestoreArguments};
use crate::cli::lfs_set::{self, LfsSetArguments};
use crate::cli::lfs_show;
use crate::cli::lfs_versions::{self, LfsVersionsArguments};
use crate::cli::storage::describe_request_error;
use crate::config::{MachineConfig, Storage};
use crate::constants::WORDS_SIZE_UNITS;
use crate::errors::{
    GitCommandError, ObjectMoveError, ProgramRunError, Refusal, RepositoryLfsError,
};
use crate::lfs::LfsState;
use crate::system::GitOperator;
use crate::words::Words;

/// Runs an `lfs` subcommand.
pub(super) fn run(invocation: &Invocation, command: &LfsCommand) -> ExitCode {
    match command {
        LfsCommand::Set(arguments) => lfs_set::run(invocation, arguments),
        LfsCommand::Show => lfs_show::run(invocation),
        LfsCommand::Clean(arguments) => lfs_clean::run(invocation, arguments),
        LfsCommand::Versions(arguments) => lfs_versions::run(invocation, arguments),
        LfsCommand::Restore(arguments) => lfs_restore::run(invocation, arguments),
    }
}

/// Returns the local clone the command runs in, with its storage and its
/// prefix, or prints why there is none.
pub(super) fn open_local_clone(
    invocation: &Invocation,
    machine: &MachineConfig,
    git: &GitOperator,
    words: &Words,
) -> Result<LocalClone, ExitCode> {
    let fail = |line: String| {
        print_error(&line);
        ExitCode::FAILURE
    };
    let current = current_folder(words)?;
    let folder = match git.top_level(&current) {
        Ok(Some(folder)) => folder,
        Ok(None) => {
            return Err(fail(
                words.refusal(&Refusal::folder_not_repository(&current)),
            ));
        }
        Err(error) => return Err(fail(describe_program_error(words, &error))),
    };
    let state = LfsState::read_folder(&folder, invocation.service_port).map_err(|error| {
        fail(words.word(
            "failure.read",
            &[
                ("file", &folder.display().to_string()),
                ("error", &error.to_string()),
            ],
        ))
    })?;
    let LfsState::Storage {
        storage, prefix, ..
    } = state
    else {
        return Err(fail(words.refusal(&Refusal::lfs_storage_none(&folder))));
    };
    let Some(storage) = machine.document.storage(&storage) else {
        return Err(fail(words.refusal(&Refusal::storage_unknown(&storage))));
    };
    let prefix = parse_prefix(&prefix).map_err(|refusal| fail(words.refusal(&refusal)))?;
    Ok(LocalClone {
        folder,
        current,
        storage: storage.clone(),
        prefix,
    })
}

/// Returns the folder the command runs in, or prints why it cannot be read.
pub(super) fn current_folder(words: &Words) -> Result<PathBuf, ExitCode> {
    std::env::current_dir().map_err(|error| {
        print_error(&words.word(
            "failure.read",
            &[("file", "."), ("error", &error.to_string())],
        ));
        ExitCode::FAILURE
    })
}

/// Returns the prefix of a `.lfsconfig` address.
///
/// # Errors
///
/// Returns a [`Refusal`] with the code `lfs_prefix_invalid` for a text that
/// is no `<account>/<repository>`.
pub(super) fn parse_prefix(text: &str) -> Result<RepositoryPrefix, Refusal> {
    text.split_once('/')
        .and_then(|(account, repository)| RepositoryPrefix::new(account, repository))
        .ok_or_else(|| Refusal::lfs_prefix_invalid(text))
}

/// Returns a path the person named as a path from the clone's top folder,
/// with `/` between its parts.
///
/// # Errors
///
/// Returns a [`Refusal`] with the code `lfs_path_outside` for a path
/// outside the working tree.
pub(super) fn repository_path(
    git: &GitOperator,
    clone: &LocalClone,
    path: &Path,
) -> Result<String, Refusal> {
    let outside = || Refusal::lfs_path_outside(path);
    let relative: PathBuf = if path.is_absolute() {
        let canonical_folder = std::fs::canonicalize(&clone.folder).unwrap_or(clone.folder.clone());
        match path.strip_prefix(&clone.folder) {
            Ok(relative) => relative.to_path_buf(),
            Err(_) => path
                .strip_prefix(&canonical_folder)
                .map_err(|_| outside())?
                .to_path_buf(),
        }
    } else {
        let prefix = git.folder_prefix(&clone.current).map_err(|_| outside())?;
        Path::new(&prefix).join(path)
    };
    let mut parts: Vec<String> = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop().ok_or_else(outside)?;
            }
            Component::RootDir | Component::Prefix(_) => return Err(outside()),
        }
    }
    if parts.is_empty() {
        return Err(outside());
    }
    Ok(parts.join("/"))
}

/// Returns a size in bytes as a person reads it: `512 B`, `1.5 MiB`.
pub(super) fn size_text(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = "B";
    for next in WORDS_SIZE_UNITS {
        if value < 1024.0 {
            break;
        }
        value /= 1024.0;
        unit = next;
    }
    format!("{value:.1} {unit}")
}

/// Describes a git that failed to run.
pub(super) fn describe_program_error(words: &Words, error: &ProgramRunError) -> String {
    words.word(
        "failure.program",
        &[("command", "git"), ("error", &error.to_string())],
    )
}

/// Describes a failed move into the trash or out of it.
pub(super) fn describe_move_error(words: &Words, error: &ObjectMoveError) -> String {
    match error {
        ObjectMoveError::Request { step, key, source } => words.word(
            "clean.step_failed",
            &[
                ("step", step),
                ("key", key),
                ("error", &describe_request_error(words, source)),
            ],
        ),
        ObjectMoveError::CopyMismatch {
            key,
            expected,
            found,
        } => words.word(
            "clean.copy_mismatch",
            &[
                ("key", key),
                ("expected", &expected.to_string()),
                ("found", &found.to_string()),
            ],
        ),
        ObjectMoveError::Refused(refusal) => words.refusal(refusal),
    }
}

/// Prints a failure to read or configure a repository's LFS: its words, and
/// what git and its hooks printed after them.
pub(super) fn print_lfs_error(words: &Words, error: &RepositoryLfsError) {
    match error {
        RepositoryLfsError::Refused(refusal) => print_error(&words.refusal(refusal)),
        RepositoryLfsError::Git(error) => print_git_error(words, error),
        RepositoryLfsError::File { path, source } => print_error(&words.word(
            "failure.write",
            &[
                ("file", &path.display().to_string()),
                ("error", &source.to_string()),
            ],
        )),
    }
}

/// Prints a failed git command: its words, then git's output.
pub(super) fn print_git_error(words: &Words, error: &GitCommandError) {
    match error {
        GitCommandError::Run(error) => print_error(&words.word(
            "failure.program",
            &[("command", "git"), ("error", &error.to_string())],
        )),
        GitCommandError::Failed {
            command,
            code,
            output,
        } => {
            let code = code.map_or_else(|| "-".to_owned(), |code| code.to_string());
            print_error(&words.word("failure.git", &[("command", command), ("code", &code)]));
            let output = output.trim_end();
            if !output.is_empty() {
                print_error(output);
            }
        }
    }
}

/// Returns the words of a count of files, as `1 file` or `12 files`.
pub(super) fn describe_files(words: &Words, count: u64) -> String {
    if count == 1 {
        words.word("lfs.file_one", &[])
    } else {
        words.word("lfs.files", &[("count", &count.to_string())])
    }
}

/// Returns the lines of a table, the cells of each column padded to the
/// column's widest one, each line indented by two spaces.
pub(super) fn table_lines(rows: &[Vec<String>]) -> Vec<String> {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|column| {
            rows.iter()
                .filter_map(|row| row.get(column))
                .map(|cell| cell.chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    rows.iter()
        .map(|row| {
            let cells: Vec<String> = row
                .iter()
                .zip(&widths)
                .map(|(cell, width)| format!("{cell:<width$}"))
                .collect();
            format!("  {}", cells.join("  ").trim_end())
        })
        .collect()
}

/// The local clone a command runs in.
pub(super) struct LocalClone {
    /// The top folder of its working tree.
    pub(super) folder: PathBuf,
    /// The folder the command runs in.
    pub(super) current: PathBuf,
    /// The storage its `.lfsconfig` names.
    pub(super) storage: Storage,
    /// Its prefix in the storage.
    pub(super) prefix: RepositoryPrefix,
}

/// The subcommands of `gluono lfs`, one file of `cli/` each.
#[derive(Subcommand)]
pub(super) enum LfsCommand {
    /// Choose the storage and the tracked patterns, commit .lfsconfig and .gitattributes alone, convert the files already committed, and push.
    Set(Box<LfsSetArguments>),
    /// Print the repository, its storage, and what each tracked pattern matches.
    Show,
    /// Move the obsolete objects of this clone's repository to the trash of its storage.
    Clean(LfsCleanArguments),
    /// List each version of a file with its commit, its size and where it is.
    Versions(LfsVersionsArguments),
    /// Move an object out of the trash, back to its place in the storage.
    Restore(LfsRestoreArguments),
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

    #[test]
    fn a_size_is_written_in_the_largest_unit_under_1024() {
        assert_eq!(size_text(0), "0 B");
        assert_eq!(size_text(1023), "1023 B");
        assert_eq!(size_text(1024), "1.0 KiB");
        assert_eq!(size_text(1536 * 1024), "1.5 MiB");
        assert_eq!(size_text(29_700_000_000), "27.7 GiB");
    }

    #[test]
    fn a_prefix_is_two_names() {
        assert_eq!(parse_prefix("acme/atlas").unwrap().as_str(), "acme/atlas");
        for text in ["acme", "acme/atlas/x", "_trash/x", "/atlas"] {
            assert_eq!(
                parse_prefix(text).unwrap_err().code().as_str(),
                "lfs_prefix_invalid",
                "{text}"
            );
        }
    }
}
