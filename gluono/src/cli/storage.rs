//! `gluono storage`: the storages of this machine. Each subcommand is a
//! file of its own, and this file has the parts they share.

use std::error::Error;
use std::future::Future;
use std::io;
use std::process::ExitCode;

use clap::Subcommand;

use crate::backends::bucket_address;
use crate::cli::entry::{Invocation, print_error};
use crate::cli::status::describe_config_error;
use crate::cli::storage_add::{self, StorageAddArguments};
use crate::cli::storage_clean::{self, StorageCleanArguments};
use crate::cli::storage_forget::{self, StorageForgetArguments};
use crate::cli::storage_list;
use crate::config::{ConfigReader, ConfigWriter, MachineConfig, StorageAddress};
use crate::errors::{ConfigFileError, StorageRequestError};
use crate::words::{Language, Words};

/// Runs a storage subcommand.
pub(super) fn run(invocation: &Invocation, command: &StorageCommand) -> ExitCode {
    match command {
        StorageCommand::Add(arguments) => storage_add::run(invocation, arguments),
        StorageCommand::List => storage_list::run(invocation),
        StorageCommand::Forget(arguments) => storage_forget::run(invocation, arguments),
        StorageCommand::Clean(arguments) => storage_clean::run(invocation, arguments),
    }
}

/// Returns this machine's configuration, its reader and writer, and the
/// words of its language, or prints why it cannot be read.
pub(super) fn open_machine(
    invocation: &Invocation,
) -> Result<(MachineConfig, ConfigReader, ConfigWriter<'_>, Words), ExitCode> {
    let config_root = &invocation.roots.config_root;
    let reader = ConfigReader::new(config_root);
    let writer = ConfigWriter::new(config_root, invocation.platform.as_ref());
    match MachineConfig::open(&reader, &writer) {
        Ok(machine) => {
            let words = Words::new(Language::from_setting(
                machine.document.appearance.language,
                &invocation.locale_tags,
            ));
            Ok((machine, reader, writer, words))
        }
        Err(error) => {
            let words = Words::new(Language::from_locale_tags(&invocation.locale_tags));
            print_error(&describe_config_error(&words, &error));
            Err(ExitCode::FAILURE)
        }
    }
}

/// Prints a failure to write the configuration and returns the failure's
/// exit code.
pub(super) fn fail_config(words: &Words, error: &ConfigFileError) -> ExitCode {
    print_error(&describe_config_error(words, error));
    ExitCode::FAILURE
}

/// Runs a future to its end on a runtime of the calling thread.
///
/// # Errors
///
/// Returns the [`io::Error`] of a runtime that cannot start.
pub(super) fn block_on<F: Future>(future: F) -> io::Result<F::Output> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    Ok(runtime.block_on(future))
}

/// Describes a failed request to a storage.
pub(super) fn describe_request_error(words: &Words, error: &StorageRequestError) -> String {
    match error {
        StorageRequestError::ObjectMissing { key } => {
            words.word("storage_error.object_missing", &[("key", key)])
        }
        StorageRequestError::RangeInvalid { key } => {
            words.word("storage_error.range_invalid", &[("key", key)])
        }
        StorageRequestError::Provider {
            status,
            code,
            message,
        } => {
            let key = if message.is_empty() {
                "storage_error.provider"
            } else {
                "storage_error.provider_message"
            };
            words.word(
                key,
                &[
                    ("status", &status.to_string()),
                    ("code", code),
                    ("message", message),
                ],
            )
        }
        StorageRequestError::AnswerInvalid => words.word("storage_error.answer_invalid", &[]),
        StorageRequestError::RootMissing { path } => words.word(
            "storage_error.root_missing",
            &[("path", &path.display().to_string())],
        ),
        StorageRequestError::Transport(source) => words.word(
            "storage_error.transport",
            &[("error", &error_chain(source))],
        ),
        StorageRequestError::Io(source) => {
            words.word("storage_error.io", &[("error", &error_chain(source))])
        }
        StorageRequestError::SigningUnsupported | StorageRequestError::LifetimeInvalid => {
            error.to_string()
        }
        StorageRequestError::Refused(refusal) => words.refusal(refusal),
    }
}

/// Returns a storage's address as the window shows it: `<endpoint>/<bucket>`
/// or the directory.
pub(super) fn address_text(address: &StorageAddress) -> String {
    match address {
        StorageAddress::S3(address) => bucket_address(address),
        StorageAddress::Directory(address) => address.path.display().to_string(),
    }
}

/// Returns an error and each of its sources, joined by `: `.
fn error_chain(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

/// The storage subcommands, one file of `cli/` each.
#[derive(Subcommand)]
pub(super) enum StorageCommand {
    /// Test a storage and add it to this machine. The secret key is read from standard input, or asked for with no echo.
    Add(Box<StorageAddArguments>),
    /// Print each storage's name, kind, address and whether it is reachable.
    List,
    /// Remove a storage and its key from this machine. Its objects stay in the storage.
    Forget(StorageForgetArguments),
    /// Move the obsolete objects of every repository of a storage with a local folder here to its trash.
    Clean(StorageCleanArguments),
}
