//! The git-lfs program: its version.

use std::ffi::OsStr;
use std::path::PathBuf;

use crate::constants::{
    ENV_GIT_CONFIG_GLOBAL, ENV_GIT_TERMINAL_PROMPT, SYSTEM_GIT_LFS_PROGRAM, SYSTEM_PROGRAM_TIMEOUT,
};
use crate::errors::ProgramRunError;
use crate::system::program::{ProgramOutput, run_program};

/// Returns the version in `git-lfs version`'s output.
fn parse_version(stdout: &str) -> Option<String> {
    let line = stdout.lines().next()?;
    let version = line.strip_prefix("git-lfs/")?.split_whitespace().next()?;
    Some(version.to_owned())
}

/// The driver of the git-lfs program.
#[derive(Debug, Clone)]
pub struct GitLfsOperator {
    global_config: Option<PathBuf>,
}

impl GitLfsOperator {
    /// Returns the driver of the git-lfs on the `PATH`.
    ///
    /// # Arguments
    ///
    /// * `global_config` - The file git-lfs reads as git's global
    ///   configuration in place of the person's, set under `--dev`.
    pub fn new(global_config: Option<PathBuf>) -> Self {
        Self { global_config }
    }

    /// Returns git-lfs's version, as `3.4.1`.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git-lfs is not on the `PATH`.
    /// * [`ProgramRunError::UnexpectedOutput`] when the output names no
    ///   version.
    /// * Any other [`ProgramRunError`] when git-lfs failed to run.
    pub fn version(&self) -> Result<String, ProgramRunError> {
        let output = self
            .run(&["version"])?
            .into_success(SYSTEM_GIT_LFS_PROGRAM)?;
        parse_version(&output.stdout).ok_or_else(|| ProgramRunError::UnexpectedOutput {
            program: SYSTEM_GIT_LFS_PROGRAM.to_owned(),
        })
    }

    fn run(&self, arguments: &[&str]) -> Result<ProgramOutput, ProgramRunError> {
        let arguments: Vec<&OsStr> = arguments.iter().map(OsStr::new).collect();
        let mut environment: Vec<(&str, &OsStr)> = vec![(ENV_GIT_TERMINAL_PROMPT, OsStr::new("0"))];
        environment.extend(
            self.global_config
                .iter()
                .map(|path| (ENV_GIT_CONFIG_GLOBAL, path.as_os_str())),
        );
        run_program(
            SYSTEM_GIT_LFS_PROGRAM,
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
    fn the_version_is_read_from_the_output() {
        assert_eq!(
            parse_version("git-lfs/3.0.2 (GitHub; linux amd64; go 1.18.1)\n").unwrap(),
            "3.0.2"
        );
        assert_eq!(
            parse_version("git-lfs/3.4.1 (GitHub; windows amd64; go 1.21.7; git 6abb9ea5)\n")
                .unwrap(),
            "3.4.1"
        );
        assert_eq!(parse_version("git: 'lfs' is not a git command."), None);
    }
}
