//! This machine's configuration document and secrets, read together.

use crate::config::{ConfigDocument, ConfigLock, ConfigReader, ConfigWriter, SecretsDocument};
use crate::constants::CONFIG_LOCK_FILE_NAME;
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
    /// lacks: an empty document, and secrets with a new machine key. A
    /// missing file is written inside the configuration lock, after both
    /// files are read again.
    ///
    /// # Errors
    ///
    /// * [`ConfigFileError::Refused`] or [`ConfigFileError::Read`] when a file
    ///   cannot be read. Nothing is written then.
    /// * [`ConfigFileError::MachineKey`] when the system gives no random bytes.
    /// * [`ConfigFileError::Write`] when the lock cannot be taken or a new
    ///   file cannot be written.
    pub fn open(reader: &ConfigReader, writer: &ConfigWriter<'_>) -> Result<Self, ConfigFileError> {
        if let (Some(document), Some(secrets)) = (reader.read_document()?, reader.read_secrets()?) {
            return Ok(Self { document, secrets });
        }
        let config_root = reader.config_root();
        let lock = ConfigLock::acquire(config_root).map_err(|source| ConfigFileError::Write {
            path: config_root.join(CONFIG_LOCK_FILE_NAME),
            source,
        })?;
        Self::open_in_lock(reader, writer, &lock)
    }

    /// Reads this machine's two files and writes each one a new machine
    /// lacks, for a caller that holds the configuration lock.
    ///
    /// # Errors
    ///
    /// The errors of [`MachineConfig::open`], the lock's left out.
    pub fn open_in_lock(
        reader: &ConfigReader,
        writer: &ConfigWriter<'_>,
        _lock: &ConfigLock,
    ) -> Result<Self, ConfigFileError> {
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
    fn processes_that_open_a_new_machine_at_once_keep_one_machine_key() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("root");
        let keys: Vec<String> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| {
                    let root = root.clone();
                    scope.spawn(move || {
                        let platform = platforms::current(PlatformEnvironment {
                            user_name: std::env::var("USERNAME").ok(),
                            user_domain: std::env::var("USERDOMAIN").ok(),
                            ..PlatformEnvironment::default()
                        });
                        let reader = ConfigReader::new(&root);
                        let writer = ConfigWriter::new(&root, platform.as_ref());
                        let machine = MachineConfig::open(&reader, &writer).unwrap();
                        machine.secrets.machine_key.expose().to_owned()
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap())
                .collect()
        });
        let stored = ConfigReader::new(&root).read_secrets().unwrap().unwrap();
        for key in &keys {
            assert_eq!(key, stored.machine_key.expose());
        }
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
