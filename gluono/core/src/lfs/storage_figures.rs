//! The figures the window shows of a storage: its size, its objects and its
//! trash, and for each prefix the bytes in use, obsolete and in the trash,
//! by file. A pure function of the storage's listing and of the sets of each
//! local clone. A prefix with no local clone gets its totals alone.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::backends::{ObjectInfo, Oid, RepositoryPrefix, oid_of_key, trash_key};
use crate::constants::{STORAGE_OWN_DIR_NAME, STORAGE_TRASH_DIR_NAME};
use crate::lfs::LfsUsage;

/// Returns the prefix and the oid of a listed key of the layout, and whether
/// it is in the trash, or `None` for any other key.
fn layout_place(object: &ObjectInfo) -> Option<(RepositoryPrefix, Oid, bool)> {
    let mut components = object.key.components();
    let first = components.next()?;
    let (account, repository, is_trash) = if first == STORAGE_OWN_DIR_NAME {
        if components.next()? != STORAGE_TRASH_DIR_NAME {
            return None;
        }
        (components.next()?, components.next()?, true)
    } else {
        (first, components.next()?, false)
    };
    let prefix = RepositoryPrefix::new(account, repository)?;
    let oid = oid_of_key(&prefix, &object.key)?;
    let is_place = (trash_key(&prefix, &oid) == object.key) == is_trash;
    is_place.then_some((prefix, oid, is_trash))
}

/// A local clone's part of a storage's figures.
#[derive(Debug, Clone, Copy)]
pub struct LfsLocalRepository<'a> {
    /// The repository's prefix in the storage.
    pub prefix: &'a RepositoryPrefix,
    /// The sets of the clone.
    pub usage: &'a LfsUsage,
    /// The tracked pattern of each path of the sets that has one, as
    /// [`crate::lfs::patterns_of_paths`] gives it, by its label.
    pub patterns: &'a BTreeMap<String, String>,
}

/// A storage's figures.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LfsStorageFigures {
    /// The bytes of every object at a key of the layout, the trash's among
    /// them.
    pub size: u64,
    /// The number of objects at a key of the layout, the trash's among them.
    pub objects: u64,
    /// The bytes in the trash.
    pub trash: u64,
    /// Each prefix with an object or a trash entry, in prefix order.
    pub prefixes: Vec<LfsPrefixFigures>,
}

impl LfsStorageFigures {
    /// Returns the figures of a storage.
    ///
    /// # Arguments
    ///
    /// * `listing` - Every object of the storage, in any order.
    /// * `local` - The local clones of this machine with their prefix in
    ///   the storage. Two clones of one prefix are joined: an object in use
    ///   in either is in use.
    pub fn new(listing: &[ObjectInfo], local: &[LfsLocalRepository<'_>]) -> Self {
        let mut figures = Self::default();
        let mut by_prefix: BTreeMap<String, PrefixListing> = BTreeMap::new();
        for object in listing {
            let Some((prefix, oid, is_trash)) = layout_place(object) else {
                continue;
            };
            figures.size += object.size;
            figures.objects += 1;
            let place = by_prefix.entry(prefix.as_str().to_owned()).or_default();
            if is_trash {
                figures.trash += object.size;
                place.trash += object.size;
            } else {
                place.stored.insert(oid, object.size);
            }
        }
        figures.prefixes = by_prefix
            .into_iter()
            .map(|(prefix, place)| {
                let clones: Vec<&LfsLocalRepository<'_>> = local
                    .iter()
                    .filter(|clone| clone.prefix.as_str() == prefix)
                    .collect();
                place.figures(prefix, &clones)
            })
            .collect();
        figures
    }
}

/// A prefix's figures in a storage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LfsPrefixFigures {
    /// The prefix, as `<account>/<repository>`.
    pub prefix: String,
    /// The bytes of the objects at their keys, out of the trash.
    pub size: u64,
    /// The number of objects at their keys.
    pub objects: u64,
    /// The bytes in the prefix's trash.
    pub trash: u64,
    /// The bytes of the objects in use, or `None` without a local clone.
    pub in_use: Option<u64>,
    /// The bytes of the obsolete objects, or `None` without a local clone.
    /// An object the clones' history does not reach is neither.
    pub obsolete: Option<u64>,
    /// Each file with an object in the storage, largest first. Empty without
    /// a local clone.
    pub files: Vec<LfsFileFigures>,
}

/// A file's figures: the stored objects of its path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LfsFileFigures {
    /// The file's path from the top folder.
    pub path: String,
    /// The tracked pattern whose line gives the path to LFS, by its label,
    /// or `None` when none does.
    pub pattern: Option<String>,
    /// The bytes of its versions in use.
    pub in_use: u64,
    /// The number of its obsolete versions.
    pub obsolete_count: u64,
    /// The bytes of its obsolete versions.
    pub obsolete: u64,
}

/// The objects of one prefix in a listing.
#[derive(Debug, Default)]
struct PrefixListing {
    /// The size of each object at its key, by oid.
    stored: BTreeMap<Oid, u64>,
    /// The bytes in the trash.
    trash: u64,
}

impl PrefixListing {
    /// Returns the figures of the prefix, with the sets of its local clones.
    fn figures(self, prefix: String, clones: &[&LfsLocalRepository<'_>]) -> LfsPrefixFigures {
        let mut figures = LfsPrefixFigures {
            prefix,
            size: self.stored.values().sum(),
            objects: self.stored.len() as u64,
            trash: self.trash,
            in_use: None,
            obsolete: None,
            files: Vec::new(),
        };
        if clones.is_empty() {
            return figures;
        }
        let in_use: BTreeSet<&Oid> = clones
            .iter()
            .flat_map(|clone| clone.usage.in_use.keys())
            .collect();
        let mut files: BTreeMap<String, LfsFileFigures> = BTreeMap::new();
        let (mut in_use_bytes, mut obsolete_bytes) = (0, 0);
        for (oid, size) in &self.stored {
            let is_in_use = in_use.contains(oid);
            let path = clones.iter().find_map(|clone| {
                let set = if is_in_use {
                    &clone.usage.in_use
                } else {
                    &clone.usage.obsolete
                };
                let path = set.get(oid)?.paths.first()?;
                Some((path.clone(), clone.patterns.get(path)))
            });
            let is_obsolete = !is_in_use
                && clones
                    .iter()
                    .any(|clone| clone.usage.obsolete.contains_key(oid));
            if is_in_use {
                in_use_bytes += size;
            } else if is_obsolete {
                obsolete_bytes += size;
            }
            let Some((path, pattern)) = path else {
                continue;
            };
            let file = files.entry(path.clone()).or_insert_with(|| LfsFileFigures {
                path,
                pattern: pattern.cloned(),
                in_use: 0,
                obsolete_count: 0,
                obsolete: 0,
            });
            if is_in_use {
                file.in_use += size;
            } else {
                file.obsolete_count += 1;
                file.obsolete += size;
            }
        }
        let mut files: Vec<LfsFileFigures> = files.into_values().collect();
        files.sort_by(|a, b| {
            (b.in_use + b.obsolete)
                .cmp(&(a.in_use + a.obsolete))
                .then_with(|| a.path.cmp(&b.path))
        });
        figures.in_use = Some(in_use_bytes);
        figures.obsolete = Some(obsolete_bytes);
        figures.files = files;
        figures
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
    use std::time::SystemTime;

    use super::*;
    use crate::backends::{ObjectKey, object_key};
    use crate::lfs::LfsObjectUse;

    fn oid(n: u8) -> Oid {
        Oid::parse(&format!("{n:064x}")).unwrap()
    }

    fn at(key: ObjectKey, size: u64) -> ObjectInfo {
        ObjectInfo {
            key,
            size,
            stored_at: SystemTime::UNIX_EPOCH,
        }
    }

    fn used(path: &str) -> LfsObjectUse {
        LfsObjectUse {
            size: 0,
            paths: [path.to_owned()].into(),
        }
    }

    #[test]
    fn a_local_prefix_gets_in_use_obsolete_trash_and_files() {
        let atlas = RepositoryPrefix::new("acme", "atlas").unwrap();
        let tide = RepositoryPrefix::new("acme", "tide").unwrap();
        let listing = [
            at(object_key(&atlas, &oid(1)), 100),
            at(object_key(&atlas, &oid(2)), 40),
            at(object_key(&atlas, &oid(3)), 30),
            at(object_key(&atlas, &oid(4)), 7),
            at(trash_key(&atlas, &oid(5)), 50),
            at(object_key(&tide, &oid(1)), 100),
            at(ObjectKey::parse("_gluono/note").unwrap(), 1),
        ];
        let usage = LfsUsage {
            in_use: [(oid(1), used("wolf/body.blend")), (oid(6), used("x.png"))].into(),
            obsolete: [(oid(2), used("wolf/body.blend")), (oid(3), used("run.mp4"))].into(),
            tag_reached: BTreeSet::new(),
        };
        let patterns: BTreeMap<String, String> =
            [("wolf/body.blend".to_owned(), "*.blend".to_owned())].into();
        let figures = LfsStorageFigures::new(
            &listing,
            &[LfsLocalRepository {
                prefix: &atlas,
                usage: &usage,
                patterns: &patterns,
            }],
        );
        assert_eq!(figures.size, 327);
        assert_eq!(figures.objects, 6);
        assert_eq!(figures.trash, 50);
        let local = &figures.prefixes[0];
        assert_eq!(local.prefix, "acme/atlas");
        assert_eq!((local.size, local.objects, local.trash), (177, 4, 50));
        assert_eq!((local.in_use, local.obsolete), (Some(100), Some(70)));
        assert_eq!(
            local.files,
            [
                LfsFileFigures {
                    path: "wolf/body.blend".to_owned(),
                    pattern: Some("*.blend".to_owned()),
                    in_use: 100,
                    obsolete_count: 1,
                    obsolete: 40,
                },
                LfsFileFigures {
                    path: "run.mp4".to_owned(),
                    pattern: None,
                    in_use: 0,
                    obsolete_count: 1,
                    obsolete: 30,
                },
            ]
        );
        let remote = &figures.prefixes[1];
        assert_eq!(remote.prefix, "acme/tide");
        assert_eq!((remote.size, remote.objects, remote.trash), (100, 1, 0));
        assert_eq!((remote.in_use, remote.obsolete), (None, None));
        assert!(remote.files.is_empty());
    }

    #[test]
    fn a_key_outside_the_layout_counts_in_no_figure() {
        let atlas = RepositoryPrefix::new("acme", "atlas").unwrap();
        let listing = [
            at(object_key(&atlas, &oid(1)), 10),
            at(trash_key(&atlas, &oid(2)), 20),
            at(ObjectKey::parse("_gluono/future/x").unwrap(), 1000),
            at(
                ObjectKey::parse("_gluono/check/0123456789abcdef").unwrap(),
                2000,
            ),
            at(ObjectKey::parse("other/y").unwrap(), 4000),
            at(ObjectKey::parse("other/y/z").unwrap(), 8000),
        ];
        let figures = LfsStorageFigures::new(&listing, &[]);
        assert_eq!((figures.size, figures.objects, figures.trash), (30, 2, 20));
        assert_eq!(
            figures
                .prefixes
                .iter()
                .map(|prefix| prefix.prefix.as_str())
                .collect::<Vec<_>>(),
            ["acme/atlas"]
        );
    }

    #[test]
    fn two_clones_of_a_prefix_count_an_object_in_use_in_either_as_in_use() {
        let atlas = RepositoryPrefix::new("acme", "atlas").unwrap();
        let listing = [at(object_key(&atlas, &oid(1)), 10)];
        let first = LfsUsage {
            obsolete: [(oid(1), used("a.bin"))].into(),
            ..LfsUsage::default()
        };
        let second = LfsUsage {
            in_use: [(oid(1), used("a.bin"))].into(),
            ..LfsUsage::default()
        };
        let patterns = BTreeMap::new();
        let clone = |usage| LfsLocalRepository {
            prefix: &atlas,
            usage,
            patterns: &patterns,
        };
        let figures = LfsStorageFigures::new(&listing, &[clone(&first), clone(&second)]);
        assert_eq!(figures.prefixes[0].in_use, Some(10));
        assert_eq!(figures.prefixes[0].obsolete, Some(0));
    }

    #[test]
    fn an_empty_storage_has_no_prefix() {
        assert_eq!(
            LfsStorageFigures::new(&[], &[]),
            LfsStorageFigures::default()
        );
    }
}
