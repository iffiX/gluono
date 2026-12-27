//! The Google Drive kind: a folder of the person's Drive, an object at the
//! path its key names, one Drive folder per component. Drive names a file
//! by its id, so a key is found by a walk of its components by name.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::pin::Pin;
use std::sync::Mutex;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use futures_core::Stream;
use reqwest::{Response, StatusCode};
use sha2::{Digest, Sha256};

use crate::backends::google_drive_api::{DriveApi, DriveFile, DriveKind, UploadTarget};
use crate::backends::s3_date::parse_iso_date;
use crate::backends::{
    Backend, BackendFuture, GoogleClient, GoogleEndpoints, GoogleGrant, ListPosition, ObjectBody,
    ObjectInfo, ObjectKey, ObjectListPage, ObjectRange, SignedMethod,
};
use crate::config::{GoogleDriveAddress, GoogleDriveKey};
use crate::constants::{
    GOOGLE_DRIVE_LIST_FOLDERS_PER_REQUEST, GOOGLE_DRIVE_LIST_REQUESTS_AT_ONCE,
    STORAGE_LIST_PAGE_SIZE,
};
use crate::errors::{Refusal, StorageRequestError};

/// Returns the files of one name in the order a read takes them: the one
/// made first, then by id.
fn earliest_first(mut files: Vec<DriveFile>) -> Vec<DriveFile> {
    files.sort_by(|a, b| {
        a.created_time
            .cmp(&b.created_time)
            .then_with(|| a.id.cmp(&b.id))
    });
    files
}

/// Returns the files of a listing with one entry per name, the one a read
/// takes.
fn one_per_name(files: Vec<DriveFile>) -> Vec<DriveFile> {
    let mut chosen: BTreeMap<(String, String), DriveFile> = BTreeMap::new();
    for file in earliest_first(files) {
        let parent = file.parents.first().cloned().unwrap_or_default();
        chosen.entry((parent, file.name.clone())).or_insert(file);
    }
    chosen.into_values().collect()
}

/// Returns whether a path's subtree holds no key after a position: the path
/// sorts before it and is none of its folders.
fn is_passed(path: &[String], after: Option<&[String]>) -> bool {
    after.is_some_and(|after| path < after && !after.starts_with(path))
}

/// Returns whether a path's subtree can hold a key that starts with the
/// prefix.
fn meets_prefix(path: &str, prefix: &str) -> bool {
    path.starts_with(prefix) || prefix.starts_with(&format!("{path}/"))
}

/// Returns the info of a file at a key.
fn info_of(key: &ObjectKey, file: &DriveFile) -> Result<ObjectInfo, StorageRequestError> {
    let size = file.byte_size().ok_or(StorageRequestError::AnswerInvalid)?;
    let stored_at = file
        .modified_time
        .as_deref()
        .and_then(parse_iso_date)
        .ok_or(StorageRequestError::AnswerInvalid)?;
    Ok(ObjectInfo {
        key: key.clone(),
        size,
        stored_at,
    })
}

fn missing(key: &ObjectKey) -> StorageRequestError {
    StorageRequestError::ObjectMissing {
        key: key.as_str().to_owned(),
    }
}

/// Returns whether a failure is a folder that is gone, which the cache of
/// folder ids can hold.
fn is_gone(error: &StorageRequestError) -> bool {
    matches!(error, StorageRequestError::Provider { status: 404, .. })
}

/// A Google Drive storage.
pub struct GoogleDriveBackend {
    api: DriveApi,
    name: String,
    folder: String,
    folder_id: String,
    folders: Mutex<HashMap<String, String>>,
    making: tokio::sync::Mutex<()>,
}

impl GoogleDriveBackend {
    /// Returns the storage of a folder, signed in with its refresh token.
    ///
    /// # Arguments
    ///
    /// * `name` - The storage's name, for the refusals.
    /// * `grant` - The tokens of a sign-in that just ended, whose access
    ///   token serves until it ends, or `None`.
    ///
    /// # Errors
    ///
    /// Returns [`StorageRequestError::Transport`] when the HTTP client cannot
    /// start.
    pub fn new(
        name: &str,
        address: &GoogleDriveAddress,
        key: &GoogleDriveKey,
        grant: Option<&GoogleGrant>,
        client: GoogleClient,
        endpoints: &GoogleEndpoints,
    ) -> Result<Self, StorageRequestError> {
        Ok(Self {
            api: DriveApi::new(name, key.refresh_token.clone(), grant, client, endpoints)?,
            name: name.to_owned(),
            folder: address.folder.clone(),
            folder_id: address.folder_id.clone(),
            folders: Mutex::new(HashMap::new()),
            making: tokio::sync::Mutex::new(()),
        })
    }

    /// Returns the id of a folder a cache holds, `""` naming the storage's
    /// folder.
    fn cached(&self, path: &str) -> Option<String> {
        if path.is_empty() {
            return Some(self.folder_id.clone());
        }
        self.folders.lock().ok()?.get(path).cloned()
    }

    fn remember(&self, path: String, id: String) {
        if let Ok(mut folders) = self.folders.lock() {
            folders.insert(path, id);
        }
    }

    fn forget_folders(&self) {
        if let Ok(mut folders) = self.folders.lock() {
            folders.clear();
        }
    }

    /// Runs an operation, and once again with no cached folder when a
    /// folder it named is gone.
    async fn with_fresh_folders<'a, T, F>(&'a self, operation: F) -> Result<T, StorageRequestError>
    where
        F: Fn() -> BackendFuture<'a, T>,
    {
        match operation().await {
            Err(error) if is_gone(&error) => {
                self.forget_folders();
                operation().await
            }
            done => done,
        }
    }

    /// Returns the id of the folder of a path's components, the one made
    /// first of each name, or `None` when one is missing.
    async fn find_folder(
        &self,
        components: &[&str],
    ) -> Result<Option<String>, StorageRequestError> {
        let mut parent = self.folder_id.clone();
        let mut path = String::new();
        for component in components {
            path = join(&path, component);
            if let Some(id) = self.cached(&path) {
                parent = id;
                continue;
            }
            let found = self.folders_named(&parent, component).await?;
            let Some(first) = found.into_iter().next() else {
                return Ok(None);
            };
            self.remember(path.clone(), first.id.clone());
            parent = first.id;
        }
        Ok(Some(parent))
    }

    /// Returns the id of the folder of a path's components, made where it
    /// is missing. A component with two folders of its name keeps the one
    /// made first: the others' files move into it, and each other folder
    /// is deleted once it is empty.
    async fn make_folder(&self, components: &[&str]) -> Result<String, StorageRequestError> {
        let mut parent = self.folder_id.clone();
        let mut path = String::new();
        for component in components {
            path = join(&path, component);
            if let Some(id) = self.cached(&path) {
                parent = id;
                continue;
            }
            let found = self.folders_named(&parent, component).await?;
            let id = match found.as_slice() {
                [only] => only.id.clone(),
                _ => {
                    let _making = self.making.lock().await;
                    let found = self.folders_named(&parent, component).await?;
                    match found.split_first() {
                        Some((first, others)) => {
                            for other in others {
                                self.merge_folder(&other.id, &first.id).await?;
                            }
                            first.id.clone()
                        }
                        None => self.api.create_folder(component, &parent).await?.id,
                    }
                }
            };
            self.remember(path.clone(), id.clone());
            parent = id;
        }
        Ok(parent)
    }

    /// Returns the folders of a name under a parent, the one made first
    /// first.
    async fn folders_named(
        &self,
        parent: &str,
        name: &str,
    ) -> Result<Vec<DriveFile>, StorageRequestError> {
        let found = self
            .api
            .children(&[parent], Some(name), Some(DriveKind::Folder))
            .await?;
        Ok(earliest_first(found))
    }

    /// Moves every file of a folder into another, and deletes the folder
    /// when it is empty after the moves.
    async fn merge_folder(&self, from: &str, into: &str) -> Result<(), StorageRequestError> {
        for child in self.api.children(&[from], None, None).await? {
            self.api.move_into(&child.id, from, into).await?;
        }
        if self.api.children(&[from], None, None).await?.is_empty() {
            self.api.delete_file(from).await?;
        }
        Ok(())
    }

    /// Returns the files at a key, the one made first first, and the id of
    /// their folder. A key whose folder is missing has none.
    async fn files_at(
        &self,
        key: &ObjectKey,
    ) -> Result<(Option<String>, Vec<DriveFile>), StorageRequestError> {
        let (folders, name) = split_key(key);
        let Some(parent) = self.find_folder(&folders).await? else {
            return Ok((None, Vec::new()));
        };
        let files = self
            .api
            .children(&[&parent], Some(name), Some(DriveKind::File))
            .await?;
        Ok((Some(parent), earliest_first(files)))
    }

    /// Returns the file a read takes at a key.
    async fn file_at(&self, key: &ObjectKey) -> Result<DriveFile, StorageRequestError> {
        let (_, files) = self.files_at(key).await?;
        files.into_iter().next().ok_or_else(|| missing(key))
    }

    /// Deletes every file of a list but one id.
    async fn delete_others(
        &self,
        files: &[DriveFile],
        kept: &str,
    ) -> Result<(), StorageRequestError> {
        for file in files.iter().filter(|file| file.id != kept) {
            self.api.delete_file(&file.id).await?;
        }
        Ok(())
    }

    /// Writes an object: a resumable upload of one request into the file at
    /// its key, or into a new file. The other files of its name are deleted
    /// after. The upload's answer names the size and the SHA-256 Drive
    /// stored, and both must equal the bytes sent.
    async fn put_object(
        &self,
        key: &ObjectKey,
        body: ObjectBody,
    ) -> Result<(), StorageRequestError> {
        let length = body.length();
        let (session, existing) = self
            .with_fresh_folders(|| Box::pin(self.start_put(key, length)))
            .await?;
        let hasher = std::sync::Arc::new(Mutex::new(Sha256::new()));
        let hashed = HashedBody {
            body,
            hasher: std::sync::Arc::clone(&hasher),
        };
        let file = self
            .api
            .upload(&session, ObjectBody::new(hashed, length))
            .await?;
        let sent = hasher
            .lock()
            .map(|hasher| hex(&hasher.clone().finalize()))
            .map_err(|_| io::Error::other("a hash's lock failed"))?;
        let is_size_equal = file.byte_size() == Some(length);
        let is_hash_equal = file
            .sha256_checksum
            .as_deref()
            .is_none_or(|stored| stored.eq_ignore_ascii_case(&sent));
        if !is_size_equal || !is_hash_equal {
            return Err(StorageRequestError::AnswerInvalid);
        }
        self.delete_others(&existing, &file.id).await
    }

    /// Starts the upload of an object, and returns the session's address
    /// and the files of the key's name in the order a read takes them.
    async fn start_put(
        &self,
        key: &ObjectKey,
        length: u64,
    ) -> Result<(String, Vec<DriveFile>), StorageRequestError> {
        let (folders, name) = split_key(key);
        let parent = self.make_folder(&folders).await?;
        let existing = earliest_first(
            self.api
                .children(&[&parent], Some(name), Some(DriveKind::File))
                .await?,
        );
        let target = match existing.first() {
            Some(file) => UploadTarget::Existing { id: &file.id },
            None => UploadTarget::New {
                name,
                parent: &parent,
            },
        };
        let session = self.api.start_upload(target, length).await?;
        Ok((session, existing))
    }

    async fn get_object(
        &self,
        key: &ObjectKey,
        range: Option<ObjectRange>,
    ) -> Result<ObjectBody, StorageRequestError> {
        let file = self
            .with_fresh_folders(|| Box::pin(self.file_at(key)))
            .await?;
        let size = file.byte_size().ok_or(StorageRequestError::AnswerInvalid)?;
        let range = range.filter(|range| range.start > 0 || range.end.is_some());
        let asked = match range {
            None => None,
            Some(range) => {
                let end = range.end.map_or(size, |end| end.min(size));
                if range.start >= end {
                    return Err(StorageRequestError::RangeInvalid {
                        key: key.as_str().to_owned(),
                    });
                }
                Some((range.start, Some(end - 1)))
            }
        };
        if size == 0 {
            return Ok(ObjectBody::from_bytes(Bytes::new()));
        }
        let response = match self.api.media(&file.id, asked).await {
            Err(StorageRequestError::Provider { status: 404, .. }) => return Err(missing(key)),
            Err(StorageRequestError::Provider { status: 416, .. }) => {
                return Err(StorageRequestError::RangeInvalid {
                    key: key.as_str().to_owned(),
                });
            }
            answered => answered?,
        };
        if asked.is_some() && response.status() != StatusCode::PARTIAL_CONTENT {
            return Err(StorageRequestError::AnswerInvalid);
        }
        let length = response
            .content_length()
            .ok_or(StorageRequestError::AnswerInvalid)?;
        Ok(ObjectBody::new(ResponseChunks::of(response), length))
    }

    async fn delete_object(&self, key: &ObjectKey) -> Result<(), StorageRequestError> {
        let (_, files) = self
            .with_fresh_folders(|| Box::pin(self.files_at(key)))
            .await?;
        for file in files {
            self.api.delete_file(&file.id).await?;
        }
        Ok(())
    }

    /// Copies the file a read takes at the source into the target's folder.
    /// The other files of the target's name are deleted after.
    async fn copy_object(
        &self,
        source: &ObjectKey,
        target: &ObjectKey,
    ) -> Result<(), StorageRequestError> {
        let file = self.file_at(source).await?;
        let (folders, name) = split_key(target);
        let parent = self.make_folder(&folders).await?;
        let existing = self
            .api
            .children(&[&parent], Some(name), Some(DriveKind::File))
            .await?;
        let copy = match self.api.copy_file(&file.id, name, &parent).await {
            Err(StorageRequestError::Provider { status: 404, .. })
                if self.files_at(source).await?.1.is_empty() =>
            {
                return Err(missing(source));
            }
            copied => copied?,
        };
        self.delete_others(&existing, &copy.id).await
    }

    /// Checks that the storage's folder exists outside Drive's trash, which
    /// also checks the refresh token.
    async fn probe_folder(&self) -> Result<(), StorageRequestError> {
        let gone = || Refusal::drive_folder_missing(&self.name, &self.folder).into();
        match self.api.file(&self.folder_id).await {
            Ok(folder) if folder.trashed || !folder.is_folder() => Err(gone()),
            Ok(_) => Ok(()),
            Err(StorageRequestError::Provider { status: 404, .. }) => Err(gone()),
            Err(error) => Err(error),
        }
    }

    /// Returns a page of the objects under a prefix after a position. The
    /// folders are read in key order by component, several at once in one
    /// request, and the next page starts after the last key of this one.
    async fn list_objects(
        &self,
        prefix: &str,
        after: Option<&ObjectKey>,
    ) -> Result<ObjectListPage, StorageRequestError> {
        let empty = ObjectListPage {
            objects: Vec::new(),
            next: None,
        };
        let (folder_path, _) = prefix.rsplit_once('/').unwrap_or(("", prefix));
        let start: Vec<&str> = folder_path
            .split('/')
            .filter(|part| !part.is_empty())
            .collect();
        let Some(start_id) = self.find_folder(&start).await? else {
            return Ok(empty);
        };
        let after: Option<Vec<String>> =
            after.map(|key| key.components().map(str::to_owned).collect());
        let after = after.as_deref();
        let mut pending: BTreeMap<Vec<String>, ListEntry> = BTreeMap::new();
        pending.insert(
            start.iter().map(|part| (*part).to_owned()).collect(),
            ListEntry::Folder(start_id),
        );
        let mut objects = Vec::new();
        while objects.len() < STORAGE_LIST_PAGE_SIZE {
            let Some((path, entry)) = pending.pop_first() else {
                break;
            };
            match entry {
                ListEntry::Object(info) => objects.push(info),
                ListEntry::Folder(id) => {
                    let mut folders = vec![(path, id)];
                    let extra = GOOGLE_DRIVE_LIST_FOLDERS_PER_REQUEST
                        * GOOGLE_DRIVE_LIST_REQUESTS_AT_ONCE
                        - 1;
                    let taken: Vec<Vec<String>> = pending
                        .iter()
                        .filter(|(_, entry)| matches!(entry, ListEntry::Folder(_)))
                        .take(extra)
                        .map(|(path, _)| path.clone())
                        .collect();
                    for path in taken {
                        if let Some(ListEntry::Folder(id)) = pending.remove(&path) {
                            folders.push((path, id));
                        }
                    }
                    for (path, entry) in self.read_folders(&folders).await? {
                        let text = path.join("/");
                        let is_kept = match &entry {
                            ListEntry::Folder(_) => {
                                !is_passed(&path, after) && meets_prefix(&text, prefix)
                            }
                            ListEntry::Object(_) => {
                                text.starts_with(prefix)
                                    && after.is_none_or(|after| path.as_slice() > after)
                            }
                        };
                        if is_kept {
                            pending.insert(path, entry);
                        }
                    }
                }
            }
        }
        let next = (objects.len() >= STORAGE_LIST_PAGE_SIZE && !pending.is_empty())
            .then(|| objects.last())
            .flatten()
            .map(|last: &ObjectInfo| ListPosition::new(last.key.as_str().to_owned()));
        Ok(ObjectListPage { objects, next })
    }

    /// Reads the children of folders, a batch of folders per request and
    /// several requests at once, one child per name.
    async fn read_folders(
        &self,
        folders: &[(Vec<String>, String)],
    ) -> Result<Vec<(Vec<String>, ListEntry)>, StorageRequestError> {
        let paths: HashMap<&str, &Vec<String>> = folders
            .iter()
            .map(|(path, id)| (id.as_str(), path))
            .collect();
        let batches: Vec<Vec<&str>> = folders
            .chunks(GOOGLE_DRIVE_LIST_FOLDERS_PER_REQUEST)
            .map(|batch| batch.iter().map(|(_, id)| id.as_str()).collect())
            .collect();
        let mut reads = Vec::new();
        for batch in &batches {
            reads.push(self.api.children(batch, None, None));
        }
        let mut children = Vec::new();
        for read in join_all(reads).await {
            children.extend(read?);
        }
        let mut entries = Vec::new();
        for child in one_per_name(children) {
            let Some(parent) = child.parents.first().and_then(|id| paths.get(id.as_str())) else {
                continue;
            };
            let mut path = (*parent).clone();
            path.push(child.name.clone());
            if child.is_folder() {
                entries.push((path, ListEntry::Folder(child.id)));
                continue;
            }
            let Some(key) = ObjectKey::parse(&path.join("/")) else {
                continue;
            };
            entries.push((path, ListEntry::Object(info_of(&key, &child)?)));
        }
        Ok(entries)
    }
}

impl Backend for GoogleDriveBackend {
    fn put<'a>(&'a self, key: &'a ObjectKey, body: ObjectBody) -> BackendFuture<'a, ()> {
        Box::pin(self.put_object(key, body))
    }

    fn get<'a>(
        &'a self,
        key: &'a ObjectKey,
        range: Option<ObjectRange>,
    ) -> BackendFuture<'a, ObjectBody> {
        Box::pin(self.get_object(key, range))
    }

    fn stat<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ObjectInfo> {
        Box::pin(async move {
            let file = self
                .with_fresh_folders(|| Box::pin(self.file_at(key)))
                .await?;
            info_of(key, &file)
        })
    }

    fn list<'a>(
        &'a self,
        prefix: &'a str,
        position: Option<&'a ListPosition>,
    ) -> BackendFuture<'a, ObjectListPage> {
        let after = position.and_then(|position| ObjectKey::parse(position.as_str()));
        Box::pin(async move {
            let after = after.as_ref();
            self.with_fresh_folders(|| Box::pin(self.list_objects(prefix, after)))
                .await
        })
    }

    fn delete<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ()> {
        Box::pin(self.delete_object(key))
    }

    fn copy<'a>(&'a self, source: &'a ObjectKey, target: &'a ObjectKey) -> BackendFuture<'a, ()> {
        Box::pin(self.with_fresh_folders(move || Box::pin(self.copy_object(source, target))))
    }

    fn probe(&self) -> BackendFuture<'_, ()> {
        Box::pin(self.probe_folder())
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

/// Returns a key's folder components and its last component.
fn split_key(key: &ObjectKey) -> (Vec<&str>, &str) {
    let mut components: Vec<&str> = key.components().collect();
    let name = components.pop().unwrap_or_default();
    (components, name)
}

/// Returns a path with one more component.
fn join(path: &str, component: &str) -> String {
    if path.is_empty() {
        component.to_owned()
    } else {
        format!("{path}/{component}")
    }
}

/// Returns the hex of bytes.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Runs futures at once and returns their outputs in their order.
async fn join_all<F: std::future::Future>(futures: Vec<F>) -> Vec<F::Output> {
    let mut futures: Vec<Pin<Box<F>>> = futures.into_iter().map(Box::pin).collect();
    let mut outputs: Vec<Option<F::Output>> = futures.iter().map(|_| None).collect();
    std::future::poll_fn(|context| {
        let mut is_pending = false;
        for (future, output) in futures.iter_mut().zip(outputs.iter_mut()) {
            if output.is_some() {
                continue;
            }
            match future.as_mut().poll(context) {
                Poll::Ready(value) => *output = Some(value),
                Poll::Pending => is_pending = true,
            }
        }
        if is_pending {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await;
    outputs.into_iter().flatten().collect()
}

/// An entry of a list's walk: a folder to read, or an object.
enum ListEntry {
    Folder(String),
    Object(ObjectInfo),
}

/// An object's body whose chunks go into a SHA-256 as they pass.
struct HashedBody {
    body: ObjectBody,
    hasher: std::sync::Arc<Mutex<Sha256>>,
}

impl Stream for HashedBody {
    type Item = io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let polled = Pin::new(&mut self.body).poll_next(context);
        if let Poll::Ready(Some(Ok(chunk))) = &polled {
            match self.hasher.lock() {
                Ok(mut hasher) => hasher.update(chunk),
                Err(_) => {
                    return Poll::Ready(Some(Err(io::Error::other("a hash's lock failed"))));
                }
            }
        }
        polled
    }
}

/// The chunks of an answer's body.
struct ResponseChunks(Pin<Box<dyn Stream<Item = reqwest::Result<Bytes>> + Send>>);

impl ResponseChunks {
    fn of(response: Response) -> Self {
        Self(Box::pin(response.bytes_stream()))
    }
}

impl Stream for ResponseChunks {
    type Item = io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0
            .as_mut()
            .poll_next(context)
            .map(|chunk| chunk.map(|chunk| chunk.map_err(io::Error::other)))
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

    fn file(id: &str, name: &str, parent: &str, created: &str) -> DriveFile {
        DriveFile {
            id: id.to_owned(),
            name: name.to_owned(),
            mime_type: "application/octet-stream".to_owned(),
            parents: vec![parent.to_owned()],
            size: Some("1".to_owned()),
            created_time: Some(created.to_owned()),
            modified_time: Some(created.to_owned()),
            sha256_checksum: None,
            trashed: false,
        }
    }

    #[test]
    fn a_read_takes_the_file_made_first_then_the_lower_id() {
        let files = vec![
            file("c", "x", "p", "2026-12-27T01:11:11.383Z"),
            file("b", "x", "p", "2026-12-27T01:11:11.336Z"),
            file("a", "x", "p", "2026-12-27T01:11:11.383Z"),
        ];
        let ids: Vec<String> = earliest_first(files).into_iter().map(|f| f.id).collect();
        assert_eq!(ids, ["b", "a", "c"]);
    }

    #[test]
    fn a_listing_keeps_one_file_per_name_and_folder() {
        let files = vec![
            file("late", "x", "p", "2026-12-27T01:11:12.000Z"),
            file("early", "x", "p", "2026-12-27T01:11:11.000Z"),
            file("other", "x", "q", "2026-12-27T01:11:13.000Z"),
        ];
        let mut ids: Vec<String> = one_per_name(files).into_iter().map(|f| f.id).collect();
        ids.sort();
        assert_eq!(ids, ["early", "other"]);
    }

    #[test]
    fn a_folder_before_the_position_is_passed_unless_it_holds_it() {
        let path = |text: &str| -> Vec<String> { text.split('/').map(str::to_owned).collect() };
        let after = path("a/b/ab/cd/x");
        assert!(is_passed(&path("a/b/aa"), Some(&after)));
        assert!(!is_passed(&path("a/b/ab"), Some(&after)));
        assert!(!is_passed(&path("a/b/ab/cd"), Some(&after)));
        assert!(!is_passed(&path("a/b/ac"), Some(&after)));
        assert!(!is_passed(&path("a/b/aa"), None));
    }

    #[test]
    fn a_folder_meets_a_prefix_that_reaches_into_it_or_under_it() {
        assert!(meets_prefix("a/b", "a/b/"));
        assert!(meets_prefix("a", "a/b/"));
        assert!(meets_prefix("a/b/cd", "a/b/"));
        assert!(!meets_prefix("a/c", "a/b/"));
        assert!(meets_prefix("_gluono/check", "_gluono/c"));
    }
}
