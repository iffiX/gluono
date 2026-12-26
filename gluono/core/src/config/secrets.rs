//! The secrets file `secrets.json`: each site's token, each storage's key and
//! the machine key. Only its owner reads it.

use std::fmt::{self, Write};

use serde::{Deserialize, Serialize};

use crate::constants::{CONFIG_FORMAT_VERSION, CONFIG_MACHINE_KEY_BYTES};

/// The secrets file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretsDocument {
    /// The file's shape, `CONFIG_FORMAT_VERSION`.
    pub version: u32,
    /// The machine key. git signs in to the service with it.
    pub machine_key: Secret,
    /// Each site's token, keyed by host and account as in `config.json`.
    pub sites: Vec<SiteToken>,
    /// Each storage's key, keyed by storage name: an S3-kind storage's key,
    /// or an SFTP storage's password or private key.
    pub storages: Vec<StorageKey>,
}

impl SecretsDocument {
    /// Returns the secrets of a new machine: a new machine key, and no token
    /// and no storage key.
    ///
    /// # Errors
    ///
    /// Returns the [`getrandom::Error`] when the system gives no random bytes.
    pub fn for_new_machine() -> Result<Self, getrandom::Error> {
        let mut bytes = [0_u8; CONFIG_MACHINE_KEY_BYTES];
        getrandom::fill(&mut bytes)?;
        let mut key = String::with_capacity(CONFIG_MACHINE_KEY_BYTES * 2);
        for byte in bytes {
            // Writing to a String does not fail.
            let _ = write!(key, "{byte:02x}");
        }
        Ok(Self {
            version: CONFIG_FORMAT_VERSION,
            machine_key: Secret::new(key),
            sites: Vec::new(),
            storages: Vec::new(),
        })
    }

    /// Returns the key of a storage.
    pub fn storage_key(&self, name: &str) -> Option<&StorageKey> {
        self.storages.iter().find(|key| key.name() == name)
    }
}

/// A site's token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SiteToken {
    /// The site's host.
    pub host: String,
    /// The site's account.
    pub account: String,
    /// The token the site's sign-in returned.
    pub token: Secret,
    /// The token that renews `token`, for a site whose tokens expire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<Secret>,
    /// When `token` expires, in seconds since the Unix epoch. `None` for a
    /// token that does not expire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<u64>,
}

/// A storage's key, keyed by the storage's name: an S3-kind storage's key,
/// or what signs in to an SFTP storage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StorageKey {
    /// An S3-kind storage's key.
    S3(S3Key),
    /// An SFTP storage's password.
    SftpPassword(SftpPassword),
    /// An SFTP storage's private key.
    SftpPrivateKey(SftpPrivateKey),
}

impl StorageKey {
    /// Returns the storage's name.
    pub fn name(&self) -> &str {
        match self {
            Self::S3(key) => &key.name,
            Self::SftpPassword(password) => &password.name,
            Self::SftpPrivateKey(key) => &key.name,
        }
    }
}

/// An S3-kind storage's key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct S3Key {
    /// The storage's name.
    pub name: String,
    /// The key's id, as the provider's console names it.
    pub access_key_id: String,
    /// The key's secret.
    pub secret_access_key: Secret,
}

/// The password of an SFTP storage's account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SftpPassword {
    /// The storage's name.
    pub name: String,
    /// The password.
    pub password: Secret,
}

/// The private key of an SFTP storage's account: the key file's text as
/// the person gave it, and its passphrase when the key has one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SftpPrivateKey {
    /// The storage's name.
    pub name: String,
    /// The key file's text.
    pub private_key: Secret,
    /// The key's passphrase, absent for a key without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passphrase: Option<Secret>,
}

/// A key or a token. Its `Debug` prints a mask, and it has no `Display`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    /// Returns a secret of the value.
    pub fn new(value: String) -> Self {
        Self(value)
    }

    /// Returns the value, for the one request or file that needs it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret(***)")
    }
}

#[cfg(test)]
// A test fails by panicking.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    #[test]
    fn a_new_machine_key_is_hex_and_differs_each_time() {
        let first = SecretsDocument::for_new_machine().unwrap();
        let second = SecretsDocument::for_new_machine().unwrap();
        let key = first.machine_key.expose();
        assert_eq!(key.len(), CONFIG_MACHINE_KEY_BYTES * 2);
        assert!(key.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(first.machine_key, second.machine_key);
    }

    #[test]
    fn no_secret_appears_in_a_debug() {
        let mut secrets = SecretsDocument::for_new_machine().unwrap();
        let machine_key = secrets.machine_key.expose().to_owned();
        secrets.sites.push(SiteToken {
            host: "github.com".to_owned(),
            account: "sample-account".to_owned(),
            token: Secret::new("site-token-sample-value".to_owned()),
            refresh_token: Some(Secret::new("site-refresh-sample-value".to_owned())),
            expires_at: Some(1_798_000_000),
        });
        secrets.storages.push(StorageKey::S3(S3Key {
            name: "r2-main".to_owned(),
            access_key_id: "sample-key-id".to_owned(),
            secret_access_key: Secret::new("storage-key-sample-value".to_owned()),
        }));
        secrets
            .storages
            .push(StorageKey::SftpPassword(SftpPassword {
                name: "sftp-nas".to_owned(),
                password: Secret::new("sftp-password-sample-value".to_owned()),
            }));
        secrets
            .storages
            .push(StorageKey::SftpPrivateKey(SftpPrivateKey {
                name: "sftp-key".to_owned(),
                private_key: Secret::new("sftp-private-key-sample-value".to_owned()),
                passphrase: Some(Secret::new("sftp-passphrase-sample-value".to_owned())),
            }));
        let texts = [
            format!("{secrets:?}"),
            format!("{secrets:#?}"),
            format!("{:?}", secrets.sites),
            format!("{:?}", secrets.storages),
            format!("{:?}", secrets.machine_key),
        ];
        for text in &texts {
            for value in [
                machine_key.as_str(),
                "site-token-sample-value",
                "site-refresh-sample-value",
                "storage-key-sample-value",
                "sftp-password-sample-value",
                "sftp-private-key-sample-value",
                "sftp-passphrase-sample-value",
            ] {
                assert!(!text.contains(value), "{value} in {text}");
            }
        }
        assert!(texts[0].contains("sample-key-id"));
    }

    #[test]
    fn each_storage_key_reads_back_as_its_own_kind() {
        let text = r#"[
            { "name": "r2-main", "access_key_id": "id", "secret_access_key": "s" },
            { "name": "sftp-nas", "password": "p" },
            { "name": "sftp-key", "private_key": "k" },
            { "name": "sftp-key-2", "private_key": "k", "passphrase": "q" }
        ]"#;
        let keys: Vec<StorageKey> = serde_json::from_str(text).unwrap();
        assert!(matches!(keys[0], StorageKey::S3(_)));
        assert!(matches!(keys[1], StorageKey::SftpPassword(_)));
        assert!(matches!(&keys[2], StorageKey::SftpPrivateKey(key) if key.passphrase.is_none()));
        assert!(matches!(&keys[3], StorageKey::SftpPrivateKey(key) if key.passphrase.is_some()));
        assert_eq!(
            serde_json::to_value(&keys).unwrap(),
            serde_json::from_str::<serde_json::Value>(text).unwrap()
        );
        assert!(
            serde_json::from_str::<StorageKey>(r#"{ "name": "x", "password": "p", "user": "u" }"#)
                .is_err()
        );
    }
}
