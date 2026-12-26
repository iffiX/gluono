//! The configuration document `config.json`: the sites, the storages, each
//! repository's local folder, the appearance, start at login and the
//! service's port.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::backends::S3Provider;
use crate::constants::{CONFIG_FORMAT_VERSION, STORAGE_NAME_LENGTH_MAX};

/// The configuration document. Everything Gluono sets up on a machine is a
/// function of it and of the secrets file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigDocument {
    /// The document's shape, `CONFIG_FORMAT_VERSION`.
    pub version: u32,
    /// The sites, in the order they were added.
    pub sites: Vec<Site>,
    /// The storages, in the order they were added.
    pub storages: Vec<Storage>,
    /// The repositories with a local folder on this machine.
    pub repositories: Vec<Repository>,
    /// The parent folder the last clone went into, or `None` before the first
    /// clone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clone_parent: Option<PathBuf>,
    /// The window's language and theme.
    pub appearance: Appearance,
    /// Whether the service starts when the person logs in.
    pub is_start_at_login: bool,
    /// The port the service moved to when the port repositories name was
    /// held, or `None` for that port.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_port: Option<u16>,
}

impl ConfigDocument {
    /// Returns the storage of a name.
    pub fn storage(&self, name: &str) -> Option<&Storage> {
        self.storages.iter().find(|storage| storage.name == name)
    }

    /// Returns the port repositories name and the port this account's
    /// service listens on: the recorded port, else the named one.
    ///
    /// # Arguments
    ///
    /// * `named_port` - The port repositories name, 23246 under `--dev`.
    pub fn service_ports(&self, named_port: u16) -> ServicePorts {
        ServicePorts {
            named: named_port,
            own: self.service_port.unwrap_or(named_port),
        }
    }
}

impl Default for ConfigDocument {
    /// Returns the document of a new machine: no site, no storage, no
    /// repository, the system's language and theme, start at login on.
    fn default() -> Self {
        Self {
            version: CONFIG_FORMAT_VERSION,
            sites: Vec::new(),
            storages: Vec::new(),
            repositories: Vec::new(),
            clone_parent: None,
            appearance: Appearance {
                language: LanguageSetting::System,
                theme: Theme::System,
            },
            is_start_at_login: true,
            service_port: None,
        }
    }
}

/// The port repositories name and the port this account's service listens
/// on. Gluono's git configuration file rewrites the first to the second
/// when they differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServicePorts {
    /// The port of the address every repository's `.lfsconfig` names.
    pub named: u16,
    /// The port this account's service listens on.
    pub own: u16,
}

impl ServicePorts {
    /// Returns the ports of a service that listens on the port repositories
    /// name.
    pub fn unmoved(port: u16) -> Self {
        Self {
            named: port,
            own: port,
        }
    }

    /// Returns whether the service listens on another port than the one
    /// repositories name.
    pub fn is_moved(&self) -> bool {
        self.named != self.own
    }
}

/// An account on a git hosting service. Its token is in the secrets file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    /// The hosting service's kind.
    pub kind: SiteKind,
    /// The host, as `github.com`.
    pub host: String,
    /// The account's name on the host.
    pub account: String,
    /// The scopes the site granted at the sign-in, or `None` for a sign-in
    /// that stored none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scopes: Option<Vec<String>>,
    /// Whether git uses this sign-in: Gluono's git configuration file gives
    /// git Gluono's credential helper for the site's HTTPS address and the
    /// HTTPS address in place of its SSH ones. Absent means on.
    #[serde(default = "is_on", skip_serializing_if = "is_on_value")]
    pub is_used_by_git: bool,
}

/// The default of a switch that is on unless the file says otherwise.
fn is_on() -> bool {
    true
}

/// Returns whether a switch is on, which a file leaves out.
// serde passes the field by reference.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_on_value(value: &bool) -> bool {
    *value
}

/// A kind of git hosting service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SiteKind {
    /// GitHub.
    Github,
}

/// Returns whether the text is a storage name: lowercase letters, digits
/// and hyphens, at most 63, neither starting nor ending with a hyphen.
pub fn is_storage_name(text: &str) -> bool {
    (1..=STORAGE_NAME_LENGTH_MAX).contains(&text.len())
        && !text.starts_with('-')
        && !text.ends_with('-')
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// A configured place for LFS objects. Its key is in the secrets file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Storage {
    /// The name `.lfsconfig` addresses the storage by. Equal on every machine.
    pub name: String,
    /// The storage's kind and the kind's address.
    pub address: StorageAddress,
}

/// A storage's kind and the address fields of that kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StorageAddress {
    /// A bucket of an S3-kind service: R2, S3, B2, COS, OSS or MinIO.
    S3(S3Address),
    /// A directory of this machine or of a mounted share.
    Directory(DirectoryAddress),
    /// A directory of a server the person reaches with SSH.
    Sftp(SftpAddress),
}

/// The address of a bucket of an S3-kind service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct S3Address {
    /// The service's provider. The fields below are composed from its
    /// fields.
    pub provider: S3Provider,
    /// The service's endpoint, as `https://<account>.r2.cloudflarestorage.com`.
    pub endpoint: String,
    /// The bucket.
    pub bucket: String,
    /// The region the requests are signed for, as `auto` for R2.
    pub region: String,
    /// Whether the bucket is addressed as `<endpoint>/<bucket>`.
    pub is_path_style: bool,
}

/// The address of a directory storage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectoryAddress {
    /// The directory, an absolute path.
    pub path: PathBuf,
}

/// The address of an SFTP storage. What signs in is in `secrets.json`,
/// under the storage's name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SftpAddress {
    /// The server's host name or address.
    pub host: String,
    /// The account on the server.
    pub user: String,
    /// The server's port.
    pub port: u16,
    /// The directory on the server, an absolute path.
    pub path: String,
    /// How the account signs in.
    pub sign_in: SftpSignInKind,
    /// The server's public key the person accepted, as OpenSSH writes it:
    /// its type and its key in Base64. A connection accepts this key alone.
    pub host_key: String,
}

/// How an SFTP storage's account signs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SftpSignInKind {
    /// A password.
    Password,
    /// A private key, with its passphrase when it has one.
    Key,
}

/// A repository of a site with a local folder on this machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repository {
    /// The host of the repository's site.
    pub host: String,
    /// The repository's owner and name on its site, as `owner/name`.
    pub name: String,
    /// The local clone's folder.
    pub folder: PathBuf,
}

/// The language and the theme.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Appearance {
    /// The window's language.
    pub language: LanguageSetting,
    /// The window's theme.
    pub theme: Theme,
}

/// The language the person chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LanguageSetting {
    /// The system's language.
    #[serde(rename = "system")]
    System,
    /// English.
    #[serde(rename = "en")]
    English,
    /// Simplified Chinese.
    #[serde(rename = "zh-CN")]
    Chinese,
}

/// The window's theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// The system's theme.
    System,
    /// Light.
    Light,
    /// Dark.
    Dark,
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
    fn a_storage_reads_from_the_shape_of_files_md() {
        let text = r#"[
            { "name": "r2-main",
              "address": { "kind": "s3", "provider": "r2",
                           "endpoint": "https://4f2a.r2.cloudflarestorage.com",
                           "bucket": "gluono-main", "region": "auto", "is_path_style": true } },
            { "name": "lab-nas", "address": { "kind": "directory", "path": "/mnt/nas/gluono" } },
            { "name": "sftp-nas", "address": { "kind": "sftp", "host": "nas", "user": "backup",
                                                "port": 22, "path": "/srv", "sign_in": "password",
                                                "host_key": "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5" } },
            { "name": "sftp-nas-2", "address": { "kind": "sftp", "host": "nas", "user": "backup",
                                                  "port": 2222, "path": "/srv", "sign_in": "key",
                                                  "host_key": "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5" } }
        ]"#;
        let storages: Vec<Storage> = serde_json::from_str(text).unwrap();
        assert_eq!(
            storages[0].address,
            StorageAddress::S3(S3Address {
                provider: S3Provider::R2,
                endpoint: "https://4f2a.r2.cloudflarestorage.com".to_owned(),
                bucket: "gluono-main".to_owned(),
                region: "auto".to_owned(),
                is_path_style: true,
            })
        );
        let json = serde_json::to_value(&storages).unwrap();
        assert_eq!(
            json,
            serde_json::from_str::<serde_json::Value>(text).unwrap()
        );
    }

    #[test]
    fn an_unknown_field_of_an_address_is_refused() {
        for text in [
            r#"{ "kind": "directory", "path": "/x", "bucket": "b" }"#,
            r#"{ "kind": "s3", "provider": "r2", "endpoint": "https://e", "bucket": "b",
                 "region": "auto", "is_path_style": true, "secret_access_key": "k" }"#,
            r#"{ "kind": "sftp", "host": "nas", "user": "u", "port": 22, "path": "/x",
                 "sign_in": "password" }"#,
            r#"{ "kind": "sftp", "host": "nas", "user": "u", "port": 22, "path": "/x",
                 "sign_in": "password", "host_key": "k", "password": "p" }"#,
            r#"{ "kind": "sftp", "host": "nas", "user": "u", "port": 22, "path": "/x",
                 "sign_in": "agent", "host_key": "k" }"#,
        ] {
            assert!(
                serde_json::from_str::<StorageAddress>(text).is_err(),
                "{text}"
            );
        }
    }

    #[test]
    fn a_site_without_the_switch_is_used_by_git_and_only_off_is_written() {
        let site: Site =
            serde_json::from_str(r#"{ "kind": "github", "host": "github.com", "account": "a" }"#)
                .unwrap();
        assert!(site.is_used_by_git);
        assert!(
            !serde_json::to_string(&site)
                .unwrap()
                .contains("is_used_by_git")
        );
        let off = Site {
            is_used_by_git: false,
            ..site
        };
        let text = serde_json::to_string(&off).unwrap();
        assert!(text.contains("\"is_used_by_git\":false"), "{text}");
        assert_eq!(serde_json::from_str::<Site>(&text).unwrap(), off);
    }

    #[test]
    fn a_storage_name_is_a_lowercase_word() {
        for name in ["r2-main", "lab-nas", "a", "s3-gluono-2"] {
            assert!(is_storage_name(name), "{name}");
        }
        let long = "a".repeat(64);
        for name in [
            "",
            "R2",
            "-a",
            "a-",
            "a_b",
            "a.b",
            "a/b",
            "名",
            long.as_str(),
        ] {
            assert!(!is_storage_name(name), "{name}");
        }
    }
}
