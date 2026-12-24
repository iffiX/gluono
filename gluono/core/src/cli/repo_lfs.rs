//! `gluono repo lfs`: the LFS of a repository, and the large files of its
//! local clone. A command acts in the local folder recorded for the
//! repository it names, or in the folder it runs in. A repository of a site
//! whose sign-in expired is refused before anything is read. Each
//! subcommand is a file of its own, and this file has the parts they share.

use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use clap::Subcommand;

use crate::backends::RepositoryPrefix;
use crate::cli::entry::{Invocation, print_error};
use crate::cli::repo::{check_site_signed_in, repository_site};
use crate::cli::repo_lfs_clean::{self, RepoLfsCleanArguments};
use crate::cli::repo_lfs_restore::{self, RepoLfsRestoreArguments};
use crate::cli::repo_lfs_set::{self, RepoLfsSetArguments};
use crate::cli::repo_lfs_show::{self, RepoLfsShowArguments};
use crate::cli::repo_lfs_versions::{self, RepoLfsVersionsArguments};
use crate::cli::storage::describe_request_error;
use crate::config::{MachineConfig, Storage};
use crate::errors::{
    GitCommandError, ObjectMoveError, ProgramRunError, Refusal, RepositoryLfsError,
};
use crate::lfs::{LfsStorageAddress, read_folder_storage};
use crate::sites::{FolderRepository, local_folder_of, repository_of_folder};
use crate::system::GitOperator;
use crate::words::Words;

/// Runs a `repo lfs` subcommand.
pub(super) fn run(invocation: &Invocation, command: &RepoLfsCommand) -> ExitCode {
    match command {
        RepoLfsCommand::Show(arguments) => repo_lfs_show::run(invocation, arguments),
        RepoLfsCommand::Set(arguments) => repo_lfs_set::run(invocation, arguments),
        RepoLfsCommand::Clean(arguments) => repo_lfs_clean::run(invocation, arguments),
        RepoLfsCommand::Versions(arguments) => repo_lfs_versions::run(invocation, arguments),
        RepoLfsCommand::Restore(arguments) => repo_lfs_restore::run(invocation, arguments),
    }
}

/// Returns the folder a command acts in: the local folder recorded for a
/// repository named as `<account>/<name>`, else the folder the command
/// runs in. A named repository of a site whose sign-in expired is refused,
/// and so is one with no recorded local folder.
pub(super) fn command_folder(
    machine: &MachineConfig,
    words: &Words,
    repository: Option<&str>,
) -> Result<PathBuf, ExitCode> {
    let Some(repository) = repository else {
        return current_folder(words);
    };
    let site = repository_site(&machine.document, words, repository)?;
    check_site_signed_in(machine, words, &site.host)?;
    local_folder_of(&machine.document.repositories, &site.host, repository)
        .map(Path::to_path_buf)
        .ok_or_else(|| {
            print_error(&words.refusal(&Refusal::repository_unknown()));
            ExitCode::FAILURE
        })
}

/// Returns the repository of a site a local clone is of, or `None` for a
/// folder of no site. A repository of a site whose sign-in expired is
/// refused, and the refusal printed.
///
/// # Arguments
///
/// * `folder` - The top folder of the clone's working tree.
pub(super) fn check_folder_signed_in(
    machine: &MachineConfig,
    git: &GitOperator,
    words: &Words,
    folder: &Path,
) -> Result<Option<FolderRepository>, ExitCode> {
    let repository = repository_of_folder(&machine.document, git, folder).map_err(|error| {
        print_error(&describe_program_error(words, &error));
        ExitCode::FAILURE
    })?;
    if let Some(repository) = &repository {
        check_site_signed_in(machine, words, &repository.host)?;
    }
    Ok(repository)
}

/// Returns the local clone a folder is in, with its storage and its prefix,
/// or prints why there is none.
///
/// # Arguments
///
/// * `current` - The folder the command acts in.
pub(super) fn open_local_clone(
    invocation: &Invocation,
    machine: &MachineConfig,
    git: &GitOperator,
    words: &Words,
    current: PathBuf,
) -> Result<LocalClone, ExitCode> {
    let fail = |line: String| {
        print_error(&line);
        ExitCode::FAILURE
    };
    let folder = match git.top_level(&current) {
        Ok(Some(folder)) => folder,
        Ok(None) => {
            return Err(fail(
                words.refusal(&Refusal::folder_not_repository(&current)),
            ));
        }
        Err(error) => return Err(fail(describe_program_error(words, &error))),
    };
    check_folder_signed_in(machine, git, words, &folder)?;
    let address = read_folder_storage(&folder, invocation.named_port).map_err(|error| {
        fail(words.word(
            "failure.read",
            &[
                ("file", &folder.display().to_string()),
                ("error", &error.to_string()),
            ],
        ))
    })?;
    let Some(LfsStorageAddress { storage, prefix }) = address else {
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
/// Returns a [`Refusal`] with the code `prefix_invalid` for a text that is
/// no `<account>/<repository>`.
pub(super) fn parse_prefix(text: &str) -> Result<RepositoryPrefix, Refusal> {
    RepositoryPrefix::parse(text).ok_or_else(|| Refusal::prefix_invalid(text))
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
        RepositoryLfsError::NotRestored { failure, restore } => {
            print_lfs_error(words, failure);
            print_error(&words.word("lfs.restore_failed", &[]));
            print_lfs_error(words, restore);
        }
    }
}

/// Prints a failed git command: its words, then git's output.
pub(super) fn print_git_error(words: &Words, error: &GitCommandError) {
    match error {
        GitCommandError::Run(error) => print_error(&describe_program_error(words, error)),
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

/// The local clone a command acts in.
pub(super) struct LocalClone {
    /// The top folder of its working tree.
    pub(super) folder: PathBuf,
    /// The folder the command acts in.
    pub(super) current: PathBuf,
    /// The storage its `.lfsconfig` names.
    pub(super) storage: Storage,
    /// Its prefix in the storage.
    pub(super) prefix: RepositoryPrefix,
}

/// The subcommands of `gluono repo lfs`, one file of `cli/` each.
#[derive(Subcommand)]
pub(super) enum RepoLfsCommand {
    /// Print the repository, its storage, what it holds there, and what each tracked pattern matches.
    Show(RepoLfsShowArguments),
    /// Choose the storage and the tracked patterns, commit .lfsconfig and .gitattributes alone, convert the files already committed, and push.
    Set(Box<RepoLfsSetArguments>),
    /// Move the obsolete objects of a repository to the trash of its storage.
    Clean(RepoLfsCleanArguments),
    /// List each version of a file with its commit, its size and where it is.
    Versions(RepoLfsVersionsArguments),
    /// Move an object out of the trash, back to its place in the storage.
    Restore(RepoLfsRestoreArguments),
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
    fn a_prefix_is_two_names() {
        assert_eq!(parse_prefix("acme/atlas").unwrap().as_str(), "acme/atlas");
        for text in ["acme", "acme/atlas/x", "_gluono/x", "/atlas"] {
            assert_eq!(
                parse_prefix(text).unwrap_err().code().as_str(),
                "prefix_invalid",
                "{text}"
            );
        }
    }
}
