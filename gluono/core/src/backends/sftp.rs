//! The SFTP kind: each object a file under a directory of an SFTP server,
//! at the path its key names, reached over SSH. A write
//! appears whole through a rename. A delete, and a write that fails,
//! removes each folder it leaves empty, up to the root.

use std::cmp::Ordering;
use std::collections::VecDeque;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::{Duration, SystemTime};

use bytes::Bytes;
use futures_core::Stream;
use tokio::sync::Mutex;

use crate::backends::sftp_connection::{ConnectionUse, PendingReply, SftpConnection};
use crate::backends::sftp_packet::{SftpAttributes, SftpReply, SftpRequest};
use crate::backends::ssh_session::{SftpTransport, SshTarget, open_sftp_channel};
use crate::backends::{
    Backend, BackendFuture, ListPosition, ObjectBody, ObjectInfo, ObjectKey, ObjectListPage,
    ObjectRange, SignedMethod,
};
use crate::config::SftpAddress;
use crate::constants::{
    SFTP_CONNECTION_SHARED_USES, SFTP_CONNECTIONS_MAX, SFTP_DEFAULT_PORT, SFTP_EXTENSION_COPY_DATA,
    SFTP_EXTENSION_FSYNC, SFTP_EXTENSION_POSIX_RENAME, SFTP_LIST_DIRECTORIES_AT_ONCE,
    SFTP_OPEN_CREATE, SFTP_OPEN_EXCLUSIVE, SFTP_OPEN_READ, SFTP_OPEN_WRITE, SFTP_PACKET_CLOSE,
    SFTP_PACKET_EXTENDED, SFTP_PACKET_FSTAT, SFTP_PACKET_LSTAT, SFTP_PACKET_MKDIR,
    SFTP_PACKET_OPEN, SFTP_PACKET_OPENDIR, SFTP_PACKET_READ, SFTP_PACKET_READDIR,
    SFTP_PACKET_REMOVE, SFTP_PACKET_RENAME, SFTP_PACKET_RMDIR, SFTP_PACKET_STAT, SFTP_PACKET_WRITE,
    SFTP_REQUEST_ATTEMPTS, SFTP_RETRY_PAUSE, SFTP_STATUS_EOF, SFTP_STATUS_NAMES,
    SFTP_STATUS_NO_SUCH_FILE, SFTP_STATUS_OK, SFTP_STATUS_OP_UNSUPPORTED,
    SFTP_STATUS_PERMISSION_DENIED, SFTP_TRANSFER_WINDOW_BYTES, STORAGE_FOLDER_CREATE_ATTEMPTS,
    STORAGE_LIST_PAGE_SIZE, STORAGE_PARTIAL_FILE_SUFFIX,
};
use crate::errors::{SshFailure, StorageRequestError};

/// Returns an SFTP storage's address as the window shows it:
/// `sftp://<user>@<host>[:<port>]<path>`, with no port for port 22.
pub fn sftp_location(address: &SftpAddress) -> String {
    let host = if address.host.contains(':') {
        format!("[{}]", address.host)
    } else {
        address.host.clone()
    };
    let port = if address.port == SFTP_DEFAULT_PORT {
        String::new()
    } else {
        format!(":{}", address.port)
    };
    format!("sftp://{}@{host}{port}{}", address.user, address.path)
}

/// What opens a connection of an SFTP storage.
pub(super) enum SftpEndpoint {
    /// An SSH connection to the storage's server.
    Ssh(Box<SshTarget>),
    /// A test's own channel.
    #[cfg(test)]
    Test(Arc<dyn Fn() -> Result<SftpTransport, StorageRequestError> + Send + Sync>),
}

impl SftpEndpoint {
    /// Opens a channel to the server.
    async fn open(&self) -> Result<SftpTransport, StorageRequestError> {
        match self {
            Self::Ssh(target) => open_sftp_channel(target).await,
            #[cfg(test)]
            Self::Test(open) => open(),
        }
    }
}

/// An SFTP storage.
pub struct SftpBackend {
    endpoint: SftpEndpoint,
    root: String,
    connections: Mutex<Vec<Arc<SftpConnection>>>,
    orphans: Arc<std::sync::Mutex<Vec<String>>>,
}

impl SftpBackend {
    /// Returns the storage of a directory of a server. No connection opens
    /// before the first request.
    ///
    /// # Arguments
    ///
    /// * `endpoint` - What opens a connection.
    /// * `root` - The directory, an absolute path on the server. It is
    ///   never created.
    pub(super) fn new(endpoint: SftpEndpoint, root: &str) -> Self {
        Self {
            endpoint,
            root: root.trim_end_matches('/').to_owned(),
            connections: Mutex::new(Vec::new()),
            orphans: Arc::new(std::sync::Mutex::new(Vec::new())),
        }
    }

    /// Returns a connection for one operation: an idle one, a new one while
    /// fewer than [`SFTP_CONNECTIONS_MAX`] are open, or the least used.
    async fn connection(&self) -> Result<ConnectionUse, StorageRequestError> {
        let mut connections = self.connections.lock().await;
        connections.retain(|connection| !connection.is_closed());
        let least_used = connections
            .iter()
            .min_by_key(|connection| connection.users())
            .cloned();
        let connection = match least_used {
            Some(connection)
                if connection.users() < SFTP_CONNECTION_SHARED_USES
                    || connections.len() >= SFTP_CONNECTIONS_MAX =>
            {
                connection
            }
            _ => {
                let connection = Arc::new(SftpConnection::open(self.endpoint.open().await?).await?);
                connections.push(Arc::clone(&connection));
                connection
            }
        };
        let orphans = self
            .orphans
            .lock()
            .map(|mut orphans| std::mem::take(&mut *orphans))
            .unwrap_or_default();
        for path in orphans {
            send_partial_removal(&connection, &self.root, &path);
        }
        Ok(connection.use_guard())
    }

    /// Runs a request without an object body, again on a new connection
    /// after a connection that failed, up to [`SFTP_REQUEST_ATTEMPTS`].
    async fn with_attempts<'b, T>(
        &self,
        attempt: impl Fn(ConnectionUse) -> BackendFuture<'b, T>,
    ) -> Result<T, StorageRequestError> {
        let mut pause = SFTP_RETRY_PAUSE;
        let mut tried = 1;
        loop {
            let result = match self.connection().await {
                Ok(connection) => attempt(connection).await,
                Err(error) => Err(error),
            };
            match result {
                Err(error) if is_connection_failure(&error) && tried < SFTP_REQUEST_ATTEMPTS => {
                    tokio::time::sleep(pause).await;
                    pause = pause.saturating_mul(2);
                    tried += 1;
                }
                result => return result,
            }
        }
    }

    /// Returns the path of a key on the server.
    fn path_of(&self, key: &ObjectKey) -> String {
        format!("{}/{}", self.root, key.as_str())
    }

    fn root_missing(&self) -> StorageRequestError {
        StorageRequestError::RootMissing {
            path: self.root_text().into(),
        }
    }

    /// Returns the root as the person typed it, `/` for the server's top.
    fn root_text(&self) -> String {
        if self.root.is_empty() {
            "/".to_owned()
        } else {
            self.root.clone()
        }
    }

    /// Fails with `RootMissing` when the root is no directory.
    async fn check_root(&self, connection: &SftpConnection) -> Result<(), StorageRequestError> {
        match stat_path(connection, &self.root_text(), SFTP_PACKET_STAT).await {
            Ok(Some(attributes)) if attributes.is_directory() == Some(true) => Ok(()),
            Ok(_) => Err(self.root_missing()),
            Err(error) => Err(error),
        }
    }

    /// Creates each folder of a path under the root, from the top down. A
    /// folder that exists fails its request, and no reply is read.
    fn make_folders(&self, connection: &SftpConnection, key: &ObjectKey) {
        let components: Vec<&str> = key.components().collect();
        let mut path = self.root.clone();
        for component in components.iter().take(components.len().saturating_sub(1)) {
            path.push('/');
            path.push_str(component);
            drop(connection.send(|id| {
                SftpRequest::new(SFTP_PACKET_MKDIR, id)
                    .string(path.as_bytes())
                    .no_attributes()
                    .finish()
            }));
        }
    }

    /// Creates each folder of a path under the root again, reading each
    /// reply, and returns the status that refused one, such as
    /// `SSH_FX_PERMISSION_DENIED` under a root the account cannot write.
    async fn folder_refusal(
        &self,
        connection: &SftpConnection,
        key: &ObjectKey,
    ) -> Result<(), StorageRequestError> {
        let components: Vec<&str> = key.components().collect();
        let mut path = self.root.clone();
        for component in components.iter().take(components.len().saturating_sub(1)) {
            path.push('/');
            path.push_str(component);
            let made = expect_ok(
                connection
                    .request(|id| {
                        SftpRequest::new(SFTP_PACKET_MKDIR, id)
                            .string(path.as_bytes())
                            .no_attributes()
                            .finish()
                    })
                    .await?,
            );
            if let Err(refused @ StorageRequestError::SftpStatus { code, .. }) = made
                && code == SFTP_STATUS_PERMISSION_DENIED
            {
                return Err(refused);
            }
        }
        Ok(())
    }

    /// Opens a new temporary file beside a key's file, creating its folders
    /// again after any status, up to [`STORAGE_FOLDER_CREATE_ATTEMPTS`]
    /// times. A delete beside it can remove the folder in between, and a
    /// server names that by its system: `SSH_FX_NO_SUCH_FILE` on Linux,
    /// `SSH_FX_BAD_MESSAGE` on macOS, `SSH_FX_PERMISSION_DENIED` on Windows.
    async fn create_partial(
        &self,
        connection: &SftpConnection,
        key: &ObjectKey,
    ) -> Result<(String, Bytes), StorageRequestError> {
        let path = format!(
            "{}.{:016x}{STORAGE_PARTIAL_FILE_SUFFIX}",
            self.path_of(key),
            getrandom::u64().map_err(io::Error::other)?
        );
        let mut attempt = 1;
        loop {
            match open_file(
                connection,
                &path,
                SFTP_OPEN_WRITE | SFTP_OPEN_CREATE | SFTP_OPEN_EXCLUSIVE,
            )
            .await
            {
                Err(StorageRequestError::SftpStatus { .. })
                    if attempt < STORAGE_FOLDER_CREATE_ATTEMPTS =>
                {
                    self.make_folders(connection, key);
                    attempt += 1;
                }
                Err(StorageRequestError::SftpStatus { code, .. })
                    if code == SFTP_STATUS_NO_SUCH_FILE =>
                {
                    self.check_root(connection).await?;
                    self.folder_refusal(connection, key).await?;
                    return Err(missing(key));
                }
                opened => return opened.map(|handle| (path, handle)),
            }
        }
    }

    /// Renames a temporary file over a key's file. Without
    /// `posix-rename@openssh.com`, an existing file is removed first.
    async fn rename_over(
        &self,
        connection: &SftpConnection,
        partial: &str,
        target: &str,
    ) -> Result<(), StorageRequestError> {
        if connection.features().has_posix_rename {
            let renamed = expect_ok(
                connection
                    .request(|id| {
                        SftpRequest::new(SFTP_PACKET_EXTENDED, id)
                            .string(SFTP_EXTENSION_POSIX_RENAME.as_bytes())
                            .string(partial.as_bytes())
                            .string(target.as_bytes())
                            .finish()
                    })
                    .await?,
            );
            match renamed {
                Err(StorageRequestError::SftpStatus { code, .. })
                    if code == SFTP_STATUS_OP_UNSUPPORTED
                        || code == SFTP_STATUS_PERMISSION_DENIED => {}
                renamed => return renamed,
            }
        }
        let rename = || {
            connection.send(|id| {
                SftpRequest::new(SFTP_PACKET_RENAME, id)
                    .string(partial.as_bytes())
                    .string(target.as_bytes())
                    .finish()
            })
        };
        match expect_ok(rename().await?) {
            Ok(()) => Ok(()),
            Err(StorageRequestError::SftpStatus { .. })
                if stat_path(connection, target, SFTP_PACKET_LSTAT)
                    .await?
                    .is_some() =>
            {
                expect_ok(
                    connection
                        .request(|id| {
                            SftpRequest::new(SFTP_PACKET_REMOVE, id)
                                .string(target.as_bytes())
                                .finish()
                        })
                        .await?,
                )
                .or_else(no_such_file_is_ok)?;
                expect_ok(rename().await?)
            }
            Err(error) => Err(error),
        }
    }

    /// Writes a body into a new temporary file beside the target, flushes
    /// it to the server's disk and renames it over the target.
    async fn put_file(
        &self,
        key: &ObjectKey,
        mut body: ObjectBody,
    ) -> Result<(), StorageRequestError> {
        let connection = Arc::new(self.connection().await?);
        let (path, handle) = self.create_partial(&connection, key).await?;
        let mut partial = PartialFile::new(&connection, self, path.clone(), handle.clone());
        let write_max = connection.features().write_max;
        let mut in_flight: VecDeque<(u64, PendingReply)> = VecDeque::new();
        let mut in_flight_bytes = 0;
        let mut offset = 0_u64;
        while let Some(chunk) = body.next_chunk().await {
            let mut chunk = chunk?;
            while !chunk.is_empty() {
                let piece = chunk.split_to(
                    chunk
                        .len()
                        .min(usize::try_from(write_max).unwrap_or(usize::MAX)),
                );
                let length = piece.len() as u64;
                in_flight.push_back((
                    length,
                    connection.send(|id| {
                        SftpRequest::new(SFTP_PACKET_WRITE, id)
                            .string(&handle)
                            .u64(offset)
                            .string(&piece)
                            .finish()
                    }),
                ));
                offset += length;
                in_flight_bytes += length;
                while in_flight_bytes > SFTP_TRANSFER_WINDOW_BYTES {
                    let Some((length, reply)) = in_flight.pop_front() else {
                        break;
                    };
                    expect_ok(reply.await?)?;
                    in_flight_bytes -= length;
                }
            }
        }
        while let Some((_, reply)) = in_flight.pop_front() {
            expect_ok(reply.await?)?;
        }
        finish_written(&connection, &handle).await?;
        partial.is_closed = true;
        self.rename_over(&connection, &path, &self.path_of(key))
            .await?;
        partial.is_renamed = true;
        Ok(())
    }

    /// Opens a key's file and returns its bytes from a range as a stream.
    async fn get_file(
        &self,
        key: &ObjectKey,
        range: Option<ObjectRange>,
    ) -> Result<ObjectBody, StorageRequestError> {
        let connection = self.connection().await?;
        let path = self.path_of(key);
        let handle = match open_file(&connection, &path, SFTP_OPEN_READ).await {
            Err(StorageRequestError::SftpStatus { code, .. })
                if code == SFTP_STATUS_NO_SUCH_FILE =>
            {
                return Err(missing(key));
            }
            opened => opened?,
        };
        let mut close = CloseOnDrop {
            connection: Arc::new(connection),
            handle,
            is_closed: false,
        };
        let size = file_size(&close.connection, &close.handle)
            .await?
            .ok_or_else(|| missing(key))?;
        let (start, end) = match range {
            None => (0, size),
            Some(range) => (range.start, range.end.unwrap_or(size).min(size)),
        };
        if start >= end && !(start == 0 && size == 0) {
            return Err(StorageRequestError::RangeInvalid {
                key: key.as_str().to_owned(),
            });
        }
        let length = end - start;
        if length == 0 {
            // The close's failure leaves an empty object read whole.
            let _ = close.close().await;
            return Ok(ObjectBody::from_bytes(Bytes::new()));
        }
        let read_max = close.connection.features().read_max;
        Ok(ObjectBody::new(
            FileReadStream {
                close,
                next: start,
                end,
                read_max,
                in_flight: VecDeque::new(),
                last: None,
            },
            length,
        ))
    }

    /// Copies a file into a new temporary file beside the target, on the
    /// server with `copy-data` when it offers it, and renames it over the
    /// target.
    async fn copy_file(
        &self,
        connection: ConnectionUse,
        source: &ObjectKey,
        target: &ObjectKey,
    ) -> Result<(), StorageRequestError> {
        let connection = Arc::new(connection);
        let source_path = self.path_of(source);
        let source_handle = match open_file(&connection, &source_path, SFTP_OPEN_READ).await {
            Err(StorageRequestError::SftpStatus { code, .. })
                if code == SFTP_STATUS_NO_SUCH_FILE =>
            {
                return Err(missing(source));
            }
            opened => opened?,
        };
        let mut source_file = CloseOnDrop {
            connection: Arc::clone(&connection),
            handle: source_handle,
            is_closed: false,
        };
        let size = file_size(&connection, &source_file.handle)
            .await?
            .ok_or_else(|| missing(source))?;
        let (path, handle) = self.create_partial(&connection, target).await?;
        let mut partial = PartialFile::new(&connection, self, path.clone(), handle.clone());
        let is_copied_on_server = connection.features().has_copy_data
            && match expect_ok(
                connection
                    .request_unbounded(|id| {
                        SftpRequest::new(SFTP_PACKET_EXTENDED, id)
                            .string(SFTP_EXTENSION_COPY_DATA.as_bytes())
                            .string(&source_file.handle)
                            .u64(0)
                            .u64(0)
                            .string(&handle)
                            .u64(0)
                            .finish()
                    })
                    .await?,
            ) {
                Ok(()) => true,
                Err(StorageRequestError::SftpStatus { code, .. })
                    if code == SFTP_STATUS_OP_UNSUPPORTED
                        || code == SFTP_STATUS_PERMISSION_DENIED =>
                {
                    false
                }
                Err(error) => return Err(error),
            };
        if !is_copied_on_server {
            relay_copy(&connection, &source_file.handle, &handle, size).await?;
        }
        // The close's failure leaves the copy whole.
        let _ = source_file.close().await;
        finish_written(&connection, &handle).await?;
        partial.is_closed = true;
        self.rename_over(&connection, &path, &self.path_of(target))
            .await?;
        partial.is_renamed = true;
        Ok(())
    }

    /// Removes a key's file, then each folder above it left empty.
    async fn delete_file(
        &self,
        connection: &SftpConnection,
        key: &ObjectKey,
    ) -> Result<(), StorageRequestError> {
        let removed = expect_ok(
            connection
                .request(|id| {
                    SftpRequest::new(SFTP_PACKET_REMOVE, id)
                        .string(self.path_of(key).as_bytes())
                        .finish()
                })
                .await?,
        );
        match removed {
            Err(StorageRequestError::SftpStatus { code, .. })
                if code == SFTP_STATUS_NO_SUCH_FILE =>
            {
                self.check_root(connection).await?;
            }
            removed => removed?,
        }
        remove_empty_folders(connection, &self.root, &self.path_of(key)).await;
        Ok(())
    }

    /// Returns a page of the files whose keys start with the prefix, after
    /// the key the position names, in key order by component.
    async fn list_files(
        &self,
        connection: &SftpConnection,
        prefix: &str,
        after: Option<&ObjectKey>,
    ) -> Result<ObjectListPage, StorageRequestError> {
        self.check_root(connection).await?;
        let (directory, _) = prefix.rsplit_once('/').unwrap_or(("", prefix));
        let start: Vec<&str> = directory
            .split('/')
            .filter(|part| !part.is_empty())
            .collect();
        let empty = ObjectListPage {
            objects: Vec::new(),
            next: None,
        };
        if start.iter().any(|part| *part == "." || *part == "..") {
            return Ok(empty);
        }
        let start_key: Vec<String> = start.iter().map(|part| (*part).to_owned()).collect();
        let start_path = start
            .iter()
            .fold(self.root.clone(), |path, part| format!("{path}/{part}"));
        let start_path = if start_path.is_empty() {
            "/".to_owned()
        } else {
            start_path
        };
        let mut read = read_directories(connection, std::slice::from_ref(&start_path)).await?;
        let Some(Some(entries)) = read.pop() else {
            return Ok(empty);
        };
        let mut walk = ListWalk {
            connection,
            prefix,
            after,
            objects: Vec::new(),
        };
        walk.visit(start_path, start_key, entries).await?;
        let next = (walk.objects.len() >= STORAGE_LIST_PAGE_SIZE)
            .then(|| walk.objects.last())
            .flatten()
            .map(|last| ListPosition::new(last.key.as_str().to_owned()));
        Ok(ObjectListPage {
            objects: walk.objects,
            next,
        })
    }
}

impl Backend for SftpBackend {
    fn put<'a>(&'a self, key: &'a ObjectKey, body: ObjectBody) -> BackendFuture<'a, ()> {
        Box::pin(self.put_file(key, body))
    }

    fn get<'a>(
        &'a self,
        key: &'a ObjectKey,
        range: Option<ObjectRange>,
    ) -> BackendFuture<'a, ObjectBody> {
        Box::pin(self.get_file(key, range))
    }

    fn stat<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ObjectInfo> {
        Box::pin(self.with_attempts(move |connection| {
            Box::pin(async move {
                match stat_path(&connection, &self.path_of(key), SFTP_PACKET_STAT).await? {
                    Some(attributes) if attributes.is_regular_file() != Some(false) => {
                        Ok(ObjectInfo {
                            key: key.clone(),
                            size: attributes.size.ok_or(StorageRequestError::AnswerInvalid)?,
                            stored_at: stored_at(&attributes)?,
                        })
                    }
                    _ => Err(missing(key)),
                }
            })
        }))
    }

    fn list<'a>(
        &'a self,
        prefix: &'a str,
        position: Option<&'a ListPosition>,
    ) -> BackendFuture<'a, ObjectListPage> {
        let after = position.and_then(|position| ObjectKey::parse(position.as_str()));
        Box::pin(async move {
            let after = after.as_ref();
            self.with_attempts(move |connection| {
                Box::pin(async move { self.list_files(&connection, prefix, after).await })
            })
            .await
        })
    }

    fn delete<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ()> {
        Box::pin(self.with_attempts(move |connection| {
            Box::pin(async move { self.delete_file(&connection, key).await })
        }))
    }

    fn copy<'a>(&'a self, source: &'a ObjectKey, target: &'a ObjectKey) -> BackendFuture<'a, ()> {
        Box::pin(
            self.with_attempts(move |connection| {
                Box::pin(self.copy_file(connection, source, target))
            }),
        )
    }

    fn probe(&self) -> BackendFuture<'_, ()> {
        Box::pin(self.with_attempts(move |connection| {
            Box::pin(async move { self.check_root(&connection).await })
        }))
    }

    fn signed_address(
        &self,
        _method: SignedMethod,
        _key: &ObjectKey,
        _lifetime: Duration,
    ) -> Result<String, StorageRequestError> {
        Err(StorageRequestError::SigningUnsupported)
    }
}

/// Returns whether a failure is one of the connection, which a new
/// connection can pass. An open that timed out is not one.
fn is_connection_failure(error: &StorageRequestError) -> bool {
    match error {
        StorageRequestError::Io(error) => matches!(
            error.kind(),
            io::ErrorKind::ConnectionAborted
                | io::ErrorKind::TimedOut
                | io::ErrorKind::BrokenPipe
                | io::ErrorKind::UnexpectedEof
        ),
        StorageRequestError::SshFailed { failure, .. } => {
            matches!(failure, SshFailure::Other)
        }
        _ => false,
    }
}

fn missing(key: &ObjectKey) -> StorageRequestError {
    StorageRequestError::ObjectMissing {
        key: key.as_str().to_owned(),
    }
}

/// Returns the failure of a status other than `SSH_FX_OK`.
fn status_error(code: u32, message: String) -> StorageRequestError {
    let name = usize::try_from(code)
        .ok()
        .and_then(|index| SFTP_STATUS_NAMES.get(index))
        .copied()
        .unwrap_or("SSH_FX_UNKNOWN");
    StorageRequestError::SftpStatus {
        code,
        name,
        message,
    }
}

/// Returns `Ok` for a reply `SSH_FX_OK`, and the failure of any other.
fn expect_ok(reply: SftpReply) -> Result<(), StorageRequestError> {
    match reply {
        SftpReply::Status { code, .. } if code == SFTP_STATUS_OK => Ok(()),
        SftpReply::Status { code, message } => Err(status_error(code, message)),
        _ => Err(StorageRequestError::AnswerInvalid),
    }
}

/// Passes a failure `SSH_FX_NO_SUCH_FILE`, and returns any other.
fn no_such_file_is_ok(error: StorageRequestError) -> Result<(), StorageRequestError> {
    match error {
        StorageRequestError::SftpStatus { code, .. } if code == SFTP_STATUS_NO_SUCH_FILE => Ok(()),
        error => Err(error),
    }
}

/// Returns a file's attributes, or `None` when the path names nothing.
async fn stat_path(
    connection: &SftpConnection,
    path: &str,
    kind: u8,
) -> Result<Option<SftpAttributes>, StorageRequestError> {
    let reply = connection
        .request(|id| SftpRequest::new(kind, id).string(path.as_bytes()).finish())
        .await?;
    match reply {
        SftpReply::Attributes(attributes) => Ok(Some(attributes)),
        SftpReply::Status { code, .. } if code == SFTP_STATUS_NO_SUCH_FILE => Ok(None),
        SftpReply::Status { code, message } => Err(status_error(code, message)),
        _ => Err(StorageRequestError::AnswerInvalid),
    }
}

/// Returns the size of an open file, or `None` when it is no regular file.
async fn file_size(
    connection: &SftpConnection,
    handle: &Bytes,
) -> Result<Option<u64>, StorageRequestError> {
    let reply = connection
        .request(|id| {
            SftpRequest::new(SFTP_PACKET_FSTAT, id)
                .string(handle)
                .finish()
        })
        .await?;
    match reply {
        SftpReply::Attributes(attributes) if attributes.is_regular_file() == Some(false) => {
            Ok(None)
        }
        SftpReply::Attributes(attributes) => attributes
            .size
            .map(Some)
            .ok_or(StorageRequestError::AnswerInvalid),
        SftpReply::Status { code, message } => Err(status_error(code, message)),
        _ => Err(StorageRequestError::AnswerInvalid),
    }
}

/// Opens a file and returns its handle.
async fn open_file(
    connection: &SftpConnection,
    path: &str,
    flags: u32,
) -> Result<Bytes, StorageRequestError> {
    let reply = connection
        .request(|id| {
            SftpRequest::new(SFTP_PACKET_OPEN, id)
                .string(path.as_bytes())
                .u32(flags)
                .no_attributes()
                .finish()
        })
        .await?;
    match reply {
        SftpReply::Handle(handle) => Ok(handle),
        SftpReply::Status { code, message } => Err(status_error(code, message)),
        _ => Err(StorageRequestError::AnswerInvalid),
    }
}

/// Flushes a written file to the server's disk when the server offers it,
/// and closes it, with no time limit: a large file takes long on a slow
/// disk.
async fn finish_written(
    connection: &SftpConnection,
    handle: &Bytes,
) -> Result<(), StorageRequestError> {
    if connection.features().has_fsync {
        expect_ok(
            connection
                .request_unbounded(|id| {
                    SftpRequest::new(SFTP_PACKET_EXTENDED, id)
                        .string(SFTP_EXTENSION_FSYNC.as_bytes())
                        .string(handle)
                        .finish()
                })
                .await?,
        )?;
    }
    expect_ok(
        connection
            .request_unbounded(|id| {
                SftpRequest::new(SFTP_PACKET_CLOSE, id)
                    .string(handle)
                    .finish()
            })
            .await?,
    )
}

/// Copies a file's bytes into another open file through the connection,
/// a window of reads and then their writes at a time.
async fn relay_copy(
    connection: &SftpConnection,
    source: &Bytes,
    target: &Bytes,
    size: u64,
) -> Result<(), StorageRequestError> {
    let chunk = connection
        .features()
        .read_max
        .min(connection.features().write_max);
    let mut offset = 0;
    while offset < size {
        let window_end = (offset + SFTP_TRANSFER_WINDOW_BYTES).min(size);
        let mut reads = VecDeque::new();
        let mut at = offset;
        while at < window_end {
            let length = chunk.min(window_end - at);
            reads.push_back((at, length, read_at(connection, source, at, length)));
            at += length;
        }
        let mut writes = VecDeque::new();
        while let Some((at, length, reply)) = reads.pop_front() {
            let data = match reply.await? {
                SftpReply::Data(data) if !data.is_empty() && data.len() as u64 <= length => data,
                SftpReply::Status { code, .. } if code == SFTP_STATUS_EOF => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "a file ended before its size",
                    )
                    .into());
                }
                SftpReply::Status { code, message } => return Err(status_error(code, message)),
                _ => return Err(StorageRequestError::AnswerInvalid),
            };
            let read = data.len() as u64;
            if read < length {
                reads.push_front((
                    at + read,
                    length - read,
                    read_at(connection, source, at + read, length - read),
                ));
            }
            writes.push_back(connection.send(|id| {
                SftpRequest::new(SFTP_PACKET_WRITE, id)
                    .string(target)
                    .u64(at)
                    .string(&data)
                    .finish()
            }));
        }
        while let Some(reply) = writes.pop_front() {
            expect_ok(reply.await?)?;
        }
        offset = window_end;
    }
    Ok(())
}

/// Sends a read of a range of an open file.
fn read_at(connection: &SftpConnection, handle: &Bytes, offset: u64, length: u64) -> PendingReply {
    connection.send(|id| {
        SftpRequest::new(SFTP_PACKET_READ, id)
            .string(handle)
            .u64(offset)
            .u32(u32::try_from(length).unwrap_or(u32::MAX))
            .finish()
    })
}

/// Removes each empty folder above a file, nearest first, up to a root and
/// never the root itself. The requests go at once: a folder that is not
/// empty fails its removal and every removal above it.
async fn remove_empty_folders(connection: &SftpConnection, root: &str, file: &str) {
    for reply in send_folder_removals(connection, root, file) {
        // A folder that is not empty stays, and the first failure is no fault.
        let _ = reply.await;
    }
}

/// Sends the removals of the folders above a file, nearest first, up to a
/// root and never the root itself.
fn send_folder_removals(connection: &SftpConnection, root: &str, file: &str) -> Vec<PendingReply> {
    let mut replies = Vec::new();
    let mut folder = file;
    while let Some((parent, _)) = folder.rsplit_once('/') {
        if parent.len() <= root.len() || !parent.starts_with(root) {
            break;
        }
        replies.push(connection.send(|id| {
            SftpRequest::new(SFTP_PACKET_RMDIR, id)
                .string(parent.as_bytes())
                .finish()
        }));
        folder = parent;
    }
    replies
}

/// Sends the removal of a temporary file and of the folders it leaves
/// empty, without waiting for the replies.
fn send_partial_removal(connection: &SftpConnection, root: &str, path: &str) {
    drop(connection.send(|id| {
        SftpRequest::new(SFTP_PACKET_REMOVE, id)
            .string(path.as_bytes())
            .finish()
    }));
    drop(send_folder_removals(connection, root, path));
}

/// Returns a file's modification time.
fn stored_at(attributes: &SftpAttributes) -> Result<SystemTime, StorageRequestError> {
    attributes
        .modified
        .map(|seconds| SystemTime::UNIX_EPOCH + Duration::from_secs(u64::from(seconds)))
        .ok_or(StorageRequestError::AnswerInvalid)
}

/// Reads the entries of several directories at once: `None` for a
/// directory that does not exist. The entries are in name order, without
/// `.`, `..` and the temporary files of writes.
async fn read_directories(
    connection: &SftpConnection,
    paths: &[String],
) -> Result<Vec<Option<Vec<DirectoryEntry>>>, StorageRequestError> {
    let opens: Vec<PendingReply> = paths
        .iter()
        .map(|path| {
            connection.send(|id| {
                SftpRequest::new(SFTP_PACKET_OPENDIR, id)
                    .string(path.as_bytes())
                    .finish()
            })
        })
        .collect();
    let mut handles = Vec::new();
    let mut first_error = None;
    for reply in opens {
        match reply.await? {
            SftpReply::Handle(handle) => handles.push(Some(handle)),
            SftpReply::Status { code, .. } if code == SFTP_STATUS_NO_SUCH_FILE => {
                handles.push(None)
            }
            SftpReply::Status { code, message } => {
                handles.push(None);
                first_error.get_or_insert(status_error(code, message));
            }
            _ => {
                handles.push(None);
                first_error.get_or_insert(StorageRequestError::AnswerInvalid);
            }
        }
    }
    let mut entries: Vec<Option<Vec<DirectoryEntry>>> = handles
        .iter()
        .map(|handle| handle.as_ref().map(|_| Vec::new()))
        .collect();
    let mut reading: Vec<usize> = (0..handles.len())
        .filter(|index| handles.get(*index).is_some_and(Option::is_some))
        .collect();
    while first_error.is_none() && !reading.is_empty() {
        let replies: Vec<(usize, PendingReply)> = reading
            .iter()
            .filter_map(|index| {
                let handle = handles.get(*index)?.as_ref()?;
                Some((
                    *index,
                    connection.send(|id| {
                        SftpRequest::new(SFTP_PACKET_READDIR, id)
                            .string(handle)
                            .finish()
                    }),
                ))
            })
            .collect();
        let mut still_reading = Vec::new();
        for (index, reply) in replies {
            match reply.await? {
                SftpReply::Name(names) => {
                    if let Some(Some(list)) = entries.get_mut(index) {
                        list.extend(names.into_iter().filter_map(|entry| {
                            let name = String::from_utf8(entry.name.to_vec()).ok()?;
                            (name != "."
                                && name != ".."
                                && !name.ends_with(STORAGE_PARTIAL_FILE_SUFFIX))
                            .then_some(DirectoryEntry {
                                name,
                                attributes: entry.attributes,
                            })
                        }));
                    }
                    still_reading.push(index);
                }
                SftpReply::Status { code, .. } if code == SFTP_STATUS_EOF => {}
                SftpReply::Status { code, message } => {
                    first_error.get_or_insert(status_error(code, message));
                }
                _ => {
                    first_error.get_or_insert(StorageRequestError::AnswerInvalid);
                }
            }
        }
        reading = still_reading;
    }
    for handle in handles.into_iter().flatten() {
        drop(connection.send(|id| {
            SftpRequest::new(SFTP_PACKET_CLOSE, id)
                .string(&handle)
                .finish()
        }));
    }
    if let Some(error) = first_error {
        return Err(error);
    }
    for list in entries.iter_mut().flatten() {
        list.sort_by(|a, b| a.name.cmp(&b.name));
    }
    Ok(entries)
}

/// An entry of a directory on the server.
struct DirectoryEntry {
    name: String,
    attributes: SftpAttributes,
}

/// A walk of the files under a directory, in key order by component, that
/// stops when a page is full.
struct ListWalk<'a> {
    connection: &'a SftpConnection,
    prefix: &'a str,
    after: Option<&'a ObjectKey>,
    objects: Vec<ObjectInfo>,
}

impl ListWalk<'_> {
    /// Visits the entries of a directory whose key components are `key`.
    /// The folders to walk below it are read [`SFTP_LIST_DIRECTORIES_AT_ONCE`]
    /// at a time.
    fn visit<'b>(
        &'b mut self,
        path: String,
        key: Vec<String>,
        entries: Vec<DirectoryEntry>,
    ) -> Pin<Box<dyn Future<Output = Result<(), StorageRequestError>> + Send + 'b>> {
        Box::pin(async move {
            let mut children: Vec<(String, Vec<String>, Option<SftpAttributes>)> = Vec::new();
            for entry in entries {
                let mut components = key.clone();
                components.push(entry.name.clone());
                let attributes = match entry.attributes.permissions {
                    Some(_) => Some(entry.attributes),
                    None => {
                        stat_path(
                            self.connection,
                            &format!("{path}/{}", entry.name),
                            SFTP_PACKET_LSTAT,
                        )
                        .await?
                    }
                };
                children.push((
                    format!("{}/{}", path.trim_end_matches('/'), entry.name),
                    components,
                    attributes,
                ));
            }
            let mut index = 0;
            while index < children.len() {
                if self.objects.len() >= STORAGE_LIST_PAGE_SIZE {
                    return Ok(());
                }
                let mut folders = Vec::new();
                while let Some((child_path, components, attributes)) = children.get(index) {
                    let text = components.join("/");
                    let Some(child) = ObjectKey::parse(&text) else {
                        index += 1;
                        continue;
                    };
                    let Some(attributes) = attributes else {
                        index += 1;
                        continue;
                    };
                    if attributes.is_directory() == Some(true) {
                        let directory_prefix = format!("{text}/");
                        let is_wanted = directory_prefix.starts_with(self.prefix)
                            || self.prefix.starts_with(&directory_prefix);
                        let is_before = self.after.is_some_and(|after| {
                            child.cmp_by_component(after) == Ordering::Less
                                && !after.as_str().starts_with(&directory_prefix)
                        });
                        if is_wanted && !is_before {
                            folders.push((child_path.clone(), components.clone()));
                            if folders.len() >= SFTP_LIST_DIRECTORIES_AT_ONCE {
                                index += 1;
                                break;
                            }
                        }
                        index += 1;
                        continue;
                    }
                    if !folders.is_empty() {
                        break;
                    }
                    index += 1;
                    if attributes.is_regular_file() == Some(true)
                        && text.starts_with(self.prefix)
                        && self
                            .after
                            .is_none_or(|after| child.cmp_by_component(after) == Ordering::Greater)
                    {
                        self.objects.push(ObjectInfo {
                            key: child,
                            size: attributes.size.ok_or(StorageRequestError::AnswerInvalid)?,
                            stored_at: stored_at(attributes)?,
                        });
                        if self.objects.len() >= STORAGE_LIST_PAGE_SIZE {
                            return Ok(());
                        }
                    }
                }
                if folders.is_empty() {
                    continue;
                }
                let paths: Vec<String> = folders.iter().map(|(path, _)| path.clone()).collect();
                let read = read_directories(self.connection, &paths).await?;
                for ((folder_path, components), entries) in folders.into_iter().zip(read) {
                    if self.objects.len() >= STORAGE_LIST_PAGE_SIZE {
                        return Ok(());
                    }
                    // A folder a delete removed since the read of its parent lists nothing.
                    if let Some(entries) = entries {
                        self.visit(folder_path, components, entries).await?;
                    }
                }
            }
            Ok(())
        })
    }
}

/// The temporary file of a write. When it is dropped before its rename,
/// after an error or with the write's future, it is closed and removed
/// with the folders it leaves empty. The requests go without waiting for
/// their replies. On a connection that has ended, the storage removes it on
/// its next connection.
struct PartialFile {
    connection: Arc<ConnectionUse>,
    orphans: Arc<std::sync::Mutex<Vec<String>>>,
    root: String,
    path: String,
    handle: Bytes,
    is_closed: bool,
    is_renamed: bool,
}

impl PartialFile {
    fn new(
        connection: &Arc<ConnectionUse>,
        storage: &SftpBackend,
        path: String,
        handle: Bytes,
    ) -> Self {
        Self {
            connection: Arc::clone(connection),
            orphans: Arc::clone(&storage.orphans),
            root: storage.root.clone(),
            path,
            handle,
            is_closed: false,
            is_renamed: false,
        }
    }
}

impl Drop for PartialFile {
    fn drop(&mut self) {
        if self.is_renamed {
            return;
        }
        if self.connection.is_closed() {
            if let Ok(mut orphans) = self.orphans.lock() {
                orphans.push(std::mem::take(&mut self.path));
            }
            return;
        }
        if !self.is_closed {
            drop(self.connection.send(|id| {
                SftpRequest::new(SFTP_PACKET_CLOSE, id)
                    .string(&self.handle)
                    .finish()
            }));
        }
        send_partial_removal(&self.connection, &self.root, &self.path);
    }
}

/// An open file closed when it is dropped, without waiting for the reply.
struct CloseOnDrop {
    connection: Arc<ConnectionUse>,
    handle: Bytes,
    is_closed: bool,
}

impl CloseOnDrop {
    /// Sends the close of the file and returns its reply to come.
    fn close(&mut self) -> PendingReply {
        self.is_closed = true;
        self.connection.send(|id| {
            SftpRequest::new(SFTP_PACKET_CLOSE, id)
                .string(&self.handle)
                .finish()
        })
    }
}

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        if !self.is_closed {
            drop(self.close());
        }
    }
}

/// The bytes of an open file from one offset to another, read a window of
/// requests ahead. The last chunk comes after the file's close: Windows'
/// server refuses to remove a file open for reading.
struct FileReadStream {
    close: CloseOnDrop,
    next: u64,
    end: u64,
    read_max: u64,
    in_flight: VecDeque<(u64, u64, PendingReply)>,
    last: Option<(Bytes, PendingReply)>,
}

impl FileReadStream {
    /// Sends reads until a window of bytes is asked and not answered.
    fn fill(&mut self) {
        let mut asked: u64 = self.in_flight.iter().map(|(_, length, _)| *length).sum();
        while self.next < self.end && asked < SFTP_TRANSFER_WINDOW_BYTES {
            let length = self.read_max.min(self.end - self.next);
            let reply = read_at(
                &self.close.connection,
                &self.close.handle,
                self.next,
                length,
            );
            self.in_flight.push_back((self.next, length, reply));
            self.next += length;
            asked += length;
        }
    }
}

impl Stream for FileReadStream {
    type Item = io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if let Some((_, closing)) = self.last.as_mut() {
            // The close's failure leaves the bytes read whole.
            if Pin::new(closing).poll(context).is_pending() {
                return Poll::Pending;
            }
            return Poll::Ready(self.last.take().map(|(data, _)| Ok(data)));
        }
        self.fill();
        let Some((offset, length, reply)) = self.in_flight.front_mut() else {
            return Poll::Ready(None);
        };
        let (offset, length) = (*offset, *length);
        let reply = match Pin::new(reply).poll(context) {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(reply) => reply,
        };
        self.in_flight.pop_front();
        let data = match reply {
            Ok(SftpReply::Data(data)) if !data.is_empty() && data.len() as u64 <= length => data,
            Ok(SftpReply::Status { code, .. }) if code == SFTP_STATUS_EOF => {
                return Poll::Ready(Some(Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the file ended before its size",
                ))));
            }
            Ok(SftpReply::Status { code, message }) => {
                return Poll::Ready(Some(Err(io::Error::other(status_error(code, message)))));
            }
            Ok(_) => {
                return Poll::Ready(Some(Err(io::Error::other(
                    StorageRequestError::AnswerInvalid,
                ))));
            }
            Err(StorageRequestError::Io(error)) => return Poll::Ready(Some(Err(error))),
            Err(error) => return Poll::Ready(Some(Err(io::Error::other(error)))),
        };
        let read = data.len() as u64;
        if read < length {
            let rest = read_at(
                &self.close.connection,
                &self.close.handle,
                offset + read,
                length - read,
            );
            self.in_flight
                .push_front((offset + read, length - read, rest));
        } else if self.in_flight.is_empty() && self.next >= self.end {
            let closing = self.close.close();
            self.last = Some((data, closing));
            return self.poll_next(context);
        }
        Poll::Ready(Some(Ok(data)))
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
    use std::path::{Path, PathBuf};

    use super::*;

    /// Returns OpenSSH's `sftp-server` of this system, or `None`.
    fn sftp_server() -> Option<PathBuf> {
        [
            "/usr/lib/openssh/sftp-server",
            "/usr/libexec/openssh/sftp-server",
            "/usr/libexec/sftp-server",
            "/usr/lib/ssh/sftp-server",
            "C:\\Program Files\\Git\\usr\\lib\\ssh\\sftp-server.exe",
        ]
        .iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
    }

    /// Returns a storage on a scratch directory through `sftp-server`, with
    /// the server's requests the arguments deny.
    fn storage_with(root: &Path, denied: &[&str]) -> Option<SftpBackend> {
        let program = sftp_server()?;
        let mut arguments = Vec::new();
        if !denied.is_empty() {
            arguments.push("-P".into());
            arguments.push(denied.join(","));
        }
        Some(SftpBackend::new(
            server_endpoint(program, arguments),
            &root.to_string_lossy().replace('\\', "/"),
        ))
    }

    /// Returns an endpoint that starts `sftp-server` for each connection and
    /// speaks over its standard input and output.
    fn server_endpoint(program: PathBuf, arguments: Vec<String>) -> SftpEndpoint {
        SftpEndpoint::Test(Arc::new(move || {
            let mut child = tokio::process::Command::new(&program)
                .args(&arguments)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .kill_on_drop(true)
                .spawn()?;
            let (Some(writer), Some(reader)) = (child.stdin.take(), child.stdout.take()) else {
                return Err(io::Error::other("no pipes").into());
            };
            Ok(SftpTransport {
                reader: Box::new(reader),
                writer: Box::new(writer),
                session: std::sync::Mutex::new(Box::new(child)),
            })
        }))
    }

    fn storage(root: &Path) -> Option<SftpBackend> {
        storage_with(root, &[])
    }

    fn key(text: &str) -> ObjectKey {
        ObjectKey::parse(text).unwrap()
    }

    async fn put(storage: &SftpBackend, text: &str, contents: &[u8]) {
        storage
            .put(
                &key(text),
                ObjectBody::from_bytes(Bytes::copy_from_slice(contents)),
            )
            .await
            .unwrap();
    }

    async fn read(storage: &SftpBackend, text: &str, range: Option<ObjectRange>) -> Vec<u8> {
        let mut body = storage.get(&key(text), range).await.unwrap();
        let mut bytes = Vec::new();
        while let Some(chunk) = body.next_chunk().await {
            bytes.extend_from_slice(&chunk.unwrap());
        }
        bytes
    }

    async fn all_keys(storage: &SftpBackend, prefix: &str) -> Vec<String> {
        let mut keys = Vec::new();
        let mut position = None;
        loop {
            let page = storage.list(prefix, position.as_ref()).await.unwrap();
            keys.extend(page.objects.iter().map(|o| o.key.as_str().to_owned()));
            match page.next {
                Some(next) => position = Some(next),
                None => return keys,
            }
        }
    }

    /// Returns every folder under a root, from the root, in name order.
    fn folders(root: &Path) -> Vec<String> {
        fn walk(root: &Path, folder: &Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    let relative = path.strip_prefix(root).unwrap().to_str().unwrap();
                    found.push(relative.replace('\\', "/"));
                    walk(root, &path, found);
                }
            }
        }
        let mut found = Vec::new();
        walk(root, root, &mut found);
        found.sort();
        found
    }

    #[tokio::test]
    async fn an_object_round_trips_and_its_range_reads() {
        let scratch = tempfile::tempdir().unwrap();
        let Some(storage) = storage(scratch.path()) else {
            return;
        };
        put(&storage, "a/b/c", b"0123456789").await;
        assert_eq!(read(&storage, "a/b/c", None).await, b"0123456789");
        let range = ObjectRange {
            start: 2,
            end: Some(5),
        };
        assert_eq!(read(&storage, "a/b/c", Some(range)).await, b"234");
        let range = ObjectRange {
            start: 7,
            end: None,
        };
        assert_eq!(read(&storage, "a/b/c", Some(range)).await, b"789");
        let info = storage.stat(&key("a/b/c")).await.unwrap();
        assert_eq!(info.size, 10);
        assert!(scratch.path().join("a/b/c").is_file());
        let error = storage
            .get(
                &key("a/b/c"),
                Some(ObjectRange {
                    start: 10,
                    end: None,
                }),
            )
            .await
            .err()
            .unwrap();
        assert!(
            matches!(error, StorageRequestError::RangeInvalid { .. }),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_large_object_round_trips_through_many_reads_and_writes() {
        let scratch = tempfile::tempdir().unwrap();
        let Some(storage) = storage(scratch.path()) else {
            return;
        };
        let contents: Vec<u8> = (0..9_000_000_u32).map(|n| (n % 251) as u8).collect();
        put(&storage, "big/x", &contents).await;
        assert_eq!(read(&storage, "big/x", None).await, contents);
        storage.copy(&key("big/x"), &key("big/y")).await.unwrap();
        assert_eq!(
            std::fs::read(scratch.path().join("big/y")).unwrap(),
            contents
        );
    }

    #[tokio::test]
    async fn a_missing_object_is_named_and_its_delete_passes() {
        let scratch = tempfile::tempdir().unwrap();
        let Some(storage) = storage(scratch.path()) else {
            return;
        };
        for error in [
            storage.stat(&key("none")).await.err().unwrap(),
            storage.get(&key("none"), None).await.err().unwrap(),
            storage
                .copy(&key("none"), &key("other"))
                .await
                .err()
                .unwrap(),
        ] {
            assert!(
                matches!(error, StorageRequestError::ObjectMissing { .. }),
                "{error:?}"
            );
        }
        storage.delete(&key("none")).await.unwrap();
        storage.delete(&key("a/b/none")).await.unwrap();
    }

    #[tokio::test]
    async fn a_put_replaces_the_object_and_leaves_no_partial_file() {
        let scratch = tempfile::tempdir().unwrap();
        for denied in [&[][..], &[SFTP_EXTENSION_POSIX_RENAME][..]] {
            let Some(storage) = storage_with(scratch.path(), denied) else {
                return;
            };
            put(&storage, "a/x", b"first").await;
            put(&storage, "a/x", b"second").await;
            assert_eq!(read(&storage, "a/x", None).await, b"second");
            let names: Vec<_> = std::fs::read_dir(scratch.path().join("a"))
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            assert_eq!(names, ["x"], "{denied:?}");
            storage.delete(&key("a/x")).await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_short_body_leaves_the_old_object_whole_and_no_folder() {
        let scratch = tempfile::tempdir().unwrap();
        let Some(storage) = storage(scratch.path()) else {
            return;
        };
        put(&storage, "a/x", b"old").await;
        let short = ObjectBody::new(chunks(vec![Bytes::from_static(b"ne")]), 10);
        let error = storage.put(&key("a/x"), short).await.unwrap_err();
        assert!(matches!(error, StorageRequestError::Io(_)), "{error:?}");
        assert_eq!(read(&storage, "a/x", None).await, b"old");
        let short = ObjectBody::new(chunks(vec![Bytes::from_static(b"ne")]), 10);
        assert!(storage.put(&key("new/deep/x"), short).await.is_err());
        // The removals of a failed write go before the next request's reply.
        assert_eq!(all_keys(&storage, "").await, ["a/x"]);
        assert_eq!(folders(scratch.path()), ["a"]);
    }

    #[tokio::test]
    async fn a_delete_and_a_move_through_the_trash_leave_no_empty_folder() {
        let scratch = tempfile::tempdir().unwrap();
        for denied in [&[][..], &[SFTP_EXTENSION_COPY_DATA][..]] {
            let Some(storage) = storage_with(scratch.path(), denied) else {
                return;
            };
            put(&storage, "acme/atlas/ab/cd/abcd", b"bytes").await;
            storage
                .copy(
                    &key("acme/atlas/ab/cd/abcd"),
                    &key("_gluono/trash/acme/atlas/abcd"),
                )
                .await
                .unwrap();
            storage.delete(&key("acme/atlas/ab/cd/abcd")).await.unwrap();
            assert_eq!(
                folders(scratch.path()),
                [
                    "_gluono",
                    "_gluono/trash",
                    "_gluono/trash/acme",
                    "_gluono/trash/acme/atlas"
                ]
            );
            storage
                .copy(
                    &key("_gluono/trash/acme/atlas/abcd"),
                    &key("acme/atlas/ab/cd/abcd"),
                )
                .await
                .unwrap();
            storage
                .delete(&key("_gluono/trash/acme/atlas/abcd"))
                .await
                .unwrap();
            assert_eq!(
                read(&storage, "acme/atlas/ab/cd/abcd", None).await,
                b"bytes"
            );
            storage.delete(&key("acme/atlas/ab/cd/abcd")).await.unwrap();
            assert_eq!(folders(scratch.path()), Vec::<String>::new(), "{denied:?}");
            assert!(scratch.path().is_dir());
        }
    }

    #[tokio::test]
    async fn a_copy_writes_a_new_file_with_a_new_time() {
        let scratch = tempfile::tempdir().unwrap();
        let Some(storage) = storage(scratch.path()) else {
            return;
        };
        put(&storage, "a/x", b"bytes").await;
        let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        std::fs::File::options()
            .write(true)
            .open(scratch.path().join("a/x"))
            .unwrap()
            .set_modified(old)
            .unwrap();
        storage
            .copy(&key("a/x"), &key("_gluono/trash/a/x"))
            .await
            .unwrap();
        let copied = storage.stat(&key("_gluono/trash/a/x")).await.unwrap();
        assert!(copied.stored_at > old);
        assert_eq!(storage.stat(&key("a/x")).await.unwrap().stored_at, old);
    }

    #[tokio::test]
    async fn a_list_pages_in_key_order_under_its_prefix() {
        let scratch = tempfile::tempdir().unwrap();
        let Some(storage) = storage(scratch.path()) else {
            return;
        };
        let mut expected = Vec::new();
        for n in 0..2_500 {
            let text = format!("p/r/{:02x}/{n:05}", n % 7);
            std::fs::create_dir_all(scratch.path().join(format!("p/r/{:02x}", n % 7))).unwrap();
            std::fs::write(scratch.path().join(&text), b"").unwrap();
            expected.push(text);
        }
        put(&storage, "p/rest", b"x").await;
        put(&storage, "q/x", b"x").await;
        std::fs::write(scratch.path().join("q/y.0123.gluono-partial"), b"").unwrap();
        expected.sort_by(|a, b| key(a).cmp_by_component(&key(b)));
        let first = storage.list("p/r/", None).await.unwrap();
        assert_eq!(first.objects.len(), 1000);
        assert!(first.next.is_some());
        assert_eq!(all_keys(&storage, "p/r/").await, expected);
        assert_eq!(all_keys(&storage, "p/r").await.len(), 2_501);
        assert_eq!(all_keys(&storage, "p/r/03/0").await.len(), 357);
        assert_eq!(all_keys(&storage, "q").await, ["q/x"]);
        assert_eq!(all_keys(&storage, "none/").await, Vec::<String>::new());
        assert_eq!(all_keys(&storage, "../").await, Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_list_of_many_folders_keeps_key_order() {
        let scratch = tempfile::tempdir().unwrap();
        let Some(storage) = storage(scratch.path()) else {
            return;
        };
        let mut expected = Vec::new();
        for n in 0..300_u32 {
            let folder = format!("acme/atlas/{:02x}/{:02x}", n % 97, n % 89);
            std::fs::create_dir_all(scratch.path().join(&folder)).unwrap();
            let text = format!("{folder}/{n:064x}");
            std::fs::write(scratch.path().join(&text), b"x").unwrap();
            expected.push(text);
        }
        expected.sort_by(|a, b| key(a).cmp_by_component(&key(b)));
        assert_eq!(all_keys(&storage, "acme/atlas/").await, expected);
    }

    #[tokio::test]
    async fn a_missing_root_is_never_created() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("not-mounted");
        let Some(storage) = storage(&root) else {
            return;
        };
        let error = storage.probe().await.unwrap_err();
        assert!(
            matches!(error, StorageRequestError::RootMissing { .. }),
            "{error:?}"
        );
        let error = storage
            .put(
                &key("a/b"),
                ObjectBody::from_bytes(Bytes::from_static(b"x")),
            )
            .await
            .unwrap_err();
        assert!(
            matches!(error, StorageRequestError::RootMissing { .. }),
            "{error:?}"
        );
        assert!(storage.list("", None).await.is_err());
        assert!(storage.delete(&key("a/b")).await.is_err());
        assert!(!root.exists());
    }

    #[tokio::test]
    async fn sixteen_requests_at_once_share_the_connections() {
        let scratch = tempfile::tempdir().unwrap();
        let Some(storage) = storage(scratch.path()) else {
            return;
        };
        let storage = Arc::new(storage);
        let mut tasks = tokio::task::JoinSet::new();
        for n in 0..16 {
            let storage = Arc::clone(&storage);
            tasks.spawn(async move {
                let text = format!("c/{n:02}");
                put(&storage, &text, text.as_bytes()).await;
                assert_eq!(read(&storage, &text, None).await, text.as_bytes());
                storage.stat(&key(&text)).await.unwrap().size
            });
        }
        while let Some(size) = tasks.join_next().await {
            assert_eq!(size.unwrap(), 4);
        }
        assert!(storage.connections.lock().await.len() <= SFTP_CONNECTIONS_MAX);
    }

    #[tokio::test]
    async fn a_dropped_connection_is_opened_again() {
        let scratch = tempfile::tempdir().unwrap();
        let Some(storage) = storage(scratch.path()) else {
            return;
        };
        put(&storage, "a/x", b"x").await;
        for connection in storage.connections.lock().await.iter() {
            connection.close();
        }
        assert_eq!(storage.stat(&key("a/x")).await.unwrap().size, 1);
    }

    #[tokio::test]
    async fn a_put_cut_with_its_connection_leaves_no_partial_file_after_the_next_request() {
        let scratch = tempfile::tempdir().unwrap();
        let Some(storage) = storage(scratch.path()) else {
            return;
        };
        put(&storage, "a/x", b"old").await;
        let (reached, is_reached) = tokio::sync::oneshot::channel();
        let body = ObjectBody::new(
            StalledAfterFirst {
                first: Some(Bytes::from_static(b"part")),
                reached: Some(reached),
            },
            10,
        );
        let target = key("a/x");
        let mut put = storage.put(&target, body);
        tokio::select! {
            result = &mut put => panic!("{result:?}"),
            _ = is_reached => {}
        }
        let names = || -> Vec<String> {
            std::fs::read_dir(scratch.path().join("a"))
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        };
        assert_eq!(names().len(), 2, "{:?}", names());
        for connection in storage.connections.lock().await.iter() {
            connection.close();
        }
        drop(put);
        assert_eq!(read(&storage, "a/x", None).await, b"old");
        assert_eq!(names(), ["x"]);
    }

    /// A body that yields one chunk, then says so on a channel and yields
    /// nothing more.
    struct StalledAfterFirst {
        first: Option<Bytes>,
        reached: Option<tokio::sync::oneshot::Sender<()>>,
    }

    impl Stream for StalledAfterFirst {
        type Item = io::Result<Bytes>;

        fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            if let Some(first) = self.first.take() {
                return Poll::Ready(Some(Ok(first)));
            }
            if let Some(reached) = self.reached.take() {
                let _ = reached.send(());
            }
            Poll::Pending
        }
    }

    #[test]
    fn a_storage_used_by_two_runtimes_one_after_the_other_opens_a_new_connection() {
        let scratch = tempfile::tempdir().unwrap();
        let Some(storage) = storage(scratch.path()) else {
            return;
        };
        let runtime = || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
        };
        runtime().block_on(put(&storage, "a/x", b"x"));
        let info = runtime().block_on(storage.stat(&key("a/x"))).unwrap();
        assert_eq!(info.size, 1);
    }

    #[tokio::test]
    async fn no_signed_address_exists() {
        let storage = SftpBackend::new(
            server_endpoint(PathBuf::from("gluono-test-no-such-program"), Vec::new()),
            "/srv",
        );
        let error = storage
            .signed_address(SignedMethod::Get, &key("a"), Duration::from_secs(60))
            .unwrap_err();
        assert!(matches!(error, StorageRequestError::SigningUnsupported));
    }

    /// A stream of fixed chunks.
    fn chunks(chunks: Vec<Bytes>) -> impl Stream<Item = io::Result<Bytes>> + Send {
        struct Chunks(Vec<Bytes>);
        impl Stream for Chunks {
            type Item = io::Result<Bytes>;
            fn poll_next(
                mut self: Pin<&mut Self>,
                _: &mut Context<'_>,
            ) -> Poll<Option<Self::Item>> {
                Poll::Ready((!self.0.is_empty()).then(|| Ok(self.0.remove(0))))
            }
        }
        Chunks(chunks)
    }

    #[tokio::test]
    async fn an_open_that_timed_out_is_tried_once() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let accepted = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = Arc::clone(&accepted);
        let silent = tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((stream, _)) = listener.accept().await {
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                held.push(stream);
            }
        });
        let mut seed = [0_u8; 32];
        getrandom::fill(&mut seed).unwrap();
        let host_key = russh::keys::PrivateKey::from(
            russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&seed),
        )
        .public_key()
        .clone();
        let target = SshTarget {
            host: "127.0.0.1".to_owned(),
            port,
            user: "gluono-sftp".to_owned(),
            sign_in: crate::backends::ssh_session::SshSignIn::Password(crate::config::Secret::new(
                "gluono".to_owned(),
            )),
            host_key,
            open_timeout: Duration::from_millis(300),
        };
        let storage = SftpBackend::new(SftpEndpoint::Ssh(Box::new(target)), "/srv");

        let started = std::time::Instant::now();
        let error = storage.probe().await.unwrap_err();
        let waited = started.elapsed();
        silent.abort();

        assert!(
            matches!(
                error,
                StorageRequestError::SshFailed {
                    failure: SshFailure::TimedOut,
                    ..
                }
            ),
            "{error:?}"
        );
        assert_eq!(accepted.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(waited < Duration::from_secs(2), "{waited:?}");
    }
}
