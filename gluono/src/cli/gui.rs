//! `gluono gui`: starts the window program `gluono_gui` beside this program
//! and exits. Under `--dev` it passes the `--dev` root and the service's
//! port on.

use std::env::consts::EXE_SUFFIX;
use std::ffi::OsStr;
use std::process::ExitCode;

use crate::cli::entry::{Invocation, print_error, print_refusal};
use crate::constants::{
    ENV_DEV_ROOT, ENV_DEV_SERVICE_PORT, WINDOW_DEV_ARGUMENT, WINDOW_PROGRAM_NAME,
};
use crate::errors::Refusal;
use crate::words::{Language, Words};

/// Starts the window program as a process that outlives this one.
pub(super) fn run(invocation: &Invocation) -> ExitCode {
    let words = Words::new(Language::from_locale_tags(&invocation.locale_tags));
    let program = match std::env::current_exe() {
        Ok(program) => program.with_file_name(format!("{WINDOW_PROGRAM_NAME}{EXE_SUFFIX}")),
        Err(error) => {
            print_error(&words.word("failure.program_path", &[("error", &error.to_string())]));
            return ExitCode::FAILURE;
        }
    };
    if !program.is_file() {
        return print_refusal(&Refusal::window_program_missing(&program));
    }
    let port = invocation.service_port.to_string();
    let (arguments, environment): (Vec<&OsStr>, Vec<(&str, &OsStr)>) = match &invocation.dev_root {
        Some(dev_root) => (
            vec![OsStr::new(WINDOW_DEV_ARGUMENT)],
            vec![
                (ENV_DEV_ROOT, dev_root.as_os_str()),
                (ENV_DEV_SERVICE_PORT, OsStr::new(&port)),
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
