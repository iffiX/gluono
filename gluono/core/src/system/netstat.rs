//! The netstat program of Windows: the processes that listen on a port.

use std::ffi::OsStr;

use crate::constants::SYSTEM_PROGRAM_TIMEOUT;
use crate::errors::ProgramRunError;
use crate::system::program::run_program;

/// The driver of netstat.
#[derive(Debug, Clone)]
pub struct NetstatOperator {
    program: String,
}

impl NetstatOperator {
    /// Returns the driver of a netstat program.
    ///
    /// # Arguments
    ///
    /// * `program` - The program's name on the `PATH`, or its path.
    pub fn new(program: &str) -> Self {
        Self {
            program: program.to_owned(),
        }
    }

    /// Returns the ids of the processes that listen on a port of
    /// `127.0.0.1`.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a netstat that failed.
    pub fn listeners(&self, port: u16) -> Result<Vec<u32>, ProgramRunError> {
        let arguments = [OsStr::new("-ano"), OsStr::new("-p"), OsStr::new("TCP")];
        let output = run_program(&self.program, &arguments, &[], SYSTEM_PROGRAM_TIMEOUT)?
            .into_success(&self.program)?;
        Ok(loopback_listeners(&output.stdout, port))
    }
}

/// Returns the process ids of `netstat -ano -p TCP`'s lines that listen on
/// `127.0.0.1:<port>`. A listening line has the foreign address `0.0.0.0:0`;
/// its state's word is the system language's and is not read.
pub fn loopback_listeners(output: &str, port: u16) -> Vec<u32> {
    let local = format!("127.0.0.1:{port}");
    output
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            match fields.as_slice() {
                [protocol, address, foreign, .., process]
                    if protocol.eq_ignore_ascii_case("TCP")
                        && *address == local
                        && *foreign == "0.0.0.0:0" =>
                {
                    process.parse().ok()
                }
                _ => None,
            }
        })
        .collect()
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
    fn the_listeners_of_the_loopback_port_are_read_in_any_language() {
        let output = "\r
Active Connections\r
\r
  Proto  Local Address          Foreign Address        State           PID\r
  TCP    0.0.0.0:135            0.0.0.0:0              LISTENING       1016\r
  TCP    127.0.0.1:23245        0.0.0.0:0              ABH\u{d6}REN         5212\r
  TCP    127.0.0.1:23245        127.0.0.1:50123        ESTABLISHED     5212\r
  TCP    127.0.0.1:50123        127.0.0.1:23245        ESTABLISHED     7777\r
  TCP    127.0.0.1:23246        0.0.0.0:0              LISTENING       6000\r
  TCP    192.168.1.5:23245      0.0.0.0:0              LISTENING       6001\r
";
        assert_eq!(loopback_listeners(output, 23245), vec![5212]);
        assert_eq!(loopback_listeners(output, 23246), vec![6000]);
        assert!(loopback_listeners(output, 1).is_empty());
    }
}
