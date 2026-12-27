//! `gluono storage add`: tests a storage with a small object of Gluono's
//! own, and adds it to this machine when the test passed.

use std::io::{self, BufRead, IsTerminal};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;

use crate::backends::{
    S3Fields, S3Provider, SftpSignInFields, check_backend, directory_address, open_backend,
    s3_address, sftp_address, sftp_host_key, sftp_storage_key,
};
use crate::cli::entry::{
    Invocation, ask_yes_on, confirm, is_question_answerable, open_machine, print_error, print_lines,
};
use crate::cli::storage::{address_text, block_on, describe_request_error, fail_config};
use crate::config::UnknownFields;
use crate::config::{
    S3Key, Secret, SftpAddress, SftpSignInKind, Storage, StorageAddress, StorageKey,
};
use crate::errors::{Refusal, RefusalCode, SshFailure, StorageRequestError};
use crate::words::Words;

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
    let mut storage = Storage {
        name: name.clone(),
        address,
        unknown_fields: UnknownFields::default(),
    };
    let key = match &storage.address {
        StorageAddress::Directory(_) => None,
        StorageAddress::Unknown(entry) => {
            return refuse(Refusal::storage_kind_unknown(&storage.name, &entry.kind));
        }
        StorageAddress::Sftp(address) => {
            match sftp_key(&words, &name, address.sign_in, arguments) {
                Ok(key) => Some(key),
                Err(code) => return code,
            }
        }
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
            Some(StorageKey::S3(S3Key {
                name: name.clone(),
                access_key_id,
                secret_access_key: secret,
                unknown_fields: UnknownFields::default(),
            }))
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
    if let StorageAddress::Sftp(sftp) = &mut storage.address {
        match accepted_host_key(invocation, &words, &name, sftp, arguments) {
            Ok(host_key) => sftp.host_key = host_key,
            Err(code) => return code,
        }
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

/// Returns what signs in to an SFTP storage: the password, or the key
/// file's text with its passphrase, each read as [`read_secret`] reads.
fn sftp_key(
    words: &Words,
    name: &str,
    kind: SftpSignInKind,
    arguments: &StorageAddArguments,
) -> Result<StorageKey, ExitCode> {
    let read = |label: &str| match read_secret(label) {
        Ok(secret) => Ok(secret),
        Err(error) => {
            print_error(&words.word("failure.secret_read", &[("error", &error.to_string())]));
            Err(ExitCode::FAILURE)
        }
    };
    let refuse = |refusal: Refusal| {
        print_error(&words.refusal(&refusal));
        ExitCode::FAILURE
    };
    let mut fields = SftpSignInFields {
        key_file: arguments.key_file.clone(),
        ..SftpSignInFields::default()
    };
    if kind == SftpSignInKind::Password {
        fields.password = Some(read(&words.word("storage.password_label", &[]))?);
    }
    match sftp_storage_key(name, kind, fields) {
        Err(refusal) if refusal.code() == RefusalCode::SshPassphraseMissing => {
            let passphrase = read(&words.word("storage.passphrase_label", &[]))?;
            let fields = SftpSignInFields {
                key_file: arguments.key_file.clone(),
                passphrase: Some(passphrase),
                ..SftpSignInFields::default()
            };
            sftp_storage_key(name, kind, fields).map_err(refuse)
        }
        key => key.map_err(refuse),
    }
}

/// Returns the host key a new SFTP storage accepts: the one the person's
/// `known_hosts` holds, the one `--host-key` names, or the one the person
/// trusts at the question a terminal asks. `--yes` trusts no key.
fn accepted_host_key(
    invocation: &Invocation,
    words: &Words,
    name: &str,
    address: &SftpAddress,
    arguments: &StorageAddArguments,
) -> Result<String, ExitCode> {
    let known_hosts = invocation.known_hosts.as_deref();
    let decided = block_on(sftp_host_key(
        address,
        known_hosts,
        arguments.host_key.as_deref(),
    ));
    let failed = |error: StorageRequestError| {
        print_error(&words.word(
            "failure.storage_check",
            &[
                ("name", name),
                ("step", "connect"),
                ("error", &describe_request_error(words, &error)),
            ],
        ));
        ExitCode::FAILURE
    };
    let shown = match decided {
        Ok(Ok(host_key)) => return Ok(host_key),
        Ok(Err(StorageRequestError::SshFailed {
            failure: SshFailure::HostKeyUnknown(shown),
            ..
        })) if arguments.host_key.is_none() && !arguments.is_yes && is_question_answerable() => {
            shown.fingerprint
        }
        Ok(Err(error)) => return Err(failed(error)),
        Err(error) => return Err(failed(StorageRequestError::Io(error))),
    };
    let Some(trusted) = trusted_fingerprint(words, address, &shown) else {
        print_lines(&[words.word("answer.cancelled", &[])]);
        return Err(ExitCode::FAILURE);
    };
    match block_on(sftp_host_key(address, None, Some(&trusted))) {
        Ok(Ok(host_key)) => Ok(host_key),
        Ok(Err(error)) => Err(failed(error)),
        Err(error) => Err(failed(StorageRequestError::Io(error))),
    }
}

/// Prints a host's key fingerprint and asks whether to trust it. Returns
/// the trusted fingerprint, or `None` for a no.
fn trusted_fingerprint(words: &Words, address: &SftpAddress, fingerprint: &str) -> Option<String> {
    print_lines(&[words.word(
        "storage.host_key_unknown",
        &[("host", &address.host), ("fingerprint", fingerprint)],
    )]);
    let question = words.word(
        "answer.question",
        &[("question", &words.word("storage.host_key_question", &[]))],
    );
    ask_yes_on(&question, &mut io::stdin().lock(), &mut io::stdout().lock())
        .then(|| fingerprint.to_owned())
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
    /// The host of an SFTP storage: a name or an address.
    #[arg(long)]
    host: Option<String>,
    /// The account on the SFTP server.
    #[arg(long)]
    user: Option<String>,
    /// The port of the SFTP server. Default: 22.
    #[arg(long)]
    port: Option<u16>,
    /// The private key an SFTP storage signs in with. Without it, the account signs in with a password.
    #[arg(long = "key-file")]
    key_file: Option<PathBuf>,
    /// The SHA256 fingerprint of the SFTP server's host key to trust, as SHA256:<Base64>.
    #[arg(long = "host-key")]
    host_key: Option<String>,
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
            ("key-file", self.key_file.is_some()),
            ("host-key", self.host_key.is_some()),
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
                let sign_in = if self.key_file.is_some() {
                    SftpSignInKind::Key
                } else {
                    SftpSignInKind::Password
                };
                return sftp_address(
                    self.host.as_deref(),
                    self.user.as_deref(),
                    self.port,
                    path.as_deref(),
                    sign_in,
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
