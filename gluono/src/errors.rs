//! Every error kind of the crate `gluono`.

use std::io;

/// A failure of a program that `system/` started.
#[derive(Debug, thiserror::Error)]
pub enum ProgramRunError {
    /// No program of that name is on the `PATH`.
    #[error("{program} is not installed")]
    NotInstalled {
        /// The program's name.
        program: String,
    },
    /// The program could not be started.
    #[error("cannot start {program}")]
    Start {
        /// The program's name.
        program: String,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// The program's exit could not be waited for.
    #[error("cannot wait for {program}")]
    Wait {
        /// The program's name.
        program: String,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// The program ran past its timeout and was stopped.
    #[error("{program} ran past its timeout")]
    TimedOut {
        /// The program's name.
        program: String,
    },
    /// The program exited with a failure status.
    #[error("{program} exited with status {code:?}")]
    Failed {
        /// The program's name.
        program: String,
        /// The exit code, or none when a signal ended the program.
        code: Option<i32>,
    },
    /// The program's output is not of the shape asked for.
    #[error("{program} printed an output of an unknown shape")]
    UnexpectedOutput {
        /// The program's name.
        program: String,
    },
}
