//! The lsof program of macOS: the processes that listen on a port, and
//! whether some process holds a file open.

use std::ffi::OsStr;
use std::path::Path;

use crate::constants::SYSTEM_PROGRAM_TIMEOUT;
use crate::errors::ProgramRunError;
use crate::system::program::run_program;

/// The exit code of an lsof that found no file to list.
const LSOF_NOTHING_FOUND_CODE: i32 = 1;

/// The driver of lsof.
#[derive(Debug, Clone)]
pub struct LsofOperator {
    program: String,
}

impl LsofOperator {
    /// Returns the driver of an lsof program.
    ///
    /// # Arguments
    ///
    /// * `program` - The program's name on the `PATH`, or its path.
    pub fn new(program: &str) -> Self {
        Self {
            program: program.to_owned(),
        }
    }

    /// Returns each process of a user that listens on a port of
    /// `127.0.0.1`, with its command's name.
    ///
    /// # Arguments
    ///
    /// * `user` - The user id whose processes are listed.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of an lsof that failed.
    pub fn listeners(&self, port: u16, user: u32) -> Result<Vec<(u32, String)>, ProgramRunError> {
        let address = format!("-iTCP@127.0.0.1:{port}");
        let user = user.to_string();
        let arguments = [
            OsStr::new("-nP"),
            OsStr::new("-a"),
            OsStr::new("-u"),
            OsStr::new(&user),
            OsStr::new(&address),
            OsStr::new("-sTCP:LISTEN"),
            OsStr::new("-Fpc"),
        ];
        let output = run_program(&self.program, &arguments, &[], SYSTEM_PROGRAM_TIMEOUT)?;
        if output.status.code() == Some(LSOF_NOTHING_FOUND_CODE) && output.stdout.is_empty() {
            return Ok(Vec::new());
        }
        let output = output.into_success(&self.program)?;
        Ok(listed_processes(&output.stdout))
    }

    /// Returns whether some process holds a file open. lsof exits 1 with
    /// no output for a file no process holds.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of an lsof that failed.
    pub fn is_open(&self, file: &Path) -> Result<bool, ProgramRunError> {
        let arguments = [OsStr::new("-t"), OsStr::new("--"), file.as_os_str()];
        let output = run_program(&self.program, &arguments, &[], SYSTEM_PROGRAM_TIMEOUT)?;
        if output.status.code() == Some(LSOF_NOTHING_FOUND_CODE) && output.stdout.is_empty() {
            return Ok(false);
        }
        output.into_success(&self.program)?;
        Ok(true)
    }
}

/// Returns the processes of lsof's field output `-Fpc`: a `p<id>` line
/// opens a process and the `c<command>` line after it names its command.
pub fn listed_processes(output: &str) -> Vec<(u32, String)> {
    let mut processes: Vec<(u32, String)> = Vec::new();
    for line in output.lines() {
        if let Some(process) = line.strip_prefix('p') {
            if let Ok(process) = process.parse() {
                processes.push((process, String::new()));
            }
        } else if let Some(command) = line.strip_prefix('c')
            && let Some(last) = processes.last_mut()
        {
            command.clone_into(&mut last.1);
        }
    }
    processes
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
    fn each_process_is_read_with_its_command() {
        let output = "p4242\ncgluono\nf7\np4343\ncother program\nf9\n";
        assert_eq!(
            listed_processes(output),
            vec![
                (4242, "gluono".to_owned()),
                (4343, "other program".to_owned())
            ]
        );
        assert!(listed_processes("").is_empty());
    }
}
