//! The icacls program of Windows: a file's access list.

use std::ffi::OsStr;
use std::path::Path;

use crate::constants::{SYSTEM_ICACLS_PROGRAM, SYSTEM_PROGRAM_TIMEOUT};
use crate::errors::ProgramRunError;
use crate::system::program::run_program;

/// Leaves a file to one account: removes every inherited entry of its access
/// list and grants the account full control alone.
///
/// # Arguments
///
/// * `account` - The account, as `DOMAIN\name` or `name`.
///
/// # Errors
///
/// * [`ProgramRunError::NotInstalled`] when icacls is not on the `PATH`.
/// * Any other [`ProgramRunError`] when icacls failed.
pub fn restrict_to_account(path: &Path, account: &str) -> Result<(), ProgramRunError> {
    let grant = format!("{account}:F");
    run_program(
        SYSTEM_ICACLS_PROGRAM,
        &[
            path.as_os_str(),
            OsStr::new("/inheritance:r"),
            OsStr::new("/grant:r"),
            OsStr::new(&grant),
        ],
        &[],
        SYSTEM_PROGRAM_TIMEOUT,
    )?
    .into_success(SYSTEM_ICACLS_PROGRAM)?;
    Ok(())
}
