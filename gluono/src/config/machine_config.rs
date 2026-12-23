//! This machine's configuration document and secrets, read together.

use crate::config::{ConfigDocument, ConfigReader, ConfigWriter, SecretsDocument};
use crate::errors::ConfigFileError;

/// This machine's configuration document and secrets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineConfig {
    /// The configuration document.
    pub document: ConfigDocument,
    /// The secrets.
    pub secrets: SecretsDocument,
}

impl MachineConfig {
    /// Reads this machine's two files, and writes each one a new machine
    /// lacks: an empty document, and secrets with a new machine key.
    ///
    /// # Errors
    ///
    /// * [`ConfigFileError::Refused`] or [`ConfigFileError::Read`] when a file
    ///   cannot be read. Nothing is written then.
    /// * [`ConfigFileError::MachineKey`] when the system gives no random bytes.
    /// * [`ConfigFileError::Write`] when a new file cannot be written.
    pub fn open(reader: &ConfigReader, writer: &ConfigWriter<'_>) -> Result<Self, ConfigFileError> {
        let document = match reader.read_document()? {
            Some(document) => document,
            None => {
                let document = ConfigDocument::default();
                writer.write_document(&document)?;
                document
            }
        };
        let secrets = match reader.read_secrets()? {
            Some(secrets) => secrets,
            None => {
                let secrets = SecretsDocument::for_new_machine()?;
                writer.write_secrets(&secrets)?;
                secrets
            }
        };
        Ok(Self { document, secrets })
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
    use std::fs;

    use super::*;
    use crate::platforms::{self, PlatformEnvironment};

    #[test]
    fn a_new_machine_gets_both_files_and_keeps_its_key() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = platforms::current(PlatformEnvironment {
            user_name: std::env::var("USERNAME").ok(),
            user_domain: std::env::var("USERDOMAIN").ok(),
            ..PlatformEnvironment::default()
        });
        let root = scratch.path().join("root");
        let reader = ConfigReader::new(&root);
        let writer = ConfigWriter::new(&root, platform.as_ref());
        let first = MachineConfig::open(&reader, &writer).unwrap();
        assert_eq!(first.document, ConfigDocument::default());
        assert!(platforms::is_owner_only(&root.join("secrets.json")));
        let second = MachineConfig::open(&reader, &writer).unwrap();
        assert_eq!(second, first);
    }

    #[test]
    fn a_refused_document_writes_nothing() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = platforms::current(PlatformEnvironment::default());
        let root = scratch.path();
        fs::write(root.join("config.json"), "{\"version\": 2}").unwrap();
        let reader = ConfigReader::new(root);
        let writer = ConfigWriter::new(root, platform.as_ref());
        let error = MachineConfig::open(&reader, &writer).unwrap_err();
        assert!(matches!(error, ConfigFileError::Refused(_)), "{error:?}");
        assert!(!root.join("secrets.json").exists());
        assert_eq!(
            fs::read_to_string(root.join("config.json")).unwrap(),
            "{\"version\": 2}"
        );
    }
}
