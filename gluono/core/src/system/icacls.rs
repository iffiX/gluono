//! The icacls program of Windows: a file's access list.

use std::ffi::OsStr;
use std::path::Path;

use crate::constants::{SYSTEM_ICACLS_PROGRAM, SYSTEM_ICACLS_REMOVED_SIDS, SYSTEM_PROGRAM_TIMEOUT};
use crate::errors::ProgramRunError;
use crate::system::program::run_program;

/// Leaves a file to one account: removes every inherited entry of its access
/// list and the explicit entries of SYSTEM and Administrators, and grants the
/// account full control. A new file gets those explicit entries from the
/// process that created it.
///
/// # Arguments
///
/// * `account_sid` - The account's security identifier, as `S-1-5-21-…`.
///
/// # Errors
///
/// * [`ProgramRunError::NotInstalled`] when icacls is not on the `PATH`.
/// * Any other [`ProgramRunError`] when icacls failed.
pub fn restrict_to_account(path: &Path, account_sid: &str) -> Result<(), ProgramRunError> {
    let grant = grant_argument(account_sid);
    let mut arguments = vec![
        path.as_os_str(),
        OsStr::new("/inheritance:r"),
        OsStr::new("/grant:r"),
        OsStr::new(&grant),
        OsStr::new("/remove:g"),
    ];
    arguments.extend(SYSTEM_ICACLS_REMOVED_SIDS.iter().map(OsStr::new));
    run_program(
        SYSTEM_ICACLS_PROGRAM,
        &arguments,
        &[],
        SYSTEM_PROGRAM_TIMEOUT,
    )?
    .into_success(SYSTEM_ICACLS_PROGRAM)?;
    Ok(())
}

/// Returns icacls's grant of full control to an account named by its
/// security identifier, `*S-1-…:F`.
pub fn grant_argument(account_sid: &str) -> String {
    format!("*{account_sid}:F")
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
    fn the_account_is_granted_by_its_sid() {
        assert_eq!(
            grant_argument("S-1-5-21-111-222-333-1000"),
            "*S-1-5-21-111-222-333-1000:F"
        );
    }
}
