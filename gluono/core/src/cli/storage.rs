//! `gluono storage`: the storages of this machine. Each subcommand is a
//! file of its own, and this file has the parts they share.

use std::future::Future;
use std::io;
use std::process::ExitCode;

use clap::Subcommand;

use crate::backends::{bucket_address, google_drive_location, sftp_location};
use crate::cli::entry::{Invocation, error_chain, print_error};
use crate::cli::settings::describe_config_error;
use crate::cli::storage_add::{self, StorageAddArguments};
use crate::cli::storage_clean::{self, StorageCleanArguments};
use crate::cli::storage_forget::{self, StorageForgetArguments};
use crate::cli::storage_list;
use crate::cli::storage_purge::{self, StoragePurgeArguments};
use crate::cli::storage_show::{self, StorageShowArguments};
use crate::cli::storage_sign_in::{self, StorageSignInArguments};
use crate::cli::storage_trust::{self, StorageTrustArguments};
use crate::config::{SftpSignInKind, StorageAddress};
use crate::constants::STORAGE_KIND_GOOGLE_DRIVE;
use crate::errors::{ConfigFileError, SshFailure, StorageRequestError};
use crate::lfs::LfsPrefixFigures;
use crate::words::{Words, size_text};

/// Runs a storage subcommand.
pub(super) fn run(invocation: &Invocation, command: &StorageCommand) -> ExitCode {
    match command {
        StorageCommand::Add(arguments) => storage_add::run(invocation, arguments),
        StorageCommand::List => storage_list::run(invocation),
        StorageCommand::Show(arguments) => storage_show::run(invocation, arguments),
        StorageCommand::Forget(arguments) => storage_forget::run(invocation, arguments),
        StorageCommand::Clean(arguments) => storage_clean::run(invocation, arguments),
        StorageCommand::Purge(arguments) => storage_purge::run(invocation, arguments),
        StorageCommand::Trust(arguments) => storage_trust::run(invocation, arguments),
        StorageCommand::SignIn(arguments) => storage_sign_in::run(invocation, arguments),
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
        StorageRequestError::SshFailed {
            host,
            port,
            failure,
            message,
        } => {
            let (key, key_type, fingerprint) = match failure {
                SshFailure::HostKeyUnknown(shown) => (
                    "storage_error.ssh_host_key_unknown",
                    shown.key_type.as_str(),
                    shown.fingerprint.as_str(),
                ),
                SshFailure::HostKeyChanged(shown) => (
                    "storage_error.ssh_host_key_changed",
                    shown.key_type.as_str(),
                    shown.fingerprint.as_str(),
                ),
                SshFailure::PasswordRefused => ("storage_error.ssh_password_refused", "", ""),
                SshFailure::KeyRefused => ("storage_error.ssh_key_refused", "", ""),
                SshFailure::KeyUnreadable => ("storage_error.ssh_key_unreadable", "", ""),
                SshFailure::PassphraseMissing => ("storage_error.ssh_passphrase_missing", "", ""),
                SshFailure::PassphraseWrong => ("storage_error.ssh_passphrase_wrong", "", ""),
                SshFailure::HostUnknown => ("storage_error.ssh_host_unknown", "", ""),
                SshFailure::HostUnreachable => ("storage_error.ssh_host_unreachable", "", ""),
                SshFailure::SubsystemMissing => ("storage_error.ssh_sftp_missing", "", ""),
                SshFailure::TimedOut => ("storage_error.ssh_timed_out", "", ""),
                SshFailure::Other => ("storage_error.ssh_failed", "", ""),
            };
            words.word(
                key,
                &[
                    ("host", host),
                    ("port", &port.to_string()),
                    ("key_type", key_type),
                    ("fingerprint", fingerprint),
                    ("message", message),
                ],
            )
        }
        StorageRequestError::SftpStatus { name, message, .. } => {
            let key = if message.is_empty() {
                "storage_error.sftp_status"
            } else {
                "storage_error.sftp_status_message"
            };
            words.word(key, &[("code", name), ("message", message)])
        }
    }
}

/// Returns a storage's address as the window shows it: `<endpoint>/<bucket>`,
/// the directory, `sftp://<user>@<host>:<port><path>`, or
/// `<account>/<folder>`.
pub(super) fn address_text(address: &StorageAddress) -> String {
    match address {
        StorageAddress::S3(address) => bucket_address(address),
        StorageAddress::Directory(address) => address.path.display().to_string(),
        StorageAddress::Sftp(address) => sftp_location(address),
        StorageAddress::GoogleDrive(address) => google_drive_location(address),
        StorageAddress::Unknown(_) => String::new(),
    }
}

/// Returns a storage's kind as the command line prints it: `directory`,
/// `sftp` and how it signs in, `google_drive`, or `s3` and the provider's
/// name.
pub(super) fn kind_text(address: &StorageAddress) -> String {
    match address {
        StorageAddress::S3(address) => format!("s3 {}", address.provider.facts().name),
        StorageAddress::Directory(_) => "directory".to_owned(),
        StorageAddress::Sftp(address) => match address.sign_in {
            SftpSignInKind::Password => "sftp password".to_owned(),
            SftpSignInKind::Key => "sftp key".to_owned(),
        },
        StorageAddress::GoogleDrive(_) => STORAGE_KIND_GOOGLE_DRIVE.to_owned(),
        StorageAddress::Unknown(entry) => entry.kind.clone(),
    }
}

/// Returns the lines of a repository's usage in its storage: in use,
/// obsolete and trash, or the total and the trash of a repository with no
/// local folder here.
pub(super) fn describe_usage(words: &Words, prefix: &LfsPrefixFigures) -> Vec<String> {
    let line = |key: &str, size: u64| words.word(key, &[("size", &size_text(size))]);
    match (prefix.in_use, prefix.obsolete) {
        (Some(in_use), Some(obsolete)) => vec![
            line("usage.in_use", in_use),
            line("usage.obsolete", obsolete),
            line("usage.trash", prefix.trash),
        ],
        _ => vec![
            line("usage.total", prefix.size),
            line("usage.trash", prefix.trash),
        ],
    }
}

/// The storage subcommands, one file of `cli/` each.
#[derive(Subcommand)]
pub(super) enum StorageCommand {
    /// Print each storage's name, kind, address and whether it is reachable.
    List,
    /// Print a storage's state and objects, and what each repository in it holds in use, obsolete and in the trash.
    Show(StorageShowArguments),
    /// Test a storage and add it to this machine. The secret key, an SFTP password or a key's passphrase is read from standard input, or asked for with no echo.
    Add(Box<StorageAddArguments>),
    /// Move the obsolete objects of the storage's repositories with a local folder here to its trash.
    Clean(StorageCleanArguments),
    /// Delete every object of the storage's trash for good, whatever its age.
    Purge(StoragePurgeArguments),
    /// Remove a storage and its key from this machine. Its objects stay in the storage.
    Forget(StorageForgetArguments),
    /// Trust the new host key of an SFTP storage whose server shows another key.
    Trust(StorageTrustArguments),
    /// Sign in to Google again for a Google Drive storage whose sign-in ended, with its own account.
    SignIn(StorageSignInArguments),
}
