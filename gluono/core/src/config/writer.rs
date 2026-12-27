//! Writes `config.json` and `secrets.json`. Each write replaces the file
//! whole, and the secrets file is owner-only from its creation.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::config::{ConfigDocument, SecretsDocument};
use crate::constants::{CONFIG_FILE_NAME, SECRETS_FILE_NAME};
use crate::errors::ConfigFileError;
use crate::platforms::Platform;

/// Replaces a file with a document's JSON. The JSON is written to a new file
/// beside it, flushed to the disk, then renamed over the file.
///
/// # Arguments
///
/// * `create` - Creates the new file. It fails when the path exists.
pub(crate) fn replace_file<T: Serialize>(
    path: &Path,
    document: &T,
    create: impl Fn(&Path) -> io::Result<File>,
) -> io::Result<()> {
    let mut contents = serde_json::to_vec_pretty(document)?;
    contents.push(b'\n');
    replace_bytes(path, &contents, create)
}

/// Replaces a file with a text only this account reads and writes. The
/// text is written to a new file beside it, flushed to the disk, then
/// renamed over the file.
///
/// # Arguments
///
/// * `platform` - Creates the new file owner-only.
///
/// # Errors
///
/// Returns the [`io::Error`] of creating, writing or renaming the file.
pub fn write_owner_only(path: &Path, text: &str, platform: &dyn Platform) -> io::Result<()> {
    replace_bytes(path, text.as_bytes(), |temporary| {
        platform.create_owner_only(temporary)
    })
}

/// Replaces a file with bytes, through a new file beside it.
///
/// # Arguments
///
/// * `create` - Creates the new file. It fails when the path exists.
fn replace_bytes(
    path: &Path,
    contents: &[u8],
    create: impl Fn(&Path) -> io::Result<File>,
) -> io::Result<()> {
    let directory = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(directory)?;
    let mut temporary_name = path.file_name().unwrap_or_default().to_os_string();
    temporary_name.push(format!(".{}.tmp", std::process::id()));
    let temporary = directory.join(temporary_name);
    match fs::remove_file(&temporary) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let written = create(&temporary).and_then(|mut file| {
        file.write_all(contents)?;
        file.sync_all()
    });
    let replaced = written.and_then(|()| fs::rename(&temporary, path));
    if replaced.is_err() {
        // The new file is removed. The first error is the one returned.
        let _ = fs::remove_file(&temporary);
    }
    replaced
}

/// The writer of a configuration root's two files.
pub struct ConfigWriter<'a> {
    config_root: PathBuf,
    platform: &'a dyn Platform,
}

impl<'a> ConfigWriter<'a> {
    /// Returns the writer of the files in a configuration root.
    ///
    /// # Arguments
    ///
    /// * `platform` - Creates the secrets file owner-only.
    pub fn new(config_root: &Path, platform: &'a dyn Platform) -> Self {
        Self {
            config_root: config_root.to_path_buf(),
            platform,
        }
    }

    /// Replaces `config.json` with the document, and creates the
    /// configuration root when it does not exist.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigFileError::Write`] when the file cannot be written.
    pub fn write_document(&self, document: &ConfigDocument) -> Result<(), ConfigFileError> {
        let path = self.config_root.join(CONFIG_FILE_NAME);
        replace_file(&path, document, |temporary| File::create_new(temporary))
            .map_err(|source| ConfigFileError::Write { path, source })
    }

    /// Replaces `secrets.json` with the secrets, in a file only this account
    /// reads and writes, and creates the configuration root when it does not
    /// exist.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigFileError::Write`] when the file cannot be written.
    pub fn write_secrets(&self, secrets: &SecretsDocument) -> Result<(), ConfigFileError> {
        let path = self.config_root.join(SECRETS_FILE_NAME);
        replace_file(&path, secrets, |temporary| {
            self.platform.create_owner_only(temporary)
        })
        .map_err(|source| ConfigFileError::Write { path, source })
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
    use crate::backends::S3Provider;
    use crate::config::S3Key;
    use crate::config::UnknownFields;
    use crate::config::{
        Appearance, ConfigReader, DirectoryAddress, LanguageSetting, Repository, S3Address, Secret,
        Site, SiteKind, SiteToken, Storage, StorageAddress, StorageKey, Theme,
    };
    use crate::platforms::{self, PlatformEnvironment};

    fn platform_of(scratch: &Path) -> Box<dyn Platform> {
        platforms::current(PlatformEnvironment {
            home: Some(scratch.join("home")),
            user_profile: Some(scratch.join("home")),
            user_name: std::env::var("USERNAME").ok(),
            user_domain: std::env::var("USERDOMAIN").ok(),
            ..PlatformEnvironment::default()
        })
    }

    fn sample_document() -> ConfigDocument {
        ConfigDocument {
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
            appearance: Appearance {
                language: LanguageSetting::Chinese,
                theme: Theme::Dark,
                unknown_fields: UnknownFields::default(),
            },
            is_start_at_login: false,
            ..ConfigDocument::default()
        }
    }

    fn sample_secrets() -> SecretsDocument {
        let mut secrets = SecretsDocument::for_new_machine().unwrap();
        secrets.sites.push(SiteToken {
            host: "github.com".to_owned(),
            account: "sample-account".to_owned(),
            token: Secret::new("site-token-sample-value".to_owned()),
            refresh_token: Some(Secret::new("site-refresh-sample-value".to_owned())),
            expires_at: Some(1_798_000_000),
            unknown_fields: UnknownFields::default(),
        });
        secrets.storages.push(StorageKey::S3(S3Key {
            name: "r2-main".to_owned(),
            access_key_id: "sample-key-id".to_owned(),
            secret_access_key: Secret::new("storage-key-sample-value".to_owned()),
            unknown_fields: UnknownFields::default(),
        }));
        secrets
    }

    #[test]
    fn the_document_survives_a_round_trip() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = platform_of(scratch.path());
        let root = scratch.path().join("root");
        let document = sample_document();
        ConfigWriter::new(&root, platform.as_ref())
            .write_document(&document)
            .unwrap();
        let read = ConfigReader::new(&root).read_document().unwrap();
        assert_eq!(read, Some(document));
    }

    #[test]
    fn the_secrets_survive_a_round_trip() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = platform_of(scratch.path());
        let root = scratch.path().join("root");
        let secrets = sample_secrets();
        ConfigWriter::new(&root, platform.as_ref())
            .write_secrets(&secrets)
            .unwrap();
        let read = ConfigReader::new(&root).read_secrets().unwrap();
        assert_eq!(read, Some(secrets));
    }

    #[test]
    fn the_secrets_file_is_owner_only_after_a_first_write_and_a_rewrite() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = platform_of(scratch.path());
        let root = scratch.path().join("root");
        let writer = ConfigWriter::new(&root, platform.as_ref());
        let path = root.join("secrets.json");
        let mut secrets = sample_secrets();
        writer.write_secrets(&secrets).unwrap();
        assert!(platforms::is_owner_only(&path));
        secrets.storages.clear();
        writer.write_secrets(&secrets).unwrap();
        assert!(platforms::is_owner_only(&path));
        assert_eq!(
            ConfigReader::new(&root).read_secrets().unwrap(),
            Some(secrets)
        );
    }

    #[test]
    fn a_write_leaves_no_temporary_file() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = platform_of(scratch.path());
        let root = scratch.path().join("root");
        let writer = ConfigWriter::new(&root, platform.as_ref());
        writer.write_document(&sample_document()).unwrap();
        writer.write_document(&sample_document()).unwrap();
        writer.write_secrets(&sample_secrets()).unwrap();
        let mut names: Vec<String> = fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["config.json", "secrets.json"]);
    }

    #[test]
    fn no_secret_appears_in_the_document_or_its_debug() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = platform_of(scratch.path());
        let root = scratch.path().join("root");
        let writer = ConfigWriter::new(&root, platform.as_ref());
        let secrets = sample_secrets();
        writer.write_document(&sample_document()).unwrap();
        writer.write_secrets(&secrets).unwrap();
        let config_text = fs::read_to_string(root.join("config.json")).unwrap();
        let debug_text = format!("{:?} {:?}", sample_document(), secrets);
        for value in [
            secrets.machine_key.expose(),
            "site-token-sample-value",
            "storage-key-sample-value",
        ] {
            assert!(!config_text.contains(value), "{value} in config.json");
            assert!(!debug_text.contains(value), "{value} in a debug");
        }
    }
}
