//! The directory kind: each object a file under a root directory, at the
//! path its key names. A write appears whole through a rename. A delete,
//! and a write that fails, removes each folder it leaves empty, up to the
//! root.

use std::cmp::Ordering;
use std::fs;
use std::io::{self, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use crate::backends::flush_pace::FlushPace;
use crate::backends::{
    Backend, BackendFuture, ListPosition, ObjectBody, ObjectInfo, ObjectKey, ObjectListPage,
    ObjectRange, SignedMethod,
};
use crate::constants::{
    STORAGE_FLUSH_STEP_BYTES, STORAGE_FOLDER_CREATE_ATTEMPTS, STORAGE_LIST_PAGE_SIZE,
    STORAGE_PARTIAL_FILE_SUFFIX,
};
use crate::errors::StorageRequestError;

/// A directory storage.
#[derive(Debug, Clone)]
pub struct DirectoryBackend {
    root: PathBuf,
}

impl DirectoryBackend {
    /// Returns the storage of a root directory. The root is never created:
    /// a share that is not mounted fails each operation.
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    /// Returns the file of a key.
    fn path_of(&self, key: &ObjectKey) -> PathBuf {
        key.components()
            .fold(self.root.clone(), |path, component| path.join(component))
    }

    /// Returns a new temporary file's path beside a file, named after it
    /// and a random number.
    fn partial_path_of(path: &Path) -> io::Result<PathBuf> {
        let number = getrandom::u64().map_err(io::Error::other)?;
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".{number:016x}{STORAGE_PARTIAL_FILE_SUFFIX}"));
        Ok(path.with_file_name(name))
    }

    /// Fails with `RootMissing` when the root is no directory.
    fn check_root(&self) -> Result<(), StorageRequestError> {
        match fs::metadata(&self.root) {
            Ok(metadata) if metadata.is_dir() => Ok(()),
            Ok(_) => Err(self.root_missing()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Err(self.root_missing()),
            Err(error) => Err(error.into()),
        }
    }

    fn root_missing(&self) -> StorageRequestError {
        StorageRequestError::RootMissing {
            path: self.root.clone(),
        }
    }

    /// Writes a body into a new temporary file beside the target, flushes it
    /// to the disk and renames it over the target. The bytes are flushed
    /// after each `STORAGE_FLUSH_STEP_BYTES` as they arrive, so a slow disk
    /// slows the write instead of the flush at its end.
    async fn put_file(
        &self,
        key: &ObjectKey,
        mut body: ObjectBody,
    ) -> Result<(), StorageRequestError> {
        let path = self.path_of(key);
        let mut partial = PartialFile {
            path: Self::partial_path_of(&path)?,
            root: self.root.clone(),
            is_renamed: false,
        };
        let storage = self.clone();
        let parent = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let partial_path = partial.path.clone();
        let file = run_blocking(move || {
            storage.check_root()?;
            Ok(in_new_folder(|| {
                fs::create_dir_all(&parent)?;
                fs::File::create_new(&partial_path)
            })?)
        })
        .await?;
        let mut file = tokio::fs::File::from_std(file);
        let mut pace = FlushPace::new(STORAGE_FLUSH_STEP_BYTES);
        while let Some(chunk) = body.next_chunk().await {
            let chunk = chunk?;
            file.write_all(&chunk).await?;
            if pace.wrote(chunk.len() as u64) {
                file.sync_data().await?;
            }
        }
        file.flush().await?;
        file.sync_all().await?;
        drop(file);
        tokio::fs::rename(&partial.path, &path).await?;
        partial.is_renamed = true;
        Ok(())
    }

    /// Copies a file into a new temporary file beside the target, sets its
    /// modification time to now, and renames it over the target. macOS
    /// copies the source's time with its bytes.
    fn copy_file(&self, source: &Path, target: &Path) -> io::Result<()> {
        let parent = target.parent().unwrap_or(&self.root);
        let partial = Self::partial_path_of(target)?;
        let copied = in_new_folder(|| {
            fs::create_dir_all(parent)?;
            fs::copy(source, &partial)
        })
        .and_then(|_| {
            let file = fs::OpenOptions::new().write(true).open(&partial)?;
            file.set_modified(SystemTime::now())?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&partial, target));
        if copied.is_err() {
            // The temporary file is removed. The first error is the one returned.
            let _ = fs::remove_file(&partial);
            remove_empty_folders(&self.root, target);
        }
        copied
    }

    /// Removes a key's file, then each folder above it left empty.
    fn delete_file(&self, key: &ObjectKey) -> Result<(), StorageRequestError> {
        self.check_root()?;
        let path = self.path_of(key);
        match fs::remove_file(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            removed => removed?,
        }
        remove_empty_folders(&self.root, &path);
        Ok(())
    }

    /// Returns a page of the files whose keys start with the prefix, after
    /// the key the position names, in key order by component.
    fn list_files(
        &self,
        prefix: &str,
        after: Option<&str>,
    ) -> Result<ObjectListPage, StorageRequestError> {
        self.check_root()?;
        let after = after.and_then(ObjectKey::parse);
        let (directory, _) = prefix.rsplit_once('/').unwrap_or(("", prefix));
        let start: Vec<&str> = directory
            .split('/')
            .filter(|part| !part.is_empty())
            .collect();
        if start.iter().any(|part| *part == "." || *part == "..") {
            return Ok(ObjectListPage {
                objects: Vec::new(),
                next: None,
            });
        }
        let mut walk = ListWalk {
            prefix,
            after: after.as_ref(),
            objects: Vec::new(),
        };
        let start_path = start
            .iter()
            .fold(self.root.clone(), |path, part| path.join(part));
        let start_key: Vec<String> = start.iter().map(|part| (*part).to_owned()).collect();
        match walk.visit(&start_path, &start_key) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
            Ok(()) => {}
        }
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

impl Backend for DirectoryBackend {
    fn put<'a>(&'a self, key: &'a ObjectKey, body: ObjectBody) -> BackendFuture<'a, ()> {
        Box::pin(self.put_file(key, body))
    }

    fn get<'a>(
        &'a self,
        key: &'a ObjectKey,
        range: Option<ObjectRange>,
    ) -> BackendFuture<'a, ObjectBody> {
        Box::pin(async move {
            let mut file = tokio::fs::File::open(self.path_of(key))
                .await
                .map_err(|error| missing_or(error, key))?;
            let size = file.metadata().await?.len();
            let (start, end) = match range {
                None => (0, size),
                Some(range) => (range.start, range.end.unwrap_or(size).min(size)),
            };
            if start >= end && !(start == 0 && size == 0) {
                return Err(StorageRequestError::RangeInvalid {
                    key: key.as_str().to_owned(),
                });
            }
            file.seek(SeekFrom::Start(start)).await?;
            let length = end - start;
            Ok(ObjectBody::from_reader(file.take(length), length))
        })
    }

    fn stat<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ObjectInfo> {
        Box::pin(async move {
            let metadata = tokio::fs::metadata(self.path_of(key))
                .await
                .map_err(|error| missing_or(error, key))?;
            if !metadata.is_file() {
                return Err(StorageRequestError::ObjectMissing {
                    key: key.as_str().to_owned(),
                });
            }
            Ok(ObjectInfo {
                key: key.clone(),
                size: metadata.len(),
                stored_at: metadata.modified()?,
            })
        })
    }

    fn list<'a>(
        &'a self,
        prefix: &'a str,
        position: Option<&'a ListPosition>,
    ) -> BackendFuture<'a, ObjectListPage> {
        let storage = self.clone();
        let prefix = prefix.to_owned();
        let after = position.map(|position| position.as_str().to_owned());
        Box::pin(async move {
            run_blocking(move || storage.list_files(&prefix, after.as_deref())).await
        })
    }

    fn delete<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ()> {
        let storage = self.clone();
        let key = key.clone();
        Box::pin(async move { run_blocking(move || storage.delete_file(&key)).await })
    }

    fn copy<'a>(&'a self, source: &'a ObjectKey, target: &'a ObjectKey) -> BackendFuture<'a, ()> {
        Box::pin(async move {
            let source_path = self.path_of(source);
            if !tokio::fs::metadata(&source_path)
                .await
                .map_err(|error| missing_or(error, source))?
                .is_file()
            {
                return Err(StorageRequestError::ObjectMissing {
                    key: source.as_str().to_owned(),
                });
            }
            let target_path = self.path_of(target);
            let storage = self.clone();
            run_blocking(move || Ok(storage.copy_file(&source_path, &target_path)?)).await
        })
    }

    fn probe(&self) -> BackendFuture<'_, ()> {
        let storage = self.clone();
        Box::pin(async move { run_blocking(move || storage.check_root()).await })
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

/// Removes each empty folder above a file, nearest first, up to a root and
/// never the root itself. The first folder that is not empty ends it.
fn remove_empty_folders(root: &Path, file: &Path) {
    let mut folder = file.parent();
    while let Some(current) = folder {
        if current == root || !current.starts_with(root) || fs::remove_dir(current).is_err() {
            return;
        }
        folder = current.parent();
    }
}

/// Runs a step that creates a folder and a new file in it, again after any
/// error, up to [`STORAGE_FOLDER_CREATE_ATTEMPTS`] times. A delete beside
/// it can remove the folder in between, and each system fails the step
/// with an error of its own: Linux with `ENOENT` or `EEXIST`, macOS also
/// with `EINVAL`, Windows also with `ERROR_ACCESS_DENIED`.
fn in_new_folder<T>(mut step: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut attempt = 1;
    loop {
        match step() {
            Err(_) if attempt < STORAGE_FOLDER_CREATE_ATTEMPTS => attempt += 1,
            done => return done,
        }
    }
}

/// Runs blocking file work on tokio's blocking threads.
async fn run_blocking<T, F>(work: F) -> Result<T, StorageRequestError>
where
    F: FnOnce() -> Result<T, StorageRequestError> + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(work)
        .await
        .map_err(io::Error::other)?
}

/// The temporary file of a write, removed with the folders it leaves empty
/// when it is dropped before its rename: after an error, or with the
/// write's future.
struct PartialFile {
    path: PathBuf,
    root: PathBuf,
    is_renamed: bool,
}

impl Drop for PartialFile {
    fn drop(&mut self) {
        if !self.is_renamed {
            // A file that was never created, or is gone, leaves nothing to remove.
            let _ = fs::remove_file(&self.path);
            remove_empty_folders(&self.root, &self.path);
        }
    }
}

/// Returns `ObjectMissing` for a file that is not found, and the error
/// itself for any other.
fn missing_or(error: io::Error, key: &ObjectKey) -> StorageRequestError {
    if error.kind() == io::ErrorKind::NotFound {
        StorageRequestError::ObjectMissing {
            key: key.as_str().to_owned(),
        }
    } else {
        error.into()
    }
}

/// A walk of the files under a directory, in key order by component, that
/// stops when a page is full.
struct ListWalk<'a> {
    prefix: &'a str,
    after: Option<&'a ObjectKey>,
    objects: Vec<ObjectInfo>,
}

impl ListWalk<'_> {
    /// Visits the entries of a directory whose key components are `key`.
    fn visit(&mut self, directory: &Path, key: &[String]) -> io::Result<()> {
        let mut entries: Vec<(String, fs::DirEntry)> = fs::read_dir(directory)?
            .filter_map(Result::ok)
            .filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry)))
            .filter(|(name, _)| !name.ends_with(STORAGE_PARTIAL_FILE_SUFFIX))
            .collect();
        entries.sort_by(|(a, _), (b, _)| a.cmp(b));
        for (name, entry) in entries {
            if self.objects.len() >= STORAGE_LIST_PAGE_SIZE {
                return Ok(());
            }
            let mut components = key.to_vec();
            components.push(name);
            let text = components.join("/");
            let Some(child) = ObjectKey::parse(&text) else {
                continue;
            };
            let metadata = match entry.metadata() {
                Ok(metadata) => metadata,
                Err(_) => continue,
            };
            if metadata.is_dir() {
                let directory_prefix = format!("{text}/");
                let is_wanted = directory_prefix.starts_with(self.prefix)
                    || self.prefix.starts_with(&directory_prefix);
                let is_before = self.after.is_some_and(|after| {
                    child.cmp_by_component(after) == Ordering::Less
                        && !after.as_str().starts_with(&directory_prefix)
                });
                // A folder a delete removed since the read of its parent lists nothing.
                if is_wanted && !is_before {
                    match self.visit(&entry.path(), &components) {
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                        visited => visited?,
                    }
                }
            } else if metadata.is_file()
                && text.starts_with(self.prefix)
                && self
                    .after
                    .is_none_or(|after| child.cmp_by_component(after) == Ordering::Greater)
            {
                self.objects.push(ObjectInfo {
                    key: child,
                    size: metadata.len(),
                    stored_at: metadata.modified()?,
                });
            }
        }
        Ok(())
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
    use bytes::Bytes;

    use super::*;

    fn key(text: &str) -> ObjectKey {
        ObjectKey::parse(text).unwrap()
    }

    async fn put(storage: &DirectoryBackend, text: &str, contents: &[u8]) {
        storage
            .put(
                &key(text),
                ObjectBody::from_bytes(Bytes::copy_from_slice(contents)),
            )
            .await
            .unwrap();
    }

    async fn read(storage: &DirectoryBackend, text: &str, range: Option<ObjectRange>) -> Vec<u8> {
        let mut body = storage.get(&key(text), range).await.unwrap();
        let mut bytes = Vec::new();
        while let Some(chunk) = body.next_chunk().await {
            bytes.extend_from_slice(&chunk.unwrap());
        }
        bytes
    }

    async fn all_keys(storage: &DirectoryBackend, prefix: &str) -> Vec<String> {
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

    #[tokio::test]
    async fn an_object_round_trips_and_its_range_reads() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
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
    }

    #[tokio::test]
    async fn an_object_of_several_flush_steps_round_trips_and_leaves_no_temporary_file() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
        let size = STORAGE_FLUSH_STEP_BYTES * 2 + 12_345;
        let contents: Vec<u8> = (0..size).map(|n| (n % 251) as u8).collect();
        let body = ObjectBody::from_reader(std::io::Cursor::new(contents.clone()), size);
        storage.put(&key("big/x"), body).await.unwrap();
        assert_eq!(read(&storage, "big/x", None).await, contents);
        let names: Vec<_> = fs::read_dir(scratch.path().join("big"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["x"]);
    }

    #[tokio::test]
    async fn a_range_past_the_end_is_refused() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
        put(&storage, "a", b"0123").await;
        let error = storage
            .get(
                &key("a"),
                Some(ObjectRange {
                    start: 4,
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
    async fn a_missing_object_is_named_and_its_delete_passes() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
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
    }

    #[tokio::test]
    async fn a_put_replaces_the_object_and_leaves_no_partial_file() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
        put(&storage, "a/x", b"first").await;
        put(&storage, "a/x", b"second").await;
        assert_eq!(read(&storage, "a/x", None).await, b"second");
        let names: Vec<_> = fs::read_dir(scratch.path().join("a"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["x"]);
    }

    #[tokio::test]
    async fn a_short_body_leaves_the_old_object_whole() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
        put(&storage, "a/x", b"old").await;
        let short = ObjectBody::new(futures_stream(vec![Bytes::from_static(b"ne")]), 10);
        let error = storage.put(&key("a/x"), short).await.unwrap_err();
        assert!(matches!(error, StorageRequestError::Io(_)), "{error:?}");
        assert_eq!(read(&storage, "a/x", None).await, b"old");
        assert_eq!(all_keys(&storage, "").await, ["a/x"]);
    }

    #[tokio::test]
    async fn a_put_dropped_in_its_body_leaves_no_partial_file_and_no_folder() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
        let (reached, is_reached) = tokio::sync::oneshot::channel();
        let body = ObjectBody::new(
            StalledAfterFirst {
                first: Some(Bytes::from_static(b"part")),
                reached: Some(reached),
            },
            10,
        );
        let key = key("a/x");
        tokio::select! {
            result = storage.put(&key, body) => panic!("{result:?}"),
            _ = is_reached => {}
        }
        let names: Vec<_> = fs::read_dir(scratch.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert!(names.is_empty(), "{names:?}");
    }

    /// A body that yields one chunk, then says so on a channel and yields
    /// nothing more.
    struct StalledAfterFirst {
        first: Option<Bytes>,
        reached: Option<tokio::sync::oneshot::Sender<()>>,
    }

    impl futures_core::Stream for StalledAfterFirst {
        type Item = io::Result<Bytes>;

        fn poll_next(
            mut self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Self::Item>> {
            if let Some(first) = self.first.take() {
                return std::task::Poll::Ready(Some(Ok(first)));
            }
            if let Some(reached) = self.reached.take() {
                let _ = reached.send(());
            }
            std::task::Poll::Pending
        }
    }

    /// Returns every folder under a root, from the root, in name order.
    fn folders(root: &Path) -> Vec<String> {
        fn walk(root: &Path, folder: &Path, found: &mut Vec<String>) {
            for entry in fs::read_dir(folder).unwrap() {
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
    async fn a_delete_removes_the_folders_it_empties_up_to_the_root() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
        put(&storage, "acme/atlas/ab/cd/one", b"1").await;
        put(&storage, "acme/atlas/ab/ef/two", b"2").await;
        put(&storage, "_gluono/check/0000000000000001", b"x").await;
        storage
            .delete(&key("_gluono/check/0000000000000001"))
            .await
            .unwrap();
        storage.delete(&key("acme/atlas/ab/cd/one")).await.unwrap();
        assert_eq!(
            folders(scratch.path()),
            ["acme", "acme/atlas", "acme/atlas/ab", "acme/atlas/ab/ef"]
        );
        storage.delete(&key("acme/atlas/ab/ef/two")).await.unwrap();
        assert_eq!(folders(scratch.path()), Vec::<String>::new());
        assert!(scratch.path().is_dir());
        storage.delete(&key("acme/atlas/ab/ef/two")).await.unwrap();
        assert!(scratch.path().is_dir());
    }

    #[tokio::test]
    async fn a_move_to_the_trash_and_back_leaves_no_empty_folder() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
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
            folders(scratch.path()),
            ["acme", "acme/atlas", "acme/atlas/ab", "acme/atlas/ab/cd"]
        );
        storage.delete(&key("acme/atlas/ab/cd/abcd")).await.unwrap();
        assert_eq!(folders(scratch.path()), Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_failed_put_or_copy_leaves_no_folder_it_made() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
        put(&storage, "kept/x", b"x").await;
        let short = ObjectBody::new(futures_stream(vec![Bytes::from_static(b"ne")]), 10);
        assert!(storage.put(&key("new/deep/x"), short).await.is_err());
        assert_eq!(folders(scratch.path()), ["kept"]);
        fs::create_dir(scratch.path().join("kept/x.dir")).unwrap();
        let error = storage
            .copy(&key("kept/x.dir"), &key("other/y"))
            .await
            .unwrap_err();
        assert!(
            matches!(error, StorageRequestError::ObjectMissing { .. }),
            "{error:?}"
        );
        assert_eq!(folders(scratch.path()), ["kept", "kept/x.dir"]);
    }

    #[tokio::test]
    async fn a_put_creates_its_folder_again_when_a_delete_removed_it() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
        for n in 0..50 {
            let other = key(&format!("a/b/other-{n}"));
            let new = key(&format!("a/b/x-{n}"));
            put(&storage, other.as_str(), b"o").await;
            let (put, deleted) = tokio::join!(
                storage.put(&new, ObjectBody::from_bytes(Bytes::from_static(b"x"))),
                storage.delete(&other)
            );
            put.unwrap();
            deleted.unwrap();
            assert_eq!(read(&storage, &format!("a/b/x-{n}"), None).await, b"x");
        }
    }

    #[test]
    fn a_step_whose_folder_a_delete_removed_runs_again_after_each_system_s_error() {
        // The errors CI runners gave a folder's or a file's creation while a
        // delete removed the folder.
        let cases: [(&str, &[io::ErrorKind]); 5] = [
            ("Linux, the file", &[io::ErrorKind::NotFound]),
            ("each system, the folder", &[io::ErrorKind::AlreadyExists]),
            ("Windows, the file", &[io::ErrorKind::PermissionDenied]),
            ("macOS, the file", &[io::ErrorKind::InvalidInput]),
            (
                "macOS, the file then the folder",
                &[io::ErrorKind::InvalidInput, io::ErrorKind::InvalidInput],
            ),
        ];
        let mut wrong = Vec::new();
        for (case, errors) in cases {
            let scratch = tempfile::tempdir().unwrap();
            let folder = scratch.path().join("a/b");
            let mut errors = errors.iter();
            let created = in_new_folder(|| {
                fs::create_dir_all(&folder)?;
                if let Some(kind) = errors.next() {
                    // The delete beside the write removes the folder.
                    fs::remove_dir(&folder)?;
                    return Err(io::Error::from(*kind));
                }
                fs::File::create_new(folder.join("x.partial"))
            });
            if created.is_err() {
                wrong.push(format!("{case}: {created:?}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[tokio::test]
    async fn a_copy_writes_a_new_file_with_a_new_time() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
        put(&storage, "a/x", b"bytes").await;
        let old = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        fs::File::options()
            .write(true)
            .open(scratch.path().join("a/x"))
            .unwrap()
            .set_modified(old)
            .unwrap();
        storage
            .copy(&key("a/x"), &key("_gluono/trash/a/x"))
            .await
            .unwrap();
        assert_eq!(read(&storage, "_gluono/trash/a/x", None).await, b"bytes");
        let copied = storage.stat(&key("_gluono/trash/a/x")).await.unwrap();
        assert!(copied.stored_at > old);
        assert_eq!(storage.stat(&key("a/x")).await.unwrap().stored_at, old);
    }

    #[tokio::test]
    async fn a_list_pages_in_key_order_under_its_prefix() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
        let mut expected = Vec::new();
        for n in 0..2_500 {
            let text = format!("p/r/{:02x}/{n:05}", n % 7);
            fs::create_dir_all(scratch.path().join(format!("p/r/{:02x}", n % 7))).unwrap();
            fs::write(scratch.path().join(&text), b"").unwrap();
            expected.push(text);
        }
        put(&storage, "p/rest", b"x").await;
        put(&storage, "q/x", b"x").await;
        expected.sort_by(|a, b| key(a).cmp_by_component(&key(b)));
        let first = storage.list("p/r/", None).await.unwrap();
        assert_eq!(first.objects.len(), 1000);
        assert!(first.next.is_some());
        assert_eq!(all_keys(&storage, "p/r/").await, expected);
        assert_eq!(all_keys(&storage, "p/r").await.len(), 2_501);
        assert_eq!(all_keys(&storage, "p/r/03/0").await.len(), 357);
        assert_eq!(all_keys(&storage, "q").await, ["q/x"]);
        assert_eq!(all_keys(&storage, "none/").await, Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_prefix_that_steps_out_lists_nothing() {
        let scratch = tempfile::tempdir().unwrap();
        let inside = scratch.path().join("root");
        fs::create_dir_all(&inside).unwrap();
        fs::write(scratch.path().join("outside"), b"secret").unwrap();
        let storage = DirectoryBackend::new(&inside);
        for prefix in ["../", "../outside", "a/../../", "/"] {
            assert_eq!(
                all_keys(&storage, prefix).await,
                Vec::<String>::new(),
                "{prefix}"
            );
        }
    }

    #[tokio::test]
    async fn no_key_reaches_outside_the_root() {
        let scratch = tempfile::tempdir().unwrap();
        let inside = scratch.path().join("root");
        fs::create_dir_all(&inside).unwrap();
        let storage = DirectoryBackend::new(&inside);
        for text in [
            "../outside",
            "a/../../outside",
            "/etc/passwd",
            "..\\outside",
            "C:\\x",
        ] {
            assert!(ObjectKey::parse(text).is_none(), "{text}");
        }
        for text in ["a/b.", "a/b ", "a/NUL", "a/b|c"] {
            assert!(ObjectKey::parse(text).is_none(), "{text}");
        }
        put(&storage, "..a/b", b"x").await;
        assert!(inside.join("..a").join("b").is_file());
        assert_eq!(fs::read_dir(scratch.path()).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn a_missing_root_is_never_created() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(&scratch.path().join("not-mounted"));
        let error = storage.probe().await.unwrap_err();
        assert!(
            matches!(error, StorageRequestError::RootMissing { .. }),
            "{error:?}"
        );
        assert!(
            storage
                .put(
                    &key("a/b"),
                    ObjectBody::from_bytes(Bytes::from_static(b"x"))
                )
                .await
                .is_err()
        );
        assert!(storage.list("", None).await.is_err());
        assert!(!scratch.path().join("not-mounted").exists());
    }

    #[tokio::test]
    async fn no_signed_address_exists() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
        let error = storage
            .signed_address(SignedMethod::Get, &key("a"), Duration::from_secs(60))
            .unwrap_err();
        assert!(matches!(error, StorageRequestError::SigningUnsupported));
    }

    /// A stream of fixed chunks.
    fn futures_stream(
        chunks: Vec<Bytes>,
    ) -> impl futures_core::Stream<Item = io::Result<Bytes>> + Send {
        struct Chunks(Vec<Bytes>);
        impl futures_core::Stream for Chunks {
            type Item = io::Result<Bytes>;
            fn poll_next(
                mut self: std::pin::Pin<&mut Self>,
                _: &mut std::task::Context<'_>,
            ) -> std::task::Poll<Option<Self::Item>> {
                std::task::Poll::Ready((!self.0.is_empty()).then(|| Ok(self.0.remove(0))))
            }
        }
        Chunks(chunks)
    }
}
