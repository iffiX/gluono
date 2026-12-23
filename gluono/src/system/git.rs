//! The git program: its version and the settings of its global configuration.

use std::ffi::OsStr;
use std::path::PathBuf;

use crate::constants::{
    ENV_GIT_CONFIG_GLOBAL, SYSTEM_GIT_CONFIG_ABSENT_CODE, SYSTEM_GIT_PROGRAM,
    SYSTEM_PROGRAM_TIMEOUT,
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

    /// Returns the credential helpers git's global configuration sets for an
    /// address, in order. The list is empty when none is set.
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
        let output = self.run(&["config", "--global", "--get-all", &key])?;
        if output.status.code() == Some(SYSTEM_GIT_CONFIG_ABSENT_CODE) {
            return Ok(Vec::new());
        }
        let output = output.into_success(SYSTEM_GIT_PROGRAM)?;
        Ok(effective_helpers(&output.stdout))
    }

    fn run(&self, arguments: &[&str]) -> Result<ProgramOutput, ProgramRunError> {
        let arguments: Vec<&OsStr> = arguments.iter().map(OsStr::new).collect();
        let environment: Vec<(&str, &OsStr)> = self
            .global_config
            .iter()
            .map(|path| (ENV_GIT_CONFIG_GLOBAL, path.as_os_str()))
            .collect();
        run_program(
            SYSTEM_GIT_PROGRAM,
            &arguments,
            &environment,
            SYSTEM_PROGRAM_TIMEOUT,
        )
    }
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
}
