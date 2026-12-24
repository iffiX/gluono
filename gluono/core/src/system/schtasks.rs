//! The schtasks program of Windows: one task of the Task Scheduler.

use std::ffi::OsStr;
use std::path::Path;

use crate::constants::SYSTEM_PROGRAM_TIMEOUT;
use crate::errors::ProgramRunError;
use crate::system::program::{ProgramOutput, run_program};

/// The driver of schtasks.
#[derive(Debug, Clone)]
pub struct SchtasksOperator {
    program: String,
}

impl SchtasksOperator {
    /// Returns the driver of a schtasks program.
    ///
    /// # Arguments
    ///
    /// * `program` - The program's name on the `PATH`, or its path.
    pub fn new(program: &str) -> Self {
        Self {
            program: program.to_owned(),
        }
    }

    /// Creates a task from a file of the Task Scheduler's XML, or replaces
    /// the task of that name.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a schtasks that failed.
    pub fn create(&self, name: &str, xml: &Path) -> Result<(), ProgramRunError> {
        let arguments = [
            OsStr::new("/Create"),
            OsStr::new("/TN"),
            OsStr::new(name),
            OsStr::new("/XML"),
            xml.as_os_str(),
            OsStr::new("/F"),
        ];
        run_program(&self.program, &arguments, &[], SYSTEM_PROGRAM_TIMEOUT)?
            .into_success(&self.program)?;
        Ok(())
    }

    /// Returns a task's XML, or `None` when schtasks finds no task of that
    /// name.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a schtasks that failed to run.
    pub fn query_xml(&self, name: &str) -> Result<Option<String>, ProgramRunError> {
        let output = self.run(&["/Query", "/TN", name, "/XML"])?;
        if !output.status.success() {
            return Ok(None);
        }
        // An output in UTF-16 reads as ASCII once its zero bytes are gone.
        Ok(Some(output.stdout.replace('\0', "")))
    }

    /// Starts a task now.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a schtasks that failed.
    pub fn run_now(&self, name: &str) -> Result<(), ProgramRunError> {
        self.run_checked(&["/Run", "/TN", name])
    }

    /// Stops a task's running instance.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a schtasks that failed.
    pub fn end(&self, name: &str) -> Result<(), ProgramRunError> {
        self.run_checked(&["/End", "/TN", name])
    }

    /// Enables or disables a task.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a schtasks that failed.
    pub fn change_enabled(&self, name: &str, is_enabled: bool) -> Result<(), ProgramRunError> {
        let switch = if is_enabled { "/ENABLE" } else { "/DISABLE" };
        self.run_checked(&["/Change", "/TN", name, switch])
    }

    /// Deletes a task.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a schtasks that failed.
    pub fn remove(&self, name: &str) -> Result<(), ProgramRunError> {
        self.run_checked(&["/Delete", "/TN", name, "/F"])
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

/// Returns whether a task's XML disables the task in its settings.
pub fn is_task_disabled(xml: &str) -> bool {
    let Some(start) = xml.find("<Settings>") else {
        return false;
    };
    let settings = xml.get(start..).unwrap_or_default();
    let settings = settings
        .find("</Settings>")
        .and_then(|end| settings.get(..end))
        .unwrap_or(settings);
    settings.contains("<Enabled>false</Enabled>")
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
    fn a_disabled_task_is_read_from_its_settings_alone() {
        let enabled = "<Task><Triggers><LogonTrigger><Enabled>false</Enabled></LogonTrigger>\
                       </Triggers><Settings><Hidden>false</Hidden></Settings></Task>";
        let disabled = "<Task><Settings>\r\n  <Enabled>false</Enabled>\r\n</Settings></Task>";
        assert!(!is_task_disabled(enabled));
        assert!(is_task_disabled(disabled));
        assert!(!is_task_disabled("no xml"));
    }
}
