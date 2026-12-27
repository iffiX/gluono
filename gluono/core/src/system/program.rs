//! Runs a program with a timeout and collects its standard output.

use std::ffi::OsStr;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crate::constants::{ENV_GIT_LOCAL_VARIABLES, SYSTEM_OUTPUT_READ_BYTES, SYSTEM_WAIT_STEP_MAX};
use crate::errors::ProgramRunError;
use crate::platforms::{end_process_tree, hide_console_window, lead_own_process_group};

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
    let mut command = program_command(program, arguments, environment);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    hide_console_window(&mut command);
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

/// Runs a program to its exit, and stops it when it runs past its timeout.
/// Its standard input is empty and its standard error is discarded. Each
/// field of its standard output is passed to a callback as it arrives.
///
/// # Arguments
///
/// * `program` - The program's name, looked up on the `PATH`.
/// * `environment` - Variables set for the program on top of this process's.
/// * `separator` - The byte that ends a field. The last field may lack it.
/// * `on_field` - Called on another thread with each field, without its
///   separator and with invalid UTF-8 replaced, in the order of the output.
///
/// # Errors
///
/// * [`ProgramRunError::NotInstalled`] when no such program is on the `PATH`.
/// * [`ProgramRunError::Start`] when it could not be started.
/// * [`ProgramRunError::Wait`] when its exit or its output could not be read.
/// * [`ProgramRunError::TimedOut`] when it ran past `timeout`.
pub(crate) fn run_program_fields(
    program: &str,
    arguments: &[&OsStr],
    environment: &[(&str, &OsStr)],
    timeout: Duration,
    separator: u8,
    on_field: &mut (dyn FnMut(&str) + Send),
) -> Result<ExitStatus, ProgramRunError> {
    let mut command = program_command(program, arguments, environment);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    hide_console_window(&mut command);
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
        let reader = scope.spawn(move || read_fields(stdout, separator, on_field));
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
    read.map_err(wait_error)?;
    Ok(status)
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
    let mut child =
        program_command(program, arguments, &[])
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

/// Runs a program to its exit with bytes on its standard input, and stops
/// it when it runs past its timeout. Both of its outputs are kept, the
/// standard output as bytes.
///
/// # Arguments
///
/// * `program` - The program's name, looked up on the `PATH`.
/// * `environment` - Variables set for the program on top of this process's.
/// * `input` - The bytes written to its standard input, which is then closed.
/// * `timeout` - How long it runs before it is stopped, or `None` for no
///   limit.
///
/// # Errors
///
/// * [`ProgramRunError::NotInstalled`] when no such program is on the `PATH`.
/// * [`ProgramRunError::Start`] when it could not be started.
/// * [`ProgramRunError::Wait`] when its exit or its output could not be read.
/// * [`ProgramRunError::TimedOut`] when it ran past `timeout`.
pub(crate) fn run_program_with_input(
    program: &str,
    arguments: &[&OsStr],
    environment: &[(&str, &OsStr)],
    input: &[u8],
    timeout: Option<Duration>,
) -> Result<ProgramBytesOutput, ProgramRunError> {
    let command = program_command(program, arguments, environment);
    let mut child = spawn_piped(program, command, Stdio::piped())?;
    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (waited, stdout, stderr) = thread::scope(|scope| {
        // A program that exits early closes its input, and the writer then returns.
        let writer = scope.spawn(move || write_pipe(stdin, input));
        let stdout_reader = scope.spawn(move || read_pipe(stdout));
        let stderr_reader = scope.spawn(move || read_pipe(stderr));
        let waited = match timeout {
            Some(timeout) => wait_with_timeout(&mut child, timeout),
            None => child.wait().map(Some),
        };
        if !matches!(waited, Ok(Some(_))) {
            // A killed program closes its pipes, and the threads then return.
            let _ = child.kill();
            let _ = child.wait();
        }
        // A failed write shows as the program's failure or its short output.
        let _ = writer.join();
        (
            waited,
            join_reader(stdout_reader.join()),
            join_reader(stderr_reader.join()),
        )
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
    Ok(ProgramBytesOutput {
        status,
        stdout: stdout.map_err(wait_error)?,
        stderr: String::from_utf8_lossy(&stderr.map_err(wait_error)?).into_owned(),
    })
}

/// Runs a program to its exit with no time limit, and passes each piece of
/// its standard output and its standard error to a callback as it arrives.
/// A piece ends with its `\r` or `\n`. A program that can be cancelled
/// leads a process group of its own, and the cancel ends it with every
/// program it started, as git starts git-lfs: a program git started would
/// otherwise run on, and hold the outputs open to its end. The output it
/// returns drops each piece a `\r` ends that no `\n` follows, but the last.
///
/// # Arguments
///
/// * `program` - The program's name, looked up on the `PATH`.
/// * `environment` - Variables set for the program on top of this process's.
/// * `on_piece` - Called on this thread with each piece of either output, in
///   the order the pieces arrive.
/// * `cancel` - Stops the program when it is set, or `None` for a program
///   that runs to its exit in this process's group, where a terminal's
///   Ctrl+C reaches it.
///
/// # Errors
///
/// * [`ProgramRunError::NotInstalled`] when no such program is on the `PATH`.
/// * [`ProgramRunError::Start`] when it could not be started.
/// * [`ProgramRunError::Wait`] when its exit or its output could not be read.
pub(crate) fn run_program_streamed(
    program: &str,
    arguments: &[&OsStr],
    environment: &[(&str, &OsStr)],
    on_piece: &mut dyn FnMut(&str),
    cancel: Option<&AtomicBool>,
) -> Result<Option<ProgramBytesOutput>, ProgramRunError> {
    let mut command = program_command(program, arguments, environment);
    if cancel.is_some() {
        lead_own_process_group(&mut command);
    }
    let mut child = spawn_piped(program, command, Stdio::null())?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (sender, receiver) = mpsc::channel();
    let (waited, read, kept, is_cancelled) = thread::scope(|scope| {
        let stdout_sender = sender.clone();
        let stdout_reader = scope.spawn(move || send_pieces(stdout, &stdout_sender, true));
        let stderr_reader = scope.spawn(move || send_pieces(stderr, &sender, false));
        let mut kept = [KeptOutput::default(), KeptOutput::default()];
        let mut on_received = |(is_stdout, piece): (bool, String)| {
            on_piece(&piece);
            if let Some(output) = kept.get_mut(usize::from(is_stdout)) {
                output.keep(&piece);
            }
        };
        let mut is_cancelled = false;
        let waited = loop {
            match receiver.recv_timeout(SYSTEM_WAIT_STEP_MAX) {
                Ok(received) => on_received(received),
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {}
            }
            if cancel.is_some_and(|cancel| cancel.load(Ordering::Relaxed)) {
                is_cancelled = true;
                // Both errors are ignored: the kill of the program alone
                // follows the end of its group, and the wait below returns
                // the exit.
                let _ = end_process_tree(child.id());
                let _ = child.kill();
                break child.wait();
            }
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => {}
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(error);
                }
            }
        };
        let read = [stdout_reader.join(), stderr_reader.join()]
            .into_iter()
            .try_for_each(|joined| {
                joined.unwrap_or_else(|_| Err(io::Error::other("the output reader stopped")))
            });
        for received in receiver.try_iter() {
            on_received(received);
        }
        (waited, read, kept, is_cancelled)
    });
    let wait_error = |source| ProgramRunError::Wait {
        program: program.to_owned(),
        source,
    };
    let status = waited.map_err(wait_error)?;
    read.map_err(wait_error)?;
    if is_cancelled {
        return Ok(None);
    }
    let [stderr, stdout] = kept;
    Ok(Some(ProgramBytesOutput {
        status,
        stdout: stdout.finish().into_bytes(),
        stderr: stderr.finish(),
    }))
}

/// Returns the command of a program: its arguments, and this process's
/// environment without git's repository-local variables and with the
/// variables given. A `GIT_DIR` set by a hook or by `git rebase --exec`
/// would otherwise point git at a repository other than the folder it names.
fn program_command(
    program: impl AsRef<OsStr>,
    arguments: &[&OsStr],
    environment: &[(&str, &OsStr)],
) -> Command {
    let mut command = Command::new(program);
    command.args(arguments);
    for name in ENV_GIT_LOCAL_VARIABLES {
        command.env_remove(name);
    }
    for (name, value) in environment {
        command.env(name, value);
    }
    command
}

/// Starts a program with its standard output and error piped.
fn spawn_piped(
    program: &str,
    mut command: Command,
    stdin: Stdio,
) -> Result<Child, ProgramRunError> {
    command
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_console_window(&mut command);
    command.spawn().map_err(|source| match source.kind() {
        io::ErrorKind::NotFound => ProgramRunError::NotInstalled {
            program: program.to_owned(),
        },
        _ => ProgramRunError::Start {
            program: program.to_owned(),
            source,
        },
    })
}

/// Starts a program that outlives this process, with no standard input or
/// output, and returns it without waiting.
///
/// # Arguments
///
/// * `program` - The program's path.
/// * `environment` - Variables set for the program on top of this process's.
/// * `detach` - Sets the system's own options that part the program from
///   this process.
///
/// # Errors
///
/// * [`ProgramRunError::NotInstalled`] when the program does not exist.
/// * [`ProgramRunError::Start`] when it could not be started.
pub(crate) fn spawn_detached(
    program: &Path,
    arguments: &[&OsStr],
    environment: &[(&str, &OsStr)],
    detach: fn(&mut Command),
) -> Result<Child, ProgramRunError> {
    let mut command = program_command(program, arguments, environment);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    detach(&mut command);
    let name = program.display().to_string();
    command.spawn().map_err(|source| match source.kind() {
        io::ErrorKind::NotFound => ProgramRunError::NotInstalled { program: name },
        _ => ProgramRunError::Start {
            program: name,
            source,
        },
    })
}

/// Runs a launcher, a program that starts another one and exits, with no
/// standard input or output, to its exit, and stops it when it runs past
/// its timeout. Returns the ended launcher.
///
/// # Arguments
///
/// * `program` - The launcher's name, looked up on the `PATH`.
/// * `environment` - Variables set for the launcher on top of this
///   process's.
/// * `detach` - Sets the system's own options that part the launcher from
///   this process.
///
/// # Errors
///
/// * [`ProgramRunError::NotInstalled`] when the launcher does not exist.
/// * [`ProgramRunError::Start`] when it could not be started.
/// * [`ProgramRunError::Wait`] when its exit could not be read.
/// * [`ProgramRunError::TimedOut`] when it ran past `timeout`.
/// * [`ProgramRunError::Failed`] when it exited with a failure status.
pub fn run_launcher(
    program: &str,
    arguments: &[&OsStr],
    environment: &[(&str, &OsStr)],
    detach: fn(&mut Command),
    timeout: Duration,
) -> Result<Child, ProgramRunError> {
    let mut child = spawn_detached(Path::new(program), arguments, environment, detach)?;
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
    if !status.success() {
        return Err(ProgramRunError::Failed {
            program: program.to_owned(),
            code: status.code(),
        });
    }
    Ok(child)
}

/// Writes bytes into a pipe and closes it.
fn write_pipe(pipe: Option<ChildStdin>, input: &[u8]) -> io::Result<()> {
    if let Some(mut pipe) = pipe {
        pipe.write_all(input)?;
    }
    Ok(())
}

/// Reads a pipe to its end and sends each piece that ends with `\r` or
/// `\n`, and the rest at the end.
fn send_pieces(
    pipe: Option<impl Read>,
    sender: &Sender<(bool, String)>,
    is_stdout: bool,
) -> io::Result<()> {
    let Some(mut pipe) = pipe else {
        return Ok(());
    };
    let mut piece = Vec::new();
    let mut buffer = [0_u8; 8192];
    loop {
        let read = pipe.read(&mut buffer)?;
        let Some(bytes) = buffer.get(..read).filter(|bytes| !bytes.is_empty()) else {
            break;
        };
        for byte in bytes {
            piece.push(*byte);
            if *byte == b'\r' || *byte == b'\n' {
                // A closed receiver drops the piece.
                let _ = sender.send((is_stdout, String::from_utf8_lossy(&piece).into_owned()));
                piece.clear();
            }
        }
    }
    if !piece.is_empty() {
        let _ = sender.send((is_stdout, String::from_utf8_lossy(&piece).into_owned()));
    }
    Ok(())
}

/// Returns what a reader thread read, or an error when the thread stopped.
fn join_reader(joined: thread::Result<io::Result<Vec<u8>>>) -> io::Result<Vec<u8>> {
    joined.unwrap_or_else(|_| Err(io::Error::other("the output reader stopped")))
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

/// Reads a pipe to its end and passes each field a separator ends to a
/// callback, and the rest at the end.
fn read_fields(
    pipe: Option<impl Read>,
    separator: u8,
    on_field: &mut (dyn FnMut(&str) + Send),
) -> io::Result<()> {
    let Some(pipe) = pipe else {
        return Ok(());
    };
    let mut reader = BufReader::with_capacity(SYSTEM_OUTPUT_READ_BYTES, pipe);
    let mut field = Vec::new();
    loop {
        field.clear();
        if reader.read_until(separator, &mut field)? == 0 {
            return Ok(());
        }
        if field.last() == Some(&separator) {
            field.pop();
        }
        on_field(&String::from_utf8_lossy(&field));
    }
}

/// Reads a pipe to its end.
fn read_pipe(pipe: Option<impl Read>) -> io::Result<Vec<u8>> {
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

/// What a program that ran to its exit left, its output as bytes.
#[derive(Debug)]
pub(crate) struct ProgramBytesOutput {
    /// The exit status.
    pub(crate) status: ExitStatus,
    /// The standard output.
    pub(crate) stdout: Vec<u8>,
    /// The standard error, with invalid UTF-8 replaced.
    pub(crate) stderr: String,
}

impl ProgramBytesOutput {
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

/// The output of a streamed program kept for its caller. A piece a `\r`
/// ends waits, and joins the text when the next piece starts with `\n`. A
/// progress line the next one overwrites is then dropped.
#[derive(Default)]
struct KeptOutput {
    text: String,
    /// The last piece a `\r` ends.
    overwritten: String,
}

impl KeptOutput {
    fn keep(&mut self, piece: &str) {
        if piece.starts_with('\n') {
            self.text.push_str(&self.overwritten);
        }
        self.overwritten.clear();
        if piece.ends_with('\r') {
            self.overwritten.push_str(piece);
        } else {
            self.text.push_str(piece);
        }
    }

    /// Returns the text kept, with the last piece a `\r` ends.
    fn finish(mut self) -> String {
        self.text.push_str(&self.overwritten);
        self.text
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
    use crate::constants::ENV_GIT_INDEX_FILE;

    const SLEEP_VARIABLE: &str = "GLUONO_TEST_SLEEP_SECONDS";
    const STARTER_VARIABLE: &str = "GLUONO_TEST_STARTER";

    #[test]
    fn git_s_local_variables_are_removed_and_the_given_ones_set_after() {
        let command = program_command("git", &[], &[(ENV_GIT_INDEX_FILE, OsStr::new("index.tmp"))]);
        let set: Vec<(&OsStr, Option<&OsStr>)> = command.get_envs().collect();
        for name in ENV_GIT_LOCAL_VARIABLES {
            let expected = (name == ENV_GIT_INDEX_FILE).then(|| OsStr::new("index.tmp"));
            assert!(
                set.contains(&(OsStr::new(name), expected)),
                "{name}: {set:?}"
            );
        }
        assert!(!set.iter().any(|(name, _)| *name == "GIT_CONFIG_GLOBAL"));
    }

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
    fn a_program_s_fields_arrive_one_by_one_and_its_timeout_stops_it() {
        let mut lines = Vec::new();
        let status = run_program_fields(
            &this_test_binary(),
            &[
                OsStr::new("--exact"),
                OsStr::new("system::program::tests::sleeper"),
            ],
            &[],
            Duration::from_secs(60),
            b'\n',
            &mut |line| lines.push(line.to_owned()),
        )
        .unwrap();
        assert!(status.success());
        assert!(
            lines.iter().any(|line| line.contains("1 passed")),
            "{lines:?}"
        );
        assert!(!lines.iter().any(|line| line.contains('\n')), "{lines:?}");
        let started = Instant::now();
        let error = run_program_fields(
            &this_test_binary(),
            &[
                OsStr::new("--exact"),
                OsStr::new("system::program::tests::sleeper"),
            ],
            &[(SLEEP_VARIABLE, OsStr::new("60"))],
            Duration::from_millis(300),
            b'\n',
            &mut |_| {},
        )
        .unwrap_err();
        assert!(
            matches!(error, ProgramRunError::TimedOut { .. }),
            "{error:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(30));
    }

    #[test]
    fn a_field_split_across_reads_arrives_whole_and_the_last_needs_no_separator() {
        let mut output = b"a\0".to_vec();
        output.extend(vec![b'x'; SYSTEM_OUTPUT_READ_BYTES + 10]);
        output.extend(b"\0\0last");
        let mut fields = Vec::new();
        read_fields(Some(io::Cursor::new(output)), 0, &mut |field| {
            fields.push(field.to_owned());
        })
        .unwrap();
        let lengths: Vec<usize> = fields.iter().map(String::len).collect();
        assert_eq!(lengths, [1, SYSTEM_OUTPUT_READ_BYTES + 10, 0, 4]);
        assert_eq!(fields[3], "last");
    }

    fn attached(_command: &mut Command) {}

    #[test]
    fn a_launcher_runs_to_its_exit_and_its_failure_or_timeout_is_returned() {
        let program = this_test_binary();
        let sleeper = [
            OsStr::new("--exact"),
            OsStr::new("system::program::tests::sleeper"),
        ];
        let mut ended =
            run_launcher(&program, &sleeper, &[], attached, Duration::from_secs(60)).unwrap();
        assert!(ended.try_wait().unwrap().is_some());
        let error = run_launcher(
            &program,
            &sleeper,
            &[(SLEEP_VARIABLE, OsStr::new("60"))],
            attached,
            Duration::from_millis(300),
        )
        .unwrap_err();
        assert!(
            matches!(error, ProgramRunError::TimedOut { .. }),
            "{error:?}"
        );
        let error = run_launcher(
            &program,
            &[OsStr::new("--no-such-option")],
            &[],
            attached,
            Duration::from_secs(60),
        )
        .unwrap_err();
        assert!(matches!(error, ProgramRunError::Failed { .. }), "{error:?}");
    }

    const ECHO_VARIABLE: &str = "GLUONO_TEST_ECHO";

    /// Copies its standard input to its standard output and writes three
    /// pieces to its standard error when the variable is set. The tests below
    /// start this test binary as a program that reads and writes.
    #[test]
    fn echoer() {
        if std::env::var_os(ECHO_VARIABLE).is_some() {
            let mut input = Vec::new();
            io::stdin().read_to_end(&mut input).unwrap();
            io::stdout().write_all(&input).unwrap();
            io::stderr().write_all(b"one\rtwo\nthree").unwrap();
        }
    }

    fn echo_arguments() -> [&'static OsStr; 3] {
        [
            OsStr::new("--exact"),
            OsStr::new("system::program::tests::echoer"),
            OsStr::new("--nocapture"),
        ]
    }

    #[test]
    fn a_program_s_error_output_is_kept_and_no_limit_waits_for_its_exit() {
        let output = run_program_with_input(
            &this_test_binary(),
            &echo_arguments(),
            &[(ECHO_VARIABLE, OsStr::new("1"))],
            b"input bytes\n",
            None,
        )
        .unwrap();
        assert!(output.status.success());
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout.contains("input bytes"), "{stdout}");
        assert!(
            output.stderr.contains("one\rtwo\nthree"),
            "{}",
            output.stderr
        );
    }

    #[test]
    fn a_streamed_program_passes_each_piece_of_both_outputs() {
        let mut pieces = Vec::new();
        let output = run_program_streamed(
            &this_test_binary(),
            &echo_arguments(),
            &[(ECHO_VARIABLE, OsStr::new("1"))],
            &mut |piece| pieces.push(piece.to_owned()),
            None,
        )
        .unwrap()
        .unwrap();
        assert!(output.status.success());
        let start = pieces.iter().position(|piece| piece == "one\r").unwrap();
        let after: Vec<&String> = pieces[start + 1..]
            .iter()
            .filter(|piece| *piece == "two\n" || piece.starts_with("three"))
            .collect();
        assert_eq!(after[0], "two\n");
        assert!(after[1].starts_with("three"), "{pieces:?}");
        assert_eq!(output.stderr, "two\nthree");
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(
            pieces
                .iter()
                .any(|piece| piece.contains("running 1 test") && stdout.contains(piece.as_str())),
            "{pieces:?}"
        );
    }

    #[test]
    fn a_progress_line_a_later_one_overwrites_is_dropped_from_the_output() {
        let mut output = KeptOutput::default();
        for piece in ["10%\r", "20%\r", "30%, done.\n", "line\r", "\n", "90%\r"] {
            output.keep(piece);
        }
        assert_eq!(output.finish(), "30%, done.\nline\r\n90%\r");
    }

    #[test]
    fn a_cancelled_program_is_stopped() {
        let started = Instant::now();
        let stopped = run_program_streamed(
            &this_test_binary(),
            &[
                OsStr::new("--exact"),
                OsStr::new("system::program::tests::sleeper"),
            ],
            &[(SLEEP_VARIABLE, OsStr::new("60"))],
            &mut |_| {},
            Some(&AtomicBool::new(true)),
        )
        .unwrap();
        assert!(stopped.is_none());
        assert!(started.elapsed() < Duration::from_secs(30));
    }

    /// Starts this test binary as a sleeper of 60 s that shares its outputs,
    /// then sleeps 60 s itself, when the variable is set.
    #[test]
    fn starter() {
        if std::env::var_os(STARTER_VARIABLE).is_some() {
            let mut sleeper = Command::new(this_test_binary())
                .args(["--exact", "system::program::tests::sleeper"])
                .env_remove(STARTER_VARIABLE)
                .env(SLEEP_VARIABLE, "60")
                .spawn()
                .unwrap();
            thread::sleep(Duration::from_secs(60));
            sleeper.wait().unwrap();
        }
    }

    #[test]
    fn a_cancel_ends_the_programs_a_program_started() {
        let cancel = AtomicBool::new(false);
        let started = Instant::now();
        let stopped = thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_secs(2));
                cancel.store(true, Ordering::Relaxed);
            });
            run_program_streamed(
                &this_test_binary(),
                &[
                    OsStr::new("--exact"),
                    OsStr::new("system::program::tests::starter"),
                ],
                &[(STARTER_VARIABLE, OsStr::new("1"))],
                &mut |_| {},
                Some(&cancel),
            )
        })
        .unwrap();
        assert!(stopped.is_none());
        assert!(started.elapsed() < Duration::from_secs(30));
    }

    #[test]
    fn a_program_reads_its_input_and_returns_its_output_as_bytes() {
        let input: Vec<u8> = (0..2_000_000_u32).map(|n| (n % 251) as u8).collect();
        let output = run_program_with_input(
            &this_test_binary(),
            &echo_arguments(),
            &[(ECHO_VARIABLE, OsStr::new("1"))],
            &input,
            Some(Duration::from_secs(60)),
        )
        .unwrap();
        assert!(output.status.success());
        assert!(
            output
                .stdout
                .windows(input.len())
                .any(|window| window == input.as_slice()),
            "the input is not in the output"
        );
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
