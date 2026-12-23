//! The PowerShell of Windows: the process that listens on a port.

use std::ffi::OsStr;

use crate::constants::{SYSTEM_POWERSHELL_STOP_LISTENER, SYSTEM_PROGRAM_TIMEOUT};
use crate::errors::ProgramRunError;
use crate::system::program::run_program;

/// The driver of PowerShell.
#[derive(Debug, Clone)]
pub struct PowershellOperator {
    program: String,
}

impl PowershellOperator {
    /// Returns the driver of a PowerShell program.
    ///
    /// # Arguments
    ///
    /// * `program` - The program's name on the `PATH`, or its path.
    pub fn new(program: &str) -> Self {
        Self {
            program: program.to_owned(),
        }
    }

    /// Stops the process that listens on a port of `127.0.0.1`, when one
    /// does and its program has the name given.
    ///
    /// # Arguments
    ///
    /// * `port` - The port.
    /// * `process_name` - The program's name without `.exe`, as PowerShell
    ///   names a process.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a PowerShell that failed.
    pub fn stop_listener(&self, port: u16, process_name: &str) -> Result<(), ProgramRunError> {
        let script = SYSTEM_POWERSHELL_STOP_LISTENER
            .replace("{port}", &port.to_string())
            .replace("{name}", process_name);
        let arguments = [
            OsStr::new("-NoProfile"),
            OsStr::new("-NonInteractive"),
            OsStr::new("-Command"),
            OsStr::new(&script),
        ];
        run_program(&self.program, &arguments, &[], SYSTEM_PROGRAM_TIMEOUT)?
            .into_success(&self.program)?;
        Ok(())
    }
}
