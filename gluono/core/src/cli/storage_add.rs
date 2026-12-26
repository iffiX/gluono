//! `gluono storage add`: tests a storage with a small object of Gluono's
//! own, and adds it to this machine when the test passed.

use std::io::{self, BufRead, IsTerminal};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;

use crate::backends::{
    S3Fields, S3Provider, check_backend, directory_address, open_backend, s3_address, sftp_address,
};
use crate::cli::entry::{Invocation, confirm, open_machine, print_error, print_lines};
use crate::cli::storage::{address_text, block_on, describe_request_error, fail_config};
use crate::config::{Secret, Storage, StorageAddress, StorageKey};
use crate::errors::Refusal;

/// Tests the storage the arguments describe and adds it.
pub(super) fn run(invocation: &Invocation, arguments: &StorageAddArguments) -> ExitCode {
    let (mut machine, reader, writer, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let refuse = |refusal: Refusal| {
        print_error(&words.refusal(&refusal));
        ExitCode::FAILURE
    };
    let (address, default_name) = match arguments.address() {
        Ok(composed) => composed,
        Err(refusal) => return refuse(refusal),
    };
    let name = arguments.name.clone().unwrap_or(default_name);
    if let Err(refusal) = machine.check_new_storage_name(&name) {
        return refuse(refusal);
    }
    let storage = Storage {
        name: name.clone(),
        address,
    };
    let key = match &storage.address {
        StorageAddress::Directory(_) | StorageAddress::Sftp(_) => None,
        StorageAddress::S3(address) => {
            let Some(access_key_id) = arguments.access_key_id.clone() else {
                return refuse(Refusal::storage_field_missing("access-key-id"));
            };
            let secret = match read_secret(address.provider.facts().secret_label) {
                Ok(secret) if !secret.expose().is_empty() => secret,
                Ok(_) => return refuse(Refusal::storage_field_missing("secret")),
                Err(error) => {
                    print_error(
                        &words.word("failure.secret_read", &[("error", &error.to_string())]),
                    );
                    return ExitCode::FAILURE;
                }
            };
            Some(StorageKey {
                name: name.clone(),
                access_key_id,
                secret_access_key: secret,
            })
        }
    };
    let address = address_text(&storage.address);
    let question = words.word(
        "storage.add_question",
        &[("name", &name), ("address", &address)],
    );
    if let Err(code) = confirm(&words, &question, arguments.is_yes) {
        return code;
    }
    print_lines(&[words.word(
        "storage.checking",
        &[("name", &name), ("address", &address)],
    )]);
    let checked = block_on(async {
        let backend = open_backend(&storage, key.as_ref())?;
        Ok(check_backend(backend.as_ref()).await)
    });
    let failure = match checked {
        Ok(Ok(Ok(()))) => None,
        Ok(Ok(Err(error))) => Some((error.step, describe_request_error(&words, &error.source))),
        Ok(Err(error)) => Some(("put", describe_request_error(&words, &error))),
        Err(error) => Some(("put", error.to_string())),
    };
    if let Some((step, error)) = failure {
        print_error(&words.word(
            "failure.storage_check",
            &[("name", &name), ("step", step), ("error", &error)],
        ));
        return ExitCode::FAILURE;
    }
    if let Err(error) = machine.add_storage(storage, key, &reader, &writer) {
        return fail_config(&words, &error);
    }
    print_lines(&[words.word("storage.added", &[("name", &name), ("address", &address)])]);
    ExitCode::SUCCESS
}

/// Returns the secret key: the first line of standard input, or a prompt
/// with no echo on a terminal.
///
/// # Arguments
///
/// * `label` - The key's name in the provider's console.
fn read_secret(label: &str) -> io::Result<Secret> {
    let stdin = io::stdin();
    let text = if stdin.is_terminal() {
        rpassword::prompt_password(format!("{label}: "))?
    } else {
        let mut line = String::new();
        stdin.lock().read_line(&mut line)?;
        line
    };
    Ok(Secret::new(text.trim_end_matches(['\r', '\n']).to_owned()))
}

/// The command line of `gluono storage add`.
#[derive(Args)]
pub(super) struct StorageAddArguments {
    /// The storage's kind.
    #[arg(long, value_parser = ["s3", "directory", "sftp"])]
    kind: String,
    /// The provider of an S3 storage.
    #[arg(long, value_parser = ["r2", "aws", "b2", "cos", "oss", "minio", "s3"])]
    provider: Option<String>,
    /// The account ID of R2.
    #[arg(long)]
    account: Option<String>,
    /// The region of Amazon S3, B2, COS, OSS or another S3 service.
    #[arg(long)]
    region: Option<String>,
    /// The endpoint of MinIO or another S3 service, as http://nas.local:9000.
    #[arg(long)]
    endpoint: Option<String>,
    /// The bucket.
    #[arg(long)]
    bucket: Option<String>,
    /// Address the bucket of another S3 service as <endpoint>/<bucket>.
    #[arg(long = "path-style")]
    is_path_style: bool,
    /// The key's ID, as the provider's console names it.
    #[arg(long = "access-key-id")]
    access_key_id: Option<String>,
    /// The directory of a directory storage, or of an SFTP storage on its server: an absolute path.
    #[arg(long)]
    path: Option<PathBuf>,
    /// The host of an SFTP storage: a name, an address, or an alias of ~/.ssh/config.
    #[arg(long)]
    host: Option<String>,
    /// The account on the SFTP server. Default: the one ssh picks.
    #[arg(long)]
    user: Option<String>,
    /// The port of the SFTP server. Default: the one ssh picks.
    #[arg(long)]
    port: Option<u16>,
    /// The storage's name, written into each repository's .lfsconfig. Default: <provider>-<bucket>, dir-main, or sftp-<host>.
    #[arg(long)]
    name: Option<String>,
    /// Add without asking.
    #[arg(long = "yes")]
    is_yes: bool,
}

impl StorageAddArguments {
    /// Returns the address the arguments compose, and the storage's default
    /// name.
    fn address(&self) -> Result<(StorageAddress, String), Refusal> {
        let sftp_flags = [
            ("host", self.host.is_some()),
            ("user", self.user.is_some()),
            ("port", self.port.is_some()),
        ];
        if self.kind != "sftp"
            && let Some((flag, _)) = sftp_flags.iter().find(|(_, is_given)| *is_given)
        {
            return Err(Refusal::storage_field_invalid(flag));
        }
        if self.kind == "directory" || self.kind == "sftp" {
            let s3_flags = [
                ("provider", self.provider.is_some()),
                ("account", self.account.is_some()),
                ("region", self.region.is_some()),
                ("endpoint", self.endpoint.is_some()),
                ("bucket", self.bucket.is_some()),
                ("path-style", self.is_path_style),
                ("access-key-id", self.access_key_id.is_some()),
            ];
            if let Some((flag, _)) = s3_flags.iter().find(|(_, is_given)| *is_given) {
                return Err(Refusal::storage_field_invalid(flag));
            }
            if self.kind == "sftp" {
                let path = self.path.as_ref().map(|path| path.to_string_lossy());
                return sftp_address(
                    self.host.as_deref(),
                    self.user.as_deref(),
                    self.port,
                    path.as_deref(),
                );
            }
            return directory_address(self.path.as_deref());
        }
        if self.path.is_some() {
            return Err(Refusal::storage_field_invalid("path"));
        }
        let provider = self
            .provider
            .as_deref()
            .ok_or_else(|| Refusal::storage_field_missing("provider"))?;
        let provider = S3Provider::from_key(provider)
            .ok_or_else(|| Refusal::storage_field_invalid("provider"))?;
        s3_address(
            provider,
            &S3Fields {
                account: self.account.clone(),
                region: self.region.clone(),
                endpoint: self.endpoint.clone(),
                bucket: self.bucket.clone(),
                is_path_style: self.is_path_style,
            },
        )
    }
}
