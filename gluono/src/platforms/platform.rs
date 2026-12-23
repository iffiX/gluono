//! The interface each system's platform implements.

use std::fs::File;
use std::io;
use std::path::Path;

use crate::errors::Refusal;
use crate::platforms::Roots;

/// What differs between Linux, macOS and Windows.
pub trait Platform {
    /// Returns the roots of an installed Gluono on this system.
    ///
    /// # Errors
    ///
    /// Returns a [`Refusal`] with the code `home_unknown` when the environment
    /// places no home directory.
    fn roots(&self) -> Result<Roots, Refusal>;

    /// Creates a new file that only this account reads and writes. The
    /// restriction is in place before the first byte is written.
    ///
    /// # Errors
    ///
    /// Returns the [`io::Error`] of the creation, with the kind
    /// `AlreadyExists` when the path exists, or of the restriction.
    fn create_owner_only(&self, path: &Path) -> io::Result<File>;
}
