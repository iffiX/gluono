//! The shell's `kill` on Linux and macOS: the end of one process, or of a
//! process group.

use std::ffi::OsStr;

use crate::constants::{SYSTEM_PROGRAM_TIMEOUT, SYSTEM_SHELL_KILL_GROUP, SYSTEM_SHELL_TERMINATE};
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
        self.run(SYSTEM_SHELL_TERMINATE, process)
    }

    /// Sends `SIGKILL` to every process of the group a process leads.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a shell or a `kill` that failed.
    pub fn kill_group(&self, leader: u32) -> Result<(), ProgramRunError> {
        self.run(SYSTEM_SHELL_KILL_GROUP, leader)
    }

    /// Runs one line of the shell with a process's id as its first argument.
    fn run(&self, line: &str, process: u32) -> Result<(), ProgramRunError> {
        let process = process.to_string();
        let arguments = [
            OsStr::new("-c"),
            OsStr::new(line),
            OsStr::new(&self.shell),
            OsStr::new(&process),
        ];
        run_program(&self.shell, &arguments, &[], SYSTEM_PROGRAM_TIMEOUT)?
            .into_success(&self.shell)?;
        Ok(())
    }
}
