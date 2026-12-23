//! Runs a program with a timeout and collects its standard output.

use std::ffi::OsStr;
use std::io::{self, Read};
use std::process::{Child, ChildStdout, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::constants::SYSTEM_WAIT_STEP_MAX;
use crate::errors::ProgramRunError;

/// Runs a program to its exit, and stops it when it runs past its timeout.
/// Its standard input is empty and its standard error is discarded.
///
/// # Arguments
///
/// * `program` - The program's name, looked up on the `PATH`.
/// * `environment` - Variables set for the program on top of this process's.
///
/// # Errors
///
/// * [`ProgramRunError::NotInstalled`] when no such program is on the `PATH`.
/// * [`ProgramRunError::Start`] when it could not be started.
/// * [`ProgramRunError::Wait`] when its exit or its output could not be read.
/// * [`ProgramRunError::TimedOut`] when it ran past `timeout`.
pub(crate) fn run_program(
    program: &str,
    arguments: &[&OsStr],
    environment: &[(&str, &OsStr)],
    timeout: Duration,
) -> Result<ProgramOutput, ProgramRunError> {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for (name, value) in environment {
        command.env(name, value);
    }
    let mut child = command.spawn().map_err(|source| match source.kind() {
        io::ErrorKind::NotFound => ProgramRunError::NotInstalled {
            program: program.to_owned(),
        },
        _ => ProgramRunError::Start {
            program: program.to_owned(),
            source,
        },
    })?;
    let stdout = child.stdout.take();
    let (waited, read) = thread::scope(|scope| {
        let reader = scope.spawn(move || read_pipe(stdout));
        let waited = wait_with_timeout(&mut child, timeout);
        if !matches!(waited, Ok(Some(_))) {
            // A killed program closes its output, and the reader then returns.
            let _ = child.kill();
            let _ = child.wait();
        }
        let read = reader
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("the output reader stopped")));
        (waited, read)
    });
    let wait_error = |source| ProgramRunError::Wait {
        program: program.to_owned(),
        source,
    };
    let status = waited
        .map_err(wait_error)?
        .ok_or_else(|| ProgramRunError::TimedOut {
            program: program.to_owned(),
        })?;
    let stdout = read.map_err(wait_error)?;
    Ok(ProgramOutput {
        status,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
    })
}

/// Runs a program on this process's terminal to its exit, and stops it when
/// it runs past its timeout. The person reads its output and answers its
/// prompts.
///
/// # Arguments
///
/// * `program` - The program's name, looked up on the `PATH`.
///
/// # Errors
///
/// * [`ProgramRunError::NotInstalled`] when no such program is on the `PATH`.
/// * [`ProgramRunError::Start`] when it could not be started.
/// * [`ProgramRunError::Wait`] when its exit could not be read.
/// * [`ProgramRunError::TimedOut`] when it ran past `timeout`.
/// * [`ProgramRunError::Failed`] when it exited with a failure status.
pub(crate) fn run_attached(
    program: &str,
    arguments: &[&OsStr],
    timeout: Duration,
) -> Result<(), ProgramRunError> {
    let mut child = Command::new(program)
        .args(arguments)
        .spawn()
        .map_err(|source| match source.kind() {
            io::ErrorKind::NotFound => ProgramRunError::NotInstalled {
                program: program.to_owned(),
            },
            _ => ProgramRunError::Start {
                program: program.to_owned(),
                source,
            },
        })?;
    let waited = wait_with_timeout(&mut child, timeout);
    if !matches!(waited, Ok(Some(_))) {
        // The timeout's error is the one returned.
        let _ = child.kill();
        let _ = child.wait();
    }
    let status = waited
        .map_err(|source| ProgramRunError::Wait {
            program: program.to_owned(),
            source,
        })?
        .ok_or_else(|| ProgramRunError::TimedOut {
            program: program.to_owned(),
        })?;
    if status.success() {
        Ok(())
    } else {
        Err(ProgramRunError::Failed {
            program: program.to_owned(),
            code: status.code(),
        })
    }
}

/// Returns the program's exit status, or `None` when it ran past the timeout.
fn wait_with_timeout(child: &mut Child, timeout: Duration) -> io::Result<Option<ExitStatus>> {
    let started = Instant::now();
    let mut pause = Duration::from_millis(1);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        let Some(left) = timeout.checked_sub(started.elapsed()) else {
            return Ok(None);
        };
        if left.is_zero() {
            return Ok(None);
        }
        thread::sleep(pause.min(left));
        pause = pause.saturating_mul(2).min(SYSTEM_WAIT_STEP_MAX);
    }
}

/// Reads a pipe to its end.
fn read_pipe(pipe: Option<ChildStdout>) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    if let Some(mut pipe) = pipe {
        pipe.read_to_end(&mut bytes)?;
    }
    Ok(bytes)
}

/// What a program that ran to its exit left.
#[derive(Debug)]
pub(crate) struct ProgramOutput {
    /// The exit status.
    pub(crate) status: ExitStatus,
    /// The standard output, with invalid UTF-8 replaced.
    pub(crate) stdout: String,
}

impl ProgramOutput {
    /// Returns the output when the program exited with success.
    ///
    /// # Errors
    ///
    /// Returns [`ProgramRunError::Failed`] with the exit code otherwise.
    pub(crate) fn into_success(self, program: &str) -> Result<Self, ProgramRunError> {
        if self.status.success() {
            Ok(self)
        } else {
            Err(ProgramRunError::Failed {
                program: program.to_owned(),
                code: self.status.code(),
            })
        }
    }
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

    const SLEEP_VARIABLE: &str = "GLUONO_TEST_SLEEP_SECONDS";

    /// Sleeps for the seconds the variable names. The tests below start this
    /// test binary as a program that runs long.
    #[test]
    fn sleeper() {
        if let Some(seconds) = std::env::var_os(SLEEP_VARIABLE) {
            let seconds: u64 = seconds.to_str().unwrap().parse().unwrap();
            thread::sleep(Duration::from_secs(seconds));
        }
    }

    fn this_test_binary() -> String {
        std::env::current_exe()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn a_program_past_its_timeout_is_stopped() {
        let started = Instant::now();
        let error = run_program(
            &this_test_binary(),
            &[
                OsStr::new("--exact"),
                OsStr::new("system::program::tests::sleeper"),
            ],
            &[(SLEEP_VARIABLE, OsStr::new("60"))],
            Duration::from_millis(300),
        )
        .unwrap_err();
        assert!(
            matches!(error, ProgramRunError::TimedOut { .. }),
            "{error:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(30));
    }

    #[test]
    fn a_program_that_exits_returns_its_output() {
        let output = run_program(
            &this_test_binary(),
            &[
                OsStr::new("--exact"),
                OsStr::new("system::program::tests::sleeper"),
            ],
            &[],
            Duration::from_secs(60),
        )
        .unwrap();
        assert!(output.status.success());
        assert!(output.stdout.contains("1 passed"), "{}", output.stdout);
    }

    #[test]
    fn a_missing_program_is_not_installed() {
        let error = run_program(
            "gluono-test-no-such-program",
            &[],
            &[],
            Duration::from_secs(5),
        )
        .unwrap_err();
        assert!(
            matches!(error, ProgramRunError::NotInstalled { .. }),
            "{error:?}"
        );
    }
}
