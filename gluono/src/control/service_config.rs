//! The configuration the service serves: each storage's backend, the
//! machine key and the words of the configured language. It is read again
//! when the modification time or the size of `config.json` or
//! `secrets.json` changes, checked on every request.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use tokio::sync::Mutex;

use crate::backends::{Backend, open_backend};
use crate::config::{ConfigReader, LanguageSetting, Secret};
use crate::constants::{CONFIG_FILE_NAME, SECRETS_FILE_NAME};
use crate::control::service_log::error_chain;
use crate::errors::{Refusal, StorageRequestError};
use crate::words::{Language, Words};

/// The configuration the service serves.
pub(super) struct ServiceConfig {
    /// The words of the configured language.
    pub(super) words: Words,
    /// The machine key, or the log text of the files' failure to read.
    machine_key: Result<Secret, String>,
    /// Each storage's backend, or the refusal of its configuration, keyed by
    /// storage name.
    storages: BTreeMap<String, Result<Arc<dyn Backend>, Refusal>>,
}

impl ServiceConfig {
    /// Reads the two files of a configuration root. A file that cannot be
    /// read, or an empty machine key, gives a configuration with no machine
    /// key and no storage.
    ///
    /// # Arguments
    ///
    /// * `locale_tags` - The locale variables the service started with, for
    ///   the system's language.
    fn read(reader: &ConfigReader, locale_tags: &[String]) -> Self {
        let (document, secrets) = match (reader.read_document(), reader.read_secrets()) {
            (Ok(Some(document)), Ok(Some(secrets))) => (document, secrets),
            (document, secrets) => {
                let failure = match (document, secrets) {
                    (Err(error), _) | (_, Err(error)) => error_chain(&error),
                    _ => format!("{CONFIG_FILE_NAME} or {SECRETS_FILE_NAME} is missing"),
                };
                return Self::failed(LanguageSetting::System, locale_tags, failure);
            }
        };
        if secrets.machine_key.expose().is_empty() {
            return Self::failed(
                document.appearance.language,
                locale_tags,
                format!("the machine key in {SECRETS_FILE_NAME} is empty"),
            );
        }
        let storages = document
            .storages
            .iter()
            .map(|storage| {
                let backend = open_backend(storage, secrets.storage_key(&storage.name))
                    .map(Arc::from)
                    .map_err(|error| match error {
                        StorageRequestError::Refused(refusal) => refusal,
                        _ => Refusal::storage_unreachable(&storage.name),
                    });
                (storage.name.clone(), backend)
            })
            .collect();
        Self {
            words: Words::new(Language::from_setting(
                document.appearance.language,
                locale_tags,
            )),
            machine_key: Ok(secrets.machine_key),
            storages,
        }
    }

    /// Returns a configuration whose files failed to read.
    fn failed(language: LanguageSetting, locale_tags: &[String], failure: String) -> Self {
        Self {
            words: Words::new(Language::from_setting(language, locale_tags)),
            machine_key: Err(failure),
            storages: BTreeMap::new(),
        }
    }

    /// Returns the machine key, or the log text of the files' failure to
    /// read.
    pub(super) fn machine_key(&self) -> Result<&Secret, &str> {
        self.machine_key.as_ref().map_err(String::as_str)
    }

    /// Returns a storage's backend or the refusal of its configuration, or
    /// `None` for a name this machine has no storage of.
    pub(super) fn backend(&self, name: &str) -> Option<Result<Arc<dyn Backend>, Refusal>> {
        self.storages.get(name).cloned()
    }

    /// Returns each storage's name with its backend or the refusal of its
    /// configuration, in name order.
    pub(super) fn storages(
        &self,
    ) -> impl Iterator<Item = (&str, &Result<Arc<dyn Backend>, Refusal>)> {
        self.storages
            .iter()
            .map(|(name, backend)| (name.as_str(), backend))
    }
}

/// The configuration root the service reads, and the configuration read
/// last with the times and sizes of its files.
pub(super) struct ServiceConfigSource {
    reader: ConfigReader,
    locale_tags: Arc<[String]>,
    config_file: PathBuf,
    secrets_file: PathBuf,
    current: Mutex<(Option<FileStamps>, Arc<ServiceConfig>)>,
}

impl ServiceConfigSource {
    /// Returns the source of a configuration root. The first request reads
    /// the files.
    ///
    /// # Arguments
    ///
    /// * `locale_tags` - The locale variables the service started with, for
    ///   the system's language.
    pub(super) fn new(config_root: &Path, locale_tags: Vec<String>) -> Self {
        let unread = ServiceConfig::failed(
            LanguageSetting::System,
            &locale_tags,
            "the configuration is not read yet".to_owned(),
        );
        Self {
            reader: ConfigReader::new(config_root),
            locale_tags: locale_tags.into(),
            config_file: config_root.join(CONFIG_FILE_NAME),
            secrets_file: config_root.join(SECRETS_FILE_NAME),
            current: Mutex::new((None, Arc::new(unread))),
        }
    }

    /// Returns the configuration, read again when a file changed since the
    /// last read.
    pub(super) async fn current(&self) -> Arc<ServiceConfig> {
        let stamps = [
            file_stamp(&self.config_file).await,
            file_stamp(&self.secrets_file).await,
        ];
        let mut current = self.current.lock().await;
        if current.0 == Some(stamps) {
            return Arc::clone(&current.1);
        }
        let reader = self.reader.clone();
        let locale_tags = Arc::clone(&self.locale_tags);
        let config =
            tokio::task::spawn_blocking(move || ServiceConfig::read(&reader, &locale_tags))
                .await
                .unwrap_or_else(|error| {
                    ServiceConfig::failed(
                        LanguageSetting::System,
                        &self.locale_tags,
                        error.to_string(),
                    )
                });
        *current = (Some(stamps), Arc::new(config));
        Arc::clone(&current.1)
    }
}

/// The modification time and the size of each file, `None` for a missing
/// one.
type FileStamps = [Option<(SystemTime, u64)>; 2];

/// Returns a file's modification time and size, or `None` when it is
/// missing.
async fn file_stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let metadata = tokio::fs::metadata(path).await.ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}
