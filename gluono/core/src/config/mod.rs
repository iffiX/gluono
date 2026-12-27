//! The configuration document `config.json` and the secrets file
//! `secrets.json`: their types, what of them this Gluono does not know, the
//! reading of their older shapes, the reader, the writer and their lock, and
//! the export and import of their sites and storages.

mod config_export;
mod config_import;
mod config_lock;
mod document;
mod export_passphrase;
mod machine_config;
mod older_shape;
mod reader;
mod secrets;
mod unknown_fields;
mod writer;

pub use config_export::ConfigExport;
pub use config_import::ConfigImport;
pub use config_lock::ConfigLock;
pub use document::{
    Appearance, ConfigDocument, DirectoryAddress, GoogleDriveAddress, LanguageSetting, Repository,
    S3Address, ServicePorts, SftpAddress, SftpSignInKind, Site, SiteKind, Storage, StorageAddress,
    Theme, is_storage_name,
};
pub use export_passphrase::{
    ExportPassphrase, PassphraseGrade, PassphraseShortfall, PassphraseStrength, passphrase_strength,
};
pub use machine_config::MachineConfig;
pub use older_shape::{OlderShape, StoredFile, read_stored};
pub use reader::ConfigReader;
pub use secrets::{
    GoogleDriveKey, S3Key, Secret, SecretsDocument, SftpPassword, SftpPrivateKey, SiteToken,
    StorageKey,
};
pub use unknown_fields::{UnknownFields, UnknownKind};
pub(crate) use writer::replace_file;
pub use writer::{ConfigWriter, write_owner_only};
