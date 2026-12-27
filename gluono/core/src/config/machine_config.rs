//! This machine's configuration document and secrets, read together.

use crate::config::{
    Appearance, ConfigDocument, ConfigExport, ConfigImport, ConfigLock, ConfigReader, ConfigWriter,
    SecretsDocument, Storage, StorageAddress, StorageKey, is_storage_name,
};
use crate::constants::CONFIG_LOCK_FILE_NAME;
use crate::errors::{ConfigFileError, Refusal};
use crate::lfs::read_folder_storage;

/// Takes the lock of the reader's configuration root.
fn lock_of(reader: &ConfigReader) -> Result<ConfigLock, ConfigFileError> {
    let config_root = reader.config_root();
    ConfigLock::acquire(config_root).map_err(|source| ConfigFileError::Write {
        path: config_root.join(CONFIG_LOCK_FILE_NAME),
        source,
    })
}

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
        let lock = lock_of(reader)?;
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

    /// Returns the kind of a storage of this machine that this Gluono does
    /// not know: its address's kind or its key's, else `None`. The command
    /// line, the service and the export tell such a storage by it.
    pub fn storage_kind_unknown<'a>(&'a self, storage: &'a Storage) -> Option<&'a str> {
        storage.unknown_kind(self.secrets.storage_key(&storage.name))
    }

    /// Returns the storage of a name, when this Gluono can use it.
    ///
    /// # Errors
    ///
    /// Returns a [`Refusal`] with the code `storage_unknown` for a name of no
    /// storage of this machine, or `storage_kind_unknown` for a storage of a
    /// kind this Gluono does not know.
    pub fn usable_storage(&self, name: &str) -> Result<&Storage, Refusal> {
        let storage = self
            .document
            .storage(name)
            .ok_or_else(|| Refusal::storage_unknown(name))?;
        match self.storage_kind_unknown(storage) {
            Some(kind) => Err(Refusal::storage_kind_unknown(name, kind)),
            None => Ok(storage),
        }
    }

    /// Returns the names of the storages this Gluono can use, in the order
    /// they were added: the storages a repository can be configured to.
    pub fn usable_storage_names(&self) -> Vec<String> {
        self.document
            .storages
            .iter()
            .filter(|storage| self.storage_kind_unknown(storage).is_none())
            .map(|storage| storage.name.clone())
            .collect()
    }

    /// Returns a refusal when the name is no storage name or is taken.
    ///
    /// # Errors
    ///
    /// Returns a [`Refusal`] with the code `storage_name_invalid` or
    /// `storage_name_taken`.
    pub fn check_new_storage_name(&self, name: &str) -> Result<(), Refusal> {
        if !is_storage_name(name) {
            return Err(Refusal::storage_name_invalid(name));
        }
        if self.document.storage(name).is_some() {
            return Err(Refusal::storage_name_taken(name));
        }
        Ok(())
    }

    /// Adds a storage and its key. Inside the configuration lock, it reads
    /// both files again into `self`, then writes the secrets file and the
    /// document. A key left of an earlier storage of the name is replaced.
    ///
    /// # Arguments
    ///
    /// * `key` - The key of an S3 storage, `None` for a directory.
    ///
    /// # Errors
    ///
    /// * [`ConfigFileError::Refused`] with the code `storage_name_invalid`
    ///   or `storage_name_taken`. Nothing is written then.
    /// * [`ConfigFileError::Refused`] or [`ConfigFileError::Read`] when a file
    ///   cannot be read again.
    /// * [`ConfigFileError::Write`] when the lock cannot be taken or a file
    ///   cannot be written.
    pub fn add_storage(
        &mut self,
        storage: Storage,
        key: Option<StorageKey>,
        reader: &ConfigReader,
        writer: &ConfigWriter<'_>,
    ) -> Result<(), ConfigFileError> {
        let lock = lock_of(reader)?;
        *self = Self::open_in_lock(reader, writer, &lock)?;
        self.check_new_storage_name(&storage.name)?;
        self.secrets
            .storages
            .retain(|old| old.name() != storage.name);
        self.secrets.storages.extend(key);
        writer.write_secrets(&self.secrets)?;
        self.document.storages.push(storage);
        writer.write_document(&self.document)
    }

    /// Imports an export's sites and storages with their tokens and keys,
    /// and returns what it added, replaced and skipped. Inside the
    /// configuration lock, it reads both files again into `self`, plans the
    /// import, then writes the secrets file and the document. An import
    /// that changes nothing writes nothing.
    ///
    /// # Arguments
    ///
    /// * `is_replace` - Whether a site or a storage this machine has already
    ///   is replaced by the export's.
    ///
    /// # Errors
    ///
    /// * [`ConfigFileError::Refused`] or [`ConfigFileError::Read`] when a file
    ///   cannot be read again.
    /// * [`ConfigFileError::Write`] when the lock cannot be taken or a file
    ///   cannot be written.
    pub fn import(
        &mut self,
        export: &ConfigExport,
        is_replace: bool,
        reader: &ConfigReader,
        writer: &ConfigWriter<'_>,
    ) -> Result<ConfigImport, ConfigFileError> {
        let lock = lock_of(reader)?;
        *self = Self::open_in_lock(reader, writer, &lock)?;
        let import = ConfigImport::plan(self, export, is_replace);
        if import.is_unchanged() {
            return Ok(import);
        }
        import.apply(self, export);
        writer.write_secrets(&self.secrets)?;
        writer.write_document(&self.document)?;
        Ok(import)
    }

    /// Changes the language and the theme. Inside the configuration lock, it
    /// reads both files again into `self`, changes the appearance and writes
    /// the document.
    ///
    /// # Errors
    ///
    /// * [`ConfigFileError::Refused`] or [`ConfigFileError::Read`] when a file
    ///   cannot be read again.
    /// * [`ConfigFileError::Write`] when the lock cannot be taken or the
    ///   document cannot be written.
    pub fn change_appearance(
        &mut self,
        change: impl FnOnce(&mut Appearance),
        reader: &ConfigReader,
        writer: &ConfigWriter<'_>,
    ) -> Result<(), ConfigFileError> {
        let lock = lock_of(reader)?;
        *self = Self::open_in_lock(reader, writer, &lock)?;
        change(&mut self.document.appearance);
        writer.write_document(&self.document)
    }

    /// Sets whether the service starts at login. Inside the configuration
    /// lock, it reads both files again into `self`, changes the setting and
    /// writes the document, and returns the setting it replaced.
    ///
    /// # Errors
    ///
    /// The errors of [`MachineConfig::change_appearance`].
    pub fn change_start_at_login(
        &mut self,
        is_start_at_login: bool,
        reader: &ConfigReader,
        writer: &ConfigWriter<'_>,
    ) -> Result<bool, ConfigFileError> {
        let lock = lock_of(reader)?;
        *self = Self::open_in_lock(reader, writer, &lock)?;
        let before = std::mem::replace(&mut self.document.is_start_at_login, is_start_at_login);
        writer.write_document(&self.document)?;
        Ok(before)
    }

    /// Records the port the service moved to. Inside the configuration lock,
    /// it reads both files again into `self`, changes the port and writes the
    /// document.
    ///
    /// # Errors
    ///
    /// The errors of [`MachineConfig::change_appearance`].
    pub fn change_service_port(
        &mut self,
        service_port: u16,
        reader: &ConfigReader,
        writer: &ConfigWriter<'_>,
    ) -> Result<(), ConfigFileError> {
        let lock = lock_of(reader)?;
        *self = Self::open_in_lock(reader, writer, &lock)?;
        self.document.service_port = Some(service_port);
        writer.write_document(&self.document)
    }

    /// Returns a refusal when the storage cannot be forgotten.
    ///
    /// # Arguments
    ///
    /// * `named_port` - The port repositories name, 23246 under `--dev`.
    ///
    /// # Errors
    ///
    /// Returns a [`Refusal`] with the code `storage_unknown`,
    /// `storage_kind_unknown` for a storage of a kind this Gluono does not
    /// know, which it keeps whole, or `storage_in_use` when the
    /// `.lfsconfig` of a repository's local folder names the storage.
    pub fn check_forget_storage(&self, name: &str, named_port: u16) -> Result<(), Refusal> {
        self.usable_storage(name)?;
        let user = self.document.repositories.iter().find(|repository| {
            matches!(
                read_folder_storage(&repository.folder, named_port),
                Ok(Some(address)) if address.storage == name
            )
        });
        match user {
            Some(repository) => Err(Refusal::storage_in_use(name, &repository.name)),
            None => Ok(()),
        }
    }

    /// Removes a storage and its key from this machine. Inside the
    /// configuration lock, it reads both files again into `self`, then writes
    /// the document and the secrets file. Nothing in the storage changes.
    ///
    /// # Arguments
    ///
    /// * `named_port` - The port repositories name, 23246 under `--dev`.
    ///
    /// # Errors
    ///
    /// * [`ConfigFileError::Refused`] with the code `storage_unknown`,
    ///   `storage_kind_unknown` or `storage_in_use`. Nothing is written then.
    /// * [`ConfigFileError::Refused`] or [`ConfigFileError::Read`] when a file
    ///   cannot be read again.
    /// * [`ConfigFileError::Write`] when the lock cannot be taken or a file
    ///   cannot be written.
    pub fn forget_storage(
        &mut self,
        name: &str,
        named_port: u16,
        reader: &ConfigReader,
        writer: &ConfigWriter<'_>,
    ) -> Result<(), ConfigFileError> {
        let lock = lock_of(reader)?;
        *self = Self::open_in_lock(reader, writer, &lock)?;
        self.check_forget_storage(name, named_port)?;
        self.document
            .storages
            .retain(|storage| storage.name != name);
        writer.write_document(&self.document)?;
        self.secrets.storages.retain(|key| key.name() != name);
        writer.write_secrets(&self.secrets)
    }

    /// Sets the host key an SFTP storage accepts. Inside the configuration
    /// lock, it reads both files again into `self`, then writes the
    /// document.
    ///
    /// # Arguments
    ///
    /// * `host_key` - The key as OpenSSH writes it: its type and its key in
    ///   Base64.
    ///
    /// # Errors
    ///
    /// * [`ConfigFileError::Refused`] with the code `storage_unknown` for a
    ///   name of no SFTP storage. Nothing is written then.
    /// * [`ConfigFileError::Refused`] or [`ConfigFileError::Read`] when a file
    ///   cannot be read again.
    /// * [`ConfigFileError::Write`] when the lock cannot be taken or the
    ///   document cannot be written.
    pub fn set_sftp_host_key(
        &mut self,
        name: &str,
        host_key: String,
        reader: &ConfigReader,
        writer: &ConfigWriter<'_>,
    ) -> Result<(), ConfigFileError> {
        let lock = lock_of(reader)?;
        *self = Self::open_in_lock(reader, writer, &lock)?;
        let address = self
            .document
            .storages
            .iter_mut()
            .find(|storage| storage.name == name)
            .and_then(|storage| match &mut storage.address {
                StorageAddress::Sftp(address) => Some(address),
                _ => None,
            })
            .ok_or_else(|| Refusal::storage_unknown(name))?;
        address.host_key = host_key;
        writer.write_document(&self.document)
    }

    /// Replaces the key of a storage in `secrets.json`, inside the lock of
    /// the configuration root, as a new sign-in of a Google Drive storage
    /// does.
    ///
    /// # Errors
    ///
    /// * [`ConfigFileError::Refused`] with the code `storage_unknown` for a
    ///   name of no storage. Nothing is written then.
    /// * [`ConfigFileError::Refused`] or [`ConfigFileError::Read`] when a file
    ///   cannot be read again.
    /// * [`ConfigFileError::Write`] when the lock cannot be taken or the
    ///   secrets cannot be written.
    pub fn set_storage_key(
        &mut self,
        key: StorageKey,
        reader: &ConfigReader,
        writer: &ConfigWriter<'_>,
    ) -> Result<(), ConfigFileError> {
        let lock = lock_of(reader)?;
        *self = Self::open_in_lock(reader, writer, &lock)?;
        let name = key.name().to_owned();
        if self.document.storage(&name).is_none() {
            return Err(Refusal::storage_unknown(&name).into());
        }
        self.secrets.storages.retain(|stored| stored.name() != name);
        self.secrets.storages.push(key);
        writer.write_secrets(&self.secrets)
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
    use std::path::{Path, PathBuf};

    use super::*;

    use crate::backends::S3Provider;
    use crate::config::S3Key;
    use crate::config::UnknownFields;
    use crate::config::{DirectoryAddress, Repository, S3Address, Secret, StorageAddress};
    use crate::constants::SERVICE_DEV_PORT;
    use crate::errors::RefusalCode;
    use crate::platforms::{self, Platform, PlatformEnvironment};

    fn platform() -> Box<dyn Platform> {
        platforms::current(PlatformEnvironment {
            user_name: std::env::var("USERNAME").ok(),
            user_domain: std::env::var("USERDOMAIN").ok(),
            ..PlatformEnvironment::default()
        })
    }

    fn r2_storage(name: &str) -> (Storage, StorageKey) {
        let storage = Storage {
            name: name.to_owned(),
            address: StorageAddress::S3(S3Address {
                provider: S3Provider::R2,
                endpoint: "https://4f2a.r2.cloudflarestorage.com".to_owned(),
                bucket: "gluono-main".to_owned(),
                region: "auto".to_owned(),
                is_path_style: true,
                unknown_fields: UnknownFields::default(),
            }),
            unknown_fields: UnknownFields::default(),
        };
        let key = StorageKey::S3(S3Key {
            name: name.to_owned(),
            access_key_id: format!("{name}-key-id"),
            secret_access_key: Secret::new("storage-key-sample-value".to_owned()),
            unknown_fields: UnknownFields::default(),
        });
        (storage, key)
    }

    fn refusal_code(error: ConfigFileError) -> RefusalCode {
        match error {
            ConfigFileError::Refused(refusal) => refusal.code(),
            other => panic!("not a refusal: {other:?}"),
        }
    }

    /// Adds an R2 storage of the name through the machine of the call.
    fn add(root: &Path, machine: &mut MachineConfig, name: &str) -> Result<(), ConfigFileError> {
        let platform = platform();
        let (storage, key) = r2_storage(name);
        machine.add_storage(
            storage,
            Some(key),
            &ConfigReader::new(root),
            &ConfigWriter::new(root, platform.as_ref()),
        )
    }

    /// Forgets a storage through the machine of the call.
    fn forget(root: &Path, machine: &mut MachineConfig, name: &str) -> Result<(), ConfigFileError> {
        let platform = platform();
        machine.forget_storage(
            name,
            SERVICE_DEV_PORT,
            &ConfigReader::new(root),
            &ConfigWriter::new(root, platform.as_ref()),
        )
    }

    fn open_root(root: &Path) -> MachineConfig {
        let platform = platform();
        MachineConfig::open(
            &ConfigReader::new(root),
            &ConfigWriter::new(root, platform.as_ref()),
        )
        .unwrap()
    }

    #[test]
    fn an_added_storage_and_its_key_are_written() {
        let scratch = tempfile::tempdir().unwrap();
        let mut machine = open_root(scratch.path());
        add(scratch.path(), &mut machine, "r2-main").unwrap();
        let (storage, key) = r2_storage("r2-main");
        let read = open_root(scratch.path());
        assert_eq!(read.document.storage("r2-main"), Some(&storage));
        assert_eq!(read.secrets.storage_key("r2-main"), Some(&key));
        let config = fs::read_to_string(scratch.path().join("config.json")).unwrap();
        assert!(!config.contains("storage-key-sample-value"));
        assert!(!config.contains("r2-main-key-id"));
    }

    #[test]
    fn a_taken_or_invalid_name_is_refused_and_nothing_is_written() {
        let scratch = tempfile::tempdir().unwrap();
        let mut machine = open_root(scratch.path());
        add(scratch.path(), &mut machine, "r2-main").unwrap();
        let before = fs::read(scratch.path().join("config.json")).unwrap();
        for (name, code) in [
            ("r2-main", RefusalCode::StorageNameTaken),
            ("R2-Main", RefusalCode::StorageNameInvalid),
            ("-r2", RefusalCode::StorageNameInvalid),
            ("r2/main", RefusalCode::StorageNameInvalid),
        ] {
            let error = add(scratch.path(), &mut machine, name).unwrap_err();
            assert_eq!(refusal_code(error), code, "{name}");
        }
        assert_eq!(
            fs::read(scratch.path().join("config.json")).unwrap(),
            before
        );
    }

    #[test]
    fn a_storage_added_by_another_process_is_seen_before_the_write() {
        let scratch = tempfile::tempdir().unwrap();
        let mut stale = open_root(scratch.path());
        let mut other = open_root(scratch.path());
        add(scratch.path(), &mut other, "r2-other").unwrap();
        add(scratch.path(), &mut stale, "r2-main").unwrap();
        let read = open_root(scratch.path());
        assert!(read.document.storage("r2-other").is_some());
        assert!(read.secrets.storage_key("r2-other").is_some());
        let error = add(scratch.path(), &mut stale, "r2-other").unwrap_err();
        assert_eq!(refusal_code(error), RefusalCode::StorageNameTaken);
    }

    #[test]
    fn storages_added_at_once_are_all_kept_with_their_keys() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("root");
        open_root(&root);
        let names: Vec<String> = (0..16).map(|n| format!("r2-{n:02}")).collect();
        std::thread::scope(|scope| {
            for name in &names {
                let root = root.clone();
                scope.spawn(move || {
                    let mut machine = open_root(&root);
                    add(&root, &mut machine, name).unwrap();
                });
            }
        });
        let read = open_root(&root);
        for name in &names {
            assert!(read.document.storage(name).is_some(), "{name} lost");
            assert!(
                read.secrets.storage_key(name).is_some(),
                "key of {name} lost"
            );
        }
        assert_eq!(read.document.storages.len(), names.len());
        assert_eq!(read.secrets.storages.len(), names.len());
    }

    #[test]
    fn forget_removes_the_storage_and_its_key() {
        let scratch = tempfile::tempdir().unwrap();
        let mut machine = open_root(scratch.path());
        add(scratch.path(), &mut machine, "r2-main").unwrap();
        forget(scratch.path(), &mut machine, "r2-main").unwrap();
        let read = open_root(scratch.path());
        assert!(read.document.storages.is_empty());
        assert!(read.secrets.storages.is_empty());
        let error = forget(scratch.path(), &mut machine, "r2-main").unwrap_err();
        assert_eq!(refusal_code(error), RefusalCode::StorageUnknown);
    }

    #[test]
    fn forget_is_refused_while_a_local_folder_uses_the_storage() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("root");
        let platform = platform();
        let reader = ConfigReader::new(&root);
        let writer = ConfigWriter::new(&root, platform.as_ref());
        let mut machine = open_root(&root);
        let folder = scratch.path().join("atlas-assets");
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join(".lfsconfig"),
            format!(
                "[lfs]\n\turl = http://127.0.0.1:{SERVICE_DEV_PORT}/s/lab-nas/sample-account/atlas-assets\n"
            ),
        )
        .unwrap();
        machine.document.repositories.push(Repository {
            host: "github.com".to_owned(),
            name: "sample-account/atlas-assets".to_owned(),
            folder: folder.clone(),
            unknown_fields: UnknownFields::default(),
        });
        writer.write_document(&machine.document).unwrap();
        let storage = Storage {
            name: "lab-nas".to_owned(),
            address: StorageAddress::Directory(DirectoryAddress {
                path: PathBuf::from("/mnt/nas/gluono"),
                unknown_fields: UnknownFields::default(),
            }),
            unknown_fields: UnknownFields::default(),
        };
        machine
            .add_storage(storage, None, &reader, &writer)
            .unwrap();
        let error = forget(&root, &mut machine, "lab-nas").unwrap_err();
        match error {
            ConfigFileError::Refused(refusal) => {
                assert_eq!(refusal.code(), RefusalCode::StorageInUse);
                assert_eq!(
                    refusal.parameters()[1],
                    ("repository", "sample-account/atlas-assets".to_owned())
                );
            }
            other => panic!("not a refusal: {other:?}"),
        }
        fs::remove_file(folder.join(".lfsconfig")).unwrap();
        forget(&root, &mut machine, "lab-nas").unwrap();
    }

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
