//! The git program: its version, the settings of its configuration, the
//! paths of its global configuration, and the working tree and remotes of a
//! local clone. It also reads, commits, pushes and clones a repository.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::constants::{
    ENV_GIT_AUTHOR_EMAIL, ENV_GIT_AUTHOR_NAME, ENV_GIT_COMMITTER_EMAIL, ENV_GIT_COMMITTER_NAME,
};
use crate::constants::{
    ENV_GIT_CONFIG_GLOBAL, ENV_GIT_CONFIG_PARAMETERS, ENV_GIT_TERMINAL_PROMPT,
    SYSTEM_GIT_CONFIG_ABSENT_CODE, SYSTEM_GIT_NOT_REPOSITORY_CODE, SYSTEM_GIT_PROGRAM,
    SYSTEM_PROGRAM_TIMEOUT,
};
use crate::constants::{
    ENV_GIT_INDEX_FILE, ENV_GIT_LFS_FORCE_PROGRESS, ENV_GIT_LFS_SKIP_SMUDGE,
    ENV_GIT_LITERAL_PATHSPECS, SYSTEM_GIT_ANSWER_NO_CODE, SYSTEM_GIT_CLONE_PHASES,
};
use crate::constants::{
    LFS_ATTRIBUTES_PATHSPEC, LFS_POINTER_SIZE_MAX, LFS_PUSH_OBJECTS_PER_RUN,
    SYSTEM_GIT_FETCH_TIMEOUT, SYSTEM_GIT_HISTORY_TIMEOUT, SYSTEM_GIT_LOCAL_TIME_FORMAT,
    SYSTEM_GIT_REFRESH_TIMEOUT,
};
use crate::errors::{GitCommandError, ProgramRunError};
use crate::system::git_lfs::{GitLfsProgress, parse_progress};
use crate::system::program::{ProgramBytesOutput, run_program_streamed, run_program_with_input};
use crate::system::program::{ProgramOutput, run_program, run_program_fields};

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
/// * `parameters` - The settings of this run, as `GIT_CONFIG_PARAMETERS`
///   holds them, or `None`.
fn git_environment<'a>(
    global_config: Option<&'a OsStr>,
    parameters: Option<&'a OsStr>,
) -> Vec<(&'static str, &'a OsStr)> {
    let mut environment = vec![(ENV_GIT_TERMINAL_PROMPT, OsStr::new("0"))];
    environment.extend(global_config.map(|path| (ENV_GIT_CONFIG_GLOBAL, path)));
    environment.extend(parameters.map(|text| (ENV_GIT_CONFIG_PARAMETERS, text)));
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

/// Returns a commit of `git log --format=%H %ct %cd`'s output.
fn parse_path_commit(line: &str) -> Option<GitPathCommit> {
    let (commit, rest) = line.split_once(' ')?;
    let (seconds, time) = rest.split_once(' ')?;
    Some(GitPathCommit {
        commit: commit.to_owned(),
        committed_at: seconds.parse().ok()?,
        time: time.to_owned(),
    })
}

/// Returns the fields of an output whose fields each end with a NUL.
fn nul_fields(stdout: &[u8]) -> Vec<String> {
    stdout
        .split(|byte| *byte == 0)
        .filter(|field| !field.is_empty())
        .map(|field| String::from_utf8_lossy(field).into_owned())
        .collect()
}

/// Returns the paths of `git status --porcelain=v1 -z`'s output. A renamed
/// or copied entry's old path follows it in a field of its own.
fn parse_status_paths(stdout: &[u8]) -> Vec<String> {
    let mut paths = Vec::new();
    let mut fields = nul_fields(stdout).into_iter();
    while let Some(entry) = fields.next() {
        let (state, path) = entry.split_at_checked(3).unwrap_or(("", ""));
        if state.starts_with('R') || state.starts_with('C') {
            fields.next();
        }
        if !path.is_empty() {
            paths.push(path.to_owned());
        }
    }
    paths
}

/// Returns the regular files of `git ls-tree -r -z`'s output, each with its
/// blob's id. An entry is `<mode> <type> <id>\t<path>`.
fn parse_tree_blobs(stdout: &[u8]) -> BTreeMap<String, String> {
    nul_fields(stdout)
        .into_iter()
        .filter_map(|entry| {
            let (head, path) = entry.split_once('\t')?;
            let mut parts = head.split(' ');
            let mode = parts.next()?;
            let kind = parts.next()?;
            let id = parts.next()?;
            let is_regular = kind == "blob" && (mode == "100644" || mode == "100755");
            is_regular.then(|| (path.to_owned(), id.to_owned()))
        })
        .collect()
}

/// Returns the path and the value of each entry of
/// `git check-attr -z`'s output, `<path>\0<attribute>\0<value>\0`.
fn parse_attribute_values(stdout: &[u8]) -> Vec<(String, String)> {
    let fields: Vec<String> = stdout
        .split(|byte| *byte == 0)
        .map(|field| String::from_utf8_lossy(field).into_owned())
        .collect();
    fields
        .as_chunks::<3>()
        .0
        .iter()
        .map(|[path, _, value]| (path.clone(), value.clone()))
        .collect()
}

/// Returns the remotes of `git config --get-regexp '^remote\..*\.url$'`'s
/// output. A line is `remote.<name>.url <address>`.
fn parse_remotes(stdout: &str) -> Vec<GitRemote> {
    stdout
        .lines()
        .filter_map(|line| {
            let (key, address) = line.split_once(' ')?;
            let name = key.strip_prefix("remote.")?.strip_suffix(".url")?;
            Some(GitRemote {
                name: name.to_owned(),
                address: address.to_owned(),
            })
        })
        .collect()
}

/// Returns a branch's upstream from `git for-each-ref
/// --format='%(upstream) %(push)'`'s output, or `None` when it names none.
fn parse_upstream(stdout: &str) -> Option<GitUpstream> {
    let line = stdout.lines().next()?;
    let (upstream, push_ref) = line.split_once(' ').unwrap_or((line, ""));
    (!upstream.is_empty()).then(|| GitUpstream {
        push_ref: (!push_ref.is_empty()).then(|| push_ref.to_owned()),
    })
}

/// Returns the entries of `git ls-files --stage -z`'s output. An entry is
/// `<mode> <oid> <stage>\t<path>`.
fn parse_index_entries(stdout: &[u8]) -> Vec<GitIndexEntry> {
    nul_fields(stdout)
        .into_iter()
        .filter_map(|entry| {
            let (head, path) = entry.split_once('\t')?;
            let mut parts = head.split(' ');
            Some(GitIndexEntry {
                mode: parts.next()?.to_owned(),
                oid: parts.next()?.to_owned(),
                stage: parts.next()?.to_owned(),
                path: path.to_owned(),
            })
        })
        .collect()
}

/// Returns the variables that give a commit an identity, or none.
fn identity_environment(identity: Option<GitIdentity<'_>>) -> Vec<(&'static str, &OsStr)> {
    let Some(identity) = identity else {
        return Vec::new();
    };
    let (name, email) = (OsStr::new(identity.name), OsStr::new(identity.email));
    vec![
        (ENV_GIT_AUTHOR_NAME, name),
        (ENV_GIT_AUTHOR_EMAIL, email),
        (ENV_GIT_COMMITTER_NAME, name),
        (ENV_GIT_COMMITTER_EMAIL, email),
    ]
}

/// Returns the end of a transfer that nothing can stop, or the fault of one
/// that stopped.
fn transfer_finished(is_done: bool) -> Result<(), GitCommandError> {
    if is_done {
        return Ok(());
    }
    Err(ProgramRunError::Wait {
        program: SYSTEM_GIT_PROGRAM.to_owned(),
        source: std::io::Error::other("the transfer was stopped"),
    }
    .into())
}

/// Returns the overall percentage a piece of `git clone --progress`'s
/// output shows, or `None` for a piece of no known phase.
fn clone_percent(piece: &str) -> Option<u8> {
    let piece = piece.trim();
    let (phase_start, phase_end, rest) =
        SYSTEM_GIT_CLONE_PHASES
            .iter()
            .find_map(|(phase, start, end)| {
                piece
                    .strip_prefix(phase)
                    .and_then(|rest| rest.strip_prefix(':'))
                    .map(|rest| (*start, *end, rest))
            })?;
    let percent: u16 = rest.trim_start().split('%').next()?.trim().parse().ok()?;
    let percent = percent.min(100);
    let span = u16::from(phase_end.saturating_sub(phase_start));
    u8::try_from(u16::from(phase_start) + span * percent / 100).ok()
}

/// Returns the progress of a run of `git lfs push` added to the runs that
/// finished before it. The total is the objects of every run.
fn progress_after(finished: &GitLfsProgress, run: &GitLfsProgress) -> GitLfsProgress {
    let objects = finished.objects.saturating_add(run.objects);
    GitLfsProgress {
        objects,
        objects_total: finished
            .objects_total
            .max(finished.objects.saturating_add(run.objects_total)),
        bytes: finished.bytes.saturating_add(run.bytes),
        rate: run.rate,
    }
}

/// Returns a output when git exited with success, and its output as a
/// failure otherwise.
fn succeeded(
    command: &str,
    output: ProgramBytesOutput,
) -> Result<ProgramBytesOutput, GitCommandError> {
    if output.status.success() {
        return Ok(output);
    }
    Err(GitCommandError::Failed {
        command: command.to_owned(),
        code: output.status.code(),
        output: output_text(&output),
    })
}

/// Returns what a git command printed, the standard output and then the
/// standard error.
fn output_text(output: &ProgramBytesOutput) -> String {
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&output.stderr);
    text
}

/// Returns paths as NUL-terminated input, for `--stdin -z` and
/// `--pathspec-file-nul`.
fn nul_input(paths: &[String]) -> Vec<u8> {
    let mut input = Vec::new();
    for path in paths {
        input.extend_from_slice(path.as_bytes());
        input.push(0);
    }
    input
}

/// Returns the variable that makes git read every pathspec as a path.
fn literal_pathspecs() -> (&'static str, &'static OsStr) {
    (ENV_GIT_LITERAL_PATHSPECS, OsStr::new("1"))
}

/// Returns the variable that makes git use an index file of its own.
fn index_file(index: &Path) -> (&'static str, &OsStr) {
    (ENV_GIT_INDEX_FILE, index.as_os_str())
}

/// Returns a setting as `GIT_CONFIG_PARAMETERS` holds it: `key=value` in
/// single quotes, a single quote and an exclamation mark closed, escaped
/// and opened again, as git's own quoting writes them.
fn config_parameter(key: &str, value: &str) -> String {
    let text = format!("{key}={value}")
        .replace('\'', "'\\''")
        .replace('!', "'\\!'");
    format!("'{text}'")
}

/// The driver of the git program.
#[derive(Debug, Clone)]
pub struct GitOperator {
    global_config: Option<PathBuf>,
    /// The settings every run takes, as `GIT_CONFIG_PARAMETERS` holds them,
    /// shared by the driver's clones.
    parameters: Arc<Mutex<Option<OsString>>>,
}

impl GitOperator {
    /// Returns the driver of the git on the `PATH`.
    ///
    /// # Arguments
    ///
    /// * `global_config` - The file git reads as its global configuration in
    ///   place of the person's, set under `--dev`.
    pub fn new(global_config: Option<PathBuf>) -> Self {
        Self {
            global_config,
            parameters: Arc::new(Mutex::new(None)),
        }
    }

    /// Sets the settings every run of this driver and its clones takes, in
    /// place of those set before, as `git -c` gives them: after every file
    /// of git's configuration.
    ///
    /// # Arguments
    ///
    /// * `settings` - Each setting as `(key, value)`, in order.
    pub fn set_settings(&self, settings: &[(String, String)]) {
        let text = (!settings.is_empty()).then(|| {
            let quoted: Vec<String> = settings
                .iter()
                .map(|(key, value)| config_parameter(key, value))
                .collect();
            OsString::from(quoted.join(" "))
        });
        if let Ok(mut parameters) = self.parameters.lock() {
            *parameters = text;
        }
    }

    /// Returns the settings every run takes, or `None`.
    fn parameters(&self) -> Option<OsString> {
        self.parameters
            .lock()
            .ok()
            .and_then(|parameters| parameters.clone())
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
    /// * `url` - The address the helpers serve, as `http://127.0.0.1:23245`.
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
        Ok(self
            .remotes(folder)?
            .into_iter()
            .map(|remote| remote.address)
            .collect())
    }

    /// Returns a local clone's remotes, each with its address, in the order
    /// of its configuration.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn remotes(&self, folder: &Path) -> Result<Vec<GitRemote>, ProgramRunError> {
        let output = self.run_in(
            folder,
            &["config", "--local", "--get-regexp", r"^remote\..*\.url$"],
        )?;
        if output.status.code() == Some(SYSTEM_GIT_CONFIG_ABSENT_CODE) {
            return Ok(Vec::new());
        }
        let output = output.into_success(SYSTEM_GIT_PROGRAM)?;
        Ok(parse_remotes(&output.stdout))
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

    /// Fetches one remote of a local clone, as `git fetch <remote>`.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * [`ProgramRunError::Failed`] when the remote could not be fetched.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn fetch_remote(&self, folder: &Path, remote: &str) -> Result<(), ProgramRunError> {
        self.run_long_in(
            folder,
            &["fetch", "--quiet", "--", remote],
            SYSTEM_GIT_FETCH_TIMEOUT,
        )?
        .into_success(SYSTEM_GIT_PROGRAM)?;
        Ok(())
    }

    /// Returns each ref of a local clone under a prefix with the object it
    /// names, as `<object> <ref>` lines in ref order.
    ///
    /// # Arguments
    ///
    /// * `prefix` - The refs' common start, as `refs/remotes/origin/`.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn ref_tips(&self, folder: &Path, prefix: &str) -> Result<Vec<String>, ProgramRunError> {
        let output = self
            .run_in(
                folder,
                &["for-each-ref", "--format=%(objectname) %(refname)", prefix],
            )?
            .into_success(SYSTEM_GIT_PROGRAM)?;
        Ok(output
            .stdout
            .lines()
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect())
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

    /// Returns the settings a local clone reads, in every scope, whose keys
    /// match a regular expression, in git's order. Each is its scope as git
    /// names it, as `local` or `global`, its key and its value.
    ///
    /// # Arguments
    ///
    /// * `pattern` - The regular expression, as `^lfs\.url$`.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn scoped_config_entries(
        &self,
        folder: &Path,
        pattern: &str,
    ) -> Result<Vec<GitScopedEntry>, ProgramRunError> {
        let output = self.run_in(
            folder,
            &["config", "--show-scope", "--null", "--get-regexp", pattern],
        )?;
        if output.status.code() == Some(SYSTEM_GIT_CONFIG_ABSENT_CODE) {
            return Ok(Vec::new());
        }
        let output = output.into_success(SYSTEM_GIT_PROGRAM)?;
        let mut fields = output.stdout.split('\0');
        let mut entries = Vec::new();
        while let (Some(scope), Some(entry)) = (fields.next(), fields.next()) {
            if scope.is_empty() {
                break;
            }
            let (key, value) = entry.split_once('\n').unwrap_or((entry, ""));
            entries.push(GitScopedEntry {
                scope: scope.to_owned(),
                key: key.to_owned(),
                value: value.to_owned(),
            });
        }
        Ok(entries)
    }

    /// Removes every value of a key from a local clone's own configuration,
    /// as `git config --local --unset-all`.
    ///
    /// # Errors
    ///
    /// * [`GitCommandError::Failed`] when git refused it.
    /// * [`GitCommandError::Run`] when git failed to run.
    pub fn unset_local_config(&self, folder: &Path, key: &str) -> Result<(), GitCommandError> {
        let output = self.run_in_with_input(
            folder,
            &["config", "--local", "--unset-all", key],
            &[],
            &[],
            None,
        )?;
        succeeded("config", output).map(|_| ())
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
            .run_in_with_input(
                folder,
                &["cat-file", "--batch-check"],
                &[],
                &input,
                Some(SYSTEM_GIT_HISTORY_TIMEOUT),
            )?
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
            .run_in_with_input(
                folder,
                &["cat-file", "--batch"],
                &[],
                &input,
                Some(SYSTEM_GIT_HISTORY_TIMEOUT),
            )?
            .into_success(SYSTEM_GIT_PROGRAM)?;
        parse_batch_contents(&output.stdout, names.len()).ok_or_else(|| {
            ProgramRunError::UnexpectedOutput {
                program: SYSTEM_GIT_PROGRAM.to_owned(),
            }
        })
    }

    /// Passes each commit of every ref's history to a callback, each before
    /// its parents, with the files it changes. A merge names a file only
    /// where its file differs from every parent's. Renames count as a delete
    /// and an add. Git's output is read as it arrives.
    ///
    /// # Arguments
    ///
    /// * `paths` - The paths, relative to the top folder and taken
    ///   literally, of the only files to pass, with the commits that change
    ///   them, or none for every file of every commit.
    /// * `on_commit` - Called on another thread with each commit. A commit
    ///   passed before a failure is part of a history never read whole.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git is not on the `PATH`.
    /// * [`ProgramRunError::UnexpectedOutput`] when the output has another
    ///   shape.
    /// * Any other [`ProgramRunError`] when git failed to run.
    pub fn history_changes(
        &self,
        folder: &Path,
        paths: &[&str],
        on_commit: &mut (dyn FnMut(GitCommitChanges) + Send),
    ) -> Result<(), ProgramRunError> {
        let mut arguments = vec![
            OsStr::new("-C"),
            folder.as_os_str(),
            OsStr::new("--literal-pathspecs"),
        ];
        arguments.extend(
            [
                "log",
                "--all",
                "--full-history",
                "--topo-order",
                "--no-renames",
                "-c",
                "--raw",
                "-r",
                "--root",
                "--no-abbrev",
                "-z",
                SYSTEM_GIT_LOCAL_TIME_FORMAT,
                "--format=%H %ct %cd",
                "--",
            ]
            .map(OsStr::new),
        );
        arguments.extend(paths.iter().map(OsStr::new));
        let global_config = self.global_config.as_deref().map(Path::as_os_str);
        let parameters = self.parameters();
        let mut reader = HistoryChangesReader::new(on_commit);
        let status = run_program_fields(
            SYSTEM_GIT_PROGRAM,
            &arguments,
            &git_environment(global_config, parameters.as_deref()),
            SYSTEM_GIT_HISTORY_TIMEOUT,
            0,
            &mut |field| reader.field(field),
        )?;
        if !status.success() {
            return Err(ProgramRunError::Failed {
                program: SYSTEM_GIT_PROGRAM.to_owned(),
                code: status.code(),
            });
        }
        reader
            .finish()
            .ok_or_else(|| ProgramRunError::UnexpectedOutput {
                program: SYSTEM_GIT_PROGRAM.to_owned(),
            })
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

    /// Returns whether a repository has a commit at HEAD.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed.
    pub fn has_head(&self, folder: &Path) -> Result<bool, GitCommandError> {
        self.has_commit(folder, "HEAD")
    }

    /// Returns whether a revision names a commit, as `HEAD` or
    /// `refs/remotes/origin/main`.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed.
    pub fn has_commit(&self, folder: &Path, revision: &str) -> Result<bool, GitCommandError> {
        let output = self.run_in_with_input(
            folder,
            &[
                "rev-parse",
                "--quiet",
                "--verify",
                &format!("{revision}^{{commit}}"),
            ],
            &[],
            &[],
            None,
        )?;
        if output.status.code() == Some(SYSTEM_GIT_ANSWER_NO_CODE) {
            return Ok(false);
        }
        succeeded("rev-parse", output).map(|_| true)
    }

    /// Returns the number of commits HEAD reaches that a revision does not.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed, and when the revision
    /// names no commit.
    pub fn commits_missing_from(
        &self,
        folder: &Path,
        revision: &str,
    ) -> Result<u64, GitCommandError> {
        let output = self.run_in_with_input(
            folder,
            &["rev-list", "--count", "HEAD", "--not", revision, "--"],
            &[],
            &[],
            None,
        )?;
        let output = succeeded("rev-list", output)?;
        String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse()
            .map_err(|_| {
                ProgramRunError::UnexpectedOutput {
                    program: SYSTEM_GIT_PROGRAM.to_owned(),
                }
                .into()
            })
    }

    /// Returns the branch HEAD names, as `main`, or `None` for a detached
    /// HEAD.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed.
    pub fn current_branch(&self, folder: &Path) -> Result<Option<String>, GitCommandError> {
        let output = self.run_in_with_input(
            folder,
            &["symbolic-ref", "--quiet", "--short", "HEAD"],
            &[],
            &[],
            None,
        )?;
        if output.status.code() == Some(SYSTEM_GIT_ANSWER_NO_CODE) {
            return Ok(None);
        }
        let output = succeeded("symbolic-ref", output)?;
        Ok(String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .filter(|branch| !branch.is_empty())
            .map(str::to_owned))
    }

    /// Returns a branch's upstream, or `None` when the branch has none.
    ///
    /// # Arguments
    ///
    /// * `branch` - The branch, as `main`.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed.
    pub fn upstream(
        &self,
        folder: &Path,
        branch: &str,
    ) -> Result<Option<GitUpstream>, GitCommandError> {
        let output = self.run_in_with_input(
            folder,
            &[
                "for-each-ref",
                "--format=%(upstream) %(push)",
                &format!("refs/heads/{branch}"),
            ],
            &[],
            &[],
            None,
        )?;
        let output = succeeded("for-each-ref", output)?;
        Ok(parse_upstream(&String::from_utf8_lossy(&output.stdout)))
    }

    /// Returns a file's bytes in the commit at HEAD, or `None` when HEAD has
    /// no such file or there is no HEAD.
    ///
    /// # Arguments
    ///
    /// * `path` - The file's path from the top of the working tree.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed to run.
    pub fn committed_file(
        &self,
        folder: &Path,
        path: &str,
    ) -> Result<Option<Vec<u8>>, GitCommandError> {
        self.blob(folder, &format!("HEAD:{path}"))
    }

    /// Returns a file's bytes in the index, or `None` when the index has no
    /// such file.
    ///
    /// # Arguments
    ///
    /// * `path` - The file's path from the top of the working tree.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed to run.
    pub fn staged_file(
        &self,
        folder: &Path,
        path: &str,
    ) -> Result<Option<Vec<u8>>, GitCommandError> {
        self.blob(folder, &format!(":{path}"))
    }

    /// Returns the index entries of paths, every stage of each, as
    /// `git ls-files --stage` lists them.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed.
    pub fn index_entries(
        &self,
        folder: &Path,
        paths: &[&str],
    ) -> Result<Vec<GitIndexEntry>, GitCommandError> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let mut arguments = vec!["ls-files", "--stage", "-z", "--"];
        arguments.extend_from_slice(paths);
        let output =
            self.run_in_with_input(folder, &arguments, &[literal_pathspecs()], &[], None)?;
        Ok(parse_index_entries(&succeeded("ls-files", output)?.stdout))
    }

    /// Replaces index entries: every entry of each path of `removed` goes,
    /// then each entry of `added` is written. No file and no other entry
    /// changes.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed.
    pub fn replace_index_entries(
        &self,
        folder: &Path,
        removed: &[GitIndexEntry],
        added: &[GitIndexEntry],
    ) -> Result<(), GitCommandError> {
        if removed.is_empty() && added.is_empty() {
            return Ok(());
        }
        let mut input = Vec::new();
        for entry in removed {
            let zero = "0".repeat(entry.oid.len());
            input.extend_from_slice(format!("0 {zero}\t{}\0", entry.path).as_bytes());
        }
        for entry in added {
            let line = format!(
                "{} {} {}\t{}\0",
                entry.mode, entry.oid, entry.stage, entry.path
            );
            input.extend_from_slice(line.as_bytes());
        }
        let output = self.run_in_with_input(
            folder,
            &["update-index", "-z", "--index-info"],
            &[],
            &input,
            None,
        )?;
        succeeded("update-index", output).map(|_| ())
    }

    /// Returns those of the paths that differ between HEAD, the index and
    /// the working tree, or exist untracked, an ignore rule naming them or
    /// not, as `git status` lists them.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed.
    pub fn changed_files(
        &self,
        folder: &Path,
        paths: &[&str],
    ) -> Result<Vec<String>, GitCommandError> {
        let mut arguments = vec![
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--ignored=matching",
            "--",
        ];
        arguments.extend_from_slice(paths);
        let output =
            self.run_in_with_input(folder, &arguments, &[literal_pathspecs()], &[], None)?;
        Ok(parse_status_paths(&succeeded("status", output)?.stdout))
    }

    /// Returns whether a path's entry in the index equals the one in HEAD,
    /// both absent counting as equal.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed.
    pub fn is_staged_as_committed(
        &self,
        folder: &Path,
        path: &str,
    ) -> Result<bool, GitCommandError> {
        let output = self.run_in_with_input(
            folder,
            &["diff", "--cached", "--quiet", "--", path],
            &[literal_pathspecs()],
            &[],
            None,
        )?;
        if output.status.code() == Some(SYSTEM_GIT_ANSWER_NO_CODE) {
            return Ok(false);
        }
        succeeded("diff", output).map(|_| true)
    }

    /// Returns the paths whose index entry or working tree file differs from
    /// HEAD. The repository has a commit at HEAD.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed.
    pub fn paths_changed_since_head(&self, folder: &Path) -> Result<Vec<String>, GitCommandError> {
        let output = self.run_in_with_input(
            folder,
            &["diff", "--name-only", "-z", "HEAD", "--"],
            &[],
            &[],
            None,
        )?;
        Ok(nul_fields(&succeeded("diff", output)?.stdout))
    }

    /// Returns the files of the index, and the untracked files that no
    /// ignore rule names when asked, as paths from the top.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed.
    pub fn files(
        &self,
        folder: &Path,
        is_untracked_listed: bool,
    ) -> Result<Vec<String>, GitCommandError> {
        let mut arguments = vec!["ls-files", "-z", "--cached"];
        if is_untracked_listed {
            arguments.extend(["--others", "--exclude-standard"]);
        }
        let output = self.run_in_with_input(folder, &arguments, &[], &[], None)?;
        Ok(nul_fields(&succeeded("ls-files", output)?.stdout))
    }

    /// Returns the `.gitattributes` files git applies to a clone: those of
    /// the index and the untracked ones no ignore rule names, as paths from
    /// the folder, each once.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed.
    pub fn attributes_files(&self, folder: &Path) -> Result<Vec<String>, GitCommandError> {
        let arguments = [
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
            LFS_ATTRIBUTES_PATHSPEC,
        ];
        let output = self.run_in_with_input(folder, &arguments, &[], &[], None)?;
        let paths: BTreeSet<String> = nul_fields(&succeeded("ls-files", output)?.stdout)
            .into_iter()
            .collect();
        Ok(paths.into_iter().collect())
    }

    /// Returns the regular files of the commit at HEAD, as paths from the
    /// top, each with its blob's id.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed, and when there is no
    /// HEAD.
    pub fn committed_blobs(
        &self,
        folder: &Path,
    ) -> Result<BTreeMap<String, String>, GitCommandError> {
        let output = self.run_in_with_input(
            folder,
            &["ls-tree", "-r", "-z", "--full-tree", "HEAD"],
            &[],
            &[],
            None,
        )?;
        Ok(parse_tree_blobs(&succeeded("ls-tree", output)?.stdout))
    }

    /// Returns the paths whose index entry differs from HEAD's. The
    /// repository has a commit at HEAD.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed.
    pub fn staged_paths(&self, folder: &Path) -> Result<Vec<String>, GitCommandError> {
        let output = self.run_in_with_input(
            folder,
            &["diff", "--cached", "--name-only", "-z", "HEAD", "--"],
            &[],
            &[],
            None,
        )?;
        Ok(nul_fields(&succeeded("diff", output)?.stdout))
    }

    /// Returns the blob id `git add` gives bytes at a path, through the
    /// filters the path's attributes name.
    ///
    /// # Arguments
    ///
    /// * `path` - The path from the top of the working tree.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed.
    pub fn hash_bytes_at(
        &self,
        folder: &Path,
        path: &str,
        bytes: &[u8],
    ) -> Result<String, GitCommandError> {
        let path = format!("--path={path}");
        let output = self.run_in_with_input(
            folder,
            &["hash-object", "--stdin", path.as_str()],
            &[],
            bytes,
            None,
        )?;
        Ok(
            String::from_utf8_lossy(&succeeded("hash-object", output)?.stdout)
                .trim_end()
                .to_owned(),
        )
    }

    /// Returns the blob id of each working tree file's bytes, as they are
    /// before any filter, in the order of the paths. A path holds no line
    /// end and starts with no `"`.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed, and when a file is
    /// missing.
    pub fn hash_files_unfiltered(
        &self,
        folder: &Path,
        paths: &[String],
    ) -> Result<Vec<String>, GitCommandError> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let mut input = paths.join("\n");
        input.push('\n');
        let output = self.run_in_with_input(
            folder,
            &["hash-object", "--no-filters", "--stdin-paths"],
            &[],
            input.as_bytes(),
            None,
        )?;
        Ok(
            String::from_utf8_lossy(&succeeded("hash-object", output)?.stdout)
                .lines()
                .map(str::to_owned)
                .collect(),
        )
    }

    /// Returns the value an attribute has for each path, in the order of the
    /// paths: `unspecified`, `set`, `unset` or the value.
    ///
    /// # Arguments
    ///
    /// * `paths` - The paths from the top of the working tree.
    /// * `attributes_file` - A file git reads as `core.attributesFile`, or
    ///   `None` for the configured one.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed.
    pub fn attribute_values(
        &self,
        folder: &Path,
        attribute: &str,
        paths: &[String],
        attributes_file: Option<&Path>,
    ) -> Result<Vec<(String, String)>, GitCommandError> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let setting = attributes_file.map(|file| {
            let mut setting = std::ffi::OsString::from("core.attributesFile=");
            setting.push(file.as_os_str());
            setting
        });
        let mut arguments: Vec<&OsStr> = Vec::new();
        if let Some(setting) = &setting {
            arguments.extend([OsStr::new("-c"), setting.as_os_str()]);
        }
        arguments.extend(["check-attr", "-z", "--stdin", attribute].map(OsStr::new));
        let output = self.run_in_with_input(folder, &arguments, &[], &nul_input(paths), None)?;
        Ok(parse_attribute_values(
            &succeeded("check-attr", output)?.stdout,
        ))
    }

    /// Returns whether the person configured git's author and committer for
    /// a folder's repository, as `git var` reads them with
    /// `user.useConfigOnly`. A name or an email git guesses counts as none.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git could not be run.
    pub fn is_identity_configured(&self, folder: &Path) -> Result<bool, GitCommandError> {
        for variable in ["GIT_AUTHOR_IDENT", "GIT_COMMITTER_IDENT"] {
            let output = self.run_in_with_input(
                folder,
                &["-c", "user.useConfigOnly=true", "var", variable],
                &[],
                &[],
                None,
            )?;
            if !output.status.success() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Adds files of the working tree to the index, as `git add --force`,
    /// an ignore rule naming them or not.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed.
    pub fn force_add(&self, folder: &Path, paths: &[&str]) -> Result<(), GitCommandError> {
        let mut arguments = vec!["add", "--force", "--"];
        arguments.extend_from_slice(paths);
        let output =
            self.run_in_with_input(folder, &arguments, &[literal_pathspecs()], &[], None)?;
        succeeded("add", output).map(|_| ())
    }

    /// Commits the working tree's version of files alone, as
    /// `git commit --only`. The index keeps its other entries, and the
    /// person's hooks and signing run.
    ///
    /// # Arguments
    ///
    /// * `identity` - The author and committer of the commit, or `None` for
    ///   git's configured ones.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] with git's and the hooks' output when
    /// git failed.
    pub fn commit_only(
        &self,
        folder: &Path,
        message: &str,
        paths: &[&str],
        identity: Option<GitIdentity<'_>>,
    ) -> Result<(), GitCommandError> {
        let mut arguments = vec!["commit", "--only", "--quiet", "-m", message, "--"];
        arguments.extend_from_slice(paths);
        let mut environment = vec![literal_pathspecs()];
        environment.extend(identity_environment(identity));
        let output = self.run_in_with_input(folder, &arguments, &environment, &[], None)?;
        succeeded("commit", output).map(|_| ())
    }

    /// Fills an index file with the tree of HEAD.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed.
    pub fn read_head_into(&self, folder: &Path, index: &Path) -> Result<(), GitCommandError> {
        let output = self.run_in_with_input(
            folder,
            &["read-tree", "HEAD"],
            &[index_file(index)],
            &[],
            None,
        )?;
        succeeded("read-tree", output).map(|_| ())
    }

    /// Adds files of the working tree to an index file again through their
    /// filters, as `git add --renormalize`.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed.
    pub fn renormalize_into(
        &self,
        folder: &Path,
        index: &Path,
        paths: &[String],
    ) -> Result<(), GitCommandError> {
        let output = self.run_in_with_input(
            folder,
            &[
                "add",
                "--renormalize",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ],
            &[index_file(index), literal_pathspecs()],
            &nul_input(paths),
            None,
        )?;
        succeeded("add", output).map(|_| ())
    }

    /// Returns the paths whose entry in an index file differs from HEAD.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed.
    pub fn staged_paths_in(
        &self,
        folder: &Path,
        index: &Path,
    ) -> Result<Vec<String>, GitCommandError> {
        let output = self.run_in_with_input(
            folder,
            &["diff", "--cached", "--name-only", "-z", "HEAD", "--"],
            &[index_file(index)],
            &[],
            None,
        )?;
        Ok(nul_fields(&succeeded("diff", output)?.stdout))
    }

    /// Commits an index file with a message. The repository's own index is
    /// left as it is, and the person's hooks and signing run.
    ///
    /// # Arguments
    ///
    /// * `identity` - The author and committer of the commit, or `None` for
    ///   git's configured ones.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] with git's and the hooks' output when
    /// git failed.
    pub fn commit_index(
        &self,
        folder: &Path,
        index: &Path,
        message: &str,
        identity: Option<GitIdentity<'_>>,
    ) -> Result<(), GitCommandError> {
        let mut environment = vec![index_file(index)];
        environment.extend(identity_environment(identity));
        let output = self.run_in_with_input(
            folder,
            &["commit", "--quiet", "-m", message],
            &environment,
            &[],
            None,
        )?;
        succeeded("commit", output).map(|_| ())
    }

    /// Sets the index entries of paths to those of HEAD, as
    /// `git reset -- <paths>`. No other entry and no file changes.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] when git failed.
    pub fn reset_paths(&self, folder: &Path, paths: &[String]) -> Result<(), GitCommandError> {
        let output = self.run_in_with_input(
            folder,
            &[
                "reset",
                "--quiet",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ],
            &[literal_pathspecs()],
            &nul_input(paths),
            None,
        )?;
        succeeded("reset", output).map(|_| ())
    }

    /// Pushes the current branch, and passes each progress line of the LFS
    /// upload of git-lfs's pre-push hook to a callback. With no upstream
    /// named, it runs `git push` with the person's settings.
    ///
    /// # Arguments
    ///
    /// * `upstream` - A remote and a branch, as `origin` and `main`. The
    ///   branch is pushed to the remote's branch of its name, which becomes
    ///   its upstream.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] with git's output when git failed.
    pub fn push(
        &self,
        folder: &Path,
        upstream: Option<(&str, &str)>,
        on_progress: &mut dyn FnMut(GitLfsProgress),
    ) -> Result<(), GitCommandError> {
        let source = upstream.map(|(_, branch)| format!("refs/heads/{branch}"));
        let mut arguments = vec![OsStr::new("push"), OsStr::new("--progress")];
        if let (Some((remote, _)), Some(source)) = (upstream, &source) {
            arguments.extend(["--set-upstream", "--", remote, source].map(OsStr::new));
        }
        let never = AtomicBool::new(false);
        let is_done = self.run_lfs_transfer(
            folder,
            "push",
            &arguments,
            &mut |piece| {
                if let Some(progress) = parse_progress(piece) {
                    on_progress(progress);
                }
            },
            &never,
        )?;
        transfer_finished(is_done)
    }

    /// Uploads LFS objects of a local clone to the LFS address of a remote,
    /// as `git lfs push --object-id <remote> <oids>`, at most
    /// `LFS_PUSH_OBJECTS_PER_RUN` objects a run. An object the LFS server
    /// holds already is skipped by its batch answer. It passes the progress
    /// of every run together to a callback.
    ///
    /// # Arguments
    ///
    /// * `remote` - The remote, as `origin`.
    /// * `oids` - The objects' oids. Each is in the clone's LFS storage.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] with git-lfs's output when it failed.
    pub fn lfs_push_objects(
        &self,
        folder: &Path,
        remote: &str,
        oids: &[String],
        on_progress: &mut dyn FnMut(GitLfsProgress),
    ) -> Result<(), GitCommandError> {
        let total = u64::try_from(oids.len()).unwrap_or(u64::MAX);
        let mut finished = GitLfsProgress {
            objects: 0,
            objects_total: total,
            bytes: 0,
            rate: None,
        };
        for chunk in oids.chunks(LFS_PUSH_OBJECTS_PER_RUN) {
            let mut arguments = ["lfs", "push", "--object-id", remote]
                .map(OsStr::new)
                .to_vec();
            arguments.extend(chunk.iter().map(OsStr::new));
            let mut last = None;
            let never = AtomicBool::new(false);
            let is_done = self.run_lfs_transfer(
                folder,
                "lfs push",
                &arguments,
                &mut |piece| {
                    if let Some(progress) = parse_progress(piece) {
                        last = Some(progress);
                        on_progress(progress_after(&finished, &progress));
                    }
                },
                &never,
            )?;
            transfer_finished(is_done)?;
            let chunk_length = u64::try_from(chunk.len()).unwrap_or(u64::MAX);
            finished.objects = finished.objects.saturating_add(chunk_length);
            finished.bytes = finished
                .bytes
                .saturating_add(last.map_or(0, |progress| progress.bytes));
        }
        Ok(())
    }

    /// Downloads the LFS objects of a clone's checked-out commit and writes
    /// their files in place of the pointers, as `git lfs pull`, and passes
    /// each progress line of git-lfs to a callback. It returns `false` when
    /// `cancel` stopped it.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] with git-lfs's output when it failed.
    pub fn lfs_pull(
        &self,
        folder: &Path,
        on_progress: &mut dyn FnMut(GitLfsProgress),
        cancel: &AtomicBool,
    ) -> Result<bool, GitCommandError> {
        let arguments = [OsStr::new("lfs"), OsStr::new("pull")];
        self.run_lfs_transfer(
            folder,
            "lfs pull",
            &arguments,
            &mut |piece| {
                if let Some(progress) = parse_progress(piece) {
                    on_progress(progress);
                }
            },
            cancel,
        )
    }

    /// Brings the index's record of each file whose bytes equal the index up
    /// to date: those `git diff-files` names, by size and time, and `git diff`
    /// does not, by content through the filters, are written again with
    /// `git update-index --stdin`. A file whose bytes differ stays as it is.
    /// git-lfs does this for the files it wrote at its end alone, so a
    /// download that stopped leaves files git status names though their
    /// bytes are right.
    ///
    /// # Errors
    ///
    /// Returns a [`ProgramRunError`] when git failed.
    pub fn refresh_index(&self, folder: &Path) -> Result<(), ProgramRunError> {
        let listed = self
            .run_long_in(
                folder,
                &["diff-files", "--name-only", "-z"],
                SYSTEM_GIT_REFRESH_TIMEOUT,
            )?
            .into_success(SYSTEM_GIT_PROGRAM)?;
        let changed = self
            .run_long_in(
                folder,
                &["diff", "--name-only", "-z"],
                SYSTEM_GIT_REFRESH_TIMEOUT,
            )?
            .into_success(SYSTEM_GIT_PROGRAM)?;
        let changed: BTreeSet<&str> = changed.stdout.split('\0').collect();
        let mut input = Vec::new();
        for path in listed.stdout.split('\0') {
            if !path.is_empty() && !changed.contains(&path) {
                input.extend_from_slice(path.as_bytes());
                input.push(0);
            }
        }
        if input.is_empty() {
            return Ok(());
        }
        self.run_in_with_input(
            folder,
            &["update-index", "-q", "-z", "--stdin"],
            &[],
            &input,
            Some(SYSTEM_GIT_REFRESH_TIMEOUT),
        )?
        .into_success(SYSTEM_GIT_PROGRAM)
        .map(drop)
    }

    /// Clones a repository into a folder that does not exist, with the
    /// pointers of its LFS files in place of their objects, and passes the
    /// overall percentage done to a callback each time it grows. It returns
    /// `false` when `cancel` stopped git.
    ///
    /// # Arguments
    ///
    /// * `address` - The repository's address, as
    ///   `https://github.com/acme/atlas.git`.
    /// * `on_percent` - Called with the percentage done, from 0 to 100.
    /// * `cancel` - Stops git when it is set.
    ///
    /// # Errors
    ///
    /// Returns a [`GitCommandError`] with git's output when git failed.
    pub fn clone_repository(
        &self,
        address: &str,
        folder: &Path,
        on_percent: &mut dyn FnMut(u8),
        cancel: &AtomicBool,
    ) -> Result<bool, GitCommandError> {
        let arguments = [
            OsStr::new("clone"),
            OsStr::new("--progress"),
            OsStr::new("--"),
            OsStr::new(address),
            folder.as_os_str(),
        ];
        let global_config = self.global_config.as_deref().map(Path::as_os_str);
        let parameters = self.parameters();
        let mut environment = git_environment(global_config, parameters.as_deref());
        environment.push((ENV_GIT_LFS_SKIP_SMUDGE, OsStr::new("1")));
        let mut shown = 0_u8;
        let mut on_piece = |piece: &str| {
            if let Some(percent) = clone_percent(piece).filter(|percent| *percent > shown) {
                shown = percent;
                on_percent(percent);
            }
        };
        let Some(output) = run_program_streamed(
            SYSTEM_GIT_PROGRAM,
            &arguments,
            &environment,
            &mut on_piece,
            cancel,
        )?
        else {
            return Ok(false);
        };
        succeeded("clone", output)?;
        if shown < 100 {
            on_percent(100);
        }
        Ok(true)
    }

    /// Runs a git command that transfers LFS objects in a folder, with
    /// git-lfs's progress line forced on, and passes each piece of its
    /// outputs to a callback. It returns `false` when `cancel` stopped it.
    fn run_lfs_transfer(
        &self,
        folder: &Path,
        command: &str,
        arguments: &[&OsStr],
        on_piece: &mut dyn FnMut(&str),
        cancel: &AtomicBool,
    ) -> Result<bool, GitCommandError> {
        let mut all = vec![OsStr::new("-C"), folder.as_os_str()];
        all.extend_from_slice(arguments);
        let global_config = self.global_config.as_deref().map(Path::as_os_str);
        let parameters = self.parameters();
        let mut environment = git_environment(global_config, parameters.as_deref());
        environment.push((ENV_GIT_LFS_FORCE_PROGRESS, OsStr::new("1")));
        match run_program_streamed(SYSTEM_GIT_PROGRAM, &all, &environment, on_piece, cancel)? {
            Some(output) => succeeded(command, output).map(|_| true),
            None => Ok(false),
        }
    }

    /// Returns a blob's bytes, or `None` when the object does not exist.
    fn blob(&self, folder: &Path, object: &str) -> Result<Option<Vec<u8>>, GitCommandError> {
        let output =
            self.run_in_with_input(folder, &["cat-file", "blob", object], &[], &[], None)?;
        if output.status.code() == Some(SYSTEM_GIT_NOT_REPOSITORY_CODE) {
            return Ok(None);
        }
        Ok(Some(succeeded("cat-file", output)?.stdout))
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
        let parameters = self.parameters();
        run_program(
            SYSTEM_GIT_PROGRAM,
            &all,
            &git_environment(global_config, parameters.as_deref()),
            timeout,
        )
    }

    /// Runs git in a folder, as `git -C <folder>`, with bytes on its standard
    /// input and variables of its own.
    ///
    /// # Arguments
    ///
    /// * `timeout` - How long git runs before it is stopped, or `None` for no
    ///   limit.
    fn run_in_with_input<A: AsRef<OsStr>>(
        &self,
        folder: &Path,
        arguments: &[A],
        environment: &[(&'static str, &OsStr)],
        input: &[u8],
        timeout: Option<Duration>,
    ) -> Result<ProgramBytesOutput, ProgramRunError> {
        let mut all = vec![OsStr::new("-C"), folder.as_os_str()];
        all.extend(arguments.iter().map(AsRef::as_ref));
        let global_config = self.global_config.as_deref().map(Path::as_os_str);
        let parameters = self.parameters();
        let mut variables = git_environment(global_config, parameters.as_deref());
        variables.extend_from_slice(environment);
        run_program_with_input(SYSTEM_GIT_PROGRAM, &all, &variables, input, timeout)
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
        let global_config = self.global_config.as_deref().map(Path::as_os_str);
        let parameters = self.parameters();
        run_program(
            SYSTEM_GIT_PROGRAM,
            arguments,
            &git_environment(global_config, parameters.as_deref()),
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

/// A remote of a local clone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitRemote {
    /// The remote's name, as `origin`.
    pub name: String,
    /// The remote's address, as `https://github.com/acme/atlas.git`.
    pub address: String,
}

/// A setting of git's configuration and the scope it is read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitScopedEntry {
    /// The scope, as git names it: `local`, `worktree`, `global`, `system`
    /// or `command`.
    pub scope: String,
    /// The key, with git's lowercase section and name.
    pub key: String,
    /// The value.
    pub value: String,
}

/// A branch's upstream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitUpstream {
    /// The remote-tracking ref `git push` updates, as
    /// `refs/remotes/origin/main`, or `None` when git names none.
    pub push_ref: Option<String>,
}

/// An entry of the index, as `git ls-files --stage` prints it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GitIndexEntry {
    /// The mode, as `100644`.
    pub mode: String,
    /// The blob's id.
    pub oid: String,
    /// The stage, `0` for a path with no conflict.
    pub stage: String,
    /// The path from the top of the working tree.
    pub path: String,
}

/// The author and committer a commit is made with, in place of git's
/// configured ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GitIdentity<'a> {
    /// The name, as `Gluono`.
    pub name: &'a str,
    /// The email, as `gluono@noreply.invalid`.
    pub email: &'a str,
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

/// A commit of the history, as `git log` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitPathCommit {
    /// The commit's id.
    pub commit: String,
    /// The commit's time, in seconds since the Unix epoch.
    pub committed_at: u64,
    /// The commit's time in the local time zone, as `2026-12-23 14:05`.
    pub time: String,
}

/// A commit of the history and the files it changes, as `git log --raw`
/// lists them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitCommitChanges {
    /// The commit.
    pub commit: GitPathCommit,
    /// The files it changes.
    pub files: Vec<GitChangedFile>,
}

/// A file a commit changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitChangedFile {
    /// The path from the top folder.
    pub path: String,
    /// The file's blob in the commit, or `None` where the commit deletes it.
    pub blob: Option<String>,
}

/// Reads the fields of `git log -c --raw -z --format=%H %ct %cd`'s output
/// one by one, and passes each commit on with the files it changes once
/// the next commit starts. A file's blob is the last id of its raw line,
/// all zeros where the commit deletes it.
struct HistoryChangesReader<'a> {
    on_commit: &'a mut (dyn FnMut(GitCommitChanges) + Send),
    /// The commit whose files are being read.
    commit: Option<GitCommitChanges>,
    /// The blob of a raw line whose path is the next field.
    raw_blob: Option<Option<String>>,
    is_valid: bool,
}

impl<'a> HistoryChangesReader<'a> {
    fn new(on_commit: &'a mut (dyn FnMut(GitCommitChanges) + Send)) -> Self {
        Self {
            on_commit,
            commit: None,
            raw_blob: None,
            is_valid: true,
        }
    }

    /// Reads a field. A field of another shape makes the whole output
    /// invalid, and the fields after it are ignored.
    fn field(&mut self, field: &str) {
        if self.is_valid && self.read(field).is_none() {
            self.is_valid = false;
        }
    }

    /// Passes the last commit on, and returns `None` when the output had
    /// another shape.
    fn finish(mut self) -> Option<()> {
        if !self.is_valid || self.raw_blob.is_some() {
            return None;
        }
        if let Some(commit) = self.commit.take() {
            (self.on_commit)(commit);
        }
        Some(())
    }

    fn read(&mut self, field: &str) -> Option<()> {
        if let Some(blob) = self.raw_blob.take() {
            self.commit.as_mut()?.files.push(GitChangedFile {
                path: field.to_owned(),
                blob,
            });
            return Some(());
        }
        let field = field.trim_start_matches('\n');
        if field.is_empty() {
            return Some(());
        }
        if !field.starts_with(':') {
            let next = GitCommitChanges {
                commit: parse_path_commit(field)?,
                files: Vec::new(),
            };
            if let Some(commit) = self.commit.replace(next) {
                (self.on_commit)(commit);
            }
            return Some(());
        }
        self.commit.as_ref()?;
        let ids: Vec<&str> = field.split(' ').collect();
        let blob = ids.len().checked_sub(2).and_then(|index| ids.get(index))?;
        let is_deleted = blob.bytes().all(|byte| byte == b'0');
        self.raw_blob = Some((!is_deleted).then(|| (*blob).to_owned()));
        Some(())
    }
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
        let url = "http://127.0.0.1:23246";
        if matches!(git.version(), Err(ProgramRunError::NotInstalled { .. })) {
            return;
        }
        assert!(git.credential_helpers(url).unwrap().is_empty());
        std::fs::write(
            &global_config,
            "[credential \"http://127.0.0.1:23246\"]\n\thelper =\n\thelper = gluono credential\n",
        )
        .unwrap();
        assert_eq!(
            git.credential_helpers(url).unwrap(),
            vec!["gluono credential".to_owned()]
        );
    }

    #[test]
    fn the_settings_of_a_driver_reach_git_after_its_files_and_quote_any_value() {
        let scratch = tempfile::tempdir().unwrap();
        let global_config = scratch.path().join("gitconfig");
        let git = GitOperator::new(Some(global_config.clone()));
        if matches!(git.version(), Err(ProgramRunError::NotInstalled { .. })) {
            return;
        }
        std::fs::write(
            &global_config,
            "[credential \"https://github.com\"]\n\thelper = store\n",
        )
        .unwrap();
        let key = "credential.https://github.com.helper";
        let helper = "!GLUONO_DEV_ROOT=/it's\\ here /usr/bin/gluono --dev credential";
        let clone = git.clone();
        git.set_settings(&[
            (key.to_owned(), String::new()),
            (key.to_owned(), helper.to_owned()),
        ]);
        let read = |git: &GitOperator| {
            git.run(&["config", "--get-all", key])
                .unwrap()
                .into_success(SYSTEM_GIT_PROGRAM)
                .unwrap()
                .stdout
        };
        assert_eq!(read(&clone), format!("store\n\n{helper}\n"));
        assert_eq!(effective_helpers(&read(&git)), vec![helper.to_owned()]);
        git.set_settings(&[]);
        assert_eq!(read(&git), "store\n");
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

    /// Returns the commits a history reader passes on for an output, or
    /// `None` for an output of another shape.
    fn read_history(stdout: &str) -> Option<Vec<GitCommitChanges>> {
        let mut commits = Vec::new();
        let mut on_commit = |commit| commits.push(commit);
        let mut reader = HistoryChangesReader::new(&mut on_commit);
        let mut fields: Vec<&str> = stdout.split('\0').collect();
        if fields.last() == Some(&"") {
            fields.pop();
        }
        for field in fields {
            reader.field(field);
        }
        reader.finish()?;
        Some(commits)
    }

    /// Returns the commits of a clone's history, every file of each.
    fn walk_history(git: &GitOperator, folder: &Path, paths: &[&str]) -> Vec<GitCommitChanges> {
        let mut commits = Vec::new();
        git.history_changes(folder, paths, &mut |commit| commits.push(commit))
            .unwrap();
        commits
    }

    #[test]
    fn a_raw_history_gives_each_commit_its_changed_files_and_their_blobs() {
        let stdout = "m1 300 2026-12-24 19:40\0\0\
                      ::100644 100644 100644 a1 b1 c1 MM\0a.bin\0\
                      s1 200 2026-12-24 19:30\0\n\
                      :100644 100644 a0 a1 M\0a.bin\0\
                      :000000 100644 0000000 e1 A\0dir/b c.bin\0\
                      d1 150 2026-12-24 19:20\0\n\
                      :100644 000000 f1 0000000 D\0gone.bin\0\
                      e1 100 2026-12-24 19:10\0";
        let commits = read_history(stdout).unwrap();
        let shape: Vec<String> = commits
            .iter()
            .map(|commit| {
                let files: Vec<String> = commit
                    .files
                    .iter()
                    .map(|file| format!("{}={}", file.path, file.blob.as_deref().unwrap_or("-")))
                    .collect();
                format!(
                    "{} {} {} [{}]",
                    commit.commit.commit,
                    commit.commit.committed_at,
                    commit.commit.time,
                    files.join(", ")
                )
            })
            .collect();
        assert_eq!(
            shape,
            [
                "m1 300 2026-12-24 19:40 [a.bin=c1]",
                "s1 200 2026-12-24 19:30 [a.bin=a1, dir/b c.bin=e1]",
                "d1 150 2026-12-24 19:20 [gone.bin=-]",
                "e1 100 2026-12-24 19:10 []",
            ]
        );
        assert_eq!(read_history(""), Some(Vec::new()));
        assert_eq!(read_history(":100644 100644 a0 a1 M\0a.bin\0"), None);
        assert_eq!(read_history("m1 300 x\0:100644 100644 a0 a1 M"), None);
        assert_eq!(read_history("m1 300 x\0bad\0"), None);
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
        let mut command = std::process::Command::new("git");
        for name in crate::constants::ENV_GIT_LOCAL_VARIABLES {
            command.env_remove(name);
        }
        let status = command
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
        let commits = walk_history(&git, &folder, &[]);
        assert_eq!(walk_history(&git, &folder, &["sub/a.bin"]).len(), 2);
        let changed: Vec<&GitCommitChanges> = commits
            .iter()
            .filter(|commit| commit.files.iter().any(|file| file.path == "sub/a.bin"))
            .collect();
        assert_eq!(changed.len(), 2, "{commits:?}");
        assert_eq!(changed[0].commit.time.len(), 16, "{commits:?}");
        assert!(
            changed[0].commit.committed_at > 1_700_000_000,
            "{commits:?}"
        );
        assert!(
            changed[0].commit.committed_at >= changed[1].commit.committed_at,
            "{commits:?}"
        );
        let blob = changed[0]
            .files
            .iter()
            .find(|file| file.path == "sub/a.bin");
        let contents = git
            .blob_contents(&folder, &[blob.unwrap().blob.clone().unwrap()])
            .unwrap();
        assert_eq!(contents[0].as_deref(), Some(&b"two\n"[..]));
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

    #[test]
    fn remotes_upstreams_and_index_entries_are_read_from_git_s_output() {
        assert_eq!(
            parse_remotes(
                "remote.origin.url https://github.com/a/b.git\nremote.my.site.url /srv/b\n"
            ),
            vec![
                GitRemote {
                    name: "origin".to_owned(),
                    address: "https://github.com/a/b.git".to_owned(),
                },
                GitRemote {
                    name: "my.site".to_owned(),
                    address: "/srv/b".to_owned(),
                },
            ]
        );
        assert_eq!(parse_upstream(" \n"), None);
        assert_eq!(parse_upstream(""), None);
        assert_eq!(
            parse_upstream("refs/remotes/origin/main refs/remotes/origin/main\n"),
            Some(GitUpstream {
                push_ref: Some("refs/remotes/origin/main".to_owned()),
            })
        );
        assert_eq!(
            parse_upstream("refs/remotes/origin/trunk \n"),
            Some(GitUpstream { push_ref: None })
        );
        assert_eq!(
            parse_index_entries(b"100644 abc 0\ta b.txt\x00100644 def 2\tc\x00"),
            vec![
                GitIndexEntry {
                    mode: "100644".to_owned(),
                    oid: "abc".to_owned(),
                    stage: "0".to_owned(),
                    path: "a b.txt".to_owned(),
                },
                GitIndexEntry {
                    mode: "100644".to_owned(),
                    oid: "def".to_owned(),
                    stage: "2".to_owned(),
                    path: "c".to_owned(),
                },
            ]
        );
        assert!(identity_environment(None).is_empty());
        let identity = GitIdentity {
            name: "Gluono",
            email: "gluono@noreply.invalid",
        };
        let names: Vec<&str> = identity_environment(Some(identity))
            .iter()
            .map(|(name, _)| *name)
            .collect();
        assert_eq!(
            names,
            [
                "GIT_AUTHOR_NAME",
                "GIT_AUTHOR_EMAIL",
                "GIT_COMMITTER_NAME",
                "GIT_COMMITTER_EMAIL"
            ]
        );
    }

    #[test]
    fn status_paths_skip_the_old_path_of_a_rename() {
        let output = b"M  c.txt\0 M b.txt\0R  new.txt\0old.txt\0?? .gitattributes\0";
        assert_eq!(
            parse_status_paths(output),
            ["c.txt", "b.txt", "new.txt", ".gitattributes"]
        );
        assert!(parse_status_paths(b"").is_empty());
    }

    #[test]
    fn attribute_values_are_read_three_fields_at_a_time() {
        let output = b"a b.bin\0filter\0lfs\0c.txt\0filter\0unspecified\0";
        assert_eq!(
            parse_attribute_values(output),
            [
                ("a b.bin".to_owned(), "lfs".to_owned()),
                ("c.txt".to_owned(), "unspecified".to_owned())
            ]
        );
    }

    #[test]
    fn tree_blobs_are_the_regular_files() {
        let output = b"100644 blob 1111\ta.txt\x00100755 blob 2222\tbin/run\x00120000 blob 3333\tlink\x00160000 commit 4444\tsub\x00";
        let blobs = parse_tree_blobs(output);
        assert_eq!(blobs.len(), 2);
        assert_eq!(blobs["a.txt"], "1111");
        assert_eq!(blobs["bin/run"], "2222");
    }

    #[test]
    fn clone_progress_moves_through_the_phases() {
        assert_eq!(clone_percent("Receiving objects:  40% (2/5)\r"), Some(30));
        assert_eq!(
            clone_percent("Receiving objects: 100% (5/5), 1.2 MiB | 3 MiB/s, done.\n"),
            Some(75)
        );
        assert_eq!(clone_percent("Resolving deltas:  50% (1/2)\r"), Some(80));
        assert_eq!(
            clone_percent("Updating files: 100% (9/9), done.\n"),
            Some(100)
        );
        assert_eq!(
            clone_percent("Filtering content:  50% (1/2), 10 MB | 5 MB/s\r"),
            Some(92)
        );
        assert_eq!(
            clone_percent("remote: Counting objects: 100% (5/5)\r"),
            None
        );
        assert_eq!(clone_percent("Cloning into 'atlas'...\n"), None);
    }

    #[test]
    fn a_run_of_lfs_push_counts_after_the_runs_before_it() {
        let finished = GitLfsProgress {
            objects: 200,
            objects_total: 250,
            bytes: 20_000_000,
            rate: None,
        };
        let run = GitLfsProgress {
            objects: 10,
            objects_total: 50,
            bytes: 1_000_000,
            rate: Some(500_000),
        };
        assert_eq!(
            progress_after(&finished, &run),
            GitLfsProgress {
                objects: 210,
                objects_total: 250,
                bytes: 21_000_000,
                rate: Some(500_000),
            }
        );
        let first = GitLfsProgress {
            objects: 0,
            objects_total: 250,
            bytes: 0,
            rate: None,
        };
        let scanning = GitLfsProgress {
            objects: 0,
            objects_total: 1,
            bytes: 0,
            rate: None,
        };
        assert_eq!(progress_after(&first, &scanning).objects_total, 250);
    }
}
