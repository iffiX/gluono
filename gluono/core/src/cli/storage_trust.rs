//! `gluono storage trust`: trusts the new host key of an SFTP storage whose
//! server shows a key other than the one it holds.

use std::io;
use std::process::ExitCode;

use clap::Args;

use crate::backends::trusted_sftp_host_key;
use crate::cli::entry::{
    Invocation, ask_yes_on, is_question_answerable, open_machine, print_error, print_lines,
};
use crate::cli::storage::{block_on, describe_request_error, fail_config};
use crate::config::StorageAddress;
use crate::errors::{Refusal, SshFailure, StorageRequestError};

/// Reads the key the storage's server shows, asks or takes `--host-key`,
/// and writes the trusted key.
pub(super) fn run(invocation: &Invocation, arguments: &StorageTrustArguments) -> ExitCode {
    let (mut machine, reader, writer, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let name = arguments.name.as_str();
    let refuse = |refusal: Refusal| {
        print_error(&words.refusal(&refusal));
        ExitCode::FAILURE
    };
    let Some(storage) = machine.document.storage(name).cloned() else {
        return refuse(Refusal::storage_unknown(name));
    };
    let StorageAddress::Sftp(address) = &storage.address else {
        return refuse(Refusal::storage_field_invalid("kind"));
    };
    let failed = |error: StorageRequestError| {
        print_error(&words.word(
            "failure.storage_check",
            &[
                ("name", name),
                ("step", "connect"),
                ("error", &describe_request_error(&words, &error)),
            ],
        ));
        ExitCode::FAILURE
    };
    let given = arguments.host_key.clone().unwrap_or_default();
    let host_key = match block_on(trusted_sftp_host_key(address, &given)) {
        Ok(Ok(host_key)) => host_key,
        Ok(Err(StorageRequestError::SshFailed {
            failure: SshFailure::HostKeyChanged(shown),
            ..
        })) if arguments.host_key.is_none() && !arguments.is_yes && is_question_answerable() => {
            let fingerprint = shown.fingerprint;
            print_lines(&[words.word(
                "storage.host_key_changed",
                &[("host", &address.host), ("fingerprint", &fingerprint)],
            )]);
            let question = words.word(
                "answer.question",
                &[("question", &words.word("storage.host_key_question", &[]))],
            );
            if !ask_yes_on(&question, &mut io::stdin().lock(), &mut io::stdout().lock()) {
                print_lines(&[words.word("answer.cancelled", &[])]);
                return ExitCode::FAILURE;
            }
            match block_on(trusted_sftp_host_key(address, &fingerprint)) {
                Ok(Ok(host_key)) => host_key,
                Ok(Err(error)) => return failed(error),
                Err(error) => return failed(StorageRequestError::Io(error)),
            }
        }
        Ok(Err(error)) => return failed(error),
        Err(error) => return failed(StorageRequestError::Io(error)),
    };
    if host_key == address.host_key {
        print_lines(&[words.word("storage.host_key_kept", &[("name", name)])]);
        return ExitCode::SUCCESS;
    }
    if let Err(error) = machine.set_sftp_host_key(name, host_key, &reader, &writer) {
        return fail_config(&words, &error);
    }
    print_lines(&[words.word("storage.host_key_trusted", &[("name", name)])]);
    ExitCode::SUCCESS
}

/// The command line of `gluono storage trust`.
#[derive(Args)]
pub(super) struct StorageTrustArguments {
    /// The storage's name.
    name: String,
    /// The SHA256 fingerprint of the server's new host key to trust, as SHA256:<Base64>.
    #[arg(long = "host-key")]
    host_key: Option<String>,
    /// Trust without asking. It trusts only the key --host-key names.
    #[arg(long = "yes")]
    is_yes: bool,
}
