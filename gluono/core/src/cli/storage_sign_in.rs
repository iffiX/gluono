//! `gluono storage sign-in`: signs in to Google again for a Google Drive
//! storage whose sign-in ended, with the storage's own account.

use std::process::ExitCode;

use clap::Args;

use crate::backends::{GoogleClient, GoogleEndpoints, GoogleOauth, google_drive_key_again};
use crate::cli::entry::{Invocation, open_machine, print_error, print_lines, print_refusal};
use crate::cli::storage::{block_on, describe_request_error, fail_config};
use crate::config::{StorageAddress, StorageKey};
use crate::errors::{Refusal, StorageRequestError};

/// Prints the one-time code and the address, waits for the person, and
/// writes the storage's new key. A build without the Google client refuses
/// before it reads the configuration.
pub(super) fn run(invocation: &Invocation, arguments: &StorageSignInArguments) -> ExitCode {
    let client = match GoogleClient::compiled_or_refused() {
        Ok(client) => client,
        Err(refusal) => return print_refusal(&refusal),
    };
    let (mut machine, reader, writer, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let name = arguments.name.as_str();
    let refuse = |refusal: Refusal| {
        print_error(&words.refusal(&refusal));
        ExitCode::FAILURE
    };
    let storage = match machine.storage(name) {
        Ok(storage) => storage.clone(),
        Err(refusal) => return refuse(refusal),
    };
    let StorageAddress::GoogleDrive(address) = &storage.address else {
        return refuse(Refusal::storage_field_invalid("kind"));
    };
    let endpoints = GoogleEndpoints::google();
    let signed_in = block_on(async {
        let oauth = GoogleOauth::new(client.clone(), &endpoints)?;
        let login = oauth.start_sign_in().await?;
        print_lines(&[
            words.word(
                "site.sign_in_code",
                &[
                    ("address", &login.verification_address),
                    ("code", &login.user_code),
                ],
            ),
            words.word("site.waiting", &[]),
        ]);
        let grant = oauth.finish_sign_in(&login).await?;
        google_drive_key_again(name, address, &grant, client, &endpoints).await
    });
    let key = match signed_in {
        Ok(Ok(key)) => key,
        Ok(Err(StorageRequestError::Refused(refusal))) => return refuse(refusal),
        Ok(Err(error)) => {
            print_error(&words.word(
                "failure.storage_sign_in",
                &[
                    ("name", name),
                    ("error", &describe_request_error(&words, &error)),
                ],
            ));
            return ExitCode::FAILURE;
        }
        Err(error) => {
            print_error(&words.word(
                "failure.storage_sign_in",
                &[("name", name), ("error", &error.to_string())],
            ));
            return ExitCode::FAILURE;
        }
    };
    if let Err(error) = machine.set_storage_key(StorageKey::GoogleDrive(key), &reader, &writer) {
        return fail_config(&words, &error);
    }
    print_lines(&[words.word(
        "storage.signed_in",
        &[("name", name), ("account", &address.account)],
    )]);
    ExitCode::SUCCESS
}

/// The command line of `gluono storage sign-in`.
#[derive(Args)]
pub(super) struct StorageSignInArguments {
    /// The Google Drive storage's name.
    name: String,
}
