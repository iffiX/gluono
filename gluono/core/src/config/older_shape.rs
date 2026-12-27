//! The reading of `config.json`, `secrets.json` and an export's payload
//! written in a shape older than today's. Each older shape is one case of
//! `OlderShape`, which brings its JSON into today's shape before it is read.
//! The shape of Gluono 0.1.x is the first and only case.

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::constants::{
    CONFIG_GLUONO_0_1_VERSION_FIELD, CONFIG_GLUONO_FIELD, CONFIG_KIND_FIELD, STORAGE_KEY_KIND_S3,
};

/// Reads the text of a file or of an export's payload into its document,
/// whichever shape since Gluono 0.1.0 wrote it.
///
/// # Errors
///
/// Returns the [`serde_json::Error`] of a text that is no JSON, or that does
/// not read into the document. An error of a file in today's shape carries
/// its line.
pub fn read_stored<T: DeserializeOwned>(
    file: StoredFile,
    text: &str,
) -> Result<T, serde_json::Error> {
    let value: Value = serde_json::from_str(text)?;
    match OlderShape::of(&value) {
        Some(shape) => shape.read(file, value),
        None => serde_json::from_str(text),
    }
}

/// What a stored text is: each names which lists hold entries of a `kind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoredFile {
    /// `config.json`.
    Config,
    /// `secrets.json`.
    Secrets,
    /// The payload of an export.
    Export,
}

/// A shape of the stored files older than today's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OlderShape {
    /// The shape of Gluono 0.1.0 and 0.1.1: `"version": 1` in place of
    /// `gluono`, and storage keys with no `kind`, each an S3 key.
    Gluono0_1,
}

impl OlderShape {
    /// The version the document of a file of Gluono 0.1.x holds in
    /// `gluono` until it is written again.
    const GLUONO_0_1: &'static str = "0.1";

    /// Returns the older shape a file's JSON is in, or `None` for today's
    /// shape and for JSON that is no file of Gluono's.
    pub fn of(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let is_gluono_0_1 = !object.contains_key(CONFIG_GLUONO_FIELD)
            && object
                .get(CONFIG_GLUONO_0_1_VERSION_FIELD)
                .and_then(Value::as_u64)
                == Some(1);
        is_gluono_0_1.then_some(Self::Gluono0_1)
    }

    /// Reads a file's JSON of this shape into today's document.
    ///
    /// # Errors
    ///
    /// Returns the [`serde_json::Error`] of JSON that does not read into the
    /// document once in today's shape. The error carries no line.
    pub fn read<T: DeserializeOwned>(
        self,
        file: StoredFile,
        value: Value,
    ) -> Result<T, serde_json::Error> {
        serde_json::from_value(self.into_today(file, value))
    }

    /// Returns a file's JSON of this shape in today's shape.
    fn into_today(self, file: StoredFile, value: Value) -> Value {
        match self {
            Self::Gluono0_1 => gluono_0_1_into_today(file, value),
        }
    }
}

/// Returns JSON of Gluono 0.1.x in today's shape: `gluono` in place of
/// `version`, first after an export's `format`, and `kind` `s3` on each
/// storage key, first in it.
fn gluono_0_1_into_today(file: StoredFile, value: Value) -> Value {
    let Value::Object(fields) = value else {
        return value;
    };
    let mut today = Map::with_capacity(fields.len());
    for (name, field) in fields {
        if name == CONFIG_GLUONO_0_1_VERSION_FIELD {
            today.insert(
                CONFIG_GLUONO_FIELD.to_owned(),
                Value::String(OlderShape::GLUONO_0_1.to_owned()),
            );
            continue;
        }
        let is_key_list = match file {
            StoredFile::Secrets => name == "storages",
            StoredFile::Export => name == "storage_keys",
            StoredFile::Config => false,
        };
        let field = match field {
            Value::Array(keys) if is_key_list => {
                Value::Array(keys.into_iter().map(with_s3_kind).collect())
            }
            other => other,
        };
        today.insert(name, field);
    }
    Value::Object(today)
}

/// Returns a storage key of Gluono 0.1.x with the `kind` `s3` first in it.
fn with_s3_kind(key: Value) -> Value {
    let Value::Object(fields) = key else {
        return key;
    };
    if fields.contains_key(CONFIG_KIND_FIELD) {
        return Value::Object(fields);
    }
    let mut today = Map::with_capacity(fields.len() + 1);
    today.insert(
        CONFIG_KIND_FIELD.to_owned(),
        Value::String(STORAGE_KEY_KIND_S3.to_owned()),
    );
    today.extend(fields);
    Value::Object(today)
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
    use std::fs;

    use super::*;
    use crate::backends::S3Provider;
    use crate::config::{
        ConfigDocument, ConfigExport, ConfigReader, ConfigWriter, LanguageSetting, MachineConfig,
        Secret, SecretsDocument, StorageAddress, StorageKey, Theme,
    };
    use crate::constants::GLUONO_VERSION;
    use crate::platforms::{self, PlatformEnvironment};

    /// The files `gluono storage add` of an S3 storage on a MinIO and of a
    /// directory, `gluono settings set --language zh-CN --theme dark` and
    /// `gluono settings export` wrote, one folder per release. The machine
    /// key, the MinIO's address and its key are replaced by sample values.
    const RELEASES: [(&str, &str, &str, &str); 2] = [
        (
            "0.1.0",
            include_str!("../../tests/data/gluono_0_1_0/config.json"),
            include_str!("../../tests/data/gluono_0_1_0/secrets.json"),
            include_str!("../../tests/data/gluono_0_1_0/export.age"),
        ),
        (
            "0.1.1",
            include_str!("../../tests/data/gluono_0_1_1/config.json"),
            include_str!("../../tests/data/gluono_0_1_1/secrets.json"),
            include_str!("../../tests/data/gluono_0_1_1/export.age"),
        ),
    ];
    /// The passphrase the exports of `RELEASES` were made with.
    const PASSPHRASE: &str = "Lab-Export-2026";

    fn check_storages(release: &str, document: &ConfigDocument) {
        assert_eq!(document.storages.len(), 2, "{release}");
        let StorageAddress::S3(address) = &document.storages[0].address else {
            panic!("{release}: lab-minio is no S3 storage");
        };
        assert_eq!(document.storages[0].name, "lab-minio");
        assert_eq!(address.provider, S3Provider::Minio);
        assert_eq!(address.endpoint, "http://192.0.2.10:9000");
        assert!(matches!(
            document.storages[1].address,
            StorageAddress::Directory(_)
        ));
    }

    fn check_key(release: &str, key: Option<&StorageKey>) {
        let Some(StorageKey::S3(key)) = key else {
            panic!("{release}: the key of lab-minio is no S3 key");
        };
        assert_eq!(key.access_key_id, "sample-key-id");
        assert_eq!(key.secret_access_key.expose(), "sample-secret-key");
    }

    #[test]
    fn each_file_of_0_1_is_of_the_shape_of_0_1_and_today_s_is_not() {
        for (release, config, secrets, _) in RELEASES {
            for text in [config, secrets] {
                let value: Value = serde_json::from_str(text).unwrap();
                assert_eq!(
                    OlderShape::of(&value),
                    Some(OlderShape::Gluono0_1),
                    "{release}"
                );
            }
        }
        let today = serde_json::to_value(ConfigDocument::default()).unwrap();
        assert_eq!(OlderShape::of(&today), None);
        for text in [
            r#"{"version": 2}"#,
            r#"{"gluono": "0.2.0", "version": 1}"#,
            "[]",
        ] {
            let value: Value = serde_json::from_str(text).unwrap();
            assert_eq!(OlderShape::of(&value), None, "{text}");
        }
    }

    #[test]
    fn the_files_of_0_1_read_and_the_first_write_gives_today_s_shape() {
        for (release, config, secrets, _) in RELEASES {
            let scratch = tempfile::tempdir().unwrap();
            let root = scratch.path();
            fs::write(root.join("config.json"), config).unwrap();
            fs::write(root.join("secrets.json"), secrets).unwrap();
            let reader = ConfigReader::new(root);
            let document = reader.read_document().unwrap().unwrap();
            let read_secrets = reader.read_secrets().unwrap().unwrap();
            assert_eq!(document.gluono, "0.1", "{release}");
            check_storages(release, &document);
            assert_eq!(document.appearance.language, LanguageSetting::Chinese);
            assert_eq!(document.appearance.theme, Theme::Dark);
            assert!(document.unknown_paths().is_empty(), "{release}");
            assert!(read_secrets.unknown_paths().is_empty(), "{release}");
            check_key(release, read_secrets.storage_key("lab-minio"));

            let platform = platforms::current(PlatformEnvironment {
                user_name: std::env::var("USERNAME").ok(),
                user_domain: std::env::var("USERDOMAIN").ok(),
                ..PlatformEnvironment::default()
            });
            let writer = ConfigWriter::new(root, platform.as_ref());
            let mut machine = MachineConfig::open(&reader, &writer).unwrap();
            machine
                .change_appearance(
                    |appearance| appearance.theme = Theme::Light,
                    &reader,
                    &writer,
                )
                .unwrap();
            writer.write_secrets(&machine.secrets).unwrap();
            let config: Value =
                serde_json::from_str(&fs::read_to_string(root.join("config.json")).unwrap())
                    .unwrap();
            let secrets: Value =
                serde_json::from_str(&fs::read_to_string(root.join("secrets.json")).unwrap())
                    .unwrap();
            for value in [&config, &secrets] {
                let object = value.as_object().unwrap();
                assert_eq!(object.keys().next().unwrap(), "gluono", "{release}");
                assert_eq!(object["gluono"], GLUONO_VERSION, "{release}");
                assert!(!object.contains_key("version"), "{release}");
                assert_eq!(OlderShape::of(value), None, "{release}");
            }
            let key = secrets["storages"][0].as_object().unwrap();
            assert_eq!(
                key.keys().collect::<Vec<_>>(),
                ["kind", "name", "access_key_id", "secret_access_key"],
                "{release}"
            );
            assert_eq!(key["kind"], "s3");
            let again = ConfigReader::new(root).read_document().unwrap().unwrap();
            check_storages(release, &again);
            assert_eq!(again.appearance.theme, Theme::Light);
        }
    }

    #[test]
    fn the_exports_of_0_1_open_with_their_storages_and_keys() {
        for (release, _, _, export) in RELEASES {
            let export = ConfigExport::open(export, &Secret::new(PASSPHRASE.to_owned())).unwrap();
            assert_eq!(export.gluono, "0.1", "{release}");
            assert_eq!(export.storages.len(), 2, "{release}");
            assert_eq!(export.storages[0].name, "lab-minio");
            check_key(release, export.storage_key("lab-minio"));
            assert!(export.sites.is_empty() && export.unknown_sites.is_empty());
        }
    }

    #[test]
    fn a_secrets_file_of_0_1_with_a_key_of_another_shape_is_refused() {
        let text = r#"{"version": 1, "machine_key": "k", "sites": [],
                       "storages": [{"name": "sftp-nas", "password": "p"}]}"#;
        assert!(read_stored::<SecretsDocument>(StoredFile::Secrets, text).is_err());
    }
}
