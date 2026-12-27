//! The trash of a storage, and the only code that moves or deletes a stored
//! LFS object. A move copies the object to its other key, checks the copy's
//! size, then deletes the source, so a stop at any step leaves the object in
//! one place or in two. An object stays in the trash 30 days from the moment
//! it entered, the stored moment of its copy, and the purge then deletes it.
//! Emptying the trash deletes the objects of a listing at once. Before the
//! purge or the emptying deletes, each object a local clone of this machine
//! uses goes back to its key.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, SystemTime};

use crate::backends::{
    Backend, ObjectInfo, ObjectKey, Oid, RepositoryPrefix, list_every_object, object_key,
    trash_key, trash_list_prefix, trash_root_list_prefix,
};
use crate::constants::{
    STORAGE_OWN_DIR_NAME, STORAGE_TRASH_DIR_NAME, TIME_DAY_SECONDS, TRASH_DAYS,
    TRASH_MOVE_DELETE_ATTEMPTS, TRASH_MOVE_DELETE_PAUSE,
};
use crate::errors::{ObjectMoveError, Refusal, StorageRequestError};
use crate::lfs::LfsRepositoryCleanup;

/// Returns the moment an object that entered the trash at a moment is
/// deleted for good.
fn purge_moment(entered_at: SystemTime) -> SystemTime {
    entered_at + Duration::from_secs(TRASH_DAYS * TIME_DAY_SECONDS)
}

/// Returns the whole seconds since the Unix epoch of a moment. A list and a
/// stat of one S3 object give its moment in milliseconds and in seconds.
fn whole_seconds(moment: SystemTime) -> u64 {
    moment
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Returns the trash entry of a listed object, or `None` for a key that is
/// no trash key of the layout.
fn trash_entry_of(object: &ObjectInfo) -> Option<LfsTrashEntry> {
    let mut components = object.key.components();
    let (own, trash, account, repository, oid) = (
        components.next()?,
        components.next()?,
        components.next()?,
        components.next()?,
        components.next()?,
    );
    if own != STORAGE_OWN_DIR_NAME || trash != STORAGE_TRASH_DIR_NAME || components.next().is_some()
    {
        return None;
    }
    let prefix = RepositoryPrefix::new(account, repository)?;
    let oid = Oid::parse(oid)?;
    let is_trash_key = trash_key(&prefix, &oid) == object.key;
    is_trash_key.then_some(LfsTrashEntry {
        prefix,
        oid,
        size: object.size,
        entered_at: object.stored_at,
    })
}

/// The trash of a storage.
pub struct LfsTrash<'a> {
    backend: &'a dyn Backend,
}

impl<'a> LfsTrash<'a> {
    /// Returns the trash of the storage a backend reaches.
    pub fn new(backend: &'a dyn Backend) -> Self {
        Self { backend }
    }

    /// Moves each object of a repository's part of a plan into the trash, one
    /// after another, and returns each one's result in the plan's order. A
    /// failed object leaves the others to go on.
    pub async fn move_cleanup(
        &self,
        cleanup: &LfsRepositoryCleanup,
    ) -> Vec<(Oid, Result<LfsObjectMove, ObjectMoveError>)> {
        let mut results = Vec::with_capacity(cleanup.objects().len());
        for object in cleanup.objects() {
            let source = object_key(cleanup.prefix(), &object.oid);
            let target = trash_key(cleanup.prefix(), &object.oid);
            let moved = match self.move_object(&source, &target).await {
                Ok(Some(moved)) => Ok(moved),
                Ok(None) => Err(ObjectMoveError::Request {
                    step: "stat",
                    key: source.as_str().to_owned(),
                    source: StorageRequestError::ObjectMissing {
                        key: source.as_str().to_owned(),
                    },
                }),
                Err(error) => Err(error),
            };
            results.push((object.oid.clone(), moved));
        }
        results
    }

    /// Moves an object of a repository out of the trash, back to its key.
    /// Its stored moment is then the moment of the restore.
    ///
    /// # Errors
    ///
    /// * [`ObjectMoveError::Refused`] with the code `trash_object_missing`
    ///   when neither the trash nor the object's key has it.
    /// * [`ObjectMoveError::Request`] when a request failed at a step.
    /// * [`ObjectMoveError::CopyMismatch`] when the copy has another size.
    pub async fn restore(
        &self,
        prefix: &RepositoryPrefix,
        oid: &Oid,
    ) -> Result<LfsObjectMove, ObjectMoveError> {
        let source = trash_key(prefix, oid);
        let target = object_key(prefix, oid);
        self.move_object(&source, &target)
            .await?
            .ok_or_else(|| Refusal::trash_object_missing(oid.as_str()).into())
    }

    /// Returns the objects of a repository in the trash, in the order the
    /// storage lists them.
    ///
    /// # Errors
    ///
    /// Returns the [`StorageRequestError`] of a page of the list that failed.
    pub async fn entries(
        &self,
        prefix: &RepositoryPrefix,
    ) -> Result<Vec<LfsTrashEntry>, StorageRequestError> {
        let listing = list_every_object(self.backend, &trash_list_prefix(prefix)).await?;
        Ok(listing.iter().filter_map(trash_entry_of).collect())
    }

    /// Returns every object of the storage's trash, every prefix's, in the
    /// order the storage lists them. A key of the trash outside the layout
    /// is left out.
    ///
    /// # Errors
    ///
    /// Returns the [`StorageRequestError`] of a page of the list that failed.
    pub async fn listing(&self) -> Result<LfsTrashListing, StorageRequestError> {
        let listing = list_every_object(self.backend, &trash_root_list_prefix()).await?;
        Ok(LfsTrashListing {
            entries: listing.iter().filter_map(trash_entry_of).collect(),
        })
    }

    /// Moves each object of a listing of the trash that a local clone uses
    /// back to its key, then deletes for good each other object that
    /// entered the trash 30 days before a moment or earlier. Each such
    /// object is stated again before its delete, and one that entered again
    /// since stays. A prefix whose clone git failed to read keeps every
    /// object.
    ///
    /// # Arguments
    ///
    /// * `in_use` - The objects the local clones of this machine use.
    /// * `now` - The moment the 30 days are counted to.
    pub async fn purge(
        &self,
        listing: &LfsTrashListing,
        in_use: &LfsInUse,
        now: SystemTime,
    ) -> LfsPurgeReport {
        let mut report = LfsPurgeReport::default();
        for entry in &listing.entries {
            if !self.take_back(entry, in_use, &mut report).await {
                continue;
            }
            if !entry.is_past(now) {
                report.kept += 1;
                continue;
            }
            self.delete_entry(entry.clone(), &mut report, |info| {
                purge_moment(info.stored_at) <= now
            })
            .await;
        }
        report
    }

    /// Moves each object of a listing of the trash that a local clone uses
    /// back to its key, then deletes for good each other object of the
    /// listing. Each is stated again before its delete, and one whose
    /// stored moment differs from the listing's stays: it entered the trash
    /// again since. A prefix whose clone git failed to read keeps every
    /// object.
    ///
    /// # Arguments
    ///
    /// * `in_use` - The objects the local clones of this machine use.
    pub async fn empty(&self, listing: &LfsTrashListing, in_use: &LfsInUse) -> LfsPurgeReport {
        let mut report = LfsPurgeReport::default();
        for entry in &listing.entries {
            if !self.take_back(entry, in_use, &mut report).await {
                continue;
            }
            let listed_at = whole_seconds(entry.entered_at);
            self.delete_entry(entry.clone(), &mut report, |info| {
                whole_seconds(info.stored_at) == listed_at
            })
            .await;
        }
        report
    }

    /// Moves a trash entry a local clone uses back to its key. Returns
    /// whether the entry may still be deleted: `false` for an entry taken
    /// back, one whose move failed, and one of a prefix whose clone git
    /// failed to read.
    async fn take_back(
        &self,
        entry: &LfsTrashEntry,
        in_use: &LfsInUse,
        report: &mut LfsPurgeReport,
    ) -> bool {
        if in_use.unread.contains(entry.prefix.as_str()) {
            report.unread += 1;
            return false;
        }
        if !in_use.contains(&entry.prefix, &entry.oid) {
            return true;
        }
        match self.restore(&entry.prefix, &entry.oid).await {
            Ok(_) => report.taken_back.push(entry.clone()),
            Err(ObjectMoveError::Refused(_)) => {}
            Err(error) => report.take_back_failed.push((entry.clone(), error)),
        }
        false
    }

    /// Stats a trash entry's key again, and deletes the object when the
    /// stat passes a check. The result goes into a report: deleted, kept,
    /// or failed. An object already gone is in none of them.
    async fn delete_entry(
        &self,
        entry: LfsTrashEntry,
        report: &mut LfsPurgeReport,
        is_deletable: impl FnOnce(&ObjectInfo) -> bool,
    ) {
        let key = trash_key(&entry.prefix, &entry.oid);
        match self.backend.stat(&key).await {
            Ok(info) if is_deletable(&info) => match self.backend.delete(&key).await {
                Ok(()) => report.deleted.push(entry),
                Err(error) => report.failed.push((entry, error)),
            },
            Ok(_) => report.kept += 1,
            Err(StorageRequestError::ObjectMissing { .. }) => {}
            Err(error) => report.failed.push((entry, error)),
        }
    }

    /// Copies the object at a source key to a target key, checks the copy's
    /// size, then deletes the source. A source already gone with the target
    /// in place is a move done before, and `None` means neither is there.
    /// Another move of the same object at the same moment can take the
    /// source from under the copy or hold it against the delete. A failed
    /// copy whose source is gone with the target in place is that other
    /// move's success, and a delete is tried again until the source is gone.
    async fn move_object(
        &self,
        source: &ObjectKey,
        target: &ObjectKey,
    ) -> Result<Option<LfsObjectMove>, ObjectMoveError> {
        let failed_at = |step, key: &ObjectKey| {
            let key = key.as_str().to_owned();
            move |source| ObjectMoveError::Request { step, key, source }
        };
        let source_info = match self.backend.stat(source).await {
            Ok(info) => info,
            Err(StorageRequestError::ObjectMissing { .. }) => {
                return match self.backend.stat(target).await {
                    Ok(_) => Ok(Some(LfsObjectMove::AlreadyMoved)),
                    Err(StorageRequestError::ObjectMissing { .. }) => Ok(None),
                    Err(error) => Err(failed_at("stat", target)(error)),
                };
            }
            Err(error) => return Err(failed_at("stat", source)(error)),
        };
        if let Err(error) = self.backend.copy(source, target).await {
            if self.is_moved(source, target, source_info.size).await {
                return Ok(Some(LfsObjectMove::AlreadyMoved));
            }
            return Err(failed_at("copy", target)(error));
        }
        let copy = self
            .backend
            .stat(target)
            .await
            .map_err(failed_at("check", target))?;
        if copy.size != source_info.size {
            return Err(ObjectMoveError::CopyMismatch {
                key: target.as_str().to_owned(),
                expected: source_info.size,
                found: copy.size,
            });
        }
        let mut attempt = 1;
        loop {
            match self.backend.delete(source).await {
                Ok(()) => break,
                Err(_) if self.is_gone(source).await => break,
                Err(_) if attempt < TRASH_MOVE_DELETE_ATTEMPTS => {
                    attempt += 1;
                    tokio::time::sleep(TRASH_MOVE_DELETE_PAUSE).await;
                }
                Err(error) => return Err(failed_at("delete", source)(error)),
            }
        }
        Ok(Some(LfsObjectMove::Moved {
            size: source_info.size,
        }))
    }

    /// Returns whether a move of an object is done: its source is gone and
    /// its target holds the source's size.
    async fn is_moved(&self, source: &ObjectKey, target: &ObjectKey, size: u64) -> bool {
        self.is_gone(source).await
            && self
                .backend
                .stat(target)
                .await
                .is_ok_and(|info| info.size == size)
    }

    /// Returns whether a stat finds no object at a key.
    async fn is_gone(&self, key: &ObjectKey) -> bool {
        matches!(
            self.backend.stat(key).await,
            Err(StorageRequestError::ObjectMissing { .. })
        )
    }
}

/// What a move into the trash or out of it did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LfsObjectMove {
    /// The object was copied, checked and its source deleted.
    Moved {
        /// The object's size in bytes.
        size: u64,
    },
    /// The source was gone and the target in place, from a move before.
    AlreadyMoved,
}

/// An object in the trash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsTrashEntry {
    /// The repository's prefix.
    pub prefix: RepositoryPrefix,
    /// The object's oid.
    pub oid: Oid,
    /// The object's size in bytes.
    pub size: u64,
    /// The moment it entered the trash.
    pub entered_at: SystemTime,
}

impl LfsTrashEntry {
    /// Returns the moment the purge deletes the object for good.
    pub fn purge_at(&self) -> SystemTime {
        purge_moment(self.entered_at)
    }

    /// Returns whether the object's 30 days are over at a moment.
    pub fn is_past(&self, now: SystemTime) -> bool {
        self.purge_at() <= now
    }
}

/// The objects of a storage's trash as one list read them. Only
/// [`LfsTrash::listing`] builds one, and [`LfsTrash::empty`] deletes no
/// other object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsTrashListing {
    entries: Vec<LfsTrashEntry>,
}

impl LfsTrashListing {
    /// Returns the objects, in the order the storage listed them.
    pub fn entries(&self) -> &[LfsTrashEntry] {
        &self.entries
    }

    /// Returns the bytes of the objects.
    pub fn bytes(&self) -> u64 {
        self.entries.iter().map(|entry| entry.size).sum()
    }
}

/// The objects the local clones of this machine use, by prefix: what the
/// trash moves back before it deletes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LfsInUse {
    by_prefix: BTreeMap<String, BTreeSet<Oid>>,
    unread: BTreeSet<String>,
}

impl LfsInUse {
    /// Adds the objects a local clone of a prefix uses.
    pub fn add(&mut self, prefix: &RepositoryPrefix, oids: BTreeSet<Oid>) {
        self.by_prefix
            .entry(prefix.as_str().to_owned())
            .or_default()
            .extend(oids);
    }

    /// Records a prefix with a local clone git failed to read. The trash
    /// then deletes none of its objects.
    pub fn add_unread(&mut self, prefix: &RepositoryPrefix) {
        self.unread.insert(prefix.as_str().to_owned());
    }

    /// Returns whether a local clone of a prefix uses an object.
    pub fn contains(&self, prefix: &RepositoryPrefix, oid: &Oid) -> bool {
        self.by_prefix
            .get(prefix.as_str())
            .is_some_and(|oids| oids.contains(oid))
    }
}

/// What a purge or the emptying of the trash did.
#[derive(Debug, Default)]
pub struct LfsPurgeReport {
    /// The objects moved back to their keys, since a local clone uses them.
    pub taken_back: Vec<LfsTrashEntry>,
    /// The objects deleted for good.
    pub deleted: Vec<LfsTrashEntry>,
    /// The objects whose delete failed, each with its error.
    pub failed: Vec<(LfsTrashEntry, StorageRequestError)>,
    /// The objects a local clone uses whose move back failed, each with its
    /// error. None of them is deleted.
    pub take_back_failed: Vec<(LfsTrashEntry, ObjectMoveError)>,
    /// The number of objects kept: their 30 days are not over, or they
    /// entered the trash again after the listing.
    pub kept: usize,
    /// The number of objects kept since git failed to read a local clone of
    /// their prefix.
    pub unread: usize,
}

impl LfsPurgeReport {
    /// Returns the number of objects a request failed for, a delete or a
    /// move back.
    pub fn failure_count(&self) -> usize {
        self.failed.len() + self.take_back_failed.len()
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
    use std::sync::Mutex;

    use bytes::Bytes;

    use super::*;
    use crate::backends::{
        BackendFuture, DirectoryBackend, ListPosition, ObjectBody, ObjectListPage, ObjectRange,
        SignedMethod,
    };
    use crate::lfs::{LfsCleanupInput, LfsCleanupPlan, LfsObjectUse, LfsUsage};

    const DAY: u64 = 86_400;

    fn oid(n: u8) -> Oid {
        Oid::parse(&format!("{n:064x}")).unwrap()
    }

    fn prefix() -> RepositoryPrefix {
        RepositoryPrefix::new("acme", "atlas").unwrap()
    }

    fn days(count: u64) -> Duration {
        Duration::from_secs(count * DAY)
    }

    async fn put(backend: &dyn Backend, key: &ObjectKey, size: usize) {
        backend
            .put(key, ObjectBody::from_bytes(Bytes::from(vec![7_u8; size])))
            .await
            .unwrap();
    }

    /// Returns every key and size of a storage, in key order.
    async fn listing(backend: &dyn Backend) -> Vec<(String, u64)> {
        let mut all: Vec<(String, u64)> = list_every_object(backend, "")
            .await
            .unwrap()
            .into_iter()
            .map(|object| (object.key.as_str().to_owned(), object.size))
            .collect();
        all.sort();
        all
    }

    /// Returns a plan that moves the objects of the numbers, as obsolete
    /// objects listed 8 days after now.
    async fn plan_of(backend: &dyn Backend, numbers: &[u8]) -> LfsCleanupPlan {
        let prefix = prefix();
        let objects = list_every_object(backend, &format!("{}/", prefix.as_str()))
            .await
            .unwrap();
        let usage = LfsUsage {
            obsolete: numbers
                .iter()
                .map(|n| (oid(*n), LfsObjectUse::default()))
                .collect(),
            ..LfsUsage::default()
        };
        let input = LfsCleanupInput {
            prefix: &prefix,
            listing: &objects,
            usage: &usage,
        };
        LfsCleanupPlan::new(&[input])
    }

    /// Lists the trash and purges it at a moment.
    async fn purge_at(trash: &LfsTrash<'_>, in_use: &LfsInUse, now: SystemTime) -> LfsPurgeReport {
        let listing = trash.listing().await.unwrap();
        trash.purge(&listing, in_use, now).await
    }

    async fn clean(backend: &dyn Backend, numbers: &[u8]) -> Vec<Result<LfsObjectMove, String>> {
        let plan = plan_of(backend, numbers).await;
        let trash = LfsTrash::new(backend);
        let mut results = Vec::new();
        for cleanup in plan.repositories() {
            for (_, result) in trash.move_cleanup(cleanup).await {
                results.push(result.map_err(|error| error.to_string()));
            }
        }
        results
    }

    #[tokio::test]
    async fn a_clean_moves_to_the_trash_and_a_restore_brings_back_the_same_listing() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
        for (n, size) in [(1, 10), (2, 20), (3, 30)] {
            put(&storage, &object_key(&prefix(), &oid(n)), size).await;
        }
        put(&storage, &ObjectKey::parse("other/repo/x").unwrap(), 5).await;
        let before = listing(&storage).await;
        let started = SystemTime::now();
        let results = clean(&storage, &[1, 3]).await;
        assert_eq!(
            results,
            [
                Ok(LfsObjectMove::Moved { size: 10 }),
                Ok(LfsObjectMove::Moved { size: 30 })
            ]
        );
        let after = listing(&storage).await;
        assert!(after.contains(&(trash_key(&prefix(), &oid(1)).as_str().to_owned(), 10)));
        assert!(
            !after
                .iter()
                .any(|(key, _)| key == object_key(&prefix(), &oid(1)).as_str())
        );
        assert_eq!(after.len(), before.len());
        let trash = LfsTrash::new(&storage);
        let entries = trash.entries(&prefix()).await.unwrap();
        assert_eq!(entries.len(), 2);
        assert!(
            entries
                .iter()
                .all(|entry| entry.entered_at + Duration::from_secs(5) >= started)
        );
        for n in [1, 3] {
            assert!(matches!(
                trash.restore(&prefix(), &oid(n)).await.unwrap(),
                LfsObjectMove::Moved { .. }
            ));
        }
        assert_eq!(listing(&storage).await, before);
        assert_eq!(
            trash.restore(&prefix(), &oid(1)).await.unwrap(),
            LfsObjectMove::AlreadyMoved
        );
        let missing = trash.restore(&prefix(), &oid(9)).await.unwrap_err();
        assert!(
            matches!(&missing, ObjectMoveError::Refused(refusal) if refusal.code().as_str() == "trash_object_missing"),
            "{missing:?}"
        );
    }

    #[tokio::test]
    async fn the_purge_keeps_an_object_29_days_and_deletes_it_at_30() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
        put(&storage, &object_key(&prefix(), &oid(1)), 10).await;
        put(&storage, &object_key(&prefix(), &oid(2)), 20).await;
        clean(&storage, &[1]).await;
        let stray = ObjectKey::parse("_gluono/trash/notes.txt").unwrap();
        put(&storage, &stray, 3).await;
        let check = ObjectKey::parse("_gluono/check/0000000000000001").unwrap();
        put(&storage, &check, 2).await;
        let entered_at = LfsTrash::new(&storage).entries(&prefix()).await.unwrap()[0].entered_at;
        let trash = LfsTrash::new(&storage);
        let report = purge_at(&trash, &LfsInUse::default(), entered_at + days(29)).await;
        assert!(report.deleted.is_empty());
        assert_eq!(report.kept, 1);
        assert_eq!(trash.entries(&prefix()).await.unwrap().len(), 1);
        let report = purge_at(&trash, &LfsInUse::default(), entered_at + days(30)).await;
        assert_eq!(report.deleted.len(), 1);
        assert_eq!(report.deleted[0].oid, oid(1));
        assert!(report.failed.is_empty());
        let left = listing(&storage).await;
        assert_eq!(
            left,
            [
                ("_gluono/check/0000000000000001".to_owned(), 2),
                ("_gluono/trash/notes.txt".to_owned(), 3),
                (object_key(&prefix(), &oid(2)).as_str().to_owned(), 20)
            ]
        );
        let again = purge_at(&trash, &LfsInUse::default(), entered_at + days(31)).await;
        assert!(again.deleted.is_empty() && again.failed.is_empty());
    }

    #[tokio::test]
    async fn the_purge_takes_back_what_a_local_tip_uses_and_deletes_the_rest_at_30_days() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
        for (n, size) in [(1, 10), (2, 20), (3, 30)] {
            put(&storage, &object_key(&prefix(), &oid(n)), size).await;
        }
        clean(&storage, &[1, 2, 3]).await;
        let entries = LfsTrash::new(&storage).entries(&prefix()).await.unwrap();
        let first_in = entries.iter().map(|entry| entry.entered_at).min().unwrap();
        let last_in = entries.iter().map(|entry| entry.entered_at).max().unwrap();
        let mut in_use = LfsInUse::default();
        in_use.add(&prefix(), [oid(2), oid(9)].into());
        let trash = LfsTrash::new(&storage);
        let report = purge_at(&trash, &in_use, first_in + days(29)).await;
        assert_eq!(report.taken_back.len(), 1);
        assert_eq!(report.taken_back[0].oid, oid(2));
        assert!(report.deleted.is_empty());
        assert_eq!(report.kept, 2);
        assert_eq!(
            storage
                .stat(&object_key(&prefix(), &oid(2)))
                .await
                .unwrap()
                .size,
            20
        );
        let report = purge_at(&trash, &in_use, last_in + days(30)).await;
        let mut deleted: Vec<Oid> = report.deleted.iter().map(|e| e.oid.clone()).collect();
        deleted.sort();
        assert_eq!(deleted, [oid(1), oid(3)]);
        assert!(report.taken_back.is_empty());
        assert_eq!(
            listing(&storage).await,
            [(object_key(&prefix(), &oid(2)).as_str().to_owned(), 20)]
        );
    }

    #[tokio::test]
    async fn a_prefix_whose_clone_git_cannot_read_keeps_its_whole_trash() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
        put(&storage, &object_key(&prefix(), &oid(1)), 10).await;
        clean(&storage, &[1]).await;
        let mut in_use = LfsInUse::default();
        in_use.add_unread(&prefix());
        let trash = LfsTrash::new(&storage);
        let listing = trash.listing().await.unwrap();
        let report = trash.empty(&listing, &in_use).await;
        assert!(report.deleted.is_empty());
        assert_eq!(report.unread, 1);
        let report = purge_at(&trash, &in_use, SystemTime::now() + days(40)).await;
        assert!(report.deleted.is_empty());
        assert_eq!(trash.entries(&prefix()).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn emptying_takes_back_what_a_local_tip_uses_and_deletes_the_others() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
        for (n, size) in [(1, 10), (2, 20), (3, 30)] {
            put(&storage, &object_key(&prefix(), &oid(n)), size).await;
        }
        clean(&storage, &[1, 2, 3]).await;
        let mut in_use = LfsInUse::default();
        in_use.add(&prefix(), [oid(3)].into());
        let trash = LfsTrash::new(&storage);
        let listing = trash.listing().await.unwrap();
        let report = trash.empty(&listing, &in_use).await;
        assert_eq!(report.taken_back.len(), 1);
        assert_eq!(report.taken_back[0].oid, oid(3));
        let mut deleted: Vec<Oid> = report.deleted.iter().map(|e| e.oid.clone()).collect();
        deleted.sort();
        assert_eq!(deleted, [oid(1), oid(2)]);
        assert_eq!(report.failure_count(), 0);
        assert_eq!(
            listing_of(&storage).await,
            [object_key(&prefix(), &oid(3)).as_str().to_owned()]
        );
    }

    #[tokio::test]
    async fn an_object_moved_again_since_the_purge_listed_it_stays() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
        put(&storage, &trash_key(&prefix(), &oid(1)), 10).await;
        let entry = ObjectInfo {
            key: trash_key(&prefix(), &oid(1)),
            size: 10,
            stored_at: SystemTime::now() - days(40),
        };
        assert!(trash_entry_of(&entry).unwrap().is_past(SystemTime::now()));
        // The file's own stored moment is now, so the second look keeps it.
        let listed = ListedAs {
            inner: storage,
            listing: vec![entry],
        };
        let report = purge_at(
            &LfsTrash::new(&listed),
            &LfsInUse::default(),
            SystemTime::now(),
        )
        .await;
        assert!(report.deleted.is_empty());
        assert_eq!(report.kept, 1);
    }

    #[tokio::test]
    async fn emptying_deletes_the_listed_objects_alone_and_keeps_one_that_entered_again() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
        let other = RepositoryPrefix::new("acme", "tide").unwrap();
        for n in [1, 2, 3] {
            put(&storage, &object_key(&prefix(), &oid(n)), 10).await;
        }
        put(&storage, &object_key(&other, &oid(4)), 40).await;
        clean(&storage, &[1, 2, 3]).await;
        put(&storage, &trash_key(&other, &oid(4)), 40).await;
        let strays = [
            "_gluono/trash/notes.txt",
            "_gluono/trash/acme/atlas/notes.txt",
            "_gluono/trash/acme/atlas/00/01/0000000000000000000000000000000000000000000000000000000000000001",
            "_gluono/trash/_gluono/atlas/0000000000000000000000000000000000000000000000000000000000000001",
            "_gluono/check/0123456789abcdef",
            "_trash/acme/atlas/0000000000000000000000000000000000000000000000000000000000000001",
            "acme/atlas/0000000000000000000000000000000000000000000000000000000000000002",
        ];
        for stray in strays {
            put(&storage, &ObjectKey::parse(stray).unwrap(), 3).await;
        }
        let trash = LfsTrash::new(&storage);
        let listing = trash.listing().await.unwrap();
        let mut listed: Vec<(String, Oid)> = listing
            .entries()
            .iter()
            .map(|entry| (entry.prefix.as_str().to_owned(), entry.oid.clone()))
            .collect();
        listed.sort();
        assert_eq!(
            listed,
            [
                ("acme/atlas".to_owned(), oid(1)),
                ("acme/atlas".to_owned(), oid(2)),
                ("acme/atlas".to_owned(), oid(3)),
                ("acme/tide".to_owned(), oid(4)),
            ]
        );
        assert_eq!(listing.bytes(), 70);
        // Number 2 enters the trash again after the listing, number 3 leaves
        // it, and number 5 enters it for the first time.
        let again = trash_key(&prefix(), &oid(2));
        let file = scratch.path().join(again.as_str());
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(SystemTime::now() + days(1))
            .unwrap();
        assert!(matches!(
            trash.restore(&prefix(), &oid(3)).await.unwrap(),
            LfsObjectMove::Moved { .. }
        ));
        put(&storage, &trash_key(&prefix(), &oid(5)), 50).await;
        let report = trash.empty(&listing, &LfsInUse::default()).await;
        let mut deleted: Vec<Oid> = report
            .deleted
            .iter()
            .map(|entry| entry.oid.clone())
            .collect();
        deleted.sort();
        assert_eq!(deleted, [oid(1), oid(4)]);
        assert_eq!(report.kept, 1);
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        let mut left: Vec<String> = listing_of(&storage).await;
        left.sort();
        let mut expected: Vec<String> = strays.iter().map(|stray| (*stray).to_owned()).collect();
        expected.extend([
            trash_key(&prefix(), &oid(2)).as_str().to_owned(),
            trash_key(&prefix(), &oid(5)).as_str().to_owned(),
            object_key(&prefix(), &oid(3)).as_str().to_owned(),
            object_key(&other, &oid(4)).as_str().to_owned(),
        ]);
        expected.sort();
        assert_eq!(left, expected);
    }

    #[tokio::test]
    async fn a_clean_and_an_emptying_leave_keys_outside_the_layout_as_they_are() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = DirectoryBackend::new(scratch.path());
        let foreign = ["_gluono/future/x", "other/y"];
        for key in foreign {
            put(&storage, &ObjectKey::parse(key).unwrap(), 3).await;
        }
        for n in [1, 2] {
            put(&storage, &object_key(&prefix(), &oid(n)), 10).await;
        }
        clean(&storage, &[1, 2]).await;
        let trash = LfsTrash::new(&storage);
        let listing = trash.listing().await.unwrap();
        assert_eq!(listing.entries().len(), 2);
        let report = trash.empty(&listing, &LfsInUse::default()).await;
        assert_eq!(report.deleted.len(), 2);
        assert_eq!(listing_of(&storage).await, foreign);
        for key in foreign {
            assert_eq!(std::fs::read(scratch.path().join(key)).unwrap().len(), 3);
        }
    }

    /// Returns every key of a storage.
    async fn listing_of(backend: &dyn Backend) -> Vec<String> {
        listing(backend)
            .await
            .into_iter()
            .map(|(key, _)| key)
            .collect()
    }

    #[tokio::test]
    async fn a_move_stopped_after_the_copy_or_the_check_runs_again_without_loss_or_double() {
        for fault in [Fault::Check, Fault::Delete] {
            let scratch = tempfile::tempdir().unwrap();
            let storage = Faulty::new(scratch.path(), fault);
            put(&storage, &object_key(&prefix(), &oid(1)), 10).await;
            let results = clean(&storage, &[1]).await;
            assert!(results[0].is_err(), "{fault:?}: {results:?}");
            let stopped = listing(&storage).await;
            assert_eq!(
                stopped,
                [
                    (trash_key(&prefix(), &oid(1)).as_str().to_owned(), 10),
                    (object_key(&prefix(), &oid(1)).as_str().to_owned(), 10),
                ],
                "{fault:?}"
            );
            storage.heal();
            assert_eq!(
                clean(&storage, &[1]).await,
                [Ok(LfsObjectMove::Moved { size: 10 })],
                "{fault:?}"
            );
            assert_eq!(
                listing(&storage).await,
                [(trash_key(&prefix(), &oid(1)).as_str().to_owned(), 10)],
                "{fault:?}"
            );
            assert!(clean(&storage, &[1]).await.is_empty(), "{fault:?}");
        }
    }

    #[tokio::test]
    async fn a_failed_copy_or_a_short_copy_leaves_the_source() {
        for fault in [Fault::Copy, Fault::ShortCopy] {
            let scratch = tempfile::tempdir().unwrap();
            let storage = Faulty::new(scratch.path(), fault);
            put(&storage, &object_key(&prefix(), &oid(1)), 10).await;
            let results = clean(&storage, &[1]).await;
            assert!(results[0].is_err(), "{fault:?}");
            assert!(
                listing(&storage)
                    .await
                    .contains(&(object_key(&prefix(), &oid(1)).as_str().to_owned(), 10)),
                "{fault:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_restore_another_move_finishes_first_ends_with_the_object_at_its_key_once() {
        let mut wrong = Vec::new();
        for fault in [
            Fault::CopyRacedOnDirectory,
            Fault::CopyRacedOnS3,
            Fault::DeleteHeld,
            Fault::DeleteHeldOnSftp,
            Fault::DeleteRaced,
        ] {
            let scratch = tempfile::tempdir().unwrap();
            let storage = Faulty::new(scratch.path(), Fault::None);
            put(&storage, &object_key(&prefix(), &oid(1)), 10).await;
            clean(&storage, &[1]).await;
            storage.set(fault);
            let restored = LfsTrash::new(&storage).restore(&prefix(), &oid(1)).await;
            let left = listing(&storage).await;
            let once = [(object_key(&prefix(), &oid(1)).as_str().to_owned(), 10)];
            if restored.is_err() || left != once {
                wrong.push(format!("{fault:?}: {restored:?} {left:?}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[tokio::test]
    async fn a_restore_stopped_after_the_copy_runs_again_without_loss_or_double() {
        let scratch = tempfile::tempdir().unwrap();
        let storage = Faulty::new(scratch.path(), Fault::None);
        put(&storage, &object_key(&prefix(), &oid(1)), 10).await;
        clean(&storage, &[1]).await;
        storage.set(Fault::Delete);
        assert!(
            LfsTrash::new(&storage)
                .restore(&prefix(), &oid(1))
                .await
                .is_err()
        );
        storage.heal();
        assert!(matches!(
            LfsTrash::new(&storage).restore(&prefix(), &oid(1)).await,
            Ok(LfsObjectMove::Moved { size: 10 })
        ));
        assert_eq!(
            listing(&storage).await,
            [(object_key(&prefix(), &oid(1)).as_str().to_owned(), 10)]
        );
    }

    /// Fails on a call to a storage's delete or copy in any Rust file of the
    /// crate, outside its tests, but `lfs/trash.rs` and `backends/backend.rs`.
    /// The second deletes the object `storage add` checks a storage with.
    #[test]
    fn no_other_file_deletes_or_copies_a_stored_object() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect_rust_files(&source, &mut files);
        assert!(files.len() > 20, "{files:?}");
        let mut callers = Vec::new();
        for file in files {
            let relative = file
                .strip_prefix(&source)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/");
            if relative == "lfs/trash.rs" || relative == "backends/backend.rs" {
                continue;
            }
            let text = std::fs::read_to_string(&file).unwrap();
            let code = text.split("#[cfg(test)]").next().unwrap();
            let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
            for call in [".delete(", ".copy(", "Backend::delete", "Backend::copy"] {
                if compact.contains(call) {
                    callers.push(format!("{relative}: {call}"));
                }
            }
        }
        assert!(callers.is_empty(), "{callers:?}");
    }

    fn collect_rust_files(directory: &Path, files: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect_rust_files(&path, files);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                files.push(path);
            }
        }
    }

    /// The step a [`Faulty`] storage fails.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Fault {
        None,
        /// The copy fails before it writes.
        Copy,
        /// The copy writes one byte less.
        ShortCopy,
        /// The stat of a trash key fails, after the copy.
        Check,
        /// The delete fails, after the check.
        Delete,
        /// Another move of the object copies and deletes the source while
        /// this copy reads it, and the copy fails as the directory kind's
        /// does: an error of the file system.
        CopyRacedOnDirectory,
        /// The same, and the copy fails as the S3 kind's does with a 404 of
        /// `NoSuchKey`, and the SFTP kind's with a source it cannot open:
        /// the object missing.
        CopyRacedOnS3,
        /// Another move of the object still reads the source, and one delete
        /// is refused as Windows refuses it.
        DeleteHeld,
        /// The same, and the delete is refused as the SFTP kind refuses it on
        /// Windows' OpenSSH server: a status of `SSH_FX_PERMISSION_DENIED`.
        DeleteHeldOnSftp,
        /// Another move deletes the source while this delete is refused.
        DeleteRaced,
    }

    /// A directory storage that fails one step of a move.
    struct Faulty {
        inner: DirectoryBackend,
        fault: Mutex<Fault>,
    }

    impl Faulty {
        fn new(root: &Path, fault: Fault) -> Self {
            Self {
                inner: DirectoryBackend::new(root),
                fault: Mutex::new(fault),
            }
        }

        fn set(&self, fault: Fault) {
            *self.fault.lock().unwrap() = fault;
        }

        fn heal(&self) {
            self.set(Fault::None);
        }

        fn fault(&self) -> Fault {
            *self.fault.lock().unwrap()
        }
    }

    fn injected() -> StorageRequestError {
        StorageRequestError::Io(std::io::Error::other("injected"))
    }

    /// The error Windows gives a delete of a file another handle reads.
    fn refused() -> StorageRequestError {
        StorageRequestError::Io(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
    }

    impl Backend for Faulty {
        fn put<'a>(&'a self, key: &'a ObjectKey, body: ObjectBody) -> BackendFuture<'a, ()> {
            self.inner.put(key, body)
        }

        fn get<'a>(
            &'a self,
            key: &'a ObjectKey,
            range: Option<ObjectRange>,
        ) -> BackendFuture<'a, ObjectBody> {
            self.inner.get(key, range)
        }

        fn stat<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ObjectInfo> {
            let is_trash = key.as_str().starts_with("_gluono/trash/");
            Box::pin(async move {
                let info = self.inner.stat(key).await?;
                if self.fault() == Fault::Check && is_trash {
                    return Err(injected());
                }
                Ok(info)
            })
        }

        fn list<'a>(
            &'a self,
            prefix: &'a str,
            position: Option<&'a ListPosition>,
        ) -> BackendFuture<'a, ObjectListPage> {
            self.inner.list(prefix, position)
        }

        fn delete<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ()> {
            Box::pin(async move {
                match self.fault() {
                    Fault::Delete => Err(injected()),
                    Fault::DeleteHeld => {
                        self.heal();
                        Err(refused())
                    }
                    Fault::DeleteHeldOnSftp => {
                        self.heal();
                        Err(StorageRequestError::SftpStatus {
                            code: crate::constants::SFTP_STATUS_PERMISSION_DENIED,
                            name: "SSH_FX_PERMISSION_DENIED",
                            message: "Permission denied".to_owned(),
                        })
                    }
                    Fault::DeleteRaced => {
                        self.heal();
                        self.inner.delete(key).await?;
                        Err(refused())
                    }
                    _ => self.inner.delete(key).await,
                }
            })
        }

        fn copy<'a>(
            &'a self,
            source: &'a ObjectKey,
            target: &'a ObjectKey,
        ) -> BackendFuture<'a, ()> {
            Box::pin(async move {
                match self.fault() {
                    Fault::Copy => Err(injected()),
                    Fault::CopyRacedOnDirectory | Fault::CopyRacedOnS3 => {
                        let fault = self.fault();
                        self.heal();
                        self.inner.copy(source, target).await?;
                        self.inner.delete(source).await?;
                        Err(match fault {
                            Fault::CopyRacedOnS3 => StorageRequestError::ObjectMissing {
                                key: target.as_str().to_owned(),
                            },
                            _ => std::io::Error::from(std::io::ErrorKind::NotFound).into(),
                        })
                    }
                    Fault::ShortCopy => {
                        let size = self.inner.stat(source).await?.size;
                        let short = usize::try_from(size - 1).unwrap();
                        put(&self.inner, target, short).await;
                        Ok(())
                    }
                    _ => self.inner.copy(source, target).await,
                }
            })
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

    /// A directory storage whose list returns a listing of the test's own.
    struct ListedAs {
        inner: DirectoryBackend,
        listing: Vec<ObjectInfo>,
    }

    impl Backend for ListedAs {
        fn put<'a>(&'a self, key: &'a ObjectKey, body: ObjectBody) -> BackendFuture<'a, ()> {
            self.inner.put(key, body)
        }

        fn get<'a>(
            &'a self,
            key: &'a ObjectKey,
            range: Option<ObjectRange>,
        ) -> BackendFuture<'a, ObjectBody> {
            self.inner.get(key, range)
        }

        fn stat<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ObjectInfo> {
            self.inner.stat(key)
        }

        fn list<'a>(
            &'a self,
            _prefix: &'a str,
            _position: Option<&'a ListPosition>,
        ) -> BackendFuture<'a, ObjectListPage> {
            let objects = self.listing.clone();
            Box::pin(async move {
                Ok(ObjectListPage {
                    objects,
                    next: None,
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
}
