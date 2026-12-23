//! The git program: its version, the settings of its configuration, the
//! paths of its global configuration, and the working tree and remotes of a
//! local clone.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::constants::{
    ENV_GIT_CONFIG_GLOBAL, ENV_GIT_TERMINAL_PROMPT, SYSTEM_GIT_CONFIG_ABSENT_CODE,
    SYSTEM_GIT_NOT_REPOSITORY_CODE, SYSTEM_GIT_PROGRAM, SYSTEM_PROGRAM_TIMEOUT,
};
use crate::constants::{
    LFS_POINTER_SIZE_MAX, SYSTEM_GIT_FETCH_TIMEOUT, SYSTEM_GIT_HISTORY_TIMEOUT,
};
use crate::errors::ProgramRunError;
use crate::system::program::{ProgramBytesOutput, run_program_with_input};
use crate::system::program::{ProgramOutput, run_program};

/// Returns the version in `git --version`'s output.
fn parse_version(stdout: &str) -> Option<String> {
    let line = stdout.lines().next()?;
    let version = line
        .strip_prefix("git version ")?
        .split_whitespace()
        .next()?;
    Some(version.to_owned())
}

/// Returns the helpers git uses from the values of a `helper` key, in
/// order. An empty value clears the helpers before it.
fn effective_helpers(stdout: &str) -> Vec<String> {
    let mut helpers = Vec::new();
    for value in stdout.lines() {
        if value.is_empty() {
            helpers.clear();
        } else {
            helpers.push(value.to_owned());
        }
    }
    helpers
}

/// Returns the entries of `git config --show-origin --null --list`'s output.
/// Each entry is `<origin>\0<key>\n<value>\0`, or `<origin>\0<key>\0` for a
/// key without a value.
fn parse_config_entries(stdout: &str) -> Option<Vec<GitConfigEntry>> {
    let mut fields = stdout.split('\0');
    let mut entries = Vec::new();
    loop {
        let origin = match fields.next() {
            None | Some("") => return Some(entries),
            Some(origin) => origin,
        };
        let pair = fields.next()?;
        let (key, value) = match pair.split_once('\n') {
            Some((key, value)) => (key, Some(value.to_owned())),
            None => (pair, None),
        };
        entries.push(GitConfigEntry {
            origin: origin.to_owned(),
            key: key.to_owned(),
            value,
        });
    }
}

/// Returns the variables every git Gluono starts runs with.
///
/// # Arguments
///
/// * `global_config` - The file git reads as its global configuration, set
///   under `--dev`.
fn git_environment(global_config: Option<&OsStr>) -> Vec<(&'static str, &OsStr)> {
    let mut environment = vec![(ENV_GIT_TERMINAL_PROMPT, OsStr::new("0"))];
    environment.extend(global_config.map(|path| (ENV_GIT_CONFIG_GLOBAL, path)));
    environment
}

/// Returns the lines `git rev-list --objects` printed: an id, then a space
/// and a path for a tree, a blob or a tag.
fn parse_listed_objects(stdout: &str) -> Vec<GitListedObject> {
    stdout
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| match line.split_once(' ') {
            Some((oid, path)) => GitListedObject {
                oid: oid.to_owned(),
                path: Some(path.to_owned()),
            },
            None => GitListedObject {
                oid: line.to_owned(),
                path: None,
            },
        })
        .collect()
}

/// Returns the standard input of `git cat-file`: one name per line.
fn batch_input(names: &[String]) -> Vec<u8> {
    let mut input = Vec::new();
    for name in names {
        input.extend_from_slice(name.as_bytes());
        input.push(b'\n');
    }
    input
}

/// Returns an object's header from a line of `git cat-file`,
/// `<oid> <type> <size>`, or `None` for a `missing` line.
fn parse_header(line: &str) -> Option<GitObjectHeader> {
    let mut parts = line.rsplitn(3, ' ');
    let size = parts.next()?.parse().ok()?;
    let kind = parts.next()?;
    let oid = parts.next()?;
    Some(GitObjectHeader {
        oid: oid.to_owned(),
        kind: kind.to_owned(),
        size,
    })
}

/// Returns the bytes of each object of `git cat-file --batch`'s output, or
/// `None` for a missing one, or `None` in all for an output of another
/// shape or another number of objects. A tree, a commit or a tag counts as
/// no blob.
fn parse_batch_contents(stdout: &[u8], count: usize) -> Option<Vec<Option<Vec<u8>>>> {
    let mut contents = Vec::with_capacity(count);
    let mut rest = stdout;
    while !rest.is_empty() {
        let end = rest.iter().position(|byte| *byte == b'\n')?;
        let line = String::from_utf8_lossy(rest.get(..end)?);
        rest = rest.get(end + 1..)?;
        match parse_header(&line) {
            None => contents.push(None),
            Some(header) => {
                let size = usize::try_from(header.size).ok()?;
                let body = rest.get(..size)?;
                if rest.get(size) != Some(&b'\n') {
                    return None;
                }
                rest = rest.get(size + 1..)?;
                contents.push((header.kind == "blob").then(|| body.to_vec()));
            }
        }
    }
    (contents.len() == count).then_some(contents)
}

/// The driver of the git program.
#[derive(Debug, Clone)]
pub struct GitOperator {
    global_config: Option<PathBuf>,
}

impl GitOperator {
    /// Returns the driver of the git on the `PATH`.
    ///
    /// # Arguments
    ///
    /// * `global_config` - The file git reads as its global configuration in
    ///   place of the person's, set under `--dev`.
    pub fn new(global_config: Option<PathBuf>) -> Self {
        Self { global_config }
    }

    /// Returns git's version, as `2.43.0`.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * [`ProgramRunError::UnexpectedOutput`] when the output names no
    ///   version.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn version(&self) -> Result<String, ProgramRunError> {
        let output = self.run(&["--version"])?.into_success(SYSTEM_GIT_PROGRAM)?;
        parse_version(&output.stdout).ok_or_else(|| ProgramRunError::UnexpectedOutput {
            program: SYSTEM_GIT_PROGRAM.to_owned(),
        })
    }

    /// Returns the credential helpers git's global configuration and the
    /// files it includes set for an address, in order. The list is empty
    /// when none is set.
    ///
    /// # Arguments
    ///
    /// * `url` - The address the helpers serve, as `http://127.0.0.1:47321`.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn credential_helpers(&self, url: &str) -> Result<Vec<String>, ProgramRunError> {
        let key = format!("credential.{url}.helper");
        let output = self.run(&["config", "--global", "--includes", "--get-all", &key])?;
        if output.status.code() == Some(SYSTEM_GIT_CONFIG_ABSENT_CODE) {
            return Ok(Vec::new());
        }
        let output = output.into_success(SYSTEM_GIT_PROGRAM)?;
        Ok(effective_helpers(&output.stdout))
    }

    /// Returns every setting of git's global configuration and of the files
    /// it includes, in the order git reads them, with the file each comes
    /// from.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * [`ProgramRunError::Failed`] when the global configuration file does
    ///   not exist.
    /// * [`ProgramRunError::UnexpectedOutput`] when the output is not a list
    ///   of entries.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn global_config_entries(&self) -> Result<Vec<GitConfigEntry>, ProgramRunError> {
        let output = self
            .run(&[
                "config",
                "--global",
                "--includes",
                "--show-origin",
                "--null",
                "--list",
            ])?
            .into_success(SYSTEM_GIT_PROGRAM)?;
        parse_config_entries(&output.stdout).ok_or_else(|| ProgramRunError::UnexpectedOutput {
            program: SYSTEM_GIT_PROGRAM.to_owned(),
        })
    }

    /// Returns the files git considers for its global configuration, from
    /// `git var GIT_CONFIG_GLOBAL`: the XDG file first when there is one, then
    /// `~/.gitconfig`, or the one file `GIT_CONFIG_GLOBAL` names.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * [`ProgramRunError::Failed`] when git is older than 2.42, which has no
    ///   such variable.
    /// * [`ProgramRunError::UnexpectedOutput`] when the output names no file.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn global_config_files(&self) -> Result<Vec<PathBuf>, ProgramRunError> {
        let output = self
            .run(&["var", "GIT_CONFIG_GLOBAL"])?
            .into_success(SYSTEM_GIT_PROGRAM)?;
        let files: Vec<PathBuf> = output
            .stdout
            .lines()
            .filter(|line| !line.is_empty())
            .map(PathBuf::from)
            .collect();
        if files.is_empty() {
            return Err(ProgramRunError::UnexpectedOutput {
                program: SYSTEM_GIT_PROGRAM.to_owned(),
            });
        }
        Ok(files)
    }

    /// Returns the top folder of the working tree a folder is in, as git
    /// prints it, or `None` when the folder is in no working tree.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn top_level(&self, folder: &Path) -> Result<Option<PathBuf>, ProgramRunError> {
        let output = self.run_in(folder, &["rev-parse", "--show-toplevel"])?;
        if output.status.code() == Some(SYSTEM_GIT_NOT_REPOSITORY_CODE) {
            return Ok(None);
        }
        let output = output.into_success(SYSTEM_GIT_PROGRAM)?;
        Ok(output
            .stdout
            .lines()
            .next()
            .filter(|line| !line.is_empty())
            .map(PathBuf::from))
    }

    /// Returns the addresses of a local clone's remotes, in the order of its
    /// configuration.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn remote_addresses(&self, folder: &Path) -> Result<Vec<String>, ProgramRunError> {
        let output = self.run_in(
            folder,
            &["config", "--local", "--get-regexp", r"^remote\..*\.url$"],
        )?;
        if output.status.code() == Some(SYSTEM_GIT_CONFIG_ABSENT_CODE) {
            return Ok(Vec::new());
        }
        let output = output.into_success(SYSTEM_GIT_PROGRAM)?;
        Ok(output
            .stdout
            .lines()
            .filter_map(|line| line.split_once(' ').map(|(_, address)| address.to_owned()))
            .collect())
    }

    /// Fetches every remote of a local clone with every tag, as
    /// `git fetch --all --tags`.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * [`ProgramRunError::Failed`] when a remote could not be fetched.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn fetch_every_remote(&self, folder: &Path) -> Result<(), ProgramRunError> {
        self.run_long_in(
            folder,
            &["fetch", "--all", "--tags", "--quiet"],
            SYSTEM_GIT_FETCH_TIMEOUT,
        )?
        .into_success(SYSTEM_GIT_PROGRAM)?;
        Ok(())
    }

    /// Returns whether a local clone is shallow.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * [`ProgramRunError::UnexpectedOutput`] when the answer is neither
    ///   `true` nor `false`.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn is_shallow(&self, folder: &Path) -> Result<bool, ProgramRunError> {
        let output = self
            .run_in(folder, &["rev-parse", "--is-shallow-repository"])?
            .into_success(SYSTEM_GIT_PROGRAM)?;
        match output.stdout.trim() {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(ProgramRunError::UnexpectedOutput {
                program: SYSTEM_GIT_PROGRAM.to_owned(),
            }),
        }
    }

    /// Returns the path of a file of a local clone's git directory, as
    /// `git rev-parse --git-path` names it.
    ///
    /// # Arguments
    ///
    /// * `name` - The file inside the git directory, as `info/grafts`.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * [`ProgramRunError::UnexpectedOutput`] when the output names no path.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn git_path(&self, folder: &Path, name: &str) -> Result<PathBuf, ProgramRunError> {
        let output = self
            .run_in(folder, &["rev-parse", "--git-path", name])?
            .into_success(SYSTEM_GIT_PROGRAM)?;
        let path = output
            .stdout
            .lines()
            .next()
            .filter(|line| !line.is_empty())
            .ok_or_else(|| ProgramRunError::UnexpectedOutput {
                program: SYSTEM_GIT_PROGRAM.to_owned(),
            })?;
        Ok(folder.join(path))
    }

    /// Returns the names of a local clone's refs under a prefix.
    ///
    /// # Arguments
    ///
    /// * `prefix` - The refs' common start, as `refs/replace/`.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn ref_names(&self, folder: &Path, prefix: &str) -> Result<Vec<String>, ProgramRunError> {
        let output = self
            .run_in(folder, &["for-each-ref", "--format=%(refname)", prefix])?
            .into_success(SYSTEM_GIT_PROGRAM)?;
        Ok(output
            .stdout
            .lines()
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// Returns the settings of a local clone's own configuration whose keys
    /// match a regular expression, in order. A key has git's lowercase
    /// section and name.
    ///
    /// # Arguments
    ///
    /// * `pattern` - The regular expression, as `^remote\.`.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * [`ProgramRunError::UnexpectedOutput`] when the output is not a list
    ///   of settings.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn local_config_entries(
        &self,
        folder: &Path,
        pattern: &str,
    ) -> Result<Vec<(String, Option<String>)>, ProgramRunError> {
        let output = self.run_in(
            folder,
            &["config", "--local", "--null", "--get-regexp", pattern],
        )?;
        if output.status.code() == Some(SYSTEM_GIT_CONFIG_ABSENT_CODE) {
            return Ok(Vec::new());
        }
        let output = output.into_success(SYSTEM_GIT_PROGRAM)?;
        Ok(output
            .stdout
            .split('\0')
            .filter(|entry| !entry.is_empty())
            .map(|entry| match entry.split_once('\n') {
                Some((key, value)) => (key.to_owned(), Some(value.to_owned())),
                None => (entry.to_owned(), None),
            })
            .collect())
    }

    /// Returns the commit each worktree of a local clone has checked out. A
    /// worktree on a branch with no commit yet is left out.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn worktree_heads(&self, folder: &Path) -> Result<Vec<String>, ProgramRunError> {
        let output = self
            .run_in(folder, &["worktree", "list", "--porcelain"])?
            .into_success(SYSTEM_GIT_PROGRAM)?;
        Ok(output
            .stdout
            .lines()
            .filter_map(|line| line.strip_prefix("HEAD "))
            .filter(|oid| oid.bytes().any(|byte| byte != b'0'))
            .map(str::to_owned)
            .collect())
    }

    /// Returns the objects `git rev-list --objects` lists for revisions,
    /// each with the path it was first seen at. Blobs of 1024 bytes or more
    /// are left out.
    ///
    /// # Arguments
    ///
    /// * `revisions` - The revisions and their options, as `--all`.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn listed_objects(
        &self,
        folder: &Path,
        revisions: &[&str],
    ) -> Result<Vec<GitListedObject>, ProgramRunError> {
        let filter = format!("--filter=blob:limit={LFS_POINTER_SIZE_MAX}");
        let mut arguments = vec!["rev-list", "--objects", filter.as_str()];
        arguments.extend_from_slice(revisions);
        let output = self
            .run_long_in(folder, &arguments, SYSTEM_GIT_HISTORY_TIMEOUT)?
            .into_success(SYSTEM_GIT_PROGRAM)?;
        Ok(parse_listed_objects(&output.stdout))
    }

    /// Returns the type and the size of each object a name names, in the
    /// order of the names, as `git cat-file --batch-check` reads them.
    ///
    /// # Arguments
    ///
    /// * `names` - Object ids, or expressions such as `<commit>:<path>`.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * [`ProgramRunError::UnexpectedOutput`] when the output has another
    ///   number of lines than the names.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn object_headers(
        &self,
        folder: &Path,
        names: &[String],
    ) -> Result<Vec<Option<GitObjectHeader>>, ProgramRunError> {
        let input = batch_input(names);
        let output = self
            .run_in_with_input(folder, &["cat-file", "--batch-check"], &input)?
            .into_success(SYSTEM_GIT_PROGRAM)?;
        let text = String::from_utf8_lossy(&output.stdout);
        let headers: Vec<Option<GitObjectHeader>> = text.lines().map(parse_header).collect();
        if headers.len() != names.len() {
            return Err(ProgramRunError::UnexpectedOutput {
                program: SYSTEM_GIT_PROGRAM.to_owned(),
            });
        }
        Ok(headers)
    }

    /// Returns the bytes of each blob a name names, in the order of the
    /// names, or `None` for a name of no blob, as `git cat-file --batch`
    /// reads them.
    ///
    /// # Arguments
    ///
    /// * `names` - Object ids, or expressions such as `<commit>:<path>`.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * [`ProgramRunError::UnexpectedOutput`] when the output is not one
    ///   object or one missing line per name.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn blob_contents(
        &self,
        folder: &Path,
        names: &[String],
    ) -> Result<Vec<Option<Vec<u8>>>, ProgramRunError> {
        let input = batch_input(names);
        let output = self
            .run_in_with_input(folder, &["cat-file", "--batch"], &input)?
            .into_success(SYSTEM_GIT_PROGRAM)?;
        parse_batch_contents(&output.stdout, names.len()).ok_or_else(|| {
            ProgramRunError::UnexpectedOutput {
                program: SYSTEM_GIT_PROGRAM.to_owned(),
            }
        })
    }

    /// Returns the commits of every ref's history that change a path, each
    /// before its parents, with its commit date as `2026-12-23`. A merge that
    /// keeps another side's version counts too.
    ///
    /// # Arguments
    ///
    /// * `path` - The path, relative to the top folder, taken literally.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn path_commits(
        &self,
        folder: &Path,
        path: &str,
    ) -> Result<Vec<(String, String)>, ProgramRunError> {
        let output = self
            .run_long_in(
                folder,
                &[
                    "--literal-pathspecs",
                    "log",
                    "--all",
                    "--full-history",
                    "--topo-order",
                    "--format=%H %cs",
                    "--",
                    path,
                ],
                SYSTEM_GIT_HISTORY_TIMEOUT,
            )?
            .into_success(SYSTEM_GIT_PROGRAM)?;
        Ok(output
            .stdout
            .lines()
            .filter_map(|line| {
                let (commit, date) = line.split_once(' ')?;
                Some((commit.to_owned(), date.to_owned()))
            })
            .collect())
    }

    /// Returns the path of a folder relative to the top folder of its
    /// working tree, with `/` between its parts and at its end, or the empty
    /// text for the top folder itself.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn folder_prefix(&self, folder: &Path) -> Result<String, ProgramRunError> {
        let output = self
            .run_in(folder, &["rev-parse", "--show-prefix"])?
            .into_success(SYSTEM_GIT_PROGRAM)?;
        Ok(output.stdout.lines().next().unwrap_or_default().to_owned())
    }

    /// Runs git in a folder with a timeout of its own.
    fn run_long_in(
        &self,
        folder: &Path,
        arguments: &[&str],
        timeout: Duration,
    ) -> Result<ProgramOutput, ProgramRunError> {
        let mut all = vec![OsStr::new("-C"), folder.as_os_str()];
        all.extend(arguments.iter().map(OsStr::new));
        let global_config = self.global_config.as_deref().map(Path::as_os_str);
        run_program(
            SYSTEM_GIT_PROGRAM,
            &all,
            &git_environment(global_config),
            timeout,
        )
    }

    /// Runs git in a folder with bytes on its standard input.
    fn run_in_with_input(
        &self,
        folder: &Path,
        arguments: &[&str],
        input: &[u8],
    ) -> Result<ProgramBytesOutput, ProgramRunError> {
        let mut all = vec![OsStr::new("-C"), folder.as_os_str()];
        all.extend(arguments.iter().map(OsStr::new));
        let global_config = self.global_config.as_deref().map(Path::as_os_str);
        run_program_with_input(
            SYSTEM_GIT_PROGRAM,
            &all,
            &git_environment(global_config),
            input,
            SYSTEM_GIT_HISTORY_TIMEOUT,
        )
    }

    fn run(&self, arguments: &[&str]) -> Result<ProgramOutput, ProgramRunError> {
        let arguments: Vec<&OsStr> = arguments.iter().map(OsStr::new).collect();
        self.run_arguments(&arguments)
    }

    /// Runs git in a folder, as `git -C <folder>`.
    fn run_in(&self, folder: &Path, arguments: &[&str]) -> Result<ProgramOutput, ProgramRunError> {
        let mut all = vec![OsStr::new("-C"), folder.as_os_str()];
        all.extend(arguments.iter().map(OsStr::new));
        self.run_arguments(&all)
    }

    fn run_arguments(&self, arguments: &[&OsStr]) -> Result<ProgramOutput, ProgramRunError> {
        let mut environment: Vec<(&str, &OsStr)> = vec![(ENV_GIT_TERMINAL_PROMPT, OsStr::new("0"))];
        environment.extend(
            self.global_config
                .iter()
                .map(|path| (ENV_GIT_CONFIG_GLOBAL, path.as_os_str())),
        );
        run_program(
            SYSTEM_GIT_PROGRAM,
            arguments,
            &environment,
            SYSTEM_PROGRAM_TIMEOUT,
        )
    }
}

/// A setting git read, with the file it comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitConfigEntry {
    /// Where git read it, as `file:/home/sample/.gitconfig`.
    pub origin: String,
    /// The key, its section and name in lowercase, as
    /// `credential.https://github.com.helper`.
    pub key: String,
    /// The value, or `None` for a key written without `=`.
    pub value: Option<String>,
}

/// An object `git rev-list --objects` listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitListedObject {
    /// The object's id.
    pub oid: String,
    /// The path the object was first seen at, the empty path for a root
    /// tree, a tag's name for a tag, or `None` for a commit.
    pub path: Option<String>,
}

/// An object's type and size, as `git cat-file --batch-check` prints them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitObjectHeader {
    /// The object's id.
    pub oid: String,
    /// The type: `blob`, `tree`, `commit` or `tag`.
    pub kind: String,
    /// The size in bytes.
    pub size: u64,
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
    fn the_version_is_read_from_each_system_s_output() {
        assert_eq!(parse_version("git version 2.34.1\n").unwrap(), "2.34.1");
        assert_eq!(
            parse_version("git version 2.43.0.windows.1\n").unwrap(),
            "2.43.0.windows.1"
        );
        assert_eq!(
            parse_version("git version 2.39.3 (Apple Git-146)\n").unwrap(),
            "2.39.3"
        );
        assert_eq!(parse_version("usage: git"), None);
    }

    #[test]
    fn an_empty_helper_clears_the_helpers_before_it() {
        assert_eq!(
            effective_helpers("cache\n\n/opt/gluono credential\n"),
            vec!["/opt/gluono credential".to_owned()]
        );
        assert!(effective_helpers("cache\n\n").is_empty());
    }

    #[test]
    fn the_helpers_are_read_from_the_given_global_configuration() {
        let scratch = tempfile::tempdir().unwrap();
        let global_config = scratch.path().join("gitconfig");
        let git = GitOperator::new(Some(global_config.clone()));
        let url = "http://127.0.0.1:47322";
        if matches!(git.version(), Err(ProgramRunError::NotInstalled { .. })) {
            return;
        }
        assert!(git.credential_helpers(url).unwrap().is_empty());
        std::fs::write(
            &global_config,
            "[credential \"http://127.0.0.1:47322\"]\n\thelper =\n\thelper = gluono credential\n",
        )
        .unwrap();
        assert_eq!(
            git.credential_helpers(url).unwrap(),
            vec!["gluono credential".to_owned()]
        );
    }

    #[test]
    fn config_entries_are_read_with_origin_key_and_value() {
        let output = "file:/h/.gitconfig\0a.b\nc d\0file:/h/inc\0credential.helper\n\0\
                      file:/h/.gitconfig\0x.flag\0";
        assert_eq!(
            parse_config_entries(output).unwrap(),
            vec![
                GitConfigEntry {
                    origin: "file:/h/.gitconfig".to_owned(),
                    key: "a.b".to_owned(),
                    value: Some("c d".to_owned()),
                },
                GitConfigEntry {
                    origin: "file:/h/inc".to_owned(),
                    key: "credential.helper".to_owned(),
                    value: Some(String::new()),
                },
                GitConfigEntry {
                    origin: "file:/h/.gitconfig".to_owned(),
                    key: "x.flag".to_owned(),
                    value: None,
                },
            ]
        );
        assert_eq!(parse_config_entries("").unwrap(), Vec::new());
        assert_eq!(parse_config_entries("file:/h/.gitconfig"), None);
    }

    #[test]
    fn global_config_entries_follow_includes_in_order() {
        let scratch = tempfile::tempdir().unwrap();
        let global_config = scratch.path().join("gitconfig");
        let included = scratch.path().join("included");
        let git = GitOperator::new(Some(global_config.clone()));
        if matches!(git.version(), Err(ProgramRunError::NotInstalled { .. })) {
            return;
        }
        std::fs::write(&included, "[credential]\n\thelper =\n").unwrap();
        let included_text = included.to_str().unwrap().replace('\\', "/");
        std::fs::write(
            &global_config,
            format!("[a]\n\tb = c\n[include]\n\tpath = \"{included_text}\"\n[x]\n\tflag\n"),
        )
        .unwrap();
        let entries = git.global_config_entries().unwrap();
        let keys: Vec<&str> = entries.iter().map(|entry| entry.key.as_str()).collect();
        assert_eq!(keys, ["a.b", "include.path", "credential.helper", "x.flag"]);
    }

    #[test]
    fn a_listed_object_has_its_path_and_a_commit_none() {
        let listed = parse_listed_objects("c1\nt1 \nb1 a b.bin\nv1 v1\n");
        assert_eq!(listed[0].path, None);
        assert_eq!(listed[1].path.as_deref(), Some(""));
        assert_eq!(listed[2].path.as_deref(), Some("a b.bin"));
        assert_eq!(listed.len(), 4);
    }

    #[test]
    fn a_batch_output_is_read_by_the_sizes_it_names() {
        let output = b"aa blob 3\nx\ny\nHEAD:no missing\nbb tree 2\n\x00\xff\ncc blob 0\n\n";
        assert_eq!(
            parse_batch_contents(output, 4).unwrap(),
            vec![Some(b"x\ny".to_vec()), None, None, Some(Vec::new())]
        );
        assert_eq!(parse_batch_contents(output, 3), None);
        assert_eq!(parse_batch_contents(b"aa blob 9\nshort\n", 1), None);
        assert_eq!(
            parse_header("aa blob 12").unwrap(),
            GitObjectHeader {
                oid: "aa".to_owned(),
                kind: "blob".to_owned(),
                size: 12,
            }
        );
        assert_eq!(parse_header("a b:c d missing"), None);
    }

    /// Runs git in a scratch repository with the scratch global file.
    fn scratch_git(global_config: &Path, folder: &Path, arguments: &[&str]) {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(folder)
            .args(arguments)
            .env("GIT_CONFIG_GLOBAL", global_config)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "git {arguments:?}");
    }

    #[test]
    fn a_scratch_history_is_listed_read_and_walked() {
        let scratch = tempfile::tempdir().unwrap();
        let global_config = scratch.path().join("gitconfig");
        std::fs::write(
            &global_config,
            "[user]\n\tname = Test\n\temail = test@example.invalid\n[init]\n\tdefaultBranch = main\n",
        )
        .unwrap();
        let git = GitOperator::new(Some(global_config.clone()));
        if matches!(git.version(), Err(ProgramRunError::NotInstalled { .. })) {
            return;
        }
        let folder = scratch.path().join("repository");
        std::fs::create_dir_all(folder.join("sub")).unwrap();
        scratch_git(&global_config, &folder, &["init", "-q"]);
        assert!(git.worktree_heads(&folder).unwrap().is_empty());
        std::fs::write(folder.join("sub").join("a.bin"), "one\n").unwrap();
        scratch_git(&global_config, &folder, &["add", "-A"]);
        scratch_git(&global_config, &folder, &["commit", "-q", "-m", "one"]);
        scratch_git(&global_config, &folder, &["tag", "-a", "v1", "-m", "v1"]);
        std::fs::write(folder.join("sub").join("a.bin"), "two\n").unwrap();
        scratch_git(
            &global_config,
            &folder,
            &["commit", "-q", "-a", "-m", "two"],
        );
        let tags = git
            .listed_objects(&folder, &["--no-walk", "--tags"])
            .unwrap();
        let tag_paths: Vec<Option<&str>> = tags.iter().map(|o| o.path.as_deref()).collect();
        assert!(tag_paths.contains(&Some("sub/a.bin")), "{tags:?}");
        let history = git.listed_objects(&folder, &["--all"]).unwrap();
        let blobs: Vec<String> = history
            .iter()
            .filter(|o| o.path.as_deref() == Some("sub/a.bin"))
            .map(|o| o.oid.clone())
            .collect();
        assert_eq!(blobs.len(), 2, "{history:?}");
        let headers = git.object_headers(&folder, &blobs).unwrap();
        assert!(headers.iter().all(|h| h.as_ref().unwrap().kind == "blob"));
        let names = vec![
            blobs[0].clone(),
            "HEAD:sub/a.bin".to_owned(),
            "HEAD:missing".to_owned(),
            "HEAD^{tree}".to_owned(),
        ];
        let contents = git.blob_contents(&folder, &names).unwrap();
        assert_eq!(contents[1].as_deref(), Some(&b"two\n"[..]));
        assert_eq!(contents[2], None);
        assert_eq!(contents[3], None);
        let commits = git.path_commits(&folder, "sub/a.bin").unwrap();
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].1.len(), 10, "{commits:?}");
        assert!(git.path_commits(&folder, "sub/*.bin").unwrap().is_empty());
        assert_eq!(git.worktree_heads(&folder).unwrap().len(), 1);
        assert_eq!(git.folder_prefix(&folder.join("sub")).unwrap(), "sub/");
        assert!(!git.is_shallow(&folder).unwrap());
        assert!(git.ref_names(&folder, "refs/replace/").unwrap().is_empty());
        assert_eq!(
            git.ref_names(&folder, "refs/tags/").unwrap(),
            ["refs/tags/v1"]
        );
        assert!(
            git.local_config_entries(&folder, r"^remote\.")
                .unwrap()
                .is_empty()
        );
        scratch_git(
            &global_config,
            &folder,
            &["remote", "add", "origin", "https://example.invalid/a/b.git"],
        );
        let remotes = git.local_config_entries(&folder, r"^remote\.").unwrap();
        assert!(remotes.contains(&(
            "remote.origin.url".to_owned(),
            Some("https://example.invalid/a/b.git".to_owned())
        )));
        assert!(
            git.git_path(&folder, "info/grafts")
                .unwrap()
                .ends_with("info/grafts")
        );
    }
}
