//! Reads `config.json` and `secrets.json`, and refuses a file of a shape this
//! Gluono does not know.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;

use crate::config::{ConfigDocument, SecretsDocument, ServicePorts};
use crate::constants::{CONFIG_FILE_NAME, CONFIG_FORMAT_VERSION, SECRETS_FILE_NAME};
use crate::errors::{ConfigFileError, Refusal};

/// Returns a file's document, or `None` when the file does not exist.
fn read_file<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, ConfigFileError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(ConfigFileError::Read {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    let invalid = |error: serde_json::Error| Refusal::config_file_invalid(path, error.line());
    let value: serde_json::Value = serde_json::from_str(&text).map_err(invalid)?;
    let version = value.get("version").and_then(serde_json::Value::as_u64);
    if version.is_some_and(|version| version > u64::from(CONFIG_FORMAT_VERSION)) {
        return Err(Refusal::config_file_newer(path).into());
    }
    if version != Some(u64::from(CONFIG_FORMAT_VERSION)) {
        return Err(Refusal::config_file_invalid(path, 1).into());
    }
    Ok(Some(serde_json::from_str(&text).map_err(invalid)?))
}

/// The reader of a configuration root's two files.
#[derive(Debug, Clone)]
pub struct ConfigReader {
    config_root: PathBuf,
}

impl ConfigReader {
    /// Returns the reader of the files in a configuration root.
    pub fn new(config_root: &Path) -> Self {
        Self {
            config_root: config_root.to_path_buf(),
        }
    }

    /// Returns the configuration root the reader reads.
    pub fn config_root(&self) -> &Path {
        &self.config_root
    }

    /// Returns the configuration document, or `None` when `config.json` does
    /// not exist.
    ///
    /// # Errors
    ///
    /// * [`ConfigFileError::Refused`] with the code `config_file_newer` when a
    ///   newer Gluono wrote the file, or `config_file_invalid` when it does
    ///   not parse into the document.
    /// * [`ConfigFileError::Read`] when the file cannot be read.
    pub fn read_document(&self) -> Result<Option<ConfigDocument>, ConfigFileError> {
        read_file(&self.config_root.join(CONFIG_FILE_NAME))
    }

    /// Returns the secrets, or `None` when `secrets.json` does not exist.
    ///
    /// # Errors
    ///
    /// * [`ConfigFileError::Refused`] with the code `config_file_newer` when a
    ///   newer Gluono wrote the file, or `config_file_invalid` when it does
    ///   not parse into the secrets.
    /// * [`ConfigFileError::Read`] when the file cannot be read.
    pub fn read_secrets(&self) -> Result<Option<SecretsDocument>, ConfigFileError> {
        read_file(&self.config_root.join(SECRETS_FILE_NAME))
    }

    /// Returns the port repositories name and the port this account's
    /// service listens on, as [`ConfigDocument::service_ports`]. A missing
    /// `config.json` gives the named port.
    ///
    /// # Arguments
    ///
    /// * `named_port` - The port repositories name, 23246 under `--dev`.
    ///
    /// # Errors
    ///
    /// The errors of [`ConfigReader::read_document`].
    pub fn read_service_ports(&self, named_port: u16) -> Result<ServicePorts, ConfigFileError> {
        Ok(self
            .read_document()?
            .map_or(ServicePorts::unmoved(named_port), |document| {
                document.service_ports(named_port)
            }))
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
    use crate::errors::RefusalCode;

    fn refusal_of(error: ConfigFileError) -> Refusal {
        match error {
            ConfigFileError::Refused(refusal) => refusal,
            other => panic!("not a refusal: {other:?}"),
        }
    }

    #[test]
    fn a_missing_file_reads_as_none() {
        let scratch = tempfile::tempdir().unwrap();
        let reader = ConfigReader::new(scratch.path());
        assert_eq!(reader.read_document().unwrap(), None);
        assert_eq!(reader.read_secrets().unwrap(), None);
    }

    #[test]
    fn a_file_of_a_newer_shape_is_refused_and_left_as_it_is() {
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("config.json");
        let text = "{\"version\": 2, \"profiles\": []}\n";
        fs::write(&path, text).unwrap();
        let refusal = refusal_of(
            ConfigReader::new(scratch.path())
                .read_document()
                .unwrap_err(),
        );
        assert_eq!(refusal.code(), RefusalCode::ConfigFileNewer);
        assert_eq!(
            refusal.parameters(),
            &[("file", path.display().to_string())]
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }

    #[test]
    fn a_secrets_file_of_a_newer_shape_is_refused() {
        let scratch = tempfile::tempdir().unwrap();
        fs::write(scratch.path().join("secrets.json"), "{\"version\": 7}").unwrap();
        let refusal = refusal_of(
            ConfigReader::new(scratch.path())
                .read_secrets()
                .unwrap_err(),
        );
        assert_eq!(refusal.code(), RefusalCode::ConfigFileNewer);
    }

    #[test]
    fn an_unknown_field_is_refused_with_its_line() {
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("config.json");
        let mut text = serde_json::to_string_pretty(&ConfigDocument::default()).unwrap();
        text = text.replacen("\"sites\"", "\"profiles\": [],\n  \"sites\"", 1);
        fs::write(&path, &text).unwrap();
        let refusal = refusal_of(
            ConfigReader::new(scratch.path())
                .read_document()
                .unwrap_err(),
        );
        assert_eq!(refusal.code(), RefusalCode::ConfigFileInvalid);
        assert_eq!(
            refusal.parameters(),
            &[
                ("file", path.display().to_string()),
                ("line", "3".to_owned())
            ]
        );
    }

    #[test]
    fn text_that_is_no_json_is_refused() {
        let scratch = tempfile::tempdir().unwrap();
        fs::write(scratch.path().join("config.json"), "\n[sites\n").unwrap();
        let refusal = refusal_of(
            ConfigReader::new(scratch.path())
                .read_document()
                .unwrap_err(),
        );
        assert_eq!(refusal.code(), RefusalCode::ConfigFileInvalid);
    }

    #[test]
    fn a_file_without_its_version_is_refused() {
        let scratch = tempfile::tempdir().unwrap();
        fs::write(scratch.path().join("config.json"), "{\"sites\": []}").unwrap();
        let refusal = refusal_of(
            ConfigReader::new(scratch.path())
                .read_document()
                .unwrap_err(),
        );
        assert_eq!(refusal.code(), RefusalCode::ConfigFileInvalid);
    }
}
