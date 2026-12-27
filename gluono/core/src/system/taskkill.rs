//! The taskkill program of Windows: the end of one process, or of a
//! process and every process it started.

use std::ffi::OsStr;

use crate::constants::SYSTEM_PROGRAM_TIMEOUT;
use crate::errors::ProgramRunError;
use crate::system::program::run_program;

/// The driver of taskkill.
#[derive(Debug, Clone)]
pub struct TaskkillOperator {
    program: String,
}

impl TaskkillOperator {
    /// Returns the driver of a taskkill program.
    ///
    /// # Arguments
    ///
    /// * `program` - The program's name on the `PATH`, or its path.
    pub fn new(program: &str) -> Self {
        Self {
            program: program.to_owned(),
        }
    }

    /// Ends a process at once.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a taskkill that failed.
    pub fn end(&self, process: u32) -> Result<(), ProgramRunError> {
        let process = process.to_string();
        let arguments = [OsStr::new("/PID"), OsStr::new(&process), OsStr::new("/F")];
        run_program(&self.program, &arguments, &[], SYSTEM_PROGRAM_TIMEOUT)?
            .into_success(&self.program)?;
        Ok(())
    }

    /// Ends a process and every process it started, at once.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a taskkill that failed.
    pub fn end_tree(&self, process: u32) -> Result<(), ProgramRunError> {
        let process = process.to_string();
        let arguments = [
            OsStr::new("/PID"),
            OsStr::new(&process),
            OsStr::new("/T"),
            OsStr::new("/F"),
        ];
        run_program(&self.program, &arguments, &[], SYSTEM_PROGRAM_TIMEOUT)?
            .into_success(&self.program)?;
        Ok(())
    }
}
