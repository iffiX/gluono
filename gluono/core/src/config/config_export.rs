//! An export: the sites and the storages of a machine with their tokens and
//! keys, as JSON encrypted with a passphrase into age's armored text.

use std::io::{self, Read, Write};
use std::iter;

use age::armor::{ArmoredReader, ArmoredWriter, Format};
use age::secrecy::SecretString;
use age::{DecryptError, Decryptor, Encryptor};
use serde::{Deserialize, Serialize};

use crate::config::document::{SiteEntry, join_sites, serialize_running_version, split_sites};
use crate::config::older_shape::{StoredFile, read_stored};
use crate::config::{
    ExportPassphrase, MachineConfig, Secret, Site, SiteToken, Storage, StorageKey, UnknownKind,
    is_storage_name,
};
use crate::constants::{EXPORT_ARMOR_BEGIN, EXPORT_FORMAT_NAME, GLUONO_VERSION};
use crate::errors::Refusal;

/// The payload of an export, under the encryption. Its fields beside these
/// are read by no Gluono that does not know them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "ConfigExportPayload", into = "ConfigExportPayload")]
pub struct ConfigExport {
    /// `EXPORT_FORMAT_NAME`.
    pub format: String,
    /// The version of the Gluono that wrote the export, as read. A seal
    /// writes the running version.
    pub gluono: String,
    /// The sites of a kind this Gluono knows, in the order of `config.json`.
    pub sites: Vec<Site>,
    /// The sites of a kind this Gluono does not know. An import skips them.
    pub unknown_sites: Vec<UnknownKind>,
    /// The storages, in the order of `config.json`.
    pub storages: Vec<Storage>,
    /// The token of each site that has one, keyed by host and account.
    pub site_tokens: Vec<SiteToken>,
    /// The key of each storage that has one, keyed by storage name.
    pub storage_keys: Vec<StorageKey>,
}

impl ConfigExport {
    /// Returns the export of a machine: its sites and storages with their
    /// tokens and keys. The machine key, the local folders, the appearance
    /// and start at login stay on the machine, and so does every site and
    /// storage of a kind this Gluono does not know.
    pub fn of_machine(machine: &MachineConfig) -> Self {
        let document = &machine.document;
        let secrets = &machine.secrets;
        let storages: Vec<Storage> = document
            .storages
            .iter()
            .filter(|storage| machine.storage_kind_unknown(storage).is_none())
            .cloned()
            .collect();
        Self {
            format: EXPORT_FORMAT_NAME.to_owned(),
            gluono: GLUONO_VERSION.to_owned(),
            sites: document.sites.clone(),
            unknown_sites: Vec::new(),
            site_tokens: secrets
                .sites
                .iter()
                .filter(|token| {
                    document
                        .sites
                        .iter()
                        .any(|site| site.host == token.host && site.account == token.account)
                })
                .cloned()
                .collect(),
            storage_keys: secrets
                .storages
                .iter()
                .filter(|key| storages.iter().any(|storage| storage.name == key.name()))
                .cloned()
                .collect(),
            storages,
        }
    }

    /// Returns how many sites and storages of a machine an export leaves
    /// out: those of a kind this Gluono does not know.
    pub fn left_out_of(machine: &MachineConfig) -> usize {
        machine.document.unknown_sites.len()
            + machine
                .document
                .storages
                .iter()
                .filter(|storage| machine.storage_kind_unknown(storage).is_some())
                .count()
    }

    /// Returns whether the export holds no site and no storage.
    pub fn is_empty(&self) -> bool {
        self.sites.is_empty() && self.storages.is_empty()
    }

    /// Returns the token of a site, or `None` for a site without one.
    pub fn site_token(&self, site: &Site) -> Option<&SiteToken> {
        self.site_tokens
            .iter()
            .find(|token| token.host == site.host && token.account == site.account)
    }

    /// Returns the key of a storage, or `None` for a directory.
    pub fn storage_key(&self, name: &str) -> Option<&StorageKey> {
        self.storage_keys.iter().find(|key| key.name() == name)
    }

    /// Encrypts the export with a passphrase into age's armored text.
    ///
    /// # Arguments
    ///
    /// * `work_factor` - The scrypt work factor `log2(N)`, or `None` for
    ///   age's own, about one second on this machine.
    ///
    /// # Errors
    ///
    /// Returns the [`io::Error`] of the encryption.
    pub fn seal(
        &self,
        passphrase: &ExportPassphrase,
        work_factor: Option<u8>,
    ) -> io::Result<String> {
        let payload = Secret::new(serde_json::to_string(self)?);
        let mut recipient = age::scrypt::Recipient::new(SecretString::from(
            passphrase.secret().expose().to_owned(),
        ));
        if let Some(work_factor) = work_factor {
            recipient.set_work_factor(work_factor);
        }
        let encryptor =
            Encryptor::with_recipients(iter::once(&recipient as _)).map_err(io::Error::other)?;
        let mut text = Vec::new();
        let armored = ArmoredWriter::wrap_output(&mut text, Format::AsciiArmor)?;
        let mut writer = encryptor.wrap_output(armored)?;
        writer.write_all(payload.expose().as_bytes())?;
        writer.finish()?.finish()?;
        String::from_utf8(text).map_err(io::Error::other)
    }

    /// Decrypts an export's text with its passphrase. Space around the text
    /// and at the end of each line is dropped.
    ///
    /// # Errors
    ///
    /// Returns a [`Refusal`] with the code:
    ///
    /// * `export_invalid` for a text with no age armor, encrypted to no
    ///   passphrase, or whose payload is no export of Gluono's.
    /// * `export_damaged` for an armor, a header or a payload that does not
    ///   read.
    /// * `export_passphrase_wrong` for a passphrase that does not open it.
    pub fn open(text: &str, passphrase: &Secret) -> Result<Self, Refusal> {
        let text = text.trim();
        if !text.starts_with(EXPORT_ARMOR_BEGIN) {
            return Err(Refusal::export_invalid());
        }
        let mut armor: String = text
            .lines()
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n");
        armor.push('\n');
        let decryptor = Decryptor::new_buffered(ArmoredReader::new(armor.as_bytes()))
            .map_err(|_| Refusal::export_damaged())?;
        if !decryptor.is_scrypt() {
            return Err(Refusal::export_invalid());
        }
        let identity =
            age::scrypt::Identity::new(SecretString::from(passphrase.expose().to_owned()));
        let mut reader =
            decryptor
                .decrypt(iter::once(&identity as _))
                .map_err(|error| match error {
                    DecryptError::DecryptionFailed => Refusal::export_passphrase_wrong(),
                    _ => Refusal::export_damaged(),
                })?;
        let mut payload = String::new();
        reader
            .read_to_string(&mut payload)
            .map_err(|_| Refusal::export_damaged())?;
        let payload = Secret::new(payload);
        Self::parse(payload.expose())
    }

    /// Returns the export a payload holds, of today's shape or an older one.
    fn parse(payload: &str) -> Result<Self, Refusal> {
        let value: serde_json::Value =
            serde_json::from_str(payload).map_err(|_| Refusal::export_invalid())?;
        if value.get("format").and_then(serde_json::Value::as_str) != Some(EXPORT_FORMAT_NAME) {
            return Err(Refusal::export_invalid());
        }
        let export: Self =
            read_stored(StoredFile::Export, payload).map_err(|_| Refusal::export_invalid())?;
        if !export
            .storages
            .iter()
            .all(|storage| is_storage_name(&storage.name))
        {
            return Err(Refusal::export_invalid());
        }
        Ok(export)
    }
}

/// An export's payload as the text holds it: the sites of every kind in one
/// list.
#[derive(Clone, Serialize, Deserialize)]
struct ConfigExportPayload {
    format: String,
    #[serde(serialize_with = "serialize_running_version")]
    gluono: String,
    sites: Vec<SiteEntry>,
    storages: Vec<Storage>,
    site_tokens: Vec<SiteToken>,
    storage_keys: Vec<StorageKey>,
}

impl From<ConfigExportPayload> for ConfigExport {
    fn from(payload: ConfigExportPayload) -> Self {
        let (sites, unknown_sites) = split_sites(payload.sites);
        Self {
            format: payload.format,
            gluono: payload.gluono,
            sites,
            unknown_sites,
            storages: payload.storages,
            site_tokens: payload.site_tokens,
            storage_keys: payload.storage_keys,
        }
    }
}

impl From<ConfigExport> for ConfigExportPayload {
    fn from(export: ConfigExport) -> Self {
        Self {
            format: export.format,
            gluono: export.gluono,
            sites: join_sites(export.sites, export.unknown_sites),
            storages: export.storages,
            site_tokens: export.site_tokens,
            storage_keys: export.storage_keys,
        }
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
    use std::path::PathBuf;

    use super::*;

    use crate::backends::S3Provider;
    use crate::config::S3Key;
    use crate::config::UnknownFields;
    use crate::config::{
        ConfigDocument, DirectoryAddress, Repository, S3Address, SecretsDocument, SiteKind,
        StorageAddress,
    };
    use crate::constants::EXPORT_ARMOR_END;
    use crate::errors::RefusalCode;

    // The fastest work factor age takes, for tests that are no measure of
    // the encryption's cost.
    const WORK_FACTOR: u8 = 2;
    const PASSPHRASE: &str = "Planted-Pass-77";

    fn passphrase() -> ExportPassphrase {
        ExportPassphrase::new(Secret::new(PASSPHRASE.to_owned())).unwrap()
    }

    fn sample_machine() -> MachineConfig {
        let document = ConfigDocument {
            sites: vec![Site {
                kind: SiteKind::Github,
                host: "github.com".to_owned(),
                account: "sample-account".to_owned(),
                scopes: None,
                is_used_by_git: true,
                unknown_fields: UnknownFields::default(),
            }],
            storages: vec![
                Storage {
                    name: "r2-main".to_owned(),
                    address: StorageAddress::S3(S3Address {
                        provider: S3Provider::R2,
                        endpoint: "https://4f2a.r2.cloudflarestorage.com".to_owned(),
                        bucket: "gluono-main".to_owned(),
                        region: "auto".to_owned(),
                        is_path_style: true,
                        unknown_fields: UnknownFields::default(),
                    }),
                    unknown_fields: UnknownFields::default(),
                },
                Storage {
                    name: "lab-nas".to_owned(),
                    address: StorageAddress::Directory(DirectoryAddress {
                        path: PathBuf::from("/mnt/nas/gluono"),
                        unknown_fields: UnknownFields::default(),
                    }),
                    unknown_fields: UnknownFields::default(),
                },
            ],
            repositories: vec![Repository {
                host: "github.com".to_owned(),
                name: "sample-account/atlas-assets".to_owned(),
                folder: PathBuf::from("/home/sample/atlas-assets"),
                unknown_fields: UnknownFields::default(),
            }],
            clone_parent: Some(PathBuf::from("/home/sample")),
            ..ConfigDocument::default()
        };
        let mut secrets = SecretsDocument::for_new_machine().unwrap();
        secrets.sites.push(SiteToken {
            host: "github.com".to_owned(),
            account: "sample-account".to_owned(),
            token: Secret::new("planted-site-token".to_owned()),
            refresh_token: Some(Secret::new("planted-refresh-token".to_owned())),
            expires_at: Some(1_798_000_000),
            unknown_fields: UnknownFields::default(),
        });
        secrets.storages.push(StorageKey::S3(S3Key {
            name: "r2-main".to_owned(),
            access_key_id: "planted-key-id".to_owned(),
            secret_access_key: Secret::new("planted-secret-key".to_owned()),
            unknown_fields: UnknownFields::default(),
        }));
        MachineConfig { document, secrets }
    }

    fn refusal_code(text: &str, passphrase: &str) -> RefusalCode {
        ConfigExport::open(text, &Secret::new(passphrase.to_owned()))
            .unwrap_err()
            .code()
    }

    /// Returns an export's text whose payload is the JSON given.
    fn sealed_payload(payload: &str) -> String {
        let recipient = {
            let mut recipient =
                age::scrypt::Recipient::new(SecretString::from(PASSPHRASE.to_owned()));
            recipient.set_work_factor(WORK_FACTOR);
            recipient
        };
        age::encrypt_and_armor(&recipient, payload.as_bytes()).unwrap()
    }

    #[test]
    fn an_export_holds_the_sites_and_storages_and_nothing_else() {
        let machine = sample_machine();
        let export = ConfigExport::of_machine(&machine);
        assert_eq!(export.sites, machine.document.sites);
        assert_eq!(export.storages, machine.document.storages);
        assert_eq!(export.site_tokens, machine.secrets.sites);
        assert_eq!(export.storage_keys, machine.secrets.storages);
        let json = serde_json::to_string(&export).unwrap();
        for absent in [
            machine.secrets.machine_key.expose(),
            "atlas-assets",
            "/home/sample",
            "appearance",
            "is_start_at_login",
        ] {
            assert!(!json.contains(absent), "{absent} in {json}");
        }
    }

    #[test]
    fn a_sealed_export_opens_with_its_passphrase() {
        let export = ConfigExport::of_machine(&sample_machine());
        let text = export.seal(&passphrase(), Some(WORK_FACTOR)).unwrap();
        assert!(text.starts_with(EXPORT_ARMOR_BEGIN), "{text}");
        assert!(text.trim_end().ends_with(EXPORT_ARMOR_END), "{text}");
        for planted in [
            "planted-site-token",
            "planted-refresh-token",
            "planted-secret-key",
            "planted-key-id",
            "sample-account",
            PASSPHRASE,
        ] {
            assert!(!text.contains(planted), "{planted} in the text");
        }
        let opened = ConfigExport::open(&text, &Secret::new(PASSPHRASE.to_owned())).unwrap();
        assert_eq!(opened, export);
    }

    #[test]
    fn a_sealed_export_carries_a_site_git_does_not_use() {
        let mut machine = sample_machine();
        machine.document.sites[0].is_used_by_git = false;
        let export = ConfigExport::of_machine(&machine);
        let text = export.seal(&passphrase(), Some(WORK_FACTOR)).unwrap();
        let opened = ConfigExport::open(&text, &Secret::new(PASSPHRASE.to_owned())).unwrap();
        assert!(!opened.sites[0].is_used_by_git);
    }

    #[test]
    fn a_pasted_text_with_spaces_and_crlf_opens() {
        let export = ConfigExport::of_machine(&sample_machine());
        let text = export.seal(&passphrase(), Some(WORK_FACTOR)).unwrap();
        let pasted = format!("\n  {}  \n\n", text.replace('\n', " \r\n"));
        let opened = ConfigExport::open(&pasted, &Secret::new(PASSPHRASE.to_owned())).unwrap();
        assert_eq!(opened, export);
    }

    #[test]
    fn a_wrong_passphrase_is_refused() {
        let export = ConfigExport::of_machine(&sample_machine());
        let text = export.seal(&passphrase(), Some(WORK_FACTOR)).unwrap();
        assert_eq!(
            refusal_code(&text, "Planted-Pass-78"),
            RefusalCode::ExportPassphraseWrong
        );
    }

    #[test]
    fn a_damaged_text_is_refused() {
        let export = ConfigExport::of_machine(&sample_machine());
        let text = export.seal(&passphrase(), Some(WORK_FACTOR)).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        // A line of the payload, a line of the header's MAC, a cut text.
        let mut payload_changed: Vec<String> =
            lines.iter().map(|line| (*line).to_owned()).collect();
        let last = payload_changed.len() - 2;
        let first = if payload_changed[last].starts_with('A') {
            "B"
        } else {
            "A"
        };
        payload_changed[last].replace_range(..1, first);
        let cut = lines[..lines.len() / 2].join("\n");
        let no_end = lines[..lines.len() - 1].join("\n");
        for damaged in [payload_changed.join("\n"), cut, no_end] {
            assert_eq!(
                refusal_code(&damaged, PASSPHRASE),
                RefusalCode::ExportDamaged,
                "{damaged}"
            );
        }
    }

    #[test]
    fn a_text_that_is_no_export_is_refused() {
        let other = sealed_payload("hello");
        let not_ours = sealed_payload(r#"{"format": "another-tool", "version": 1}"#);
        let bad_name = sealed_payload(
            r#"{"format": "gluono-export", "version": 1, "sites": [], "storage_keys": [],
                "site_tokens": [], "storages": [{"name": "Bad Name",
                "address": {"kind": "directory", "path": "/x"}}]}"#,
        );
        let unknown_field = sealed_payload(
            r#"{"format": "gluono-export", "gluono": "0.2.0", "sites": "github", "storages": [],
                "site_tokens": [], "storage_keys": []}"#,
        );
        for text in [
            "hello".to_owned(),
            String::new(),
            other,
            not_ours,
            bad_name,
            unknown_field,
        ] {
            assert_eq!(
                refusal_code(&text, PASSPHRASE),
                RefusalCode::ExportInvalid,
                "{text}"
            );
        }
    }

    #[test]
    fn a_text_encrypted_to_a_key_is_refused() {
        let key = age::pq::Identity::generate();
        let text = age::encrypt_and_armor(&key.to_public(), b"{}").unwrap();
        assert_eq!(refusal_code(&text, PASSPHRASE), RefusalCode::ExportInvalid);
    }

    #[test]
    fn an_export_of_a_later_gluono_opens_with_what_this_one_knows() {
        let text = sealed_payload(
            r#"{"format": "gluono-export", "gluono": "0.9.0", "profiles": [{"id": 1}],
                "sites": [
                  {"kind": "github", "host": "github.com", "account": "a", "avatar": "x.png"},
                  {"kind": "gitlab", "host": "gitlab.com", "account": "b"}],
                "storages": [
                  {"name": "lab-nas", "address": {"kind": "directory", "path": "/srv"}},
                  {"name": "drive", "address": {"kind": "google_drive", "folder": "f"}},
                  {"name": "r2-main", "address": {"kind": "s3", "provider": "r2",
                   "endpoint": "https://e", "bucket": "b", "region": "auto",
                   "is_path_style": true}}],
                "site_tokens": [],
                "storage_keys": [
                  {"kind": "google_drive_token", "name": "drive", "refresh": "planted-drive"},
                  {"kind": "s3_session", "name": "r2-main", "session": "planted-session"}]}"#,
        );
        let export = ConfigExport::open(&text, &Secret::new(PASSPHRASE.to_owned())).unwrap();
        assert_eq!(export.gluono, "0.9.0");
        assert_eq!(export.sites.len(), 1);
        assert_eq!(export.sites[0].unknown_fields.text("avatar"), Some("x.png"));
        assert_eq!(export.unknown_sites[0].kind, "gitlab");
        assert_eq!(export.storages.len(), 3);
        let debug = format!("{export:?}");
        assert!(!debug.contains("planted"), "{debug}");
    }

    #[test]
    fn an_export_leaves_out_and_counts_the_entries_of_an_unknown_kind() {
        let mut machine = sample_machine();
        machine.document.unknown_sites.push(
            serde_json::from_str(r#"{"kind": "gitlab", "host": "gitlab.com", "account": "b"}"#)
                .unwrap(),
        );
        machine.document.storages.push(
            serde_json::from_str(r#"{"name": "drive", "address": {"kind": "google_drive"}}"#)
                .unwrap(),
        );
        machine.secrets.storages.push(
            serde_json::from_str(
                r#"{"kind": "google_drive_token", "name": "drive", "refresh": "x"}"#,
            )
            .unwrap(),
        );
        let export = ConfigExport::of_machine(&machine);
        assert_eq!(ConfigExport::left_out_of(&machine), 2);
        assert_eq!(export.storages.len(), 2);
        assert!(export.storage_key("drive").is_none());
        assert!(export.unknown_sites.is_empty());
        let json = serde_json::to_string(&export).unwrap();
        for absent in ["gitlab", "drive"] {
            assert!(!json.contains(absent), "{absent} in {json}");
        }
    }

    #[test]
    fn no_secret_appears_in_a_debug_or_a_refusal() {
        let export = ConfigExport::of_machine(&sample_machine());
        let text = export.seal(&passphrase(), Some(WORK_FACTOR)).unwrap();
        let refusal =
            ConfigExport::open(&text, &Secret::new("Wrong-Pass-99".to_owned())).unwrap_err();
        let texts = [
            format!("{export:?}"),
            format!("{:?}", passphrase()),
            format!("{refusal:?} {refusal}"),
        ];
        for text in &texts {
            for planted in [
                "planted-site-token",
                "planted-refresh-token",
                "planted-secret-key",
                PASSPHRASE,
                "Wrong-Pass-99",
            ] {
                assert!(!text.contains(planted), "{planted} in {text}");
            }
        }
    }
}
