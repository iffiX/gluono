//! The configuration document `config.json`: the sites, the storages, each
//! repository's local folder, the appearance, start at login and the
//! service's port.

use std::path::PathBuf;

use serde::de::Deserializer;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Map;

use crate::backends::S3Provider;
use crate::config::unknown_fields::{entry_of, is_value_unknown, serialize_with_kind, split_kind};
use crate::config::{StorageKey, UnknownFields, UnknownKind};
use crate::constants::{
    CONFIG_KIND_FIELD, GLUONO_VERSION, STORAGE_KIND_DIRECTORY, STORAGE_KIND_GOOGLE_DRIVE,
    STORAGE_KIND_S3, STORAGE_KIND_SFTP, STORAGE_NAME_LENGTH_MAX,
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
#[serde(from = "ConfigDocumentFile", into = "ConfigDocumentFile")]
pub struct ConfigDocument {
    /// The version of the Gluono that last wrote the file, as read. A write
    /// writes the running version.
    pub gluono: String,
    /// The sites of a kind this Gluono knows, in the order they were added.
    pub sites: Vec<Site>,
    /// The sites of a kind this Gluono does not know, kept whole and never
    /// used. They are written after the others.
    pub unknown_sites: Vec<UnknownKind>,
    /// The storages, in the order they were added.
    pub storages: Vec<Storage>,
    /// The repositories with a local folder on this machine.
    pub repositories: Vec<Repository>,
    /// The parent folder the last clone went into, or `None` before the first
    /// clone.
    pub clone_parent: Option<PathBuf>,
    /// The window's language and theme.
    pub appearance: Appearance,
    /// Whether the service starts when the person logs in.
    pub is_start_at_login: bool,
    /// The port the service moved to when the port repositories name was
    /// held, or `None` for that port.
    pub service_port: Option<u16>,
    /// The fields of the document this Gluono does not know.
    pub unknown_fields: UnknownFields,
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

    /// Returns the path of every field and every entry of the document this
    /// Gluono does not know, as `sites[0].avatar` or `storages[2]`.
    pub fn unknown_paths(&self) -> Vec<String> {
        let mut paths = Vec::new();
        self.unknown_fields.push_paths("", &mut paths);
        for (index, site) in self.sites.iter().enumerate() {
            site.unknown_fields
                .push_paths(&format!("sites[{index}]"), &mut paths);
        }
        for index in 0..self.unknown_sites.len() {
            paths.push(format!("sites[{}]", self.sites.len() + index));
        }
        for (index, storage) in self.storages.iter().enumerate() {
            let path = format!("storages[{index}]");
            storage.unknown_fields.push_paths(&path, &mut paths);
            let address = format!("{path}.address");
            match &storage.address {
                StorageAddress::S3(fields) => {
                    fields.unknown_fields.push_paths(&address, &mut paths)
                }
                StorageAddress::Directory(fields) => {
                    fields.unknown_fields.push_paths(&address, &mut paths);
                }
                StorageAddress::Sftp(fields) => {
                    fields.unknown_fields.push_paths(&address, &mut paths);
                }
                StorageAddress::GoogleDrive(fields) => {
                    fields.unknown_fields.push_paths(&address, &mut paths);
                }
                StorageAddress::Unknown(_) => paths.push(address),
            }
        }
        for (index, repository) in self.repositories.iter().enumerate() {
            repository
                .unknown_fields
                .push_paths(&format!("repositories[{index}]"), &mut paths);
        }
        self.appearance
            .unknown_fields
            .push_paths("appearance", &mut paths);
        paths
    }
}

impl Default for ConfigDocument {
    /// Returns the document of a new machine: no site, no storage, no
    /// repository, the system's language and theme, start at login on.
    fn default() -> Self {
        Self {
            gluono: GLUONO_VERSION.to_owned(),
            sites: Vec::new(),
            unknown_sites: Vec::new(),
            storages: Vec::new(),
            repositories: Vec::new(),
            clone_parent: None,
            appearance: Appearance {
                language: LanguageSetting::System,
                theme: Theme::System,
                unknown_fields: UnknownFields::default(),
            },
            is_start_at_login: true,
            service_port: None,
            unknown_fields: UnknownFields::default(),
        }
    }
}

/// `config.json` as the file holds it: the sites of every kind in one list.
#[derive(Clone, Serialize, Deserialize)]
struct ConfigDocumentFile {
    #[serde(serialize_with = "serialize_running_version")]
    gluono: String,
    sites: Vec<SiteEntry>,
    storages: Vec<Storage>,
    repositories: Vec<Repository>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    clone_parent: Option<PathBuf>,
    appearance: Appearance,
    is_start_at_login: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    service_port: Option<u16>,
    #[serde(flatten)]
    unknown_fields: UnknownFields,
}

impl From<ConfigDocumentFile> for ConfigDocument {
    fn from(file: ConfigDocumentFile) -> Self {
        let (sites, unknown_sites) = split_sites(file.sites);
        Self {
            gluono: file.gluono,
            sites,
            unknown_sites,
            storages: file.storages,
            repositories: file.repositories,
            clone_parent: file.clone_parent,
            appearance: file.appearance,
            is_start_at_login: file.is_start_at_login,
            service_port: file.service_port,
            unknown_fields: file.unknown_fields,
        }
    }
}

impl From<ConfigDocument> for ConfigDocumentFile {
    fn from(document: ConfigDocument) -> Self {
        Self {
            gluono: document.gluono,
            sites: join_sites(document.sites, document.unknown_sites),
            storages: document.storages,
            repositories: document.repositories,
            clone_parent: document.clone_parent,
            appearance: document.appearance,
            is_start_at_login: document.is_start_at_login,
            service_port: document.service_port,
            unknown_fields: document.unknown_fields,
        }
    }
}

/// Returns the sites of a kind this Gluono knows and the others, each in
/// the list's order.
pub(crate) fn split_sites(entries: Vec<SiteEntry>) -> (Vec<Site>, Vec<UnknownKind>) {
    let mut sites = Vec::new();
    let mut unknown = Vec::new();
    for entry in entries {
        match entry {
            SiteEntry::Known(site) => sites.push(site),
            SiteEntry::Unknown(entry) => unknown.push(entry),
        }
    }
    (sites, unknown)
}

/// Returns one list of the sites: those of a kind this Gluono knows, then
/// the others.
pub(crate) fn join_sites(sites: Vec<Site>, unknown: Vec<UnknownKind>) -> Vec<SiteEntry> {
    sites
        .into_iter()
        .map(SiteEntry::Known)
        .chain(unknown.into_iter().map(SiteEntry::Unknown))
        .collect()
}

/// A site as a file holds it: of a kind this Gluono knows, or kept whole.
#[derive(Clone)]
pub(crate) enum SiteEntry {
    /// A site of a kind this Gluono knows.
    Known(Site),
    /// A site of a later Gluono's kind.
    Unknown(UnknownKind),
}

impl Serialize for SiteEntry {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Known(site) => site.serialize(serializer),
            Self::Unknown(entry) => entry.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for SiteEntry {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let fields = Map::deserialize(deserializer)?;
        let (kind, rest) = split_kind::<D::Error>(fields.clone())?;
        if is_value_unknown::<SiteKind>(&fields, CONFIG_KIND_FIELD) {
            return Ok(Self::Unknown(UnknownKind::new(kind, rest)));
        }
        entry_of(fields).map(Self::Known)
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
    /// The fields of the site this Gluono does not know.
    #[serde(flatten)]
    pub unknown_fields: UnknownFields,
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
pub struct Storage {
    /// The name `.lfsconfig` addresses the storage by. Equal on every machine.
    pub name: String,
    /// The storage's kind and the kind's address.
    pub address: StorageAddress,
    /// The fields of the storage this Gluono does not know.
    #[serde(flatten)]
    pub unknown_fields: UnknownFields,
}

impl Storage {
    /// Returns the kind of a storage this Gluono cannot use: its address's
    /// kind, or its key's, when this Gluono does not know it. A storage
    /// whose kinds it knows returns `None`.
    ///
    /// # Arguments
    ///
    /// * `key` - The storage's key from the secrets file.
    pub fn unknown_kind<'a>(&'a self, key: Option<&'a StorageKey>) -> Option<&'a str> {
        match (&self.address, key) {
            (StorageAddress::Unknown(entry), _) | (_, Some(StorageKey::Unknown(entry))) => {
                Some(&entry.kind)
            }
            _ => None,
        }
    }
}

/// A storage's kind and the address fields of that kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StorageAddress {
    /// A bucket of an S3-kind service: R2, S3, B2, COS, OSS or MinIO.
    S3(S3Address),
    /// A directory of this machine or of a mounted share.
    Directory(DirectoryAddress),
    /// A directory of a server the person reaches with SSH.
    Sftp(SftpAddress),
    /// A folder of a Google Drive.
    GoogleDrive(GoogleDriveAddress),
    /// An address of a kind this Gluono does not know, or of a provider or
    /// a sign-in it does not know, kept whole.
    Unknown(UnknownKind),
}

impl Serialize for StorageAddress {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::S3(address) => serialize_with_kind(STORAGE_KIND_S3, address, serializer),
            Self::Directory(address) => {
                serialize_with_kind(STORAGE_KIND_DIRECTORY, address, serializer)
            }
            Self::Sftp(address) => serialize_with_kind(STORAGE_KIND_SFTP, address, serializer),
            Self::GoogleDrive(address) => {
                serialize_with_kind(STORAGE_KIND_GOOGLE_DRIVE, address, serializer)
            }
            Self::Unknown(entry) => entry.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for StorageAddress {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let (kind, fields) = split_kind::<D::Error>(Map::deserialize(deserializer)?)?;
        let is_variant_unknown = match kind.as_str() {
            STORAGE_KIND_S3 => is_value_unknown::<S3Provider>(&fields, "provider"),
            STORAGE_KIND_SFTP => is_value_unknown::<SftpSignInKind>(&fields, "sign_in"),
            STORAGE_KIND_DIRECTORY | STORAGE_KIND_GOOGLE_DRIVE => false,
            _ => true,
        };
        if is_variant_unknown {
            return Ok(Self::Unknown(UnknownKind::new(kind, fields)));
        }
        match kind.as_str() {
            STORAGE_KIND_S3 => entry_of(fields).map(Self::S3),
            STORAGE_KIND_SFTP => entry_of(fields).map(Self::Sftp),
            STORAGE_KIND_GOOGLE_DRIVE => entry_of(fields).map(Self::GoogleDrive),
            _ => entry_of(fields).map(Self::Directory),
        }
    }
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
    /// The fields of the address this Gluono does not know.
    #[serde(flatten)]
    pub unknown_fields: UnknownFields,
}

/// The address of a directory storage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectoryAddress {
    /// The directory, an absolute path.
    pub path: PathBuf,
    /// The fields of the address this Gluono does not know.
    #[serde(flatten)]
    pub unknown_fields: UnknownFields,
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
    /// The fields of the address this Gluono does not know.
    #[serde(flatten)]
    pub unknown_fields: UnknownFields,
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
    /// The fields of the address this Gluono does not know.
    #[serde(flatten)]
    pub unknown_fields: UnknownFields,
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
    /// The repository's owner and name on its site, as `owner/name`.
    pub name: String,
    /// The local clone's folder.
    pub folder: PathBuf,
    /// The fields of the repository this Gluono does not know.
    #[serde(flatten)]
    pub unknown_fields: UnknownFields,
}

/// The language and the theme.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Appearance {
    /// The window's language.
    pub language: LanguageSetting,
    /// The window's theme.
    pub theme: Theme,
    /// The fields of the appearance this Gluono does not know.
    #[serde(flatten)]
    pub unknown_fields: UnknownFields,
}

/// The language the person chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LanguageSetting {
    /// The system's language.
    System,
    /// English.
    English,
    /// Simplified Chinese.
    Chinese,
    /// A language of a later Gluono, as the file writes it. The window
    /// shows the system's language for it, and a write keeps it.
    Unknown(String),
}

impl LanguageSetting {
    /// The setting of each text the file writes.
    const NAMES: [(Self, &'static str); 3] = [
        (Self::System, "system"),
        (Self::English, "en"),
        (Self::Chinese, "zh-CN"),
    ];

    /// Returns the text the file writes.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Unknown(text) => text,
            known => Self::NAMES
                .iter()
                .find(|(setting, _)| setting == known)
                .map_or("system", |(_, name)| name),
        }
    }

    /// Returns the setting of a text, a later Gluono's for a text this
    /// Gluono does not know.
    pub fn of(text: &str) -> Self {
        Self::NAMES
            .iter()
            .find(|(_, name)| *name == text)
            .map_or_else(
                || Self::Unknown(text.to_owned()),
                |(setting, _)| setting.clone(),
            )
    }
}

impl Serialize for LanguageSetting {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for LanguageSetting {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::of(&String::deserialize(deserializer)?))
    }
}

/// The window's theme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Theme {
    /// The system's theme.
    System,
    /// Light.
    Light,
    /// Dark.
    Dark,
    /// A theme of a later Gluono, as the file writes it. The window shows
    /// the system's theme for it, and a write keeps it.
    Unknown(String),
}

impl Theme {
    /// The theme of each text the file writes.
    const NAMES: [(Self, &'static str); 3] = [
        (Self::System, "system"),
        (Self::Light, "light"),
        (Self::Dark, "dark"),
    ];

    /// Returns the text the file writes.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Unknown(text) => text,
            known => Self::NAMES
                .iter()
                .find(|(theme, _)| theme == known)
                .map_or("system", |(_, name)| name),
        }
    }

    /// Returns the theme of a text, a later Gluono's for a text this Gluono
    /// does not know.
    pub fn of(text: &str) -> Self {
        Self::NAMES
            .iter()
            .find(|(_, name)| *name == text)
            .map_or_else(
                || Self::Unknown(text.to_owned()),
                |(theme, _)| theme.clone(),
            )
    }
}

impl Serialize for Theme {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Theme {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::of(&String::deserialize(deserializer)?))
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
                unknown_fields: UnknownFields::default(),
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
    fn an_address_keeps_its_unknown_fields_and_writes_them_back() {
        let text = r#"{"kind":"sftp","host":"nas","user":"u","port":22,"path":"/x","sign_in":"password","host_key":"k","jump":{"host":"gw","port":2200},"compression":true}"#;
        let address: StorageAddress = serde_json::from_str(text).unwrap();
        let StorageAddress::Sftp(sftp) = &address else {
            panic!("not an SFTP address: {address:?}");
        };
        let mut paths = Vec::new();
        sftp.unknown_fields.push_paths("address", &mut paths);
        assert_eq!(paths, ["address.jump", "address.compression"]);
        assert_eq!(serde_json::to_string(&address).unwrap(), text);
    }

    #[test]
    fn an_address_of_an_unknown_kind_provider_or_sign_in_is_kept_whole() {
        for (text, kind) in [
            (
                r#"{"kind":"onedrive","folder":"abc","quota":{"gb":15}}"#,
                "onedrive",
            ),
            (
                r#"{"kind":"s3","provider":"gcs","endpoint":"https://e","bucket":"b","region":"auto","is_path_style":true}"#,
                "s3",
            ),
            (
                r#"{"kind":"sftp","host":"nas","user":"u","port":22,"path":"/x","sign_in":"agent","host_key":"k"}"#,
                "sftp",
            ),
        ] {
            let address: StorageAddress = serde_json::from_str(text).unwrap();
            let StorageAddress::Unknown(entry) = &address else {
                panic!("not kept whole: {address:?}");
            };
            assert_eq!(entry.kind, kind);
            assert_eq!(serde_json::to_string(&address).unwrap(), text);
            let storage = Storage {
                name: "kept".to_owned(),
                address,
                unknown_fields: UnknownFields::default(),
            };
            assert_eq!(storage.unknown_kind(None), Some(kind));
        }
    }

    #[test]
    fn a_document_keeps_every_unknown_field_and_entry_where_it_was() {
        let text = r#"{
  "gluono": "0.9.0",
  "sites": [
    {
      "kind": "github",
      "host": "github.com",
      "account": "a",
      "avatar": "https://x/a.png"
    },
    {
      "kind": "gitlab",
      "host": "gitlab.com",
      "account": "b",
      "group": {
        "id": 12,
        "path": "g/h"
      }
    }
  ],
  "storages": [
    {
      "name": "lab-nas",
      "address": {
        "kind": "directory",
        "path": "/srv",
        "mount": "nfs"
      },
      "is_public_download": false
    },
    {
      "name": "drive",
      "address": {
        "kind": "onedrive",
        "folder": "abc"
      }
    }
  ],
  "repositories": [
    {
      "host": "github.com",
      "name": "a/atlas",
      "folder": "/w/atlas",
      "pinned": true
    }
  ],
  "appearance": {
    "language": "ja",
    "theme": "sepia",
    "font_size": 14
  },
  "is_start_at_login": true,
  "profiles": [
    1,
    2.5,
    "three",
    null
  ]
}
"#;
        let document: ConfigDocument = serde_json::from_str(text).unwrap();
        assert_eq!(document.sites.len(), 1);
        assert_eq!(document.unknown_sites[0].kind, "gitlab");
        assert_eq!(
            document.appearance.language,
            LanguageSetting::Unknown("ja".to_owned())
        );
        assert_eq!(
            document.appearance.theme,
            Theme::Unknown("sepia".to_owned())
        );
        assert_eq!(
            document.unknown_paths(),
            [
                "profiles",
                "sites[0].avatar",
                "sites[1]",
                "storages[0].is_public_download",
                "storages[0].address.mount",
                "storages[1].address",
                "repositories[0].pinned",
                "appearance.font_size",
            ]
        );
        let mut written = serde_json::to_string_pretty(&document).unwrap();
        written.push('\n');
        let expected = text.replacen("\"0.9.0\"", &format!("\"{GLUONO_VERSION}\""), 1);
        assert_eq!(written, expected);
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
