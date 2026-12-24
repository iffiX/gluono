//! What a clean moves to the trash. An object moves when the storage holds
//! it at its key under the repository's prefix, it is obsolete, no tag
//! reaches it, and it was stored 7 days ago or more. A pure function of the
//! storage's listing, the sets and a clock.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, SystemTime};

use crate::backends::{ObjectInfo, ObjectKey, Oid, RepositoryPrefix, object_key, oid_of_key};
use crate::constants::{CLEAN_MIN_AGE_DAYS, TIME_DAY_SECONDS};
use crate::lfs::LfsUsage;

/// Returns the oid of a listed object when every rule of a clean but its
/// age lets it move, or `None` when any of them keeps it.
fn candidate_oid(prefix: &RepositoryPrefix, object: &ObjectInfo, usage: &LfsUsage) -> Option<Oid> {
    let oid = oid_of_key(prefix, &object.key)?;
    let is_at_its_key = object.key == object_key(prefix, &oid);
    let is_obsolete = usage.obsolete.contains_key(&oid)
        && !usage.in_use.contains_key(&oid)
        && !usage.tag_reached.contains(&oid);
    (is_at_its_key && is_obsolete).then_some(oid)
}

/// Returns the moment an object stored at a moment is old enough to move.
fn movable_at(stored_at: SystemTime) -> SystemTime {
    stored_at + Duration::from_secs(CLEAN_MIN_AGE_DAYS * TIME_DAY_SECONDS)
}

/// Returns the objects of one prefix that every input of it lets move, in
/// oid order, and the moment the first of those that wait for their age
/// can move.
fn plan_prefix(
    inputs: &[&LfsCleanupInput<'_>],
    now: SystemTime,
) -> (Vec<LfsCleanupObject>, Option<SystemTime>) {
    let mut candidates: Option<BTreeMap<Oid, &ObjectInfo>> = None;
    for input in inputs {
        let this: BTreeMap<Oid, &ObjectInfo> = input
            .listing
            .iter()
            .filter_map(|object| Some((candidate_oid(input.prefix, object, input.usage)?, object)))
            .collect();
        candidates = Some(match candidates {
            None => this,
            Some(before) => before
                .into_iter()
                .filter(|(oid, _)| this.contains_key(oid))
                .collect(),
        });
    }
    let mut next_move_at: Option<SystemTime> = None;
    let mut objects = Vec::new();
    for (oid, object) in candidates.unwrap_or_default() {
        // A moment after the clock is no age at all.
        let at = movable_at(object.stored_at);
        if object.stored_at > now || at > now {
            next_move_at = Some(next_move_at.map_or(at, |next| next.min(at)));
            continue;
        }
        let paths: BTreeSet<String> = inputs
            .iter()
            .filter_map(|input| input.usage.obsolete.get(&oid))
            .flat_map(|object| object.paths.iter().cloned())
            .collect();
        objects.push(LfsCleanupObject {
            oid,
            key: object.key.clone(),
            size: object.size,
            paths: paths.into_iter().collect(),
        });
    }
    (objects, next_move_at)
}

/// A repository's part of a clean's inputs.
#[derive(Debug, Clone, Copy)]
pub struct LfsCleanupInput<'a> {
    /// The repository's prefix in the storage.
    pub prefix: &'a RepositoryPrefix,
    /// The storage's objects under the prefix, in any order.
    pub listing: &'a [ObjectInfo],
    /// The sets of a local clone of the repository.
    pub usage: &'a LfsUsage,
}

/// What a clean moves to the trash, by repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsCleanupPlan {
    repositories: Vec<LfsRepositoryCleanup>,
    next_move_at: Option<SystemTime>,
}

impl LfsCleanupPlan {
    /// Returns the objects to move of every repository of the inputs.
    ///
    /// Inputs of one prefix, from several local clones, are joined: an
    /// object moves only when the rules let it move in each of them.
    ///
    /// # Arguments
    ///
    /// * `now` - The moment the objects' ages are counted to.
    pub fn new(inputs: &[LfsCleanupInput<'_>], now: SystemTime) -> Self {
        let mut by_prefix: BTreeMap<&str, Vec<&LfsCleanupInput<'_>>> = BTreeMap::new();
        for input in inputs {
            by_prefix
                .entry(input.prefix.as_str())
                .or_default()
                .push(input);
        }
        let mut repositories = Vec::new();
        let mut next_move_at: Option<SystemTime> = None;
        for inputs in by_prefix.into_values() {
            let Some(first) = inputs.first() else {
                continue;
            };
            let (objects, next) = plan_prefix(&inputs, now);
            if let Some(at) = next {
                next_move_at = Some(next_move_at.map_or(at, |before| before.min(at)));
            }
            if !objects.is_empty() {
                repositories.push(LfsRepositoryCleanup {
                    prefix: first.prefix.clone(),
                    objects,
                });
            }
        }
        Self {
            repositories,
            next_move_at,
        }
    }

    /// Returns the repositories with an object to move, in prefix order.
    pub fn repositories(&self) -> &[LfsRepositoryCleanup] {
        &self.repositories
    }

    /// Returns the bytes the plan frees.
    pub fn bytes(&self) -> u64 {
        self.repositories
            .iter()
            .map(LfsRepositoryCleanup::bytes)
            .sum()
    }

    /// Returns the number of objects the plan moves.
    pub fn object_count(&self) -> usize {
        self.repositories
            .iter()
            .map(|cleanup| cleanup.objects.len())
            .sum()
    }

    /// Returns whether the plan moves nothing.
    pub fn is_empty(&self) -> bool {
        self.repositories.is_empty()
    }

    /// Returns the moment the first object kept only by its 7 days can
    /// move, or `None` when no object waits for its age.
    pub fn next_move_at(&self) -> Option<SystemTime> {
        self.next_move_at
    }
}

/// The objects a clean moves out of one repository's prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsRepositoryCleanup {
    prefix: RepositoryPrefix,
    objects: Vec<LfsCleanupObject>,
}

impl LfsRepositoryCleanup {
    /// Returns the repository's prefix.
    pub fn prefix(&self) -> &RepositoryPrefix {
        &self.prefix
    }

    /// Returns the objects to move, in oid order.
    pub fn objects(&self) -> &[LfsCleanupObject] {
        &self.objects
    }

    /// Returns the bytes the repository's objects free.
    pub fn bytes(&self) -> u64 {
        self.objects.iter().map(|object| object.size).sum()
    }
}

/// An object a clean moves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsCleanupObject {
    /// The object's oid.
    pub oid: Oid,
    /// Its key in the storage.
    pub key: ObjectKey,
    /// Its size in the storage's listing, the bytes its move frees.
    pub size: u64,
    /// The paths the history lists it at, in byte order.
    pub paths: Vec<String>,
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
    use std::time::UNIX_EPOCH;

    use super::*;
    use crate::backends::trash_key;
    use crate::lfs::{LfsObjectUse, LfsPointer};
    use crate::system::GitListedObject;

    const DAY: u64 = 86_400;
    const HOUR: u64 = 3_600;

    fn now() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_800_000_000)
    }

    fn oid(n: u8) -> Oid {
        Oid::parse(&format!("{n:064x}")).unwrap()
    }

    fn prefix(repository: &str) -> RepositoryPrefix {
        RepositoryPrefix::new("acme", repository).unwrap()
    }

    /// Returns an object of the prefix stored a number of seconds before now.
    fn stored(prefix: &RepositoryPrefix, n: u8, size: u64, age: u64) -> ObjectInfo {
        ObjectInfo {
            key: object_key(prefix, &oid(n)),
            size,
            stored_at: now() - Duration::from_secs(age),
        }
    }

    fn used(path: &str, size: u64) -> LfsObjectUse {
        LfsObjectUse {
            size,
            paths: [path.to_owned()].into(),
        }
    }

    /// Returns the sets: in use, obsolete, and tag-reached, by number.
    fn usage(in_use: &[u8], obsolete: &[u8], tags: &[u8]) -> LfsUsage {
        LfsUsage {
            in_use: in_use
                .iter()
                .map(|n| (oid(*n), used("in.bin", 1)))
                .collect(),
            obsolete: obsolete
                .iter()
                .map(|n| (oid(*n), used(&format!("old{n}.bin"), 1)))
                .collect(),
            tag_reached: tags.iter().map(|n| oid(*n)).collect(),
        }
    }

    fn planned(plan: &LfsCleanupPlan) -> Vec<(String, Vec<u8>)> {
        plan.repositories()
            .iter()
            .map(|cleanup| {
                let numbers = cleanup
                    .objects()
                    .iter()
                    .map(|object| u8::from_str_radix(&object.oid.as_str()[62..], 16).unwrap())
                    .collect();
                (cleanup.prefix().as_str().to_owned(), numbers)
            })
            .collect()
    }

    fn plan_of(listing: &[ObjectInfo], usage: &LfsUsage) -> LfsCleanupPlan {
        let atlas = prefix("atlas");
        let input = LfsCleanupInput {
            prefix: &atlas,
            listing,
            usage,
        };
        LfsCleanupPlan::new(&[input], now())
    }

    fn plan_one(listing: &[ObjectInfo], usage: &LfsUsage) -> Vec<u8> {
        let atlas = prefix("atlas");
        let input = LfsCleanupInput {
            prefix: &atlas,
            listing,
            usage,
        };
        planned(&LfsCleanupPlan::new(&[input], now()))
            .into_iter()
            .flat_map(|(_, numbers)| numbers)
            .collect()
    }

    #[test]
    fn an_old_obsolete_object_moves_and_an_in_use_one_stays() {
        let atlas = prefix("atlas");
        let listing = [
            stored(&atlas, 1, 10, 30 * DAY),
            stored(&atlas, 2, 20, 30 * DAY),
        ];
        assert_eq!(plan_one(&listing, &usage(&[2], &[1], &[])), [1]);
    }

    #[test]
    fn an_object_a_tag_and_an_old_commit_share_never_moves() {
        let atlas = prefix("atlas");
        let listing = [stored(&atlas, 1, 10, 400 * DAY)];
        assert_eq!(
            plan_one(&listing, &usage(&[1], &[], &[1])),
            Vec::<u8>::new()
        );
        // A tag-reached object a faulty set also calls obsolete still stays.
        assert_eq!(
            plan_one(&listing, &usage(&[], &[1], &[1])),
            Vec::<u8>::new()
        );
    }

    #[test]
    fn an_annotated_tag_s_object_and_a_remote_branch_s_object_stay() {
        // Both arrive as members of the in-use set. A faulty obsolete set
        // that also names them moves neither.
        let atlas = prefix("atlas");
        let listing = [
            stored(&atlas, 3, 1, 90 * DAY),
            stored(&atlas, 4, 1, 90 * DAY),
        ];
        assert_eq!(
            plan_one(&listing, &usage(&[3, 4], &[3, 4], &[3])),
            Vec::<u8>::new()
        );
    }

    #[test]
    fn an_object_under_seven_days_stays_and_one_of_seven_days_moves() {
        let atlas = prefix("atlas");
        let listing = [
            stored(&atlas, 1, 1, 7 * DAY - HOUR),
            stored(&atlas, 2, 1, 7 * DAY),
            stored(&atlas, 3, 1, 7 * DAY - 1),
            stored(&atlas, 4, 1, 0),
        ];
        assert_eq!(plan_one(&listing, &usage(&[], &[1, 2, 3, 4], &[])), [2]);
    }

    #[test]
    fn a_plan_of_young_objects_alone_names_the_moment_the_first_can_move() {
        let atlas = prefix("atlas");
        let listing = [
            stored(&atlas, 1, 1, 2 * DAY),
            stored(&atlas, 2, 1, 5 * DAY),
            stored(&atlas, 3, 1, 6 * DAY + 23 * HOUR),
            stored(&atlas, 4, 1, 30 * DAY),
            stored(&atlas, 5, 1, 30 * DAY),
        ];
        // 3 is in use, 4 tag-reached, 5 unknown to the history: none of them
        // waits for its age.
        let mut sets = usage(&[3, 4], &[1, 2, 3, 4], &[4]);
        sets.obsolete.remove(&oid(3));
        let input = LfsCleanupInput {
            prefix: &atlas,
            listing: &listing,
            usage: &sets,
        };
        let plan = LfsCleanupPlan::new(&[input], now());
        assert!(plan.is_empty(), "{plan:?}");
        let expected = now() - Duration::from_secs(5 * DAY) + Duration::from_secs(7 * DAY);
        assert_eq!(plan.next_move_at(), Some(expected));
        let later = LfsCleanupPlan::new(&[input], expected);
        assert_eq!(planned(&later), [("acme/atlas".to_owned(), vec![2])]);
        assert_eq!(
            later.next_move_at(),
            Some(now() - Duration::from_secs(2 * DAY) + Duration::from_secs(7 * DAY))
        );
    }

    #[test]
    fn a_plan_with_no_young_object_names_no_moment() {
        let atlas = prefix("atlas");
        let listing = [stored(&atlas, 1, 1, 30 * DAY), stored(&atlas, 2, 1, DAY)];
        let plan = plan_of(&listing, &usage(&[2], &[1], &[]));
        assert_eq!(planned(&plan), [("acme/atlas".to_owned(), vec![1])]);
        assert_eq!(plan.next_move_at(), None);
        assert_eq!(LfsCleanupPlan::new(&[], now()).next_move_at(), None);
    }

    #[test]
    fn an_object_stored_after_the_clock_waits_7_days_from_its_moment() {
        let atlas = prefix("atlas");
        let mut object = stored(&atlas, 1, 1, 0);
        object.stored_at = now() + Duration::from_secs(DAY);
        let plan = plan_of(&[object], &usage(&[], &[1], &[]));
        assert!(plan.is_empty());
        assert_eq!(
            plan.next_move_at(),
            Some(now() + Duration::from_secs(8 * DAY))
        );
    }

    #[test]
    fn two_clones_wait_only_for_an_object_both_let_move() {
        let atlas = prefix("atlas");
        let listing = [stored(&atlas, 1, 1, DAY), stored(&atlas, 2, 1, 3 * DAY)];
        let first = usage(&[], &[1, 2], &[]);
        let second = usage(&[2], &[1], &[]);
        let plan = LfsCleanupPlan::new(
            &[
                LfsCleanupInput {
                    prefix: &atlas,
                    listing: &listing,
                    usage: &first,
                },
                LfsCleanupInput {
                    prefix: &atlas,
                    listing: &listing,
                    usage: &second,
                },
            ],
            now(),
        );
        assert!(plan.is_empty());
        assert_eq!(
            plan.next_move_at(),
            Some(now() + Duration::from_secs(6 * DAY))
        );
    }

    #[test]
    fn an_object_stored_after_the_clock_stays() {
        let atlas = prefix("atlas");
        let mut object = stored(&atlas, 1, 1, 0);
        object.stored_at = now() + Duration::from_secs(30 * DAY);
        assert_eq!(
            plan_one(&[object], &usage(&[], &[1], &[])),
            Vec::<u8>::new()
        );
    }

    #[test]
    fn an_object_the_history_does_not_know_stays() {
        let atlas = prefix("atlas");
        let listing = [
            stored(&atlas, 9, 1, 300 * DAY),
            stored(&atlas, 1, 1, 300 * DAY),
        ];
        assert_eq!(plan_one(&listing, &usage(&[2], &[1], &[])), [1]);
    }

    #[test]
    fn an_object_under_another_prefix_or_in_the_trash_or_astray_stays() {
        let atlas = prefix("atlas");
        let other = prefix("other");
        let old = 300 * DAY;
        let listing = [
            stored(&other, 1, 1, old),
            ObjectInfo {
                key: trash_key(&atlas, &oid(1)),
                size: 1,
                stored_at: now() - Duration::from_secs(old),
            },
            ObjectInfo {
                key: ObjectKey::parse(&format!("acme/atlas/{}", oid(1).as_str())).unwrap(),
                size: 1,
                stored_at: now() - Duration::from_secs(old),
            },
            ObjectInfo {
                key: ObjectKey::parse(&format!("acme/atlas/00/01/{}", oid(1).as_str())).unwrap(),
                size: 1,
                stored_at: now() - Duration::from_secs(old),
            },
        ];
        assert_eq!(plan_one(&listing, &usage(&[], &[1], &[])), Vec::<u8>::new());
    }

    #[test]
    fn an_empty_storage_or_an_empty_history_moves_nothing() {
        let atlas = prefix("atlas");
        assert!(plan_one(&[], &usage(&[1], &[2, 3], &[1])).is_empty());
        let listing = [stored(&atlas, 1, 1, 300 * DAY)];
        assert!(plan_one(&listing, &LfsUsage::default()).is_empty());
        let plan = LfsCleanupPlan::new(&[], now());
        assert!(plan.is_empty());
        assert_eq!(plan.bytes(), 0);
    }

    #[test]
    fn one_oid_in_two_repositories_is_planned_per_prefix() {
        let atlas = prefix("atlas");
        let tide = prefix("tide");
        let atlas_listing = [stored(&atlas, 1, 100, 30 * DAY)];
        let tide_listing = [stored(&tide, 1, 100, 30 * DAY)];
        let atlas_usage = usage(&[], &[1], &[]);
        let tide_usage = usage(&[1], &[], &[]);
        let plan = LfsCleanupPlan::new(
            &[
                LfsCleanupInput {
                    prefix: &atlas,
                    listing: &atlas_listing,
                    usage: &atlas_usage,
                },
                LfsCleanupInput {
                    prefix: &tide,
                    listing: &tide_listing,
                    usage: &tide_usage,
                },
            ],
            now(),
        );
        assert_eq!(planned(&plan), [("acme/atlas".to_owned(), vec![1])]);
        assert_eq!(
            plan.repositories()[0].objects()[0].key,
            object_key(&atlas, &oid(1))
        );
    }

    #[test]
    fn two_clones_of_one_prefix_move_only_what_both_let_move() {
        let atlas = prefix("atlas");
        let listing = [
            stored(&atlas, 1, 10, 30 * DAY),
            stored(&atlas, 2, 20, 30 * DAY),
            stored(&atlas, 3, 30, 30 * DAY),
        ];
        let first = usage(&[], &[1, 2, 3], &[]);
        let second = usage(&[2], &[1], &[]);
        let plan = LfsCleanupPlan::new(
            &[
                LfsCleanupInput {
                    prefix: &atlas,
                    listing: &listing,
                    usage: &first,
                },
                LfsCleanupInput {
                    prefix: &atlas,
                    listing: &listing,
                    usage: &second,
                },
            ],
            now(),
        );
        assert_eq!(planned(&plan), [("acme/atlas".to_owned(), vec![1])]);
    }

    #[test]
    fn a_plan_names_each_object_s_bytes_and_paths_and_each_repository_s_total() {
        let atlas = prefix("atlas");
        let listing = [
            stored(&atlas, 2, 2_000, 30 * DAY),
            stored(&atlas, 1, 1_000, 30 * DAY),
            stored(&atlas, 1, 1_000, 30 * DAY),
        ];
        let sets = usage(&[], &[1, 2], &[]);
        let input = LfsCleanupInput {
            prefix: &atlas,
            listing: &listing,
            usage: &sets,
        };
        let plan = LfsCleanupPlan::new(&[input], now());
        let cleanup = &plan.repositories()[0];
        assert_eq!(cleanup.objects().len(), 2);
        assert_eq!(cleanup.objects()[0].size, 1_000);
        assert_eq!(cleanup.objects()[0].paths, ["old1.bin"]);
        assert_eq!(cleanup.bytes(), 3_000);
        assert_eq!(plan.bytes(), 3_000);
        assert_eq!(plan.object_count(), 2);
    }

    // --- the property over generated histories ---

    /// The seed of the generated histories. A failure prints it with the
    /// history's number.
    const PROPERTY_SEED: u64 = 0x0010_5EED_C1EA_0001;

    /// The number of generated histories.
    const PROPERTY_HISTORIES: u64 = 4_000;

    /// A seeded generator of numbers, SplitMix64.
    struct Seeded(u64);

    impl Seeded {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }

        fn below(&mut self, bound: u64) -> u64 {
            self.next() % bound.max(1)
        }

        fn index(&mut self, length: usize) -> usize {
            self.below(length as u64) as usize
        }

        fn chance(&mut self, percent: u64) -> bool {
            self.below(100) < percent
        }
    }

    /// A ref's target: a commit, or a blob a tag names directly.
    #[derive(Debug, Clone)]
    enum Target {
        Commit(usize),
        Blob(String),
    }

    /// A generated history: each commit's tree of path to blob, its parents,
    /// and the pointer of each blob that is one.
    #[derive(Debug)]
    struct History {
        trees: Vec<BTreeMap<String, String>>,
        parents: Vec<Vec<usize>>,
        pointers: BTreeMap<String, LfsPointer>,
    }

    /// A local clone's refs into a history.
    #[derive(Debug)]
    struct CloneRefs {
        /// Branches, remote-tracking branches and checked-out commits.
        tips: Vec<usize>,
        /// Lightweight and annotated tags alike.
        tags: Vec<Target>,
        /// Refs that are neither, as a stash: reached by `--all` alone.
        others: Vec<usize>,
    }

    const PATHS: [&str; 5] = ["a.bin", "dir/b.bin", "c.dat", "dir/sub/d.bin", "e.psd"];

    /// Returns a blob of a generated history: a pointer to one of the
    /// objects, in one of two texts, or a plain file.
    fn random_blob(random: &mut Seeded, objects: u64) -> String {
        if random.chance(10) {
            return format!("plain{}", random.below(3));
        }
        let n = 1 + random.below(objects);
        if random.chance(20) {
            format!("crlf{n}")
        } else {
            format!("lf{n}")
        }
    }

    fn generate(random: &mut Seeded) -> (History, Vec<CloneRefs>) {
        let objects = 3 + random.below(10);
        let mut pointers = BTreeMap::new();
        for n in 1..=objects {
            let pointer = LfsPointer {
                oid: oid(n as u8),
                size: n * 10,
            };
            pointers.insert(format!("lf{n}"), pointer.clone());
            pointers.insert(format!("crlf{n}"), pointer);
        }
        let commit_count = 2 + random.index(15);
        let mut trees: Vec<BTreeMap<String, String>> = Vec::new();
        let mut parents: Vec<Vec<usize>> = Vec::new();
        for commit in 0..commit_count {
            let mut commit_parents = Vec::new();
            if commit > 0 && !random.chance(10) {
                let parent = if random.chance(70) {
                    commit - 1
                } else {
                    random.index(commit)
                };
                commit_parents.push(parent);
                if random.chance(20) {
                    commit_parents.push(random.index(commit));
                }
            }
            let mut tree = commit_parents
                .first()
                .map(|parent| trees[*parent].clone())
                .unwrap_or_default();
            for _ in 0..1 + random.below(3) {
                let path = PATHS[random.index(PATHS.len())].to_owned();
                if random.chance(15) {
                    tree.remove(&path);
                } else {
                    tree.insert(path, random_blob(random, objects));
                }
            }
            trees.push(tree);
            parents.push(commit_parents);
        }
        let clone_count = if random.chance(25) { 2 } else { 1 };
        let clones = (0..clone_count)
            .map(|_| {
                let tip_count = if random.chance(10) {
                    0
                } else {
                    1 + random.below(2)
                };
                let tips = (0..tip_count)
                    .map(|_| commit_count - 1 - random.index(commit_count.min(4)))
                    .collect();
                let mut tags: Vec<Target> = (0..random.below(3))
                    .map(|_| Target::Commit(random.index(commit_count)))
                    .collect();
                if random.chance(15) {
                    tags.push(Target::Blob(random_blob(random, objects)));
                }
                let others = (0..random.below(2))
                    .map(|_| random.index(commit_count))
                    .collect();
                CloneRefs { tips, tags, others }
            })
            .collect();
        (
            History {
                trees,
                parents,
                pointers,
            },
            clones,
        )
    }

    /// Returns what `git rev-list --objects` lists for commits: each commit,
    /// its root tree, and each blob of its tree with its path.
    fn tree_objects(history: &History, commits: &[usize]) -> Vec<GitListedObject> {
        let mut objects = Vec::new();
        for commit in commits {
            objects.push(GitListedObject {
                oid: format!("commit{commit}"),
                path: None,
            });
            objects.push(GitListedObject {
                oid: format!("tree{commit}"),
                path: Some(String::new()),
            });
            for (path, blob) in &history.trees[*commit] {
                objects.push(GitListedObject {
                    oid: blob.clone(),
                    path: Some(path.clone()),
                });
            }
        }
        objects
    }

    /// Returns what git lists of a clone: its tips, its tags, its history.
    fn listings(
        history: &History,
        refs: &CloneRefs,
    ) -> (
        Vec<GitListedObject>,
        Vec<GitListedObject>,
        Vec<GitListedObject>,
    ) {
        let tips = tree_objects(history, &refs.tips);
        let tag_commits: Vec<usize> = refs
            .tags
            .iter()
            .filter_map(|target| match target {
                Target::Commit(commit) => Some(*commit),
                Target::Blob(_) => None,
            })
            .collect();
        let tag_blobs: Vec<GitListedObject> = refs
            .tags
            .iter()
            .filter_map(|target| match target {
                Target::Blob(blob) => Some(GitListedObject {
                    oid: blob.clone(),
                    path: Some(String::new()),
                }),
                Target::Commit(_) => None,
            })
            .collect();
        let mut tags = tree_objects(history, &tag_commits);
        tags.extend(tag_blobs.iter().cloned());
        let mut reached = BTreeSet::new();
        let mut walk: Vec<usize> = refs
            .tips
            .iter()
            .chain(&tag_commits)
            .chain(&refs.others)
            .copied()
            .collect();
        while let Some(commit) = walk.pop() {
            if reached.insert(commit) {
                walk.extend(&history.parents[commit]);
            }
        }
        let reached: Vec<usize> = reached.into_iter().collect();
        let mut all = tree_objects(history, &reached);
        all.extend(tag_blobs);
        (tips, tags, all)
    }

    /// Returns the objects a clone's tips and tags reach, read slowly from
    /// each ref's own tree.
    fn reference_protected(history: &History, refs: &CloneRefs) -> BTreeSet<Oid> {
        let mut blobs: Vec<&String> = Vec::new();
        for commit in &refs.tips {
            blobs.extend(history.trees[*commit].values());
        }
        for target in &refs.tags {
            match target {
                Target::Commit(commit) => blobs.extend(history.trees[*commit].values()),
                Target::Blob(blob) => blobs.push(blob),
            }
        }
        blobs
            .into_iter()
            .filter_map(|blob| history.pointers.get(blob))
            .map(|pointer| pointer.oid.clone())
            .collect()
    }

    /// Returns the objects any commit every ref reaches names, read slowly.
    fn reference_known(history: &History, refs: &CloneRefs) -> BTreeSet<Oid> {
        let mut known = BTreeSet::new();
        for start in refs
            .tips
            .iter()
            .chain(&refs.others)
            .chain(refs.tags.iter().filter_map(|target| match target {
                Target::Commit(commit) => Some(commit),
                Target::Blob(_) => None,
            }))
        {
            let mut walk = vec![*start];
            while let Some(commit) = walk.pop() {
                for blob in history.trees[commit].values() {
                    if let Some(pointer) = history.pointers.get(blob) {
                        known.insert(pointer.oid.clone());
                    }
                }
                walk.extend(&history.parents[commit]);
            }
        }
        for target in &refs.tags {
            if let Target::Blob(blob) = target
                && let Some(pointer) = history.pointers.get(blob)
            {
                known.insert(pointer.oid.clone());
            }
        }
        known
    }

    /// Returns a storage listing of the generated objects and a few unknown
    /// ones: at their keys of the prefix, in the trash, under another
    /// prefix, some twice, at ages around the 7 days.
    fn random_listing(
        random: &mut Seeded,
        atlas: &RepositoryPrefix,
        objects: u8,
    ) -> Vec<ObjectInfo> {
        let other = prefix("other");
        let ages = [
            0,
            7 * DAY - 1,
            7 * DAY - HOUR,
            7 * DAY,
            8 * DAY,
            400 * DAY,
            400 * DAY,
            400 * DAY,
        ];
        let mut listing = Vec::new();
        for n in 1..=objects + 3 {
            let age = ages[random.index(ages.len())];
            let size = 1 + random.below(1000);
            let mut stored_at = now() - Duration::from_secs(age);
            if random.chance(5) {
                stored_at = now() + Duration::from_secs(DAY);
            }
            let place = random.below(10);
            let key = match place {
                0 => trash_key(atlas, &oid(n)),
                1 => object_key(&other, &oid(n)),
                _ => object_key(atlas, &oid(n)),
            };
            let object = ObjectInfo {
                key,
                size,
                stored_at,
            };
            if random.chance(10) {
                listing.push(object.clone());
            }
            if !random.chance(10) {
                listing.push(object);
            }
        }
        let count = listing.len();
        for _ in 0..count {
            let (a, b) = (random.index(count), random.index(count));
            listing.swap(a, b);
        }
        listing
    }

    #[test]
    fn no_object_a_tip_or_a_tag_reaches_is_ever_in_a_plan_of_a_generated_history() {
        let atlas = prefix("atlas");
        let mut planned_objects = 0;
        let mut guarded_objects = 0;
        for number in 0..PROPERTY_HISTORIES {
            let seed = PROPERTY_SEED ^ number.wrapping_mul(0x9E37_79B9);
            let mut random = Seeded(seed);
            let (history, clones) = generate(&mut random);
            let objects = (history.pointers.len() / 2) as u8;
            let listing = random_listing(&mut random, &atlas, objects);
            let usages: Vec<LfsUsage> = clones
                .iter()
                .map(|refs| {
                    let (tips, tags, all) = listings(&history, refs);
                    LfsUsage::from_listed(&tips, &tags, &all, &history.pointers)
                })
                .collect();
            let inputs: Vec<LfsCleanupInput<'_>> = usages
                .iter()
                .map(|usage| LfsCleanupInput {
                    prefix: &atlas,
                    listing: &listing,
                    usage,
                })
                .collect();
            let plan = LfsCleanupPlan::new(&inputs, now());
            let moved: BTreeSet<Oid> = plan
                .repositories()
                .iter()
                .flat_map(|cleanup| cleanup.objects().iter().map(|object| object.oid.clone()))
                .collect();
            let context = format!("seed {PROPERTY_SEED:#x}, history {number} (seed {seed:#x})");
            for refs in &clones {
                let protected = reference_protected(&history, refs);
                assert!(
                    moved.is_disjoint(&protected),
                    "{context}: moved {moved:?} protected {protected:?} {history:?} {refs:?}"
                );
            }
            guarded_objects += listing
                .iter()
                .filter(|object| {
                    let is_old = now()
                        .duration_since(object.stored_at)
                        .is_ok_and(|age| age.as_secs() >= 7 * DAY);
                    let oid = oid_of_key(&atlas, &object.key);
                    is_old
                        && oid.as_ref().is_some_and(|oid| {
                            object.key == object_key(&atlas, oid)
                                && clones
                                    .iter()
                                    .any(|refs| reference_protected(&history, refs).contains(oid))
                        })
                })
                .count();
            let mut expected: Option<BTreeSet<Oid>> = None;
            for refs in &clones {
                let protected = reference_protected(&history, refs);
                let known = reference_known(&history, refs);
                let this: BTreeSet<Oid> = listing
                    .iter()
                    .filter(|object| {
                        let Some(n) =
                            (1..=15_u8).find(|n| object.key == object_key(&atlas, &oid(*n)))
                        else {
                            return false;
                        };
                        let is_old = now()
                            .duration_since(object.stored_at)
                            .is_ok_and(|age| age.as_secs() >= 7 * DAY);
                        known.contains(&oid(n)) && !protected.contains(&oid(n)) && is_old
                    })
                    .map(|object| oid_of_key(&atlas, &object.key).unwrap())
                    .collect();
                expected = Some(match expected {
                    None => this,
                    Some(before) => before.intersection(&this).cloned().collect(),
                });
            }
            assert_eq!(moved, expected.unwrap(), "{context}");
            planned_objects += moved.len();
        }
        assert!(planned_objects > 1_500, "{planned_objects}");
        assert!(guarded_objects > 6_000, "{guarded_objects}");
    }

    #[test]
    fn the_size_of_a_plan_s_object_is_the_storage_s() {
        let atlas = prefix("atlas");
        let listing = [stored(&atlas, 1, 777, 30 * DAY)];
        let mut sets = usage(&[], &[1], &[]);
        sets.obsolete.get_mut(&oid(1)).unwrap().size = 5;
        let input = LfsCleanupInput {
            prefix: &atlas,
            listing: &listing,
            usage: &sets,
        };
        assert_eq!(LfsCleanupPlan::new(&[input], now()).bytes(), 777);
    }
}
