//! The tasklist program of Windows: a process's program.

use std::ffi::OsStr;

use crate::constants::SYSTEM_PROGRAM_TIMEOUT;
use crate::errors::ProgramRunError;
use crate::system::program::run_program;

/// The driver of tasklist.
#[derive(Debug, Clone)]
pub struct TasklistOperator {
    program: String,
}

impl TasklistOperator {
    /// Returns the driver of a tasklist program.
    ///
    /// # Arguments
    ///
    /// * `program` - The program's name on the `PATH`, or its path.
    pub fn new(program: &str) -> Self {
        Self {
            program: program.to_owned(),
        }
    }

    /// Returns the file name of a process's program, as `gluono.exe`, or
    /// `None` when no process of the account has that id.
    ///
    /// # Arguments
    ///
    /// * `account` - The account whose process it is, as `DOMAIN\name`.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a tasklist that failed.
    pub fn image_name(
        &self,
        process: u32,
        account: &str,
    ) -> Result<Option<String>, ProgramRunError> {
        let filter = format!("PID eq {process}");
        let user_filter = format!("USERNAME eq {account}");
        let arguments = [
            OsStr::new("/FI"),
            OsStr::new(&filter),
            OsStr::new("/FI"),
            OsStr::new(&user_filter),
            OsStr::new("/FO"),
            OsStr::new("CSV"),
            OsStr::new("/NH"),
        ];
        let output = run_program(&self.program, &arguments, &[], SYSTEM_PROGRAM_TIMEOUT)?
            .into_success(&self.program)?;
        Ok(first_image_name(&output.stdout))
    }
}

/// Returns the first field of `tasklist /FO CSV /NH`'s first line of a
/// process, or `None` for its line of no process, which has no quotes.
pub fn first_image_name(output: &str) -> Option<String> {
    let line = output.lines().find(|line| line.starts_with('"'))?;
    let rest = line.strip_prefix('"')?;
    let end = rest.find('"')?;
    rest.get(..end).map(str::to_owned)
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
    fn the_image_name_is_the_first_field_and_no_process_is_none() {
        let output = "\r\n\"gluono.exe\",\"5212\",\"Console\",\"1\",\"12,345 K\"\r\n";
        assert_eq!(first_image_name(output).as_deref(), Some("gluono.exe"));
        let none = "INFO: No tasks are running which match the specified criteria.\r\n";
        assert_eq!(first_image_name(none), None);
    }
}
