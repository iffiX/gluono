//! What the refs of a local clone use: the LFS objects in use, which a
//! branch tip, a remote-tracking branch, a worktree's checked-out commit or
//! a tag reaches, and the obsolete objects, which only older commits reach.
//! git alone lists the pointer files, and the sizes come from them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::backends::{Oid, RepositoryPrefix};
use crate::constants::LFS_POINTER_SIZE_MAX;
use crate::errors::{ProgramRunError, Refusal, UsageReadError};
use crate::lfs::LfsPointer;
use crate::sites::remote_repository_of;
use crate::system::{GitListedObject, GitOperator};

/// Returns why the history of a local clone cannot be trusted for a clean,
/// or `None` when it can.
///
/// # Arguments
///
/// * `folder` - The local clone's top folder, named in the refusal.
/// * `prefix` - The prefix the clone's `.lfsconfig` names.
pub fn clean_refusal(
    folder: &Path,
    prefix: &RepositoryPrefix,
    facts: &LfsCleanFacts,
) -> Option<Refusal> {
    if facts.is_shallow {
        return Some(Refusal::clean_shallow(folder));
    }
    if facts.is_partial_clone || facts.remotes.iter().any(|remote| remote.is_promisor) {
        return Some(Refusal::clean_partial_clone(folder));
    }
    if facts.has_grafts || facts.has_replace_refs {
        return Some(Refusal::clean_history_replaced(folder));
    }
    let remotes: Vec<&LfsRemoteFacts> = facts
        .remotes
        .iter()
        .filter(|remote| {
            remote.addresses.iter().any(|address| {
                remote_repository_of(address)
                    .is_some_and(|repository| repository.eq_ignore_ascii_case(prefix.as_str()))
            })
        })
        .collect();
    if remotes.is_empty() {
        return Some(Refusal::clean_remote_missing(folder, prefix.as_str()));
    }
    remotes
        .into_iter()
        .find(|remote| {
            remote.is_skip_fetch_all
                || !remote
                    .fetch_refspecs
                    .iter()
                    .any(|refspec| is_every_branch(refspec))
        })
        .map(|remote| Refusal::clean_remote_incomplete(folder, &remote.name))
}

/// Returns whether a fetch refspec brings every branch of the remote into
/// a local branch or a remote-tracking branch. A negative refspec leaves
/// some out, and so does the clone's lack of every other refspec.
fn is_every_branch(refspec: &str) -> bool {
    let refspec = refspec.strip_prefix('+').unwrap_or(refspec);
    let Some((source, destination)) = refspec.split_once(':') else {
        return false;
    };
    match source {
        "refs/heads/*" => {
            destination.ends_with("/*")
                && (destination.starts_with("refs/remotes/")
                    || destination.starts_with("refs/heads/"))
        }
        "refs/*" => {
            destination == "refs/*"
                || (destination.starts_with("refs/remotes/") && destination.ends_with("/*"))
        }
        _ => false,
    }
}

/// Returns whether a git setting's value is true: a key with no value,
/// `true`, `yes`, `on` or a number other than 0.
fn is_config_true(value: Option<&str>) -> bool {
    match value.map(str::to_ascii_lowercase).as_deref() {
        None | Some("true" | "yes" | "on") => true,
        Some(text) => text.parse::<i64>().is_ok_and(|number| number != 0),
    }
}

/// Reads a local clone's facts and returns their refusal, if any.
fn check_trusted(
    git: &GitOperator,
    folder: &Path,
    prefix: &RepositoryPrefix,
) -> Result<(), UsageReadError> {
    let facts = LfsCleanFacts::read(git, folder)?;
    match clean_refusal(folder, prefix, &facts) {
        Some(refusal) => Err(refusal.into()),
        None => Ok(()),
    }
}

/// Lists the objects of the trees of a local clone's tips: its branches, its
/// remote-tracking branches and each worktree's checked-out commit, and the
/// objects of the trees its tags reach.
fn list_tips_and_tags(
    git: &GitOperator,
    folder: &Path,
) -> Result<(Vec<GitListedObject>, Vec<GitListedObject>), ProgramRunError> {
    let heads = git.worktree_heads(folder)?;
    let mut tip_revisions = vec!["--no-walk", "--branches", "--remotes"];
    tip_revisions.extend(heads.iter().map(String::as_str));
    let tips = git.listed_objects(folder, &tip_revisions)?;
    let tags = git.listed_objects(folder, &["--no-walk", "--tags"])?;
    Ok((tips, tags))
}

/// Reads the pointer file of each listed blob that is one, by blob id.
fn read_pointers<'a>(
    git: &GitOperator,
    folder: &Path,
    objects: impl Iterator<Item = &'a GitListedObject>,
) -> Result<BTreeMap<String, LfsPointer>, ProgramRunError> {
    let named: BTreeSet<&str> = objects
        .filter(|object| object.path.is_some())
        .map(|object| object.oid.as_str())
        .collect();
    let named: Vec<String> = named.into_iter().map(str::to_owned).collect();
    let headers = git.object_headers(folder, &named)?;
    let small_blobs: Vec<String> = headers
        .into_iter()
        .flatten()
        .filter(|header| header.kind == "blob" && header.size < LFS_POINTER_SIZE_MAX)
        .map(|header| header.oid)
        .collect();
    let contents = git.blob_contents(folder, &small_blobs)?;
    Ok(small_blobs
        .into_iter()
        .zip(contents)
        .filter_map(|(blob, bytes)| Some((blob, LfsPointer::parse(&bytes?)?)))
        .collect())
}

/// Returns the pointer of each LFS object the objects of revisions reach,
/// each object once, in the order git lists them.
///
/// # Arguments
///
/// * `revisions` - The revisions and their options, as `--remotes=origin`.
///
/// # Errors
///
/// Returns the [`ProgramRunError`] of a git that failed to run.
pub fn read_listed_pointers(
    git: &GitOperator,
    folder: &Path,
    revisions: &[&str],
) -> Result<Vec<LfsPointer>, ProgramRunError> {
    let listed = git.listed_objects(folder, revisions)?;
    let pointers = read_pointers(git, folder, listed.iter())?;
    let mut seen = BTreeSet::new();
    Ok(listed
        .iter()
        .filter_map(|object| pointers.get(&object.oid))
        .filter(|pointer| seen.insert(pointer.oid.clone()))
        .cloned()
        .collect())
}

/// Adds an object's pointer and the path it was listed at to a set.
fn add_object(set: &mut BTreeMap<Oid, LfsObjectUse>, pointer: &LfsPointer, path: Option<&str>) {
    let object = set.entry(pointer.oid.clone()).or_default();
    object.size = object.size.max(pointer.size);
    if let Some(path) = path.filter(|path| !path.is_empty()) {
        object.paths.insert(path.to_owned());
    }
}

/// The facts of a local clone that decide whether its history can be
/// trusted for a clean.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LfsCleanFacts {
    /// Whether the clone is shallow.
    pub is_shallow: bool,
    /// Whether `extensions.partialClone` is set.
    pub is_partial_clone: bool,
    /// Whether the git directory has an `info/grafts` file.
    pub has_grafts: bool,
    /// Whether any ref is under `refs/replace/`.
    pub has_replace_refs: bool,
    /// The remotes, in the order of the clone's configuration.
    pub remotes: Vec<LfsRemoteFacts>,
}

impl LfsCleanFacts {
    /// Reads the facts of a local clone with git.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a git that failed to run.
    pub fn read(git: &GitOperator, folder: &Path) -> Result<Self, ProgramRunError> {
        let mut facts = Self {
            is_shallow: git.is_shallow(folder)?,
            has_grafts: git.git_path(folder, "info/grafts")?.exists(),
            has_replace_refs: !git.ref_names(folder, "refs/replace/")?.is_empty(),
            ..Self::default()
        };
        let entries =
            git.local_config_entries(folder, r"^(remote\..*|extensions\.partialclone)$")?;
        for (key, value) in entries {
            if key == "extensions.partialclone" {
                facts.is_partial_clone = true;
                continue;
            }
            let Some((name, variable)) = key
                .strip_prefix("remote.")
                .and_then(|rest| rest.rsplit_once('.'))
            else {
                continue;
            };
            let index = match facts.remotes.iter().position(|remote| remote.name == name) {
                Some(index) => index,
                None => {
                    facts.remotes.push(LfsRemoteFacts {
                        name: name.to_owned(),
                        ..LfsRemoteFacts::default()
                    });
                    facts.remotes.len() - 1
                }
            };
            let Some(remote) = facts.remotes.get_mut(index) else {
                continue;
            };
            match variable {
                "url" => remote.addresses.extend(value),
                "fetch" => remote.fetch_refspecs.extend(value),
                "skipfetchall" => remote.is_skip_fetch_all = is_config_true(value.as_deref()),
                "promisor" => remote.is_promisor |= is_config_true(value.as_deref()),
                "partialclonefilter" => remote.is_promisor = true,
                _ => {}
            }
        }
        Ok(facts)
    }
}

/// The facts of a remote of a local clone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LfsRemoteFacts {
    /// The remote's name, as `origin`.
    pub name: String,
    /// The addresses of its `url` settings, as written.
    pub addresses: Vec<String>,
    /// Its fetch refspecs, as `+refs/heads/*:refs/remotes/origin/*`.
    pub fetch_refspecs: Vec<String>,
    /// Whether `git fetch --all` leaves it out.
    pub is_skip_fetch_all: bool,
    /// Whether objects of it can be missing from the clone.
    pub is_promisor: bool,
}

/// The LFS objects a local clone's history reaches, as two sets keyed by
/// oid, and the objects a tag reaches.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LfsUsage {
    /// The objects a branch tip, a remote-tracking branch, a worktree's
    /// checked-out commit or a tag reaches, by oid.
    pub in_use: BTreeMap<Oid, LfsObjectUse>,
    /// The objects only older commits reach, by oid. No oid of `in_use` is
    /// in it.
    pub obsolete: BTreeMap<Oid, LfsObjectUse>,
    /// The objects a tag reaches, also in `in_use`.
    pub tag_reached: BTreeSet<Oid>,
}

impl LfsUsage {
    /// Returns the usage from the objects git listed. An object any tip or
    /// tag lists is in use, and any other object of the history obsolete.
    ///
    /// # Arguments
    ///
    /// * `tips` - The objects of the trees of the branches, the
    ///   remote-tracking branches and each worktree's checked-out commit.
    /// * `tags` - The objects of the trees the tags reach.
    /// * `history` - The objects of every commit every ref reaches.
    /// * `pointers` - The pointer file of each blob that is one, by blob id.
    pub fn from_listed(
        tips: &[GitListedObject],
        tags: &[GitListedObject],
        history: &[GitListedObject],
        pointers: &BTreeMap<String, LfsPointer>,
    ) -> Self {
        let mut usage = Self::default();
        for object in tips.iter().chain(tags) {
            if let Some(pointer) = pointers.get(&object.oid) {
                add_object(&mut usage.in_use, pointer, object.path.as_deref());
            }
        }
        for object in tags {
            if let Some(pointer) = pointers.get(&object.oid) {
                usage.tag_reached.insert(pointer.oid.clone());
            }
        }
        for object in history {
            if let Some(pointer) = pointers.get(&object.oid)
                && !usage.in_use.contains_key(&pointer.oid)
            {
                add_object(&mut usage.obsolete, pointer, object.path.as_deref());
            }
        }
        usage
    }

    /// Reads the usage of a local clone with git.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a git that failed to run.
    pub fn read(git: &GitOperator, folder: &Path) -> Result<Self, ProgramRunError> {
        let (tips, tags) = list_tips_and_tags(git, folder)?;
        let history = git.listed_objects(folder, &["--all"])?;
        let pointers = read_pointers(git, folder, tips.iter().chain(&tags).chain(&history))?;
        Ok(Self::from_listed(&tips, &tags, &history, &pointers))
    }

    /// Reads the objects in use of a local clone with git: the walks of its
    /// tips and of its tags, with no fetch and no walk of older commits.
    ///
    /// # Errors
    ///
    /// Returns the [`ProgramRunError`] of a git that failed to run.
    pub fn read_in_use(git: &GitOperator, folder: &Path) -> Result<BTreeSet<Oid>, ProgramRunError> {
        let (tips, tags) = list_tips_and_tags(git, folder)?;
        let pointers = read_pointers(git, folder, tips.iter().chain(&tags))?;
        Ok(tips
            .iter()
            .chain(&tags)
            .filter_map(|object| pointers.get(&object.oid))
            .map(|pointer| pointer.oid.clone())
            .collect())
    }

    /// Fetches every remote of a local clone with its tags, then reads its
    /// usage. The history's facts are checked before the fetch and after it.
    ///
    /// # Arguments
    ///
    /// * `prefix` - The prefix the clone's `.lfsconfig` names.
    ///
    /// # Errors
    ///
    /// * [`UsageReadError::Refused`] with the refusal of
    ///   [`clean_refusal`], or with the code `clean_fetch_failed` when the
    ///   fetch failed or ran past its timeout.
    /// * [`UsageReadError::Git`] when git failed to run.
    pub fn read_for_clean(
        git: &GitOperator,
        folder: &Path,
        prefix: &RepositoryPrefix,
    ) -> Result<Self, UsageReadError> {
        check_trusted(git, folder, prefix)?;
        match git.fetch_every_remote(folder) {
            Ok(()) => {}
            Err(ProgramRunError::Failed { .. } | ProgramRunError::TimedOut { .. }) => {
                return Err(Refusal::clean_fetch_failed(folder).into());
            }
            Err(error) => return Err(error.into()),
        }
        check_trusted(git, folder, prefix)?;
        Ok(Self::read(git, folder)?)
    }

    /// Returns the use of an object: in use, obsolete, or `None` for an
    /// object this history does not reach.
    pub fn object(&self, oid: &Oid) -> Option<(&LfsObjectUse, bool)> {
        self.in_use
            .get(oid)
            .map(|object| (object, true))
            .or_else(|| self.obsolete.get(oid).map(|object| (object, false)))
    }
}

/// An LFS object a history reaches.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LfsObjectUse {
    /// The size its pointer names, in bytes.
    pub size: u64,
    /// The paths git listed it at, from the top folder, in byte order.
    pub paths: BTreeSet<String>,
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

    fn oid(n: u8) -> Oid {
        Oid::parse(&format!("{n:064x}")).unwrap()
    }

    fn listed(blob: &str, path: &str) -> GitListedObject {
        GitListedObject {
            oid: blob.to_owned(),
            path: Some(path.to_owned()),
        }
    }

    fn pointers(pairs: &[(&str, u8, u64)]) -> BTreeMap<String, LfsPointer> {
        pairs
            .iter()
            .map(|(blob, n, size)| {
                (
                    (*blob).to_owned(),
                    LfsPointer {
                        oid: oid(*n),
                        size: *size,
                    },
                )
            })
            .collect()
    }

    fn prefix() -> RepositoryPrefix {
        RepositoryPrefix::new("acme", "atlas").unwrap()
    }

    fn remote(url: &str, fetch: &str) -> LfsRemoteFacts {
        LfsRemoteFacts {
            name: "origin".to_owned(),
            addresses: vec![url.to_owned()],
            fetch_refspecs: vec![fetch.to_owned()],
            ..LfsRemoteFacts::default()
        }
    }

    fn trusted() -> LfsCleanFacts {
        LfsCleanFacts {
            remotes: vec![remote(
                "https://github.com/acme/atlas.git",
                "+refs/heads/*:refs/remotes/origin/*",
            )],
            ..LfsCleanFacts::default()
        }
    }

    #[test]
    fn a_tip_object_is_in_use_and_an_older_one_obsolete() {
        let pointers = pointers(&[("b1", 1, 10), ("b2", 2, 20), ("b3", 3, 30)]);
        let tips = [listed("b2", "model.bin"), listed("t", "")];
        let history = [
            listed("b2", "model.bin"),
            listed("b1", "model.bin"),
            listed("b3", "old.bin"),
            GitListedObject {
                oid: "c".to_owned(),
                path: None,
            },
        ];
        let usage = LfsUsage::from_listed(&tips, &[], &history, &pointers);
        assert_eq!(usage.in_use.keys().collect::<Vec<_>>(), [&oid(2)]);
        assert_eq!(
            usage.obsolete.keys().collect::<Vec<_>>(),
            [&oid(1), &oid(3)]
        );
        assert_eq!(usage.obsolete[&oid(3)].size, 30);
        assert!(usage.obsolete[&oid(3)].paths.contains("old.bin"));
        assert!(usage.tag_reached.is_empty());
    }

    #[test]
    fn a_tag_object_is_in_use_and_tag_reached() {
        let pointers = pointers(&[("b1", 1, 10), ("b2", 2, 20)]);
        let tags = [listed("b1", "model.bin")];
        let history = [listed("b2", "model.bin"), listed("b1", "model.bin")];
        let usage = LfsUsage::from_listed(&[listed("b2", "model.bin")], &tags, &history, &pointers);
        assert!(usage.in_use.contains_key(&oid(1)));
        assert!(usage.tag_reached.contains(&oid(1)));
        assert!(usage.obsolete.is_empty());
    }

    #[test]
    fn two_pointer_blobs_of_one_object_in_use_and_old_keep_it_in_use() {
        let pointers = pointers(&[("crlf", 1, 10), ("lf", 1, 10)]);
        let usage = LfsUsage::from_listed(
            &[listed("crlf", "a.bin")],
            &[],
            &[listed("lf", "b.bin"), listed("crlf", "a.bin")],
            &pointers,
        );
        assert!(usage.in_use.contains_key(&oid(1)));
        assert!(usage.obsolete.is_empty());
    }

    #[test]
    fn a_trusted_history_has_no_refusal() {
        assert_eq!(clean_refusal(Path::new("/w"), &prefix(), &trusted()), None);
        let mut mirror = trusted();
        mirror.remotes[0].fetch_refspecs = vec!["+refs/*:refs/*".to_owned()];
        assert_eq!(clean_refusal(Path::new("/w"), &prefix(), &mirror), None);
        let mut ssh = trusted();
        ssh.remotes[0].addresses = vec!["git@github.com:ACME/atlas".to_owned()];
        assert_eq!(clean_refusal(Path::new("/w"), &prefix(), &ssh), None);
    }

    #[test]
    fn each_untrusted_history_has_its_refusal() {
        let code = |facts: &LfsCleanFacts| {
            clean_refusal(Path::new("/w"), &prefix(), facts)
                .unwrap()
                .code()
                .as_str()
        };
        let mut facts = trusted();
        facts.is_shallow = true;
        assert_eq!(code(&facts), "clean_shallow");
        let mut facts = trusted();
        facts.is_partial_clone = true;
        assert_eq!(code(&facts), "clean_partial_clone");
        let mut facts = trusted();
        facts.remotes[0].is_promisor = true;
        assert_eq!(code(&facts), "clean_partial_clone");
        let mut facts = trusted();
        facts.has_grafts = true;
        assert_eq!(code(&facts), "clean_history_replaced");
        let mut facts = trusted();
        facts.has_replace_refs = true;
        assert_eq!(code(&facts), "clean_history_replaced");
        let mut facts = trusted();
        facts.remotes[0].addresses = vec!["https://github.com/other/atlas.git".to_owned()];
        assert_eq!(code(&facts), "clean_remote_missing");
        let mut facts = trusted();
        facts.remotes.clear();
        assert_eq!(code(&facts), "clean_remote_missing");
        for refspec in [
            "+refs/heads/main:refs/remotes/origin/main",
            "refs/heads/*",
            "+refs/heads/*:refs/other/*",
            "^refs/heads/wip",
            "+refs/tags/*:refs/tags/*",
        ] {
            let mut facts = trusted();
            facts.remotes[0].fetch_refspecs = vec![refspec.to_owned()];
            assert_eq!(code(&facts), "clean_remote_incomplete", "{refspec}");
        }
        let mut facts = trusted();
        facts.remotes[0].is_skip_fetch_all = true;
        assert_eq!(code(&facts), "clean_remote_incomplete");
    }

    #[test]
    fn a_setting_is_true_as_git_reads_it() {
        for value in [
            None,
            Some("true"),
            Some("Yes"),
            Some("on"),
            Some("1"),
            Some("-2"),
        ] {
            assert!(is_config_true(value), "{value:?}");
        }
        for value in [Some("false"), Some("no"), Some("off"), Some("0"), Some("")] {
            assert!(!is_config_true(value), "{value:?}");
        }
    }
}
