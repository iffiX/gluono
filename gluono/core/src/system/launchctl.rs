//! The launchctl program of macOS, on the account's GUI domain, and the id
//! program that names the account's user id.

use std::ffi::OsStr;
use std::path::Path;

use crate::constants::SYSTEM_PROGRAM_TIMEOUT;
use crate::errors::ProgramRunError;
use crate::system::program::{ProgramOutput, run_program};

/// The driver of launchctl.
#[derive(Debug, Clone)]
pub struct LaunchctlOperator {
    program: String,
    id_program: String,
}

impl LaunchctlOperator {
    /// Returns the driver of a launchctl program.
    ///
    /// # Arguments
    ///
    /// * `program` - launchctl's name on the `PATH`, or its path.
    /// * `id_program` - id's name on the `PATH`, or its path.
    pub fn new(program: &str, id_program: &str) -> Self {
        Self {
            program: program.to_owned(),
            id_program: id_program.to_owned(),
        }
    }

    /// Returns the account's GUI domain, `gui/<uid>`.
    ///
    /// # Errors
    ///
    /// The errors of [`LaunchctlOperator::user_id`].
    pub fn gui_domain(&self) -> Result<String, ProgramRunError> {
        Ok(format!("gui/{}", self.user_id()?))
    }

    /// Returns the account's user id, as `id -u` prints it.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::UnexpectedOutput`] when id printed no number.
    /// * Any other [`ProgramRunError`] when id failed.
    pub fn user_id(&self) -> Result<u32, ProgramRunError> {
        let output = run_program(
            &self.id_program,
            &[OsStr::new("-u")],
            &[],
            SYSTEM_PROGRAM_TIMEOUT,
        )?
        .into_success(&self.id_program)?;
        output
            .stdout
            .trim()
            .parse()
            .map_err(|_| ProgramRunError::UnexpectedOutput {
                program: self.id_program.clone(),
            })
    }

    /// Returns whether launchd has a domain or a service, as `gui/501` or
    /// `gui/501/<label>` names it.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a launchctl that failed to run.
    pub fn has(&self, target: &str) -> Result<bool, ProgramRunError> {
        Ok(self.run(&["print", target])?.status.success())
    }

    /// Returns whether a service of a domain is disabled.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a launchctl that failed.
    pub fn is_disabled(&self, domain: &str, label: &str) -> Result<bool, ProgramRunError> {
        let output = self
            .run(&["print-disabled", domain])?
            .into_success(&self.program)?;
        let quoted = format!("\"{label}\"");
        Ok(output.stdout.lines().any(|line| {
            let line = line.trim();
            line.starts_with(&quoted) && (line.ends_with("disabled") || line.ends_with("true"))
        }))
    }

    /// Loads a LaunchAgent's file into a domain. A file with `RunAtLoad`
    /// starts its service.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a launchctl that failed.
    pub fn bootstrap(&self, domain: &str, plist: &Path) -> Result<(), ProgramRunError> {
        let arguments = [
            OsStr::new("bootstrap"),
            OsStr::new(domain),
            plist.as_os_str(),
        ];
        run_program(&self.program, &arguments, &[], SYSTEM_PROGRAM_TIMEOUT)?
            .into_success(&self.program)?;
        Ok(())
    }

    /// Stops a service and unloads it from its domain.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a launchctl that failed.
    pub fn bootout(&self, service: &str) -> Result<(), ProgramRunError> {
        self.run_checked(&["bootout", service])
    }

    /// Starts a loaded service that does not run.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a launchctl that failed.
    pub fn kickstart(&self, service: &str) -> Result<(), ProgramRunError> {
        self.run_checked(&["kickstart", service])
    }

    /// Lets launchd load a service again.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a launchctl that failed.
    pub fn enable(&self, service: &str) -> Result<(), ProgramRunError> {
        self.run_checked(&["enable", service])
    }

    /// Keeps launchd from loading a service at log in.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a launchctl that failed.
    pub fn disable(&self, service: &str) -> Result<(), ProgramRunError> {
        self.run_checked(&["disable", service])
    }

    fn run_checked(&self, arguments: &[&str]) -> Result<(), ProgramRunError> {
        self.run(arguments)?.into_success(&self.program)?;
        Ok(())
    }

    fn run(&self, arguments: &[&str]) -> Result<ProgramOutput, ProgramRunError> {
        let arguments: Vec<&OsStr> = arguments.iter().map(OsStr::new).collect();
        run_program(&self.program, &arguments, &[], SYSTEM_PROGRAM_TIMEOUT)
    }
}
