//! The local clones of a storage on this machine: which they are, their sets
//! read for the storage's figures, and for a clean their sets read after a
//! fetch and one plan over every prefix. A prefix with a clone that cannot be
//! read is left out of the plan, and gets its totals alone in the figures.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::backends::{
    Backend, ObjectInfo, RepositoryPrefix, list_every_object, objects_list_prefix,
    trash_list_prefix,
};
use crate::config::ConfigDocument;
use crate::errors::{StorageRequestError, UsageReadError};
use crate::lfs::{
    LfsAttributeFiles, LfsCleanupInput, LfsCleanupPlan, LfsInUse, LfsLocalRepository,
    LfsStorageFigures, LfsUsage, patterns_of_paths, read_folder_storage,
};
use crate::system::GitOperator;

/// Returns each repository with a local folder on this machine whose
/// `.lfsconfig` names a storage, with its folder and its prefix, in the
/// order of `config.json`. A folder that cannot be read is left out.
///
/// # Arguments
///
/// * `named_port` - The port repositories name, 23246 under `--dev`.
/// * `storage` - The storage's name.
pub fn local_clones_of(
    document: &ConfigDocument,
    named_port: u16,
    storage: &str,
) -> Vec<(PathBuf, RepositoryPrefix)> {
    document
        .repositories
        .iter()
        .filter(|record| record.folder.is_dir())
        .filter_map(|record| {
            let address = read_folder_storage(&record.folder, named_port).ok()??;
            (address.storage == storage)
                .then(|| RepositoryPrefix::parse(&address.prefix))
                .flatten()
                .map(|prefix| (record.folder.clone(), prefix))
        })
        .collect()
}

/// Reads the sets and the tracked patterns of each local clone of a storage
/// whose prefix the listing holds, and returns the storage's figures.
///
/// # Arguments
///
/// * `named_port` - The port repositories name, 23246 under `--dev`.
/// * `storage` - The storage's name.
/// * `listing` - The objects of the storage, or of the prefixes asked for.
pub fn read_storage_figures(
    git: &GitOperator,
    document: &ConfigDocument,
    named_port: u16,
    storage: &str,
    listing: &[ObjectInfo],
) -> LfsStorageFigures {
    let read: Vec<(RepositoryPrefix, LfsUsage, BTreeMap<String, String>)> =
        local_clones_of(document, named_port, storage)
            .into_iter()
            .filter(|(_, prefix)| {
                let objects = objects_list_prefix(prefix);
                let trash = trash_list_prefix(prefix);
                listing.iter().any(|object| {
                    let key = object.key.as_str();
                    key.starts_with(&objects) || key.starts_with(&trash)
                })
            })
            .filter_map(|(folder, prefix)| {
                let usage = LfsUsage::read(git, &folder).ok()?;
                let paths: BTreeSet<String> = usage
                    .in_use
                    .values()
                    .chain(usage.obsolete.values())
                    .filter_map(|used| used.paths.first().cloned())
                    .collect();
                let paths: Vec<String> = paths.into_iter().collect();
                let files = LfsAttributeFiles::read(git, &folder).ok()?;
                let patterns = patterns_of_paths(git, &folder, &files, &paths)
                    .ok()?
                    .into_iter()
                    .map(|(path, pattern)| (path, pattern.label()))
                    .collect();
                Some((prefix, usage, patterns))
            })
            .collect();
    let local: Vec<LfsLocalRepository<'_>> = read
        .iter()
        .map(|(prefix, usage, patterns)| LfsLocalRepository {
            prefix,
            usage,
            patterns,
        })
        .collect();
    LfsStorageFigures::new(listing, &local)
}

/// Reads the objects each local clone uses from its own refs, with no
/// fetch: what the trash moves back before it deletes. A clone a clean
/// refuses counts too, and one git fails to read keeps its prefix's whole
/// trash.
///
/// # Arguments
///
/// * `clones` - Each local clone's top folder and its prefix.
pub fn read_in_use(git: &GitOperator, clones: &[(PathBuf, RepositoryPrefix)]) -> LfsInUse {
    let mut in_use = LfsInUse::default();
    for (folder, prefix) in clones {
        match LfsUsage::read_in_use(git, folder) {
            Ok(oids) => in_use.add(prefix, oids),
            Err(_) => in_use.add_unread(prefix),
        }
    }
    in_use
}

/// Fetches each local clone and reads its sets for a clean. A prefix with a
/// clone that is refused or that git fails to read has no sets in the
/// result.
///
/// # Arguments
///
/// * `clones` - Each local clone's top folder and its prefix.
/// * `on_clone` - Called with each clone's folder before its fetch.
pub fn read_clean_usages(
    git: &GitOperator,
    clones: &[(PathBuf, RepositoryPrefix)],
    on_clone: &mut dyn FnMut(&Path),
) -> LfsCleanUsages {
    let mut usages = Vec::new();
    let mut refused = Vec::new();
    for (folder, prefix) in clones {
        on_clone(folder);
        match LfsUsage::read_for_clean(git, folder, prefix) {
            Ok(usage) => usages.push((prefix.clone(), usage)),
            Err(error) => refused.push((folder.clone(), prefix.clone(), error)),
        }
    }
    let refused_prefixes: BTreeSet<&str> = refused
        .iter()
        .map(|(_, prefix, _)| prefix.as_str())
        .collect();
    usages.retain(|(prefix, _)| !refused_prefixes.contains(prefix.as_str()));
    LfsCleanUsages { usages, refused }
}

/// Lists the storage's objects under each prefix of the sets, and returns
/// the plan that moves what every rule of a clean lets move.
///
/// # Arguments
///
/// * `usages` - Each prefix with the sets of a local clone of it.
///
/// # Errors
///
/// Returns the [`StorageRequestError`] of a list that failed.
pub async fn plan_storage_clean(
    backend: &dyn Backend,
    usages: &[(RepositoryPrefix, LfsUsage)],
) -> Result<LfsCleanupPlan, StorageRequestError> {
    let prefixes: BTreeMap<&str, &RepositoryPrefix> = usages
        .iter()
        .map(|(prefix, _)| (prefix.as_str(), prefix))
        .collect();
    let mut listings: BTreeMap<String, Vec<ObjectInfo>> = BTreeMap::new();
    for prefix in prefixes.into_values() {
        let listing = list_every_object(backend, &objects_list_prefix(prefix)).await?;
        listings.insert(prefix.as_str().to_owned(), listing);
    }
    let inputs: Vec<LfsCleanupInput<'_>> = usages
        .iter()
        .filter_map(|(prefix, usage)| {
            Some(LfsCleanupInput {
                prefix,
                listing: listings.get(prefix.as_str())?,
                usage,
            })
        })
        .collect();
    Ok(LfsCleanupPlan::new(&inputs))
}

/// The sets of the local clones of a storage's clean.
#[derive(Debug, Default)]
pub struct LfsCleanUsages {
    /// Each prefix with the sets of a local clone of it, in the order of the
    /// clones. No prefix of `refused` is in it.
    pub usages: Vec<(RepositoryPrefix, LfsUsage)>,
    /// Each clone that could not be read, with its folder, its prefix and
    /// the failure.
    pub refused: Vec<(PathBuf, RepositoryPrefix, UsageReadError)>,
}
