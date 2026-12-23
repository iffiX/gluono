//! Parses the command line and runs a subcommand.

use std::io::{self, Write};
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use crate::cli::version;
use crate::constants::GLUONO_COMMAND;

/// Runs `gluono` with this process's arguments.
pub fn entry() -> ExitCode {
    let arguments = match Arguments::try_parse() {
        Ok(arguments) => arguments,
        Err(error) => {
            // A closed standard output or error leaves nothing to report to.
            let _ = error.print();
            return ExitCode::from(u8::try_from(error.exit_code()).unwrap_or(1));
        }
    };
    match arguments.command {
        Command::Version => version::run(),
    }
}

/// Prints lines to the standard output. A closed output drops them.
pub(super) fn print_lines(lines: &[String]) {
    let mut stdout = io::stdout().lock();
    for line in lines {
        if writeln!(stdout, "{line}").is_err() {
            return;
        }
    }
}

/// The command line of `gluono`.
#[derive(Parser)]
#[command(name = GLUONO_COMMAND, about = "Large files of git repositories in your own storage, through Git LFS.")]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

/// The subcommands, one file of `cli/` each.
#[derive(Subcommand)]
enum Command {
    /// Print Gluono's version.
    Version,
}
