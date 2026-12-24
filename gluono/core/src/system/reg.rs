//! The reg program of Windows: one value of a key of the registry.

use std::ffi::OsStr;

use crate::constants::SYSTEM_PROGRAM_TIMEOUT;
use crate::errors::ProgramRunError;
use crate::system::program::{ProgramOutput, run_program};

/// The driver of reg.
#[derive(Debug, Clone)]
pub struct RegOperator {
    program: String,
}

impl RegOperator {
    /// Returns the driver of a reg program.
    ///
    /// # Arguments
    ///
    /// * `program` - The program's name on the `PATH`, or its path.
    pub fn new(program: &str) -> Self {
        Self {
            program: program.to_owned(),
        }
    }

    /// Returns the data of a value as `reg query` prints it, or `None` when
    /// the key has no value of that name.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a reg that failed to run.
    pub fn query(&self, key: &str, name: &str) -> Result<Option<String>, ProgramRunError> {
        let output = self.run(&["query", key, "/v", name])?;
        if !output.status.success() {
            return Ok(None);
        }
        Ok(value_data(&output.stdout, name))
    }

    /// Writes a value of the kind `REG_SZ` or `REG_BINARY`, or replaces it.
    ///
    /// # Arguments
    ///
    /// * `kind` - `REG_SZ` or `REG_BINARY`.
    /// * `data` - The text, or the bytes as hexadecimal digits.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a reg that failed.
    pub fn set(
        &self,
        key: &str,
        name: &str,
        kind: &str,
        data: &str,
    ) -> Result<(), ProgramRunError> {
        self.run(&["add", key, "/v", name, "/t", kind, "/d", data, "/f"])?
            .into_success(&self.program)?;
        Ok(())
    }

    /// Deletes a value. A key with no value of that name is left as it is.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a reg that failed.
    pub fn remove(&self, key: &str, name: &str) -> Result<(), ProgramRunError> {
        if self.query(key, name)?.is_none() {
            return Ok(());
        }
        self.run(&["delete", key, "/v", name, "/f"])?
            .into_success(&self.program)?;
        Ok(())
    }

    fn run(&self, arguments: &[&str]) -> Result<ProgramOutput, ProgramRunError> {
        let arguments: Vec<&OsStr> = arguments.iter().map(OsStr::new).collect();
        run_program(&self.program, &arguments, &[], SYSTEM_PROGRAM_TIMEOUT)
    }
}

/// Returns the data of a value from `reg query`'s output, the text after
/// the value's name and its kind on the value's line.
fn value_data(output: &str, name: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let mut words = line.trim_start().splitn(2, "    ");
        if !words.next()?.eq_ignore_ascii_case(name) {
            return None;
        }
        let rest = words.next()?.trim_start();
        let (_, data) = rest.split_once("    ")?;
        Some(data.trim().to_owned())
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
    fn a_value_s_data_is_read_from_its_line() {
        let output = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\r\n    \
                      Gluono    REG_SZ    \"C:\\Users\\样例\\Gluono\\gluonow.exe\" serve\r\n\r\n";
        assert_eq!(
            value_data(output, "Gluono").unwrap(),
            "\"C:\\Users\\样例\\Gluono\\gluonow.exe\" serve"
        );
        assert_eq!(value_data(output, "Other"), None);
        let binary = "    Gluono    REG_BINARY    030000000000000000000000\r\n";
        assert_eq!(
            value_data(binary, "Gluono").unwrap(),
            "030000000000000000000000"
        );
    }
}
