//! The systemctl program of Linux, on the account's own service manager:
//! `systemctl --user`.

use std::ffi::OsStr;

use crate::constants::{SYSTEM_PROGRAM_TIMEOUT, SYSTEM_SYSTEMD_RUNNING_STATES};
use crate::errors::ProgramRunError;
use crate::system::program::{ProgramOutput, run_program};

/// The driver of `systemctl --user`.
#[derive(Debug, Clone)]
pub struct SystemctlOperator {
    program: String,
}

impl SystemctlOperator {
    /// Returns the driver of a systemctl program.
    ///
    /// # Arguments
    ///
    /// * `program` - The program's name on the `PATH`, or its path.
    pub fn new(program: &str) -> Self {
        Self {
            program: program.to_owned(),
        }
    }

    /// Returns whether the account's service manager runs. A system without
    /// systemctl has none.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a systemctl that failed to run.
    pub fn has_user_session(&self) -> Result<bool, ProgramRunError> {
        let output = match self.run(&["is-system-running"]) {
            Ok(output) => output,
            Err(ProgramRunError::NotInstalled { .. }) => return Ok(false),
            Err(error) => return Err(error),
        };
        let state = output.stdout.lines().next().unwrap_or_default().trim();
        Ok(SYSTEM_SYSTEMD_RUNNING_STATES.contains(&state))
    }

    /// Reads every unit file again.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a systemctl that failed.
    pub fn daemon_reload(&self) -> Result<(), ProgramRunError> {
        self.run_checked(&["daemon-reload"])
    }

    /// Turns a unit's start at log in on.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a systemctl that failed.
    pub fn enable(&self, unit: &str) -> Result<(), ProgramRunError> {
        self.run_checked(&["enable", unit])
    }

    /// Turns a unit's start at log in off.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a systemctl that failed.
    pub fn disable(&self, unit: &str) -> Result<(), ProgramRunError> {
        self.run_checked(&["disable", unit])
    }

    /// Starts a unit.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a systemctl that failed.
    pub fn start(&self, unit: &str) -> Result<(), ProgramRunError> {
        self.run_checked(&["start", unit])
    }

    /// Stops a unit.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a systemctl that failed.
    pub fn stop(&self, unit: &str) -> Result<(), ProgramRunError> {
        self.run_checked(&["stop", unit])
    }

    /// Returns whether a unit starts at log in.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::UnexpectedOutput`] when systemctl printed no
    ///   state.
    /// * Any other [`ProgramRunError`] when systemctl failed to run.
    pub fn is_enabled(&self, unit: &str) -> Result<bool, ProgramRunError> {
        let output = self.run(&["is-enabled", unit])?;
        match output.stdout.lines().next().map(str::trim) {
            Some("enabled") => Ok(true),
            Some(state) if !state.is_empty() => Ok(false),
            _ => Err(ProgramRunError::UnexpectedOutput {
                program: self.program.clone(),
            }),
        }
    }

    fn run_checked(&self, arguments: &[&str]) -> Result<(), ProgramRunError> {
        self.run(arguments)?.into_success(&self.program)?;
        Ok(())
    }

    fn run(&self, arguments: &[&str]) -> Result<ProgramOutput, ProgramRunError> {
        let mut all: Vec<&OsStr> = vec![OsStr::new("--user")];
        all.extend(arguments.iter().map(OsStr::new));
        run_program(&self.program, &all, &[], SYSTEM_PROGRAM_TIMEOUT)
    }
}
