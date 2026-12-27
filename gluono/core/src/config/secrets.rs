//! The secrets file `secrets.json`: each site's token, each storage's key and
//! the machine key. Only its owner reads it.

use std::fmt::{self, Write};

use serde::de::Deserializer;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Map;

use crate::config::document::serialize_running_version;
use crate::config::unknown_fields::{entry_of, serialize_with_kind, split_kind};
use crate::config::{UnknownFields, UnknownKind};
use crate::constants::{
    CONFIG_MACHINE_KEY_BYTES, GLUONO_VERSION, STORAGE_KEY_KIND_GOOGLE_DRIVE, STORAGE_KEY_KIND_S3,
    STORAGE_KEY_KIND_SFTP_PASSWORD, STORAGE_KEY_KIND_SFTP_PRIVATE_KEY,
};

/// The secrets file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretsDocument {
    /// The version of the Gluono that last wrote the file, as read. A write
    /// writes the running version.
    #[serde(serialize_with = "serialize_running_version")]
    pub gluono: String,
    /// The machine key. git signs in to the service with it.
    pub machine_key: Secret,
    /// Each site's token, keyed by host and account as in `config.json`.
    pub sites: Vec<SiteToken>,
    /// Each storage's key, keyed by storage name: an S3-kind storage's key,
    /// an SFTP storage's password or private key, or a Google Drive
    /// storage's refresh token.
    pub storages: Vec<StorageKey>,
    /// The fields of the file this Gluono does not know.
    #[serde(flatten)]
    pub unknown_fields: UnknownFields,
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
            gluono: GLUONO_VERSION.to_owned(),
            machine_key: Secret::new(key),
            sites: Vec::new(),
            storages: Vec::new(),
            unknown_fields: UnknownFields::default(),
        })
    }

    /// Returns the key of a storage.
    pub fn storage_key(&self, name: &str) -> Option<&StorageKey> {
        self.storages.iter().find(|key| key.name() == name)
    }

    /// Returns the path of every field and every entry of the file this
    /// Gluono does not know, as `storages[0].session` or `storages[1]`.
    /// A path never holds a value.
    pub fn unknown_paths(&self) -> Vec<String> {
        let mut paths = Vec::new();
        self.unknown_fields.push_paths("", &mut paths);
        for (index, token) in self.sites.iter().enumerate() {
            token
                .unknown_fields
                .push_paths(&format!("sites[{index}]"), &mut paths);
        }
        for (index, key) in self.storages.iter().enumerate() {
            let path = format!("storages[{index}]");
            match key {
                StorageKey::S3(key) => key.unknown_fields.push_paths(&path, &mut paths),
                StorageKey::SftpPassword(key) => key.unknown_fields.push_paths(&path, &mut paths),
                StorageKey::SftpPrivateKey(key) => {
                    key.unknown_fields.push_paths(&path, &mut paths);
                }
                StorageKey::GoogleDrive(key) => key.unknown_fields.push_paths(&path, &mut paths),
                StorageKey::Unknown(_) => paths.push(path),
            }
        }
        paths
    }
}

/// A site's token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    /// The fields of the token this Gluono does not know.
    #[serde(flatten)]
    pub unknown_fields: UnknownFields,
}

/// A storage's key, keyed by the storage's name, of the kind its `kind`
/// names: an S3-kind storage's key, what signs in to an SFTP storage, or a
/// Google Drive storage's refresh token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StorageKey {
    /// An S3-kind storage's key, `s3`.
    S3(S3Key),
    /// An SFTP storage's password, `sftp_password`.
    SftpPassword(SftpPassword),
    /// An SFTP storage's private key, `sftp_private_key`.
    SftpPrivateKey(SftpPrivateKey),
    /// A Google Drive storage's refresh token, `google_drive`.
    GoogleDrive(GoogleDriveKey),
    /// A key of a kind this Gluono does not know, kept whole. Its `Debug`
    /// names its fields alone.
    Unknown(UnknownKind),
}

impl StorageKey {
    /// Returns the storage's name, empty for a key of a kind this Gluono
    /// does not know that names none.
    pub fn name(&self) -> &str {
        match self {
            Self::S3(key) => &key.name,
            Self::SftpPassword(password) => &password.name,
            Self::SftpPrivateKey(key) => &key.name,
            Self::GoogleDrive(key) => &key.name,
            Self::Unknown(entry) => entry.fields.text("name").unwrap_or_default(),
        }
    }
}

impl Serialize for StorageKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::S3(key) => serialize_with_kind(STORAGE_KEY_KIND_S3, key, serializer),
            Self::SftpPassword(key) => {
                serialize_with_kind(STORAGE_KEY_KIND_SFTP_PASSWORD, key, serializer)
            }
            Self::SftpPrivateKey(key) => {
                serialize_with_kind(STORAGE_KEY_KIND_SFTP_PRIVATE_KEY, key, serializer)
            }
            Self::GoogleDrive(key) => {
                serialize_with_kind(STORAGE_KEY_KIND_GOOGLE_DRIVE, key, serializer)
            }
            Self::Unknown(entry) => entry.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for StorageKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let (kind, fields) = split_kind::<D::Error>(Map::deserialize(deserializer)?)?;
        match kind.as_str() {
            STORAGE_KEY_KIND_S3 => entry_of(fields).map(Self::S3),
            STORAGE_KEY_KIND_SFTP_PASSWORD => entry_of(fields).map(Self::SftpPassword),
            STORAGE_KEY_KIND_SFTP_PRIVATE_KEY => entry_of(fields).map(Self::SftpPrivateKey),
            STORAGE_KEY_KIND_GOOGLE_DRIVE => entry_of(fields).map(Self::GoogleDrive),
            _ => Ok(Self::Unknown(UnknownKind::new(kind, fields))),
        }
    }
}

/// An S3-kind storage's key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct S3Key {
    /// The storage's name.
    pub name: String,
    /// The key's id, as the provider's console names it.
    pub access_key_id: String,
    /// The key's secret.
    pub secret_access_key: Secret,
    /// The fields of the key this Gluono does not know.
    #[serde(flatten)]
    pub unknown_fields: UnknownFields,
}

/// The password of an SFTP storage's account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SftpPassword {
    /// The storage's name.
    pub name: String,
    /// The password.
    pub password: Secret,
    /// The fields of the key this Gluono does not know.
    #[serde(flatten)]
    pub unknown_fields: UnknownFields,
}

/// The private key of an SFTP storage's account: the key file's text as
/// the person gave it, and its passphrase when the key has one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SftpPrivateKey {
    /// The storage's name.
    pub name: String,
    /// The key file's text.
    pub private_key: Secret,
    /// The key's passphrase, absent for a key without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passphrase: Option<Secret>,
    /// The fields of the key this Gluono does not know.
    #[serde(flatten)]
    pub unknown_fields: UnknownFields,
}

/// The refresh token of a Google Drive storage's sign-in. The access token
/// it renews lives in the memory of a process alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoogleDriveKey {
    /// The storage's name.
    pub name: String,
    /// The refresh token the sign-in returned.
    pub refresh_token: Secret,
    /// The fields of the key this Gluono does not know.
    #[serde(flatten)]
    pub unknown_fields: UnknownFields,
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
            unknown_fields: UnknownFields::default(),
        });
        secrets.storages.push(StorageKey::S3(S3Key {
            name: "r2-main".to_owned(),
            access_key_id: "sample-key-id".to_owned(),
            secret_access_key: Secret::new("storage-key-sample-value".to_owned()),
            unknown_fields: UnknownFields::default(),
        }));
        secrets
            .storages
            .push(StorageKey::SftpPassword(SftpPassword {
                name: "sftp-nas".to_owned(),
                password: Secret::new("sftp-password-sample-value".to_owned()),
                unknown_fields: UnknownFields::default(),
            }));
        secrets
            .storages
            .push(StorageKey::SftpPrivateKey(SftpPrivateKey {
                name: "sftp-key".to_owned(),
                private_key: Secret::new("sftp-private-key-sample-value".to_owned()),
                passphrase: Some(Secret::new("sftp-passphrase-sample-value".to_owned())),
                unknown_fields: UnknownFields::default(),
            }));
        secrets
            .storages
            .push(StorageKey::GoogleDrive(GoogleDriveKey {
                name: "drive-iris".to_owned(),
                refresh_token: Secret::new("drive-refresh-sample-value".to_owned()),
                unknown_fields: UnknownFields::default(),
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
                "drive-refresh-sample-value",
            ] {
                assert!(!text.contains(value), "{value} in {text}");
            }
        }
        assert!(texts[0].contains("sample-key-id"));
    }

    #[test]
    fn each_storage_key_reads_back_as_its_own_kind() {
        let text = r#"[
            { "kind": "s3", "name": "r2-main", "access_key_id": "id", "secret_access_key": "s" },
            { "kind": "sftp_password", "name": "sftp-nas", "password": "p" },
            { "kind": "sftp_private_key", "name": "sftp-key", "private_key": "k" },
            { "kind": "sftp_private_key", "name": "sftp-key-2", "private_key": "k",
              "passphrase": "q" },
            { "kind": "onedrive_token", "name": "drive", "refresh": "r" },
            { "kind": "google_drive", "name": "drive-iris", "refresh_token": "t" }
        ]"#;
        let keys: Vec<StorageKey> = serde_json::from_str(text).unwrap();
        assert!(matches!(keys[0], StorageKey::S3(_)));
        assert!(matches!(keys[1], StorageKey::SftpPassword(_)));
        assert!(matches!(&keys[2], StorageKey::SftpPrivateKey(key) if key.passphrase.is_none()));
        assert!(matches!(&keys[3], StorageKey::SftpPrivateKey(key) if key.passphrase.is_some()));
        assert!(matches!(&keys[4], StorageKey::Unknown(entry) if entry.kind == "onedrive_token"));
        assert_eq!(keys[4].name(), "drive");
        assert!(matches!(&keys[5], StorageKey::GoogleDrive(key) if key.name == "drive-iris"));
        assert_eq!(
            serde_json::to_value(&keys).unwrap(),
            serde_json::from_str::<serde_json::Value>(text).unwrap()
        );
        for refused in [
            r#"{ "name": "x", "password": "p" }"#,
            r#"{ "kind": "sftp_password", "name": "x" }"#,
            r#"{ "kind": "s3", "name": "x", "access_key_id": 7, "secret_access_key": "s" }"#,
            r#"{ "kind": "google_drive", "name": "x" }"#,
        ] {
            assert!(
                serde_json::from_str::<StorageKey>(refused).is_err(),
                "{refused}"
            );
        }
    }

    #[test]
    fn a_secrets_file_keeps_every_unknown_field_and_key_and_shows_no_value() {
        let text = r#"{
  "gluono": "0.9.0",
  "machine_key": "machine-key-sample-value",
  "sites": [
    {
      "host": "github.com",
      "account": "a",
      "token": "site-token-sample-value",
      "token_kind": "fine_grained",
      "signing_key": "planted-site-signing-key"
    }
  ],
  "storages": [
    {
      "kind": "s3",
      "name": "r2-main",
      "access_key_id": "id",
      "secret_access_key": "storage-key-sample-value",
      "session_token": "planted-session-token"
    },
    {
      "kind": "onedrive_token",
      "name": "drive",
      "refresh_token": "planted-drive-refresh"
    }
  ],
  "vault": {
    "salt": "planted-vault-salt"
  }
}
"#;
        let secrets: SecretsDocument = serde_json::from_str(text).unwrap();
        assert_eq!(
            secrets.unknown_paths(),
            [
                "vault",
                "sites[0].token_kind",
                "sites[0].signing_key",
                "storages[0].session_token",
                "storages[1]",
            ]
        );
        let mut written = serde_json::to_string_pretty(&secrets).unwrap();
        written.push('\n');
        assert_eq!(
            written,
            text.replacen("\"0.9.0\"", &format!("\"{GLUONO_VERSION}\""), 1)
        );
        let debug = format!("{secrets:?} {secrets:#?}");
        for value in [
            "machine-key-sample-value",
            "site-token-sample-value",
            "storage-key-sample-value",
            "planted",
        ] {
            assert!(!debug.contains(value), "{value} in {debug}");
        }
        assert!(debug.contains("session_token"), "{debug}");
    }
}
