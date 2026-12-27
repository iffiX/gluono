//! Windows PowerShell's queries: a process's program and the security
//! identifier of its owner.

use std::ffi::OsStr;

use crate::constants::SYSTEM_POWERSHELL_QUERY_TIMEOUT;
use crate::errors::ProgramRunError;
use crate::system::program::run_program;
use crate::system::whoami::is_sid;

/// A process of Windows: the file name of its program and the security
/// identifier of its owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsProcess {
    /// The file name of its program, as `gluono.exe`.
    pub image_name: String,
    /// Its owner's security identifier, or `None` when this account may not
    /// read it.
    pub owner_sid: Option<String>,
}

/// The driver of Windows PowerShell's queries.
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

    /// Returns a process's program and owner, or `None` when no process has
    /// that id.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a PowerShell that failed.
    pub fn process(&self, process: u32) -> Result<Option<WindowsProcess>, ProgramRunError> {
        let command = process_query(process);
        let arguments = [
            OsStr::new("-NoProfile"),
            OsStr::new("-NonInteractive"),
            OsStr::new("-Command"),
            OsStr::new(&command),
        ];
        let output = run_program(
            &self.program,
            &arguments,
            &[],
            SYSTEM_POWERSHELL_QUERY_TIMEOUT,
        )?
        .into_success(&self.program)?;
        Ok(process_line(&output.stdout))
    }
}

/// Returns the PowerShell command that prints a process's program and its
/// owner's security identifier, `<program>|<SID>`, or nothing when no
/// process has that id. The identifier is empty when this account may not
/// read it.
pub fn process_query(process: u32) -> String {
    format!(
        "$ErrorActionPreference = 'Stop'; \
         $p = Get-CimInstance Win32_Process -Filter 'ProcessId = {process}'; \
         if ($p) {{ $p.Name + '|' + (Invoke-CimMethod -InputObject $p -MethodName GetOwnerSid).Sid }}"
    )
}

/// Returns the process of [`process_query`]'s line, or `None` when it
/// printed none.
pub fn process_line(output: &str) -> Option<WindowsProcess> {
    let line = output.lines().find(|line| line.contains('|'))?;
    let (image_name, owner_sid) = line.trim().split_once('|')?;
    if image_name.is_empty() {
        return None;
    }
    Some(WindowsProcess {
        image_name: image_name.to_owned(),
        owner_sid: is_sid(owner_sid).then(|| owner_sid.to_owned()),
    })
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
    fn the_query_names_the_process_by_its_id() {
        let query = process_query(4242);
        assert!(query.contains("-Filter 'ProcessId = 4242'"), "{query}");
        assert!(query.contains("GetOwnerSid"), "{query}");
    }

    #[test]
    fn a_line_gives_the_program_and_its_owner() {
        assert_eq!(
            process_line("gluono.exe|S-1-5-21-1-2-3-1001\r\n"),
            Some(WindowsProcess {
                image_name: "gluono.exe".to_owned(),
                owner_sid: Some("S-1-5-21-1-2-3-1001".to_owned()),
            })
        );
        assert_eq!(
            process_line("gluonow.exe|\r\n"),
            Some(WindowsProcess {
                image_name: "gluonow.exe".to_owned(),
                owner_sid: None,
            })
        );
        assert_eq!(process_line(""), None);
        assert_eq!(process_line("|S-1-5-18"), None);
    }
}
