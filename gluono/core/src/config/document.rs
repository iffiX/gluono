//! The configuration document `config.json`: the sites, the storages, each
//! repository's local folder, the appearance, start at login and the
//! service's port.

use std::path::PathBuf;

use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;

use crate::backends::S3Provider;
use crate::config::known_entries::is_kind_outside;
use crate::constants::{
    GITHUB_KIND_NAME, GITLAB_KIND_NAME, GLUONO_VERSION, STORAGE_KIND_DIRECTORY,
    STORAGE_KIND_GOOGLE_DRIVE, STORAGE_KIND_S3, STORAGE_KIND_SFTP, STORAGE_NAME_LENGTH_MAX,
};

/// Writes the version of the running Gluono in place of the version a file
/// was read with.
///
/// # Errors
///
/// Returns the serializer's error.
pub(crate) fn serialize_running_version<S: Serializer>(
    _read: &str,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(GLUONO_VERSION)
}

/// The configuration document. Everything Gluono sets up on a machine is a
/// function of it and of the secrets file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigDocument {
    /// The version of the Gluono that last wrote the file, as read. A write
    /// writes the running version.
    #[serde(serialize_with = "serialize_running_version")]
    pub gluono: String,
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
            gluono: GLUONO_VERSION.to_owned(),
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

impl Site {
    /// Returns whether a site, as the file holds it, is of a kind this
    /// Gluono does not know.
    pub(crate) fn is_kind_unknown(entry: &Value) -> bool {
        is_kind_outside(Some(entry), &[GITHUB_KIND_NAME, GITLAB_KIND_NAME])
    }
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
    /// GitLab.
    Gitlab,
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
pub struct Storage {
    /// The name `.lfsconfig` addresses the storage by. Equal on every machine.
    pub name: String,
    /// The storage's kind and the kind's address.
    pub address: StorageAddress,
}

impl Storage {
    /// Returns whether a storage, as the file holds it, has an address of a
    /// kind this Gluono does not know.
    pub(crate) fn is_kind_unknown(entry: &Value) -> bool {
        is_kind_outside(
            entry.get("address"),
            &[
                STORAGE_KIND_S3,
                STORAGE_KIND_DIRECTORY,
                STORAGE_KIND_SFTP,
                STORAGE_KIND_GOOGLE_DRIVE,
            ],
        )
    }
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
    /// A folder of a Google Drive.
    GoogleDrive(GoogleDriveAddress),
}

/// The address of a bucket of an S3-kind service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
pub struct DirectoryAddress {
    /// The directory, an absolute path.
    pub path: PathBuf,
}

/// The address of an SFTP storage. What signs in is in `secrets.json`,
/// under the storage's name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

/// The address of a Google Drive storage: the account its sign-in named
/// and the folder its objects lie in. The refresh token is in
/// `secrets.json`, under the storage's name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoogleDriveAddress {
    /// The account's e-mail address, as Google named it at the sign-in.
    pub account: String,
    /// The folder's name in My Drive when the storage was added.
    pub folder: String,
    /// The folder's id. Every request names the folder by it.
    pub folder_id: String,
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
pub struct Repository {
    /// The host of the repository's site.
    pub host: String,
    /// The repository's path on its site: `owner/name` on GitHub,
    /// `group/subgroup/project` of two parts or more on GitLab.
    pub name: String,
    /// The local clone's folder.
    pub folder: PathBuf,
}

/// The language and the theme.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    use crate::config::{StoredFile, read_stored};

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
                                                  "host_key": "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5" } },
            { "name": "drive-iris", "address": { "kind": "google_drive",
                                                  "account": "iris@example.com", "folder": "Gluono",
                                                  "folder_id": "1sample-folder-id" } }
        ]"#;
        let storages: Vec<Storage> = serde_json::from_str(text).unwrap();
        assert!(matches!(
            &storages[4].address,
            StorageAddress::GoogleDrive(address)
                if address.account == "iris@example.com" && address.folder_id == "1sample-folder-id"
        ));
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
    fn an_address_with_a_known_field_missing_or_of_the_wrong_type_is_refused() {
        for text in [
            r#"{ "kind": "directory" }"#,
            r#"{ "kind": "directory", "path": 7 }"#,
            r#"{ "kind": "s3", "provider": 7, "endpoint": "https://e", "bucket": "b",
                 "region": "auto", "is_path_style": true }"#,
            r#"{ "kind": "sftp", "host": "nas", "user": "u", "port": 22, "path": "/x",
                 "sign_in": "password" }"#,
            r#"{ "kind": "sftp", "host": "nas", "user": "u", "port": "22", "path": "/x",
                 "sign_in": "password", "host_key": "k" }"#,
            r#"{ "kind": "google_drive", "account": "iris@example.com", "folder": "Gluono" }"#,
            r#"{ "path": "/x" }"#,
        ] {
            assert!(
                serde_json::from_str::<StorageAddress>(text).is_err(),
                "{text}"
            );
        }
    }

    #[test]
    fn a_document_ignores_unknown_fields_sections_and_kinds() {
        let text = r#"{
  "gluono": "0.9.0",
  "sites": [
    { "kind": "github", "host": "github.com", "account": "a", "avatar": "https://x/a.png" },
    { "kind": "gitea", "host": "gitea.com", "account": "b", "group": { "id": 12 } }
  ],
  "storages": [
    { "name": "lab-nas", "address": { "kind": "directory", "path": "/srv", "mount": "nfs" },
      "is_public_download": false },
    { "name": "drive", "address": { "kind": "onedrive", "folder": "abc" } }
  ],
  "repositories": [
    { "host": "github.com", "name": "a/atlas", "folder": "/w/atlas", "pinned": true }
  ],
  "appearance": { "language": "zh-CN", "theme": "dark", "font_size": 14 },
  "is_start_at_login": true,
  "profiles": [1, 2.5, "three", null]
}"#;
        let document: ConfigDocument = read_stored(StoredFile::Config, text).unwrap();
        assert_eq!(document.sites.len(), 1);
        assert_eq!(document.sites[0].account, "a");
        assert_eq!(document.storages.len(), 1);
        assert_eq!(document.storages[0].name, "lab-nas");
        assert_eq!(document.repositories.len(), 1);
        assert_eq!(document.appearance.language, LanguageSetting::Chinese);
        let written = serde_json::to_string(&document).unwrap();
        for unknown in [
            "0.9.0",
            "avatar",
            "gitea",
            "mount",
            "is_public_download",
            "onedrive",
            "pinned",
            "font_size",
            "profiles",
        ] {
            assert!(!written.contains(unknown), "{unknown} in {written}");
        }
        assert!(written.starts_with(&format!(r#"{{"gluono":"{GLUONO_VERSION}","sites""#)));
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
