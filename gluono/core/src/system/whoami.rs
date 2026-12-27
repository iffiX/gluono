//! The whoami program of Windows: the security identifier of the account
//! of this process's own token.

use std::ffi::OsStr;

use crate::constants::SYSTEM_PROGRAM_TIMEOUT;
use crate::errors::ProgramRunError;
use crate::system::program::run_program;

/// The driver of whoami.
#[derive(Debug, Clone)]
pub struct WhoamiOperator {
    program: String,
}

impl WhoamiOperator {
    /// Returns the driver of a whoami program.
    ///
    /// # Arguments
    ///
    /// * `program` - The program's name on the `PATH`, or its path.
    pub fn new(program: &str) -> Self {
        Self {
            program: program.to_owned(),
        }
    }

    /// Returns the security identifier of this process's account, as
    /// `S-1-5-21-…`, which whoami reads from the process's token.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::UnexpectedOutput`] when whoami printed no
    ///   security identifier.
    /// * Any other [`ProgramRunError`] when whoami failed.
    pub fn account_sid(&self) -> Result<String, ProgramRunError> {
        let arguments = [
            OsStr::new("/user"),
            OsStr::new("/fo"),
            OsStr::new("csv"),
            OsStr::new("/nh"),
        ];
        let output = run_program(&self.program, &arguments, &[], SYSTEM_PROGRAM_TIMEOUT)?
            .into_success(&self.program)?;
        user_line_sid(&output.stdout).ok_or_else(|| ProgramRunError::UnexpectedOutput {
            program: self.program.clone(),
        })
    }
}

/// Returns the security identifier of `whoami /user /fo csv /nh`'s line,
/// `"<domain>\<name>","S-1-…"`: its last field, when it is one.
pub fn user_line_sid(output: &str) -> Option<String> {
    let line = output.lines().find(|line| !line.trim().is_empty())?;
    let (_, last) = line.trim_end().rsplit_once(',')?;
    let sid = last.strip_prefix('"')?.strip_suffix('"')?;
    is_sid(sid).then(|| sid.to_owned())
}

/// Returns whether a text is a security identifier: `S-1-`, then numbers
/// parted by dashes.
pub fn is_sid(text: &str) -> bool {
    text.strip_prefix("S-1-").is_some_and(|rest| {
        rest.split('-')
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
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
    fn the_sid_is_the_line_s_last_field() {
        let output = "\"sample-pc\\sample\",\"S-1-5-21-111-222-333-1000\"\r\n";
        assert_eq!(
            user_line_sid(output).as_deref(),
            Some("S-1-5-21-111-222-333-1000")
        );
        let comma_in_name = "\r\n\"sample-pc\\a,b\",\"S-1-5-21-1-2-3-1001\"\r\n";
        assert_eq!(
            user_line_sid(comma_in_name).as_deref(),
            Some("S-1-5-21-1-2-3-1001")
        );
    }

    #[test]
    fn a_line_with_no_sid_has_none() {
        assert_eq!(user_line_sid(""), None);
        assert_eq!(user_line_sid("\"sample-pc\\sample\"\r\n"), None);
        assert_eq!(
            user_line_sid("\"sample-pc\\sample\",\"WORKGROUP\\sample\""),
            None
        );
        assert_eq!(user_line_sid("\"a\",\"S-1-5-21-\""), None);
        assert_eq!(user_line_sid("\"a\",\"S-1-5-21-x\""), None);
    }

    #[test]
    fn a_sid_is_numbers_after_s_1() {
        assert!(is_sid("S-1-5-18"));
        assert!(is_sid("S-1-5-32-544"));
        assert!(!is_sid("S-1-"));
        assert!(!is_sid("S-2-5"));
        assert!(!is_sid("sample"));
        assert!(!is_sid("S-1-5-21-1:F"));
    }
}
