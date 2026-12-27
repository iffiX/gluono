//! The decisions of adding an SFTP storage that the command line and the
//! window share: what signs in, kept in `secrets.json`, and the host key
//! the storage accepts, kept in `config.json`.

use std::fs;
use std::path::{Path, PathBuf};

use crate::backends::ssh_session::{
    checked_private_key, host_key_text, key_facts, known_host_keys, parse_host_key, read_host_key,
};
use crate::config::UnknownFields;
use crate::config::{Secret, SftpAddress, SftpPassword, SftpSignInKind, StorageKey};
use crate::errors::{Refusal, ShownHostKey, SshFailure, StorageRequestError};

/// What the person gave to sign in to an SFTP storage.
#[derive(Debug, Default)]
pub struct SftpSignInFields {
    /// The password.
    pub password: Option<Secret>,
    /// The private key's file.
    pub key_file: Option<PathBuf>,
    /// The private key's passphrase.
    pub passphrase: Option<Secret>,
}

/// Returns what signs in to an SFTP storage as `secrets.json` keeps it: the
/// password, or the key file's text and its passphrase once they decode.
///
/// # Errors
///
/// Returns a [`Refusal`] with the code `storage_field_missing` without a
/// password or a key file, `ssh_key_unreadable` for a file that cannot be
/// read or holds no private key, `ssh_passphrase_missing` or
/// `ssh_passphrase_wrong`.
pub fn sftp_storage_key(
    name: &str,
    kind: SftpSignInKind,
    fields: SftpSignInFields,
) -> Result<StorageKey, Refusal> {
    match kind {
        SftpSignInKind::Password => {
            let password = fields
                .password
                .filter(|password| !password.expose().is_empty())
                .ok_or_else(|| Refusal::storage_field_missing("password"))?;
            Ok(StorageKey::SftpPassword(SftpPassword {
                name: name.to_owned(),
                password,
                unknown_fields: UnknownFields::default(),
            }))
        }
        SftpSignInKind::Key => {
            let file = fields
                .key_file
                .filter(|file| !file.as_os_str().is_empty())
                .ok_or_else(|| Refusal::storage_field_missing("key-file"))?;
            let text = fs::read_to_string(&file).map_err(|_| Refusal::ssh_key_unreadable(name))?;
            checked_private_key(name, text, fields.passphrase)
                .map(StorageKey::SftpPrivateKey)
                .map_err(|failure| Refusal::ssh_failed(name, "", 0, &failure, ""))
        }
    }
}

/// Returns the host key a new SFTP storage accepts, as `config.json`
/// keeps it: the key the host shows, when `known_hosts` holds it or its
/// fingerprint is the one the person trusted.
///
/// # Arguments
///
/// * `known_hosts` - The person's `known_hosts`, or `None` for none.
/// * `trusted` - The fingerprint the person accepted, as `SHA256:<Base64>`.
///
/// # Errors
///
/// * [`StorageRequestError::SshFailed`] with [`SshFailure::HostKeyUnknown`]
///   and the shown key's type and fingerprint, for a key neither holds.
/// * [`StorageRequestError::SshFailed`] when no connection opens.
pub async fn sftp_host_key(
    address: &SftpAddress,
    known_hosts: Option<&Path>,
    trusted: Option<&str>,
) -> Result<String, StorageRequestError> {
    let shown = read_host_key(&address.host, address.port).await?;
    let (key_type, fingerprint) = key_facts(&shown);
    let is_known = known_hosts.is_some_and(|known_hosts| {
        known_host_keys(known_hosts, &address.host, address.port)
            .iter()
            .any(|known| known.key_data() == shown.key_data())
    });
    if is_known || trusted.is_some_and(|trusted| trusted.trim() == fingerprint) {
        return Ok(host_key_text(&shown));
    }
    Err(StorageRequestError::SshFailed {
        host: address.host.clone(),
        port: address.port,
        failure: SshFailure::HostKeyUnknown(Box::new(ShownHostKey {
            key_type,
            fingerprint,
        })),
        message: String::new(),
    })
}

/// Returns the new host key of an SFTP storage whose host shows a key other
/// than the one it holds, when its fingerprint is the one the person
/// trusted. A host that shows the held key returns it.
///
/// # Errors
///
/// * [`StorageRequestError::SshFailed`] with [`SshFailure::HostKeyChanged`]
///   and the shown key's type and fingerprint, when the fingerprint is
///   another one.
/// * [`StorageRequestError::SshFailed`] when no connection opens.
pub async fn trusted_sftp_host_key(
    address: &SftpAddress,
    trusted: &str,
) -> Result<String, StorageRequestError> {
    let shown = read_host_key(&address.host, address.port).await?;
    let is_held =
        parse_host_key(&address.host_key).is_some_and(|held| held.key_data() == shown.key_data());
    let (key_type, fingerprint) = key_facts(&shown);
    if is_held || trusted.trim() == fingerprint {
        return Ok(host_key_text(&shown));
    }
    Err(StorageRequestError::SshFailed {
        host: address.host.clone(),
        port: address.port,
        failure: SshFailure::HostKeyChanged(Box::new(ShownHostKey {
            key_type,
            fingerprint,
        })),
        message: String::new(),
    })
}
