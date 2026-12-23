//! The configuration document `config.json` and the secrets file
//! `secrets.json`: their types, the reader and the writer.

mod document;
mod machine_config;
mod reader;
mod secrets;
mod writer;

pub use document::{
    Appearance, ConfigDocument, LanguageSetting, Repository, Site, SiteKind, Storage,
    StorageAddress, Theme,
};
pub use machine_config::MachineConfig;
pub use reader::ConfigReader;
pub use secrets::{Secret, SecretsDocument, SiteToken, StorageKey};
pub use writer::ConfigWriter;
