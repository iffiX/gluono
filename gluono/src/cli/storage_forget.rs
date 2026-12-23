//! `gluono storage forget`: removes a storage and its key from this
//! machine, after a `[y/N]` question. Nothing in the storage changes.

use std::process::ExitCode;

use clap::Args;

use crate::cli::entry::{Invocation, ask_yes, print_error, print_lines};
use crate::cli::storage::{fail_config, open_machine};

/// Asks, then forgets the storage.
pub(super) fn run(invocation: &Invocation, arguments: &StorageForgetArguments) -> ExitCode {
    let (mut machine, reader, writer, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let name = arguments.name.as_str();
    if let Err(refusal) = machine.check_forget_storage(name, invocation.service_port) {
        print_error(&words.refusal(&refusal));
        return ExitCode::FAILURE;
    }
    if !arguments.is_confirmed
        && !ask_yes(&words.word("storage.forget_question", &[("name", name)]))
    {
        print_lines(&[words.word("storage.forget_cancelled", &[])]);
        return ExitCode::FAILURE;
    }
    if let Err(error) = machine.forget_storage(name, invocation.service_port, &reader, &writer) {
        return fail_config(&words, &error);
    }
    print_lines(&[words.word("storage.forgotten", &[("name", name)])]);
    ExitCode::SUCCESS
}

/// The command line of `gluono storage forget`.
#[derive(Args)]
pub(super) struct StorageForgetArguments {
    /// The storage's name.
    name: String,
    /// Forget without asking.
    #[arg(long = "yes")]
    is_confirmed: bool,
}
