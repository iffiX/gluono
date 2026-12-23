//! The configuration document `config.json`: the sites, the storages, each
//! repository's local folder, the appearance and start at login.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::constants::CONFIG_FORMAT_VERSION;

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
    /// The window's language and theme, and the command line's language.
    pub appearance: Appearance,
    /// Whether the service starts when the person logs in.
    pub is_start_at_login: bool,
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
            appearance: Appearance {
                language: LanguageSetting::System,
                theme: Theme::System,
            },
            is_start_at_login: true,
        }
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
}

/// A kind of git hosting service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SiteKind {
    /// GitHub.
    Github,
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
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StorageAddress {
    /// A bucket of an S3-kind service: R2, S3, B2, COS, OSS or MinIO.
    S3 {
        /// The service's endpoint, as `https://<account>.r2.cloudflarestorage.com`.
        endpoint: String,
        /// The bucket.
        bucket: String,
        /// The region the requests are signed for, as `auto` for R2.
        region: String,
        /// Whether the bucket is addressed as `<endpoint>/<bucket>`.
        is_path_style: bool,
    },
    /// A directory of this machine or of a mounted share.
    Directory {
        /// The directory.
        path: PathBuf,
    },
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
    /// The language of the window and the command line.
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
