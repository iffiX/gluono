//! The program `gluono`.

#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    gluono::cli::entry()
}
