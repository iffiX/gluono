//! The interface every storage kind implements, and the one table that
//! opens a storage's kind from its configured address.

use std::cmp::Ordering;
use std::future::Future;
use std::io;
use std::path::Path;
use std::pin::Pin;
use std::time::{Duration, SystemTime};

use bytes::{Bytes, BytesMut};

use crate::backends::sftp::SftpEndpoint;
use crate::backends::ssh_session::{SshSignIn, SshTarget, parse_host_key};
use crate::backends::{
    DirectoryBackend, GoogleClient, GoogleDriveBackend, GoogleEndpoints, ObjectBody, S3Backend,
    S3Fields, S3Provider, SftpBackend, check_key, check_list_prefix, is_check_key,
};
use crate::config::UnknownFields;
use crate::config::{
    DirectoryAddress, SftpAddress, SftpSignInKind, Storage, StorageAddress, StorageKey,
    is_storage_name,
};
use crate::constants::{
    SFTP_DEFAULT_NAME_PREFIX, SFTP_DEFAULT_PORT, STORAGE_CHECK_CONTENTS,
    STORAGE_CHECK_LEFTOVER_AGE, STORAGE_DIRECTORY_DEFAULT_NAME, STORAGE_KEY_FORBIDDEN_CHARACTERS,
    STORAGE_KEY_LENGTH_MAX, STORAGE_KEY_RESERVED_NAMES, STORAGE_NAME_LENGTH_MAX,
};
use crate::errors::{Refusal, ShownHostKey, SshFailure, StorageCheckError, StorageRequestError};

/// Returns the address of a directory storage, and its default name.
///
/// # Errors
///
/// Returns a [`Refusal`] with the code `storage_field_missing` without a
/// path, or `storage_field_invalid` for a path that is not absolute.
pub fn directory_address(path: Option<&Path>) -> Result<(StorageAddress, String), Refusal> {
    let path = path
        .filter(|path| !path.as_os_str().is_empty())
        .ok_or_else(|| Refusal::storage_field_missing("path"))?;
    if !path.is_absolute() {
        return Err(Refusal::storage_field_invalid("path"));
    }
    let address = StorageAddress::Directory(DirectoryAddress {
        path: path.to_path_buf(),
        unknown_fields: UnknownFields::default(),
    });
    Ok((address, STORAGE_DIRECTORY_DEFAULT_NAME.to_owned()))
}

/// Returns the address of an SFTP storage, and its default name,
/// `sftp-<host>` in the letters a storage name takes. Its host key is
/// empty until [`crate::backends::sftp_host_key`] decides it.
///
/// # Arguments
///
/// * `host` - A host name or an address.
/// * `user` - The account.
/// * `port` - The port, or `None` for port 22.
/// * `path` - The directory on the server, an absolute path.
/// * `sign_in` - How the account signs in.
///
/// # Errors
///
/// Returns a [`Refusal`] with the code `storage_field_missing` without a
/// host, a user or a path, or `storage_field_invalid` for a host or a user
/// that starts with `-` or holds a space, a port of 0, or a path that is
/// not absolute or steps out of a directory.
pub fn sftp_address(
    host: Option<&str>,
    user: Option<&str>,
    port: Option<u16>,
    path: Option<&str>,
    sign_in: SftpSignInKind,
) -> Result<(StorageAddress, String), Refusal> {
    let is_plain = |text: &str, forbidden: &[char]| {
        !text.starts_with('-')
            && !text
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || forbidden.contains(&c))
    };
    let host = host
        .filter(|host| !host.is_empty())
        .ok_or_else(|| Refusal::storage_field_missing("host"))?;
    if !is_plain(host, &['@', '/']) {
        return Err(Refusal::storage_field_invalid("host"));
    }
    let user = user
        .filter(|user| !user.is_empty())
        .ok_or_else(|| Refusal::storage_field_missing("user"))?;
    if !is_plain(user, &['@', ':', '/']) {
        return Err(Refusal::storage_field_invalid("user"));
    }
    if port == Some(0) {
        return Err(Refusal::storage_field_invalid("port"));
    }
    let path = path
        .filter(|path| !path.is_empty())
        .ok_or_else(|| Refusal::storage_field_missing("path"))?;
    let is_path_valid = path.starts_with('/')
        && !path.chars().any(char::is_control)
        && !path.split('/').any(|part| part == "." || part == "..");
    if !is_path_valid {
        return Err(Refusal::storage_field_invalid("path"));
    }
    let trimmed = path.trim_end_matches('/');
    let path = if trimmed.is_empty() { "/" } else { trimmed };
    let address = StorageAddress::Sftp(SftpAddress {
        host: host.to_owned(),
        user: user.to_owned(),
        port: port.unwrap_or(SFTP_DEFAULT_PORT),
        path: path.to_owned(),
        sign_in,
        host_key: String::new(),
        unknown_fields: UnknownFields::default(),
    });
    let mut name = SFTP_DEFAULT_NAME_PREFIX.to_owned();
    for c in host.to_lowercase().chars() {
        let c = if c.is_ascii_lowercase() || c.is_ascii_digit() {
            c
        } else {
            '-'
        };
        if !(c == '-' && name.ends_with('-')) {
            name.push(c);
        }
    }
    let name: String = name.chars().take(STORAGE_NAME_LENGTH_MAX).collect();
    let name = name.trim_end_matches('-').to_owned();
    let name = if is_storage_name(&name) {
        name
    } else {
        SFTP_DEFAULT_NAME_PREFIX.trim_end_matches('-').to_owned()
    };
    Ok((address, name))
}

/// Returns the address an S3 provider's fields compose, and its default
/// name, `<short name>-<bucket>`.
///
/// # Errors
///
/// Returns the [`Refusal`] of [`S3Provider::address`].
pub fn s3_address(
    provider: S3Provider,
    fields: &S3Fields,
) -> Result<(StorageAddress, String), Refusal> {
    let address = provider.address(fields)?;
    let default_name = format!("{}-{}", provider.facts().short_name, address.bucket);
    Ok((StorageAddress::S3(address), default_name))
}

/// Returns the backend of a storage's kind.
///
/// # Arguments
///
/// * `key` - The storage's key from the secrets file. An S3, an SFTP and a
///   Google Drive storage need one, and a directory storage takes none.
///
/// # Errors
///
/// * [`StorageRequestError::Refused`] with the code `storage_kind_unknown`
///   for a storage whose address or key is of a kind this Gluono does not
///   know, `storage_key_missing` for an S3 or a Google Drive storage
///   without a key, `drive_client_missing` for a Google Drive storage in a
///   build without the Google app's client, or `storage_field_invalid` for
///   an endpoint that is no address.
/// * [`StorageRequestError::Transport`] when the HTTP client cannot start.
pub fn open_backend(
    storage: &Storage,
    key: Option<&StorageKey>,
) -> Result<Box<dyn Backend>, StorageRequestError> {
    if let Some(kind) = storage.unknown_kind(key) {
        return Err(Refusal::storage_kind_unknown(&storage.name, kind).into());
    }
    match &storage.address {
        StorageAddress::Unknown(entry) => {
            Err(Refusal::storage_kind_unknown(&storage.name, &entry.kind).into())
        }
        StorageAddress::S3(address) => {
            let Some(StorageKey::S3(key)) = key else {
                return Err(Refusal::storage_key_missing(&storage.name).into());
            };
            Ok(Box::new(S3Backend::new(address, key)?))
        }
        StorageAddress::Directory(address) => Ok(Box::new(DirectoryBackend::new(&address.path))),
        StorageAddress::GoogleDrive(address) => {
            let Some(StorageKey::GoogleDrive(key)) = key else {
                return Err(Refusal::storage_key_missing(&storage.name).into());
            };
            let client = GoogleClient::compiled_or_refused()?;
            Ok(Box::new(GoogleDriveBackend::new(
                &storage.name,
                address,
                key,
                None,
                client,
                &GoogleEndpoints::google(),
            )?))
        }
        StorageAddress::Sftp(address) => {
            let sign_in = SshSignIn::of_key(key)
                .ok_or_else(|| Refusal::storage_key_missing(&storage.name))?;
            let host_key = parse_host_key(&address.host_key).ok_or_else(|| {
                StorageRequestError::SshFailed {
                    host: address.host.clone(),
                    port: address.port,
                    failure: SshFailure::HostKeyUnknown(Box::new(ShownHostKey {
                        key_type: String::new(),
                        fingerprint: String::new(),
                    })),
                    message: String::new(),
                }
            })?;
            let target = SshTarget {
                host: address.host.clone(),
                port: address.port,
                user: address.user.clone(),
                sign_in,
                host_key,
            };
            Ok(Box::new(SftpBackend::new(
                SftpEndpoint::Ssh(Box::new(target)),
                &address.path,
            )))
        }
    }
}

/// Puts, stats, gets and deletes a small object of Gluono's own under a
/// key of its own, and compares what comes back. The check objects listed
/// before the put that were stored a day or more before the check's own
/// object are deleted after the four steps passed. A failed list or delete
/// of them fails nothing.
///
/// # Errors
///
/// Returns a [`StorageCheckError`] that names the failed step. A stat or
/// a get that returns other bytes fails with
/// [`StorageRequestError::AnswerInvalid`].
pub async fn check_backend(backend: &dyn Backend) -> Result<(), StorageCheckError> {
    let failed_at = |step| move |source| StorageCheckError { step, source };
    let number = getrandom::u64().map_err(|error| StorageCheckError {
        step: "put",
        source: io::Error::other(error).into(),
    })?;
    let key = check_key(number);
    let leftovers = list_every_object(backend, &check_list_prefix())
        .await
        .unwrap_or_default();
    let contents = Bytes::from_static(STORAGE_CHECK_CONTENTS);
    backend
        .put(&key, ObjectBody::from_bytes(contents.clone()))
        .await
        .map_err(failed_at("put"))?;
    let info = backend.stat(&key).await.map_err(failed_at("stat"))?;
    if info.size != contents.len() as u64 {
        return Err(failed_at("stat")(StorageRequestError::AnswerInvalid));
    }
    let mut body = backend.get(&key, None).await.map_err(failed_at("get"))?;
    let mut received = BytesMut::new();
    while let Some(chunk) = body.next_chunk().await {
        received.extend_from_slice(&chunk.map_err(|error| failed_at("get")(error.into()))?);
    }
    if received.freeze() != contents {
        return Err(failed_at("get")(StorageRequestError::AnswerInvalid));
    }
    backend.delete(&key).await.map_err(failed_at("delete"))?;
    for leftover in &leftovers {
        let is_old = leftover
            .stored_at
            .checked_add(STORAGE_CHECK_LEFTOVER_AGE)
            .is_some_and(|moment| moment <= info.stored_at);
        if is_old && is_check_key(&leftover.key) {
            let _ = backend.delete(&leftover.key).await;
        }
    }
    Ok(())
}

/// Returns every object whose key starts with a prefix, page after page, in
/// the order the storage lists them.
///
/// # Errors
///
/// * The [`StorageRequestError`] of a page that failed.
/// * [`StorageRequestError::AnswerInvalid`] when a page names the position
///   it started at as the next one.
pub async fn list_every_object(
    backend: &dyn Backend,
    prefix: &str,
) -> Result<Vec<ObjectInfo>, StorageRequestError> {
    let mut objects = Vec::new();
    let mut position: Option<ListPosition> = None;
    loop {
        let page = backend.list(prefix, position.as_ref()).await?;
        objects.extend(page.objects);
        match page.next {
            None => return Ok(objects),
            Some(next) if Some(&next) == position.as_ref() => {
                return Err(StorageRequestError::AnswerInvalid);
            }
            Some(next) => position = Some(next),
        }
    }
}

/// Returns whether a name is a file name on Linux, macOS and Windows alike,
/// and steps out of no directory. It is not empty, `.` or `..`, and ends in
/// no `.` or space. It contains no control character and none of
/// `\ : < > " | ? *`, and it is no device name of Windows.
pub fn is_portable_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().to_uppercase();
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name
            .chars()
            .any(|c| c.is_control() || STORAGE_KEY_FORBIDDEN_CHARACTERS.contains(c))
        && !STORAGE_KEY_RESERVED_NAMES.contains(&stem.as_str())
}

/// A future a backend returns.
pub type BackendFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, StorageRequestError>> + Send + 'a>>;

/// What a storage kind does with objects. Every operation names an object
/// by its key, and none moves or deletes an object on its own.
pub trait Backend: Send + Sync {
    /// Writes an object from its body. An object of the same key is
    /// replaced, and a reader sees the old object or the new one whole.
    fn put<'a>(&'a self, key: &'a ObjectKey, body: ObjectBody) -> BackendFuture<'a, ()>;

    /// Reads an object, or the bytes of a range of it, as a stream.
    ///
    /// A missing object fails with [`StorageRequestError::ObjectMissing`],
    /// and a range past its end with [`StorageRequestError::RangeInvalid`].
    fn get<'a>(
        &'a self,
        key: &'a ObjectKey,
        range: Option<ObjectRange>,
    ) -> BackendFuture<'a, ObjectBody>;

    /// Returns an object's size and the moment it was stored.
    ///
    /// A missing object fails with [`StorageRequestError::ObjectMissing`].
    fn stat<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ObjectInfo>;

    /// Returns a page of the objects whose keys start with the prefix, in
    /// key order, from the position the previous page ended at.
    fn list<'a>(
        &'a self,
        prefix: &'a str,
        position: Option<&'a ListPosition>,
    ) -> BackendFuture<'a, ObjectListPage>;

    /// Deletes an object. A missing object is no failure.
    fn delete<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ()>;

    /// Writes a new object at the target key with the source's bytes. The
    /// target's stored moment is the moment of the copy.
    ///
    /// A missing source fails with [`StorageRequestError::ObjectMissing`].
    fn copy<'a>(&'a self, source: &'a ObjectKey, target: &'a ObjectKey) -> BackendFuture<'a, ()>;

    /// Checks that the storage is reachable with its key.
    fn probe(&self) -> BackendFuture<'_, ()>;

    /// Returns an address anyone can send one request to within the
    /// lifetime, without the storage's key.
    ///
    /// # Errors
    ///
    /// * [`StorageRequestError::SigningUnsupported`] for a kind without
    ///   signed addresses.
    /// * [`StorageRequestError::LifetimeInvalid`] for a lifetime under a
    ///   second or over 7 days.
    fn signed_address(
        &self,
        method: SignedMethod,
        key: &ObjectKey,
        lifetime: Duration,
    ) -> Result<String, StorageRequestError>;
}

/// The key of an object: components joined by `/`, each one a name no file
/// system reads as a step out of a directory.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ObjectKey(String);

impl ObjectKey {
    /// Returns the key, or `None` when the text is empty, longer than 1024
    /// bytes, or has a component that is no portable name.
    pub fn parse(text: &str) -> Option<Self> {
        if text.is_empty() || text.len() > STORAGE_KEY_LENGTH_MAX {
            return None;
        }
        text.split('/')
            .all(is_portable_name)
            .then(|| Self(text.to_owned()))
    }

    /// Returns a key the object layout builds from a valid prefix and oid.
    /// Such a key always parses.
    pub(super) fn from_layout(text: String) -> Self {
        Self(text)
    }

    /// Returns the key's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the key's components.
    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }

    /// Compares two keys component by component, the order a directory
    /// storage lists in.
    pub fn cmp_by_component(&self, other: &Self) -> Ordering {
        self.components().cmp(other.components())
    }
}

/// An object's size and the moment it was stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectInfo {
    /// The object's key.
    pub key: ObjectKey,
    /// The object's size in bytes.
    pub size: u64,
    /// The moment the object was last written at this key: an S3 object's
    /// `Last-Modified`, a file's modification time. A copy writes it anew.
    pub stored_at: SystemTime,
}

/// A range of an object's bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectRange {
    /// The first byte.
    pub start: u64,
    /// The byte after the last, or `None` for the object's end.
    pub end: Option<u64>,
}

/// A page of a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectListPage {
    /// The objects of the page, in key order.
    pub objects: Vec<ObjectInfo>,
    /// Where the next page starts, or `None` after the last page.
    pub next: Option<ListPosition>,
}

/// Where the next page of a list starts. Only the backend that returned it
/// reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListPosition(String);

impl ListPosition {
    /// Returns a position of the text a backend reads.
    pub(crate) fn new(text: String) -> Self {
        Self(text)
    }

    /// Returns the text.
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

/// The request a signed address sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignedMethod {
    /// Reads the object.
    Get,
    /// Writes the object.
    Put,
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
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    use super::*;
    use crate::config::DirectoryAddress;
    use crate::errors::RefusalCode;

    #[test]
    fn a_storage_of_an_unknown_kind_opens_no_backend() {
        let drive: Storage =
            serde_json::from_str(r#"{"name": "drive", "address": {"kind": "onedrive"}}"#).unwrap();
        let nas: Storage = serde_json::from_str(
            r#"{"name": "lab-nas", "address": {"kind": "directory", "path": "/srv"}}"#,
        )
        .unwrap();
        let key: StorageKey =
            serde_json::from_str(r#"{"kind": "directory_token", "name": "lab-nas"}"#).unwrap();
        for (storage, key, kind) in [
            (&drive, None, "onedrive"),
            (&nas, Some(&key), "directory_token"),
        ] {
            let Err(StorageRequestError::Refused(refusal)) = open_backend(storage, key) else {
                panic!("{} opened", storage.name);
            };
            assert_eq!(refusal.code(), RefusalCode::StorageKindUnknown);
            assert_eq!(
                refusal.parameters(),
                &[("name", storage.name.clone()), ("kind", kind.to_owned())]
            );
        }
        assert!(open_backend(&nas, None).is_ok());
    }

    #[test]
    fn a_key_of_plain_components_parses() {
        for text in [
            "a",
            "owner/repo/ab/cd/abcd",
            ".github/x",
            "_gluono/check/0123456789abcdef",
            "console/contoso",
            "a b/c+d&é",
        ] {
            assert_eq!(ObjectKey::parse(text).unwrap().as_str(), text);
        }
    }

    #[test]
    fn a_key_that_steps_out_or_names_a_device_is_refused() {
        let long = "a".repeat(1025);
        for text in [
            "",
            "/abs",
            "a/",
            "a//b",
            ".",
            "..",
            "../x",
            "a/../../x",
            "a/./b",
            "a\\..\\b",
            "C:x",
            "a/b:c",
            "a\nb",
            "a\0b",
            "a/b.",
            "a/b ",
            "a/CON",
            "a/con.txt",
            "Lpt1/x",
            "a/b|c",
            "a/b?c",
            "a/b*c",
            "a/<b>",
            "a/\"b\"",
            long.as_str(),
        ] {
            assert!(ObjectKey::parse(text).is_none(), "{text:?}");
        }
    }

    #[test]
    fn an_sftp_address_keeps_its_fields_and_names_its_storage_after_the_host() {
        let (address, name) = sftp_address(
            Some("NAS.local"),
            Some("backup"),
            Some(2222),
            Some("/volume1/gluono/"),
            SftpSignInKind::Key,
        )
        .unwrap();
        assert_eq!(
            address,
            StorageAddress::Sftp(SftpAddress {
                host: "NAS.local".to_owned(),
                user: "backup".to_owned(),
                port: 2222,
                path: "/volume1/gluono".to_owned(),
                sign_in: SftpSignInKind::Key,
                host_key: String::new(),
                unknown_fields: UnknownFields::default(),
            })
        );
        assert_eq!(name, "sftp-nas-local");
        let (address, name) = sftp_address(
            Some("nas"),
            Some("u"),
            None,
            Some("/"),
            SftpSignInKind::Password,
        )
        .unwrap();
        let StorageAddress::Sftp(address) = address else {
            panic!("{address:?}");
        };
        assert_eq!((address.port, address.path.as_str()), (22, "/"));
        assert_eq!(name, "sftp-nas");
        assert_eq!(
            sftp_address(
                Some("::1"),
                Some("u"),
                None,
                Some("/x"),
                SftpSignInKind::Password
            )
            .unwrap()
            .1,
            "sftp-1"
        );
    }

    #[test]
    fn an_sftp_field_that_is_missing_or_misread_is_refused() {
        let user = Some("u");
        for (host, user, port, path, field) in [
            (None, user, None, Some("/x"), "host"),
            (Some("-oProxyCommand=x"), user, None, Some("/x"), "host"),
            (Some("nas host"), user, None, Some("/x"), "host"),
            (Some("user@nas"), user, None, Some("/x"), "host"),
            (Some("nas"), None, None, Some("/x"), "user"),
            (Some("nas"), Some(""), None, Some("/x"), "user"),
            (Some("nas"), Some("-l"), None, Some("/x"), "user"),
            (Some("nas"), Some("a:b"), None, Some("/x"), "user"),
            (Some("nas"), user, Some(0), Some("/x"), "port"),
            (Some("nas"), user, None, None, "path"),
            (Some("nas"), user, None, Some("x/y"), "path"),
            (Some("nas"), user, None, Some("/x/../y"), "path"),
        ] {
            let refusal =
                sftp_address(host, user, port, path, SftpSignInKind::Password).unwrap_err();
            assert_eq!(
                refusal.parameters(),
                [("field", field.to_owned())],
                "{refusal:?}"
            );
        }
    }

    #[test]
    fn keys_compare_by_component() {
        let key = |text| ObjectKey::parse(text).unwrap();
        assert_eq!(key("a/x").cmp_by_component(&key("a-b/x")), Ordering::Less);
        assert_eq!("a/x".cmp("a-b/x"), Ordering::Greater);
    }

    #[tokio::test]
    async fn a_directory_storage_passes_the_check_and_keeps_nothing() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = Storage {
            name: "lab-nas".to_owned(),
            address: StorageAddress::Directory(DirectoryAddress {
                path: scratch.path().to_path_buf(),
                unknown_fields: UnknownFields::default(),
            }),
            unknown_fields: UnknownFields::default(),
        };
        let backend = open_backend(&storage, None).unwrap();
        check_backend(backend.as_ref()).await.unwrap();
        let page = backend.list("", None).await.unwrap();
        assert!(page.objects.is_empty(), "{page:?}");
        let left: Vec<_> = std::fs::read_dir(scratch.path()).unwrap().collect();
        assert!(left.is_empty(), "{left:?}");
    }

    /// A directory storage that writes down each request's method and key.
    struct Recorded {
        inner: DirectoryBackend,
        requests: std::sync::Mutex<Vec<String>>,
    }

    impl Recorded {
        fn note(&self, method: &str, key: &str) {
            self.requests
                .lock()
                .unwrap()
                .push(format!("{method} {key}"));
        }
    }

    impl Backend for Recorded {
        fn put<'a>(&'a self, key: &'a ObjectKey, body: ObjectBody) -> BackendFuture<'a, ()> {
            self.note("put", key.as_str());
            self.inner.put(key, body)
        }

        fn get<'a>(
            &'a self,
            key: &'a ObjectKey,
            range: Option<ObjectRange>,
        ) -> BackendFuture<'a, ObjectBody> {
            self.note("get", key.as_str());
            self.inner.get(key, range)
        }

        fn stat<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ObjectInfo> {
            self.note("stat", key.as_str());
            self.inner.stat(key)
        }

        fn list<'a>(
            &'a self,
            prefix: &'a str,
            position: Option<&'a ListPosition>,
        ) -> BackendFuture<'a, ObjectListPage> {
            self.note("list", prefix);
            self.inner.list(prefix, position)
        }

        fn delete<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ()> {
            self.note("delete", key.as_str());
            self.inner.delete(key)
        }

        fn copy<'a>(
            &'a self,
            source: &'a ObjectKey,
            target: &'a ObjectKey,
        ) -> BackendFuture<'a, ()> {
            self.note("copy", source.as_str());
            self.inner.copy(source, target)
        }

        fn probe(&self) -> BackendFuture<'_, ()> {
            self.inner.probe()
        }

        fn signed_address(
            &self,
            method: SignedMethod,
            key: &ObjectKey,
            lifetime: Duration,
        ) -> Result<String, StorageRequestError> {
            self.inner.signed_address(method, key, lifetime)
        }
    }

    #[tokio::test]
    async fn the_check_lists_the_check_folder_then_puts_stats_gets_and_deletes_one_key_in_it() {
        let scratch = tempfile::tempdir().unwrap();
        let backend = Recorded {
            inner: DirectoryBackend::new(scratch.path()),
            requests: std::sync::Mutex::new(Vec::new()),
        };
        check_backend(&backend).await.unwrap();
        let requests = backend.requests.into_inner().unwrap();
        let methods: Vec<&str> = requests
            .iter()
            .filter_map(|request| request.split_once(' ').map(|(method, _)| method))
            .collect();
        assert_eq!(methods, ["list", "put", "stat", "get", "delete"]);
        assert_eq!(requests.first().unwrap(), "list _gluono/check/");
        let keys: BTreeSet<&str> = requests
            .iter()
            .skip(1)
            .filter_map(|request| request.split_once(' ').map(|(_, key)| key))
            .collect();
        assert_eq!(keys.len(), 1, "{requests:?}");
        let key = keys.first().unwrap();
        let number = key.strip_prefix("_gluono/check/").unwrap();
        assert_eq!(number.len(), 16, "{key}");
        assert!(number.bytes().all(|byte| byte.is_ascii_hexdigit()), "{key}");
        let left: Vec<_> = std::fs::read_dir(scratch.path()).unwrap().collect();
        assert!(left.is_empty(), "{left:?}");
    }

    /// A directory storage whose clock runs a fixed time behind this
    /// machine's, and whose list or get fails when named.
    struct Shifted {
        inner: DirectoryBackend,
        behind: Duration,
        failing_method: &'static str,
    }

    impl Shifted {
        fn shift(&self, info: ObjectInfo) -> ObjectInfo {
            ObjectInfo {
                stored_at: info.stored_at - self.behind,
                ..info
            }
        }
    }

    impl Backend for Shifted {
        fn put<'a>(&'a self, key: &'a ObjectKey, body: ObjectBody) -> BackendFuture<'a, ()> {
            self.inner.put(key, body)
        }

        fn get<'a>(
            &'a self,
            key: &'a ObjectKey,
            range: Option<ObjectRange>,
        ) -> BackendFuture<'a, ObjectBody> {
            if self.failing_method == "get" {
                return Box::pin(async { Err(StorageRequestError::AnswerInvalid) });
            }
            self.inner.get(key, range)
        }

        fn stat<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ObjectInfo> {
            Box::pin(async move { Ok(self.shift(self.inner.stat(key).await?)) })
        }

        fn list<'a>(
            &'a self,
            prefix: &'a str,
            position: Option<&'a ListPosition>,
        ) -> BackendFuture<'a, ObjectListPage> {
            Box::pin(async move {
                if self.failing_method == "list" {
                    return Err(StorageRequestError::AnswerInvalid);
                }
                let page = self.inner.list(prefix, position).await?;
                Ok(ObjectListPage {
                    objects: page.objects.into_iter().map(|o| self.shift(o)).collect(),
                    next: page.next,
                })
            })
        }

        fn delete<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ()> {
            self.inner.delete(key)
        }

        fn copy<'a>(
            &'a self,
            source: &'a ObjectKey,
            target: &'a ObjectKey,
        ) -> BackendFuture<'a, ()> {
            self.inner.copy(source, target)
        }

        fn probe(&self) -> BackendFuture<'_, ()> {
            self.inner.probe()
        }

        fn signed_address(
            &self,
            method: SignedMethod,
            key: &ObjectKey,
            lifetime: Duration,
        ) -> Result<String, StorageRequestError> {
            self.inner.signed_address(method, key, lifetime)
        }
    }

    /// Writes a file under the storage's root, stored a time before now.
    fn write_stored_before(root: &Path, key: &str, age: Duration) {
        let file = root.join(key);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, STORAGE_CHECK_CONTENTS).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(SystemTime::now() - age)
            .unwrap();
    }

    const HOUR: Duration = Duration::from_secs(3600);

    #[tokio::test]
    async fn the_check_deletes_check_objects_a_day_older_than_its_own_and_keeps_the_rest() {
        let scratch = tempfile::tempdir().unwrap();
        let old = "_gluono/check/00000000000000aa";
        let young = "_gluono/check/00000000000000bb";
        let stray = "_gluono/check/notes.txt";
        let upper = "_gluono/check/00000000000000CC";
        let deep = "_gluono/check/00000000000000dd/x";
        write_stored_before(scratch.path(), old, 25 * HOUR);
        write_stored_before(scratch.path(), young, 23 * HOUR);
        for key in [stray, upper, deep] {
            write_stored_before(scratch.path(), key, 100 * 24 * HOUR);
        }
        // The storage's clock runs 3 days behind this machine's.
        let backend = Shifted {
            inner: DirectoryBackend::new(scratch.path()),
            behind: 72 * HOUR,
            failing_method: "",
        };
        check_backend(&backend).await.unwrap();
        let mut left: Vec<String> = list_every_object(&backend, "")
            .await
            .unwrap()
            .into_iter()
            .map(|object| object.key.as_str().to_owned())
            .collect();
        left.sort();
        let mut expected = vec![young, stray, upper, deep];
        expected.sort_unstable();
        assert_eq!(left, expected);
    }

    #[tokio::test]
    async fn a_failed_list_of_check_objects_fails_no_check() {
        let scratch = tempfile::tempdir().unwrap();
        let old = "_gluono/check/00000000000000aa";
        write_stored_before(scratch.path(), old, 48 * HOUR);
        let backend = Shifted {
            inner: DirectoryBackend::new(scratch.path()),
            behind: Duration::ZERO,
            failing_method: "list",
        };
        check_backend(&backend).await.unwrap();
        assert!(scratch.path().join(old).is_file());
    }

    #[tokio::test]
    async fn a_failed_check_deletes_no_check_object() {
        let scratch = tempfile::tempdir().unwrap();
        let old = "_gluono/check/00000000000000aa";
        write_stored_before(scratch.path(), old, 48 * HOUR);
        let backend = Shifted {
            inner: DirectoryBackend::new(scratch.path()),
            behind: Duration::ZERO,
            failing_method: "get",
        };
        let error = check_backend(&backend).await.unwrap_err();
        assert_eq!(error.step, "get");
        assert!(scratch.path().join(old).is_file());
    }

    #[tokio::test]
    async fn a_missing_directory_fails_the_check_at_put() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = Storage {
            name: "lab-nas".to_owned(),
            address: StorageAddress::Directory(DirectoryAddress {
                path: PathBuf::from(scratch.path()).join("not-mounted"),
                unknown_fields: UnknownFields::default(),
            }),
            unknown_fields: UnknownFields::default(),
        };
        let backend = open_backend(&storage, None).unwrap();
        let error = check_backend(backend.as_ref()).await.unwrap_err();
        assert_eq!(error.step, "put");
        assert!(!scratch.path().join("not-mounted").exists());
    }
}
