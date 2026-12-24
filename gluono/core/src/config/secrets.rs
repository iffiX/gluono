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
    /// Each S3-kind storage's key, keyed by storage name.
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
        self.storages.iter().find(|key| key.name == name)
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

/// An S3-kind storage's key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorageKey {
    /// The storage's name.
    pub name: String,
    /// The key's id, as the provider's console names it.
    pub access_key_id: String,
    /// The key's secret.
    pub secret_access_key: Secret,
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
        secrets.storages.push(StorageKey {
            name: "r2-main".to_owned(),
            access_key_id: "sample-key-id".to_owned(),
            secret_access_key: Secret::new("storage-key-sample-value".to_owned()),
        });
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
            ] {
                assert!(!text.contains(value), "{value} in {text}");
            }
        }
        assert!(texts[0].contains("sample-key-id"));
    }
}
