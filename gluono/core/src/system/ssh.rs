//! The system's OpenSSH client: a channel to a host's SFTP subsystem on the
//! pipes of `ssh -s`. The person's own keys, agent, `~/.ssh/config` and
//! `known_hosts` decide the connection.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::PathBuf;
use std::process::Stdio;

use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout};

use crate::constants::{SFTP_SSH_OPTIONS, SFTP_SUBSYSTEM, SYSTEM_SSH_PROGRAM};
use crate::errors::ProgramRunError;
use crate::platforms::hide_console_window;
use crate::system::program::program_command;

/// A program that speaks SFTP on its standard input and output, and its
/// arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SftpCommand {
    program: PathBuf,
    arguments: Vec<OsString>,
}

impl SftpCommand {
    /// Returns the command that opens a host's SFTP subsystem with `ssh` in
    /// batch mode, with no terminal and no forwarding.
    ///
    /// # Arguments
    ///
    /// * `host` - A host name, an address, or an alias of the person's
    ///   `~/.ssh/config`.
    /// * `user` - The account, or `None` for the one `ssh` picks.
    /// * `port` - The port, or `None` for the one `ssh` picks.
    pub fn ssh(host: &str, user: Option<&str>, port: Option<u16>) -> Self {
        let mut arguments: Vec<OsString> = vec!["-T".into(), "-x".into(), "-a".into()];
        for option in SFTP_SSH_OPTIONS {
            arguments.push("-o".into());
            arguments.push(option.into());
        }
        if let Some(user) = user {
            arguments.push("-l".into());
            arguments.push(user.into());
        }
        if let Some(port) = port {
            arguments.push("-p".into());
            arguments.push(port.to_string().into());
        }
        arguments.extend(["-s".into(), "--".into(), host.into(), SFTP_SUBSYSTEM.into()]);
        Self {
            program: PathBuf::from(SYSTEM_SSH_PROGRAM),
            arguments,
        }
    }

    /// Returns the command of a program that is an SFTP server itself, as
    /// OpenSSH's `sftp-server`.
    pub fn server(program: PathBuf, arguments: Vec<OsString>) -> Self {
        Self { program, arguments }
    }

    /// Returns the program's name or path.
    pub fn program(&self) -> &OsStr {
        self.program.as_os_str()
    }

    /// Returns the arguments.
    pub fn arguments(&self) -> &[OsString] {
        &self.arguments
    }

    /// Starts the program with its three standard streams piped. The
    /// program is killed when its [`SftpChannel`] is dropped.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when no such program is on the
    ///   `PATH`.
    /// * [`ProgramRunError::Start`] when it could not be started.
    pub fn start(&self) -> Result<SftpChannel, ProgramRunError> {
        let arguments: Vec<&OsStr> = self.arguments.iter().map(OsString::as_os_str).collect();
        let mut command = program_command(&self.program, &arguments, &[]);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        hide_console_window(&mut command);
        let mut command = tokio::process::Command::from(command);
        command.kill_on_drop(true);
        let name = self.program.display().to_string();
        let mut child = command.spawn().map_err(|source| match source.kind() {
            io::ErrorKind::NotFound => ProgramRunError::NotInstalled {
                program: name.clone(),
            },
            _ => ProgramRunError::Start {
                program: name.clone(),
                source,
            },
        })?;
        let pipe_missing = || ProgramRunError::Start {
            program: name.clone(),
            source: io::Error::other("a pipe of the program is missing"),
        };
        let input = child.stdin.take().ok_or_else(pipe_missing)?;
        let output = child.stdout.take().ok_or_else(pipe_missing)?;
        let errors = child.stderr.take().ok_or_else(pipe_missing)?;
        Ok(SftpChannel {
            child,
            input,
            output,
            errors,
        })
    }
}

/// The pipes of a running SFTP program.
#[derive(Debug)]
pub struct SftpChannel {
    /// The program, killed when it is dropped.
    pub child: Child,
    /// Its standard input, where requests go.
    pub input: ChildStdin,
    /// Its standard output, where replies come from.
    pub output: ChildStdout,
    /// Its standard error, where `ssh` names a failure to connect.
    pub errors: ChildStderr,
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

    fn texts(command: &SftpCommand) -> Vec<String> {
        command
            .arguments()
            .iter()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn the_ssh_command_runs_in_batch_mode_and_ends_with_the_host_and_the_subsystem() {
        let command = SftpCommand::ssh("nas", Some("backup"), Some(2222));
        assert_eq!(command.program(), "ssh");
        let arguments = texts(&command);
        assert!(arguments.contains(&"BatchMode=yes".to_owned()));
        let tail = ["-l", "backup", "-p", "2222", "-s", "--", "nas", "sftp"].map(String::from);
        assert!(arguments.ends_with(&tail), "{arguments:?}");
        let bare = texts(&SftpCommand::ssh("nas", None, None));
        assert!(!bare.contains(&"-l".to_owned()) && !bare.contains(&"-p".to_owned()));
        assert_eq!(bare[bare.len() - 4..], ["-s", "--", "nas", "sftp"]);
    }

    #[test]
    fn a_host_that_looks_like_an_option_stays_a_host() {
        let arguments = texts(&SftpCommand::ssh("-oProxyCommand=x", None, None));
        let separator = arguments.iter().position(|a| a == "--").unwrap();
        assert_eq!(arguments[separator + 1], "-oProxyCommand=x");
    }
}
