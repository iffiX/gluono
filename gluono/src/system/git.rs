//! The git program: its version, the settings of its configuration, the
//! paths of its global configuration, and the working tree and remotes of a
//! local clone.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::constants::{
    ENV_GIT_CONFIG_GLOBAL, ENV_GIT_TERMINAL_PROMPT, SYSTEM_GIT_CONFIG_ABSENT_CODE,
    SYSTEM_GIT_NOT_REPOSITORY_CODE, SYSTEM_GIT_PROGRAM, SYSTEM_PROGRAM_TIMEOUT,
};
use crate::errors::ProgramRunError;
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
}
