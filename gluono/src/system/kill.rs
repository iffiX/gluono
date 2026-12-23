//! The shell's `kill` on Linux and macOS: the end of one process.

use std::ffi::OsStr;

use crate::constants::{SYSTEM_PROGRAM_TIMEOUT, SYSTEM_SHELL_TERMINATE};
use crate::errors::ProgramRunError;
use crate::system::program::run_program;

/// The driver of the shell's `kill`.
#[derive(Debug, Clone)]
pub struct KillOperator {
    shell: String,
}

impl KillOperator {
    /// Returns the driver of a shell's `kill`.
    ///
    /// # Arguments
    ///
    /// * `shell` - The shell's name on the `PATH`, or its path.
    pub fn new(shell: &str) -> Self {
        Self {
            shell: shell.to_owned(),
        }
    }

    /// Sends a process `SIGTERM`.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a shell or a `kill` that failed.
    pub fn terminate(&self, process: u32) -> Result<(), ProgramRunError> {
        let process = process.to_string();
        let arguments = [
            OsStr::new("-c"),
            OsStr::new(SYSTEM_SHELL_TERMINATE),
            OsStr::new(&self.shell),
            OsStr::new(&process),
        ];
        run_program(&self.shell, &arguments, &[], SYSTEM_PROGRAM_TIMEOUT)?
            .into_success(&self.shell)?;
        Ok(())
    }
}
