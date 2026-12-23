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
/// * `account` - The account, as `DOMAIN\name` or `name`.
///
/// # Errors
///
/// * [`ProgramRunError::NotInstalled`] when icacls is not on the `PATH`.
/// * Any other [`ProgramRunError`] when icacls failed.
pub fn restrict_to_account(path: &Path, account: &str) -> Result<(), ProgramRunError> {
    let grant = format!("{account}:F");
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
