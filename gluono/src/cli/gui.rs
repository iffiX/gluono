//! `gluono gui`: starts the window program `gluono_gui` beside this program,
//! a link to it resolved, and exits. Under `--dev` it passes the `--dev`
//! root, the port repositories name and the spare ports on.

use std::env::consts::EXE_SUFFIX;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use crate::cli::entry::{Invocation, print_error, print_refusal, spare_ports_text};
use crate::constants::{
    ENV_DEV_ROOT, ENV_DEV_SERVICE_PORT, ENV_DEV_SERVICE_SPARE_PORTS, WINDOW_DEV_ARGUMENT,
    WINDOW_PROGRAM_NAME,
};
use crate::errors::Refusal;
use crate::words::Words;

/// Starts the window program as a process that outlives this one.
pub(super) fn run(invocation: &Invocation) -> ExitCode {
    let words = Words::new();
    let program = match std::env::current_exe().and_then(resolved_link) {
        Ok(program) => program.with_file_name(format!("{WINDOW_PROGRAM_NAME}{EXE_SUFFIX}")),
        Err(error) => {
            print_error(&words.word("failure.program_path", &[("error", &error.to_string())]));
            return ExitCode::FAILURE;
        }
    };
    if !program.is_file() {
        return print_refusal(&Refusal::window_program_missing(&program));
    }
    let port = invocation.named_port.to_string();
    let spare_ports = spare_ports_text(&invocation.spare_ports);
    let (arguments, environment): (Vec<&OsStr>, Vec<(&str, &OsStr)>) = match &invocation.dev_root {
        Some(dev_root) => (
            vec![OsStr::new(WINDOW_DEV_ARGUMENT)],
            vec![
                (ENV_DEV_ROOT, dev_root.as_os_str()),
                (ENV_DEV_SERVICE_PORT, OsStr::new(&port)),
                (ENV_DEV_SERVICE_SPARE_PORTS, OsStr::new(&spare_ports)),
            ],
        ),
        None => (Vec::new(), Vec::new()),
    };
    match invocation
        .platform
        .start_detached(&program, &arguments, &environment)
    {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            print_error(&words.word(
                "failure.program",
                &[
                    ("command", &program.display().to_string()),
                    ("error", &error.to_string()),
                ],
            ));
            ExitCode::FAILURE
        }
    }
}

/// Returns the file a link points at, and any other path as it is. On macOS
/// `/usr/local/bin/gluono` links into `Gluono.app`, where `gluono_gui` lies.
fn resolved_link(path: PathBuf) -> io::Result<PathBuf> {
    if fs::symlink_metadata(&path)?.file_type().is_symlink() {
        fs::canonicalize(&path)
    } else {
        Ok(path)
    }
}
