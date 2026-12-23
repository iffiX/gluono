//! `gluono version`: prints the version.

use std::process::ExitCode;

use crate::cli::entry::print_lines;
use crate::constants::{GLUONO_COMMAND, GLUONO_VERSION};

/// Prints `gluono <version>`.
pub(super) fn run() -> ExitCode {
    print_lines(&[format!("{GLUONO_COMMAND} {GLUONO_VERSION}")]);
    ExitCode::SUCCESS
}
