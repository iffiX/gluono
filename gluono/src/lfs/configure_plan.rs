//! The plan of configuring a repository's LFS: from the two files of the
//! commit at HEAD, the tracked patterns of the other attributes files and
//! what the person chose, the files to write with their bytes and the
//! commits to make. It is pure.

use crate::backends::RepositoryPrefix;
use crate::constants::{
    LFS_ATTRIBUTES_FILE_NAME, LFS_CONFIG_FILE_NAME, LFS_SITE_LFS_WORDS, LFS_STORAGE_PATH_PREFIX,
    SERVICE_HOST,
};
use crate::errors::Refusal;
use crate::lfs::{
    LfsConfig, LfsState, TrackedPattern, is_trackable_pattern, parse_tracked_patterns,
    rewrite_tracked_patterns,
};

/// Returns the text of a pair of bytes the parsers read, invalid UTF-8
/// replaced.
fn text_of(bytes: Option<&[u8]>) -> Option<String> {
    bytes.map(|bytes| String::from_utf8_lossy(bytes).into_owned())
}

/// Returns `.lfsconfig` with a section that names a storage through the
/// service appended, in the text's line ending.
fn lfs_config_with_storage(
    text: &[u8],
    service_port: u16,
    storage: &str,
    prefix: &RepositoryPrefix,
) -> Vec<u8> {
    let line_end: &[u8] = if text.windows(2).any(|pair| pair == b"\r\n") {
        b"\r\n"
    } else {
        b"\n"
    };
    let mut bytes = text.to_vec();
    if bytes.last().is_some_and(|last| *last != b'\n') {
        bytes.extend_from_slice(line_end);
    }
    bytes.extend_from_slice(b"[lfs]");
    bytes.extend_from_slice(line_end);
    let address = format!(
        "\turl = http://{SERVICE_HOST}:{service_port}{LFS_STORAGE_PATH_PREFIX}{storage}/{}",
        prefix.as_str()
    );
    bytes.extend_from_slice(address.as_bytes());
    bytes.extend_from_slice(line_end);
    bytes
}

/// Returns the patterns of a list, each once, in their first place.
fn unique(patterns: &[String]) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for pattern in patterns {
        if !seen.contains(pattern) {
            seen.push(pattern.clone());
        }
    }
    seen
}

/// Where a repository's LFS objects are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LfsStorageChoice {
    /// The site's own LFS: no `.lfsconfig` of Gluono's.
    SiteLfs,
    /// A storage of this machine, by name.
    Storage(String),
}

/// What the person chose for a repository's LFS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsConfigureChoice {
    /// The storage, or `None` to keep the repository's.
    pub storage: Option<LfsStorageChoice>,
    /// Every pattern of the top folder's `.gitattributes` after, in the
    /// order new lines are added.
    pub tracked_patterns: Vec<String>,
    /// Whether the files already committed are converted in a second commit.
    pub is_convert: bool,
    /// Whether the current branch is pushed after the commits.
    pub is_push: bool,
    /// The message of the first commit, or `None` for the default.
    pub message: Option<String>,
}

/// The two files of a repository's commit at HEAD, and the tracked
/// patterns of its other attributes files, which the plan leaves as they
/// are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LfsCommittedFiles {
    /// `.lfsconfig`, or `None` without one.
    pub lfs_config: Option<Vec<u8>>,
    /// `.gitattributes`, or `None` without one.
    pub git_attributes: Option<Vec<u8>>,
    /// The tracked patterns of every attributes file but the top folder's
    /// `.gitattributes`, in git's order.
    pub other_patterns: Vec<TrackedPattern>,
}

/// A file the plan writes at the top of the working tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsPlannedFile {
    /// The file's name, `.lfsconfig` or `.gitattributes`.
    pub name: &'static str,
    /// The file's whole new bytes.
    pub bytes: Vec<u8>,
}

/// The plan of configuring a repository's LFS: the files the first commit
/// holds, the conversion and the push.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsConfigurePlan {
    /// Where the repository keeps its objects after, or `None` for no LFS.
    pub storage: Option<LfsStorageChoice>,
    /// Every pattern of the top folder's `.gitattributes` after.
    pub tracked_patterns: Vec<String>,
    /// The tracked patterns of the other attributes files, as before.
    pub other_patterns: Vec<TrackedPattern>,
    /// The patterns the first commit starts to track, in order.
    pub added_patterns: Vec<String>,
    /// The patterns the first commit stops tracking, in order.
    pub removed_patterns: Vec<String>,
    /// The files the first commit writes and holds, `.lfsconfig` first. No
    /// file means no first commit.
    pub files: Vec<LfsPlannedFile>,
    /// The first commit's message.
    pub message: String,
    /// Whether the files already committed are converted in a second commit.
    pub is_convert: bool,
    /// The second commit's message.
    pub convert_message: String,
    /// Whether the current branch is pushed after the commits.
    pub is_push: bool,
}

impl LfsConfigurePlan {
    /// Returns the plan for a repository's committed files and the
    /// person's choice.
    ///
    /// # Arguments
    ///
    /// * `committed` - The two files of the commit at HEAD.
    /// * `choice` - What the person chose.
    /// * `prefix` - The repository's prefix, `<account>/<repository>` of its
    ///   site, or `None` when the folder is no clone of a site's repository.
    /// * `storages` - The names of this machine's storages.
    /// * `service_port` - The service's port, 23246 under `--dev`.
    ///
    /// # Errors
    ///
    /// Returns a [`Refusal`] with the code:
    ///
    /// * `pattern_invalid` for a pattern `.gitattributes` cannot hold.
    /// * `storage_fixed` when the repository uses a storage and another one
    ///   or site LFS was chosen.
    /// * `site_lfs_fixed` when the repository uses site LFS and a storage was
    ///   chosen.
    /// * `storage_not_chosen` when a repository with no LFS gets tracked
    ///   patterns and neither a storage nor site LFS.
    /// * `storage_unknown` for a storage this machine does not have.
    /// * `lfs_server_other` when `.lfsconfig` names another LFS server.
    /// * `repository_unknown` when a storage needs a prefix and there is none.
    pub fn new(
        committed: &LfsCommittedFiles,
        choice: &LfsConfigureChoice,
        prefix: Option<&RepositoryPrefix>,
        storages: &[String],
        service_port: u16,
    ) -> Result<Self, Refusal> {
        if let Some(pattern) = choice
            .tracked_patterns
            .iter()
            .find(|pattern| !is_trackable_pattern(pattern))
        {
            return Err(Refusal::pattern_invalid(pattern));
        }
        let tracked_patterns = unique(&choice.tracked_patterns);
        let lfs_config_text = text_of(committed.lfs_config.as_deref());
        let attributes_text = text_of(committed.git_attributes.as_deref());
        let current_patterns = attributes_text
            .as_deref()
            .map(parse_tracked_patterns)
            .unwrap_or_default();
        let every_pattern = current_patterns
            .iter()
            .map(|pattern| TrackedPattern::top(pattern))
            .chain(committed.other_patterns.iter().cloned())
            .collect();
        let state = LfsState::new(lfs_config_text.as_deref(), every_pattern, service_port);
        let mut files = Vec::new();
        let storage = match (&state, &choice.storage) {
            (LfsState::Storage { storage, .. }, None) => {
                Some(LfsStorageChoice::Storage(storage.clone()))
            }
            (LfsState::Storage { storage, .. }, Some(chosen)) => {
                if *chosen != LfsStorageChoice::Storage(storage.clone()) {
                    return Err(Refusal::storage_fixed(storage));
                }
                Some(chosen.clone())
            }
            (LfsState::SiteLfs { .. }, None | Some(LfsStorageChoice::SiteLfs)) => {
                Some(LfsStorageChoice::SiteLfs)
            }
            (LfsState::SiteLfs { .. }, Some(LfsStorageChoice::Storage(_))) => {
                return Err(Refusal::site_lfs_fixed());
            }
            (LfsState::NoLfs, None) if tracked_patterns.is_empty() => None,
            (LfsState::NoLfs, None) => return Err(Refusal::storage_not_chosen()),
            (LfsState::NoLfs, Some(LfsStorageChoice::SiteLfs)) => Some(LfsStorageChoice::SiteLfs),
            (LfsState::NoLfs, Some(LfsStorageChoice::Storage(name))) => {
                if !storages.contains(name) {
                    return Err(Refusal::storage_unknown(name));
                }
                let other = lfs_config_text.as_deref().map(LfsConfig::parse);
                if let Some(address) = other.and_then(|config| config.push_url.or(config.url)) {
                    return Err(Refusal::lfs_server_other(&address));
                }
                let prefix = prefix.ok_or_else(Refusal::repository_unknown)?;
                files.push(LfsPlannedFile {
                    name: LFS_CONFIG_FILE_NAME,
                    bytes: lfs_config_with_storage(
                        committed.lfs_config.as_deref().unwrap_or_default(),
                        service_port,
                        name,
                        prefix,
                    ),
                });
                Some(LfsStorageChoice::Storage(name.clone()))
            }
        };
        let attributes = committed.git_attributes.as_deref().unwrap_or_default();
        let rewritten = rewrite_tracked_patterns(attributes, &tracked_patterns);
        if rewritten != attributes {
            files.push(LfsPlannedFile {
                name: LFS_ATTRIBUTES_FILE_NAME,
                bytes: rewritten,
            });
        }
        let added_patterns: Vec<String> = tracked_patterns
            .iter()
            .filter(|pattern| !current_patterns.contains(pattern))
            .cloned()
            .collect();
        let removed_patterns: Vec<String> = current_patterns
            .iter()
            .filter(|pattern| !tracked_patterns.contains(pattern))
            .cloned()
            .collect();
        let storage_words = match &storage {
            Some(LfsStorageChoice::Storage(name)) => name.clone(),
            Some(LfsStorageChoice::SiteLfs) | None => LFS_SITE_LFS_WORDS.to_owned(),
        };
        let default_message = if !added_patterns.is_empty() {
            format!(
                "LFS: track {} in {storage_words}",
                added_patterns.join(", ")
            )
        } else if !removed_patterns.is_empty() {
            format!("LFS: untrack {}", removed_patterns.join(", "))
        } else {
            format!("LFS: store large files in {storage_words}")
        };
        let message = choice
            .message
            .clone()
            .filter(|message| !message.trim().is_empty())
            .unwrap_or(default_message);
        let convert_message = format!(
            "LFS: convert the committed files of {}",
            tracked_patterns.join(", ")
        );
        Ok(Self {
            storage,
            tracked_patterns,
            other_patterns: committed.other_patterns.clone(),
            added_patterns,
            removed_patterns,
            files,
            message,
            is_convert: choice.is_convert,
            convert_message,
            is_push: choice.is_push,
        })
    }

    /// Returns the plan's file of a name.
    pub fn file(&self, name: &str) -> Option<&LfsPlannedFile> {
        self.files.iter().find(|file| file.name == name)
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
    use crate::errors::RefusalCode;

    const PORT: u16 = 23245;
    const LFS_CONFIG: &str = "[lfs]\n\turl = http://127.0.0.1:23245/s/r2-main/acme/atlas\n";

    fn committed(lfs_config: Option<&str>, git_attributes: Option<&str>) -> LfsCommittedFiles {
        LfsCommittedFiles {
            lfs_config: lfs_config.map(|text| text.as_bytes().to_vec()),
            git_attributes: git_attributes.map(|text| text.as_bytes().to_vec()),
            other_patterns: Vec::new(),
        }
    }

    fn choice(storage: Option<LfsStorageChoice>, patterns: &[&str]) -> LfsConfigureChoice {
        LfsConfigureChoice {
            storage,
            tracked_patterns: patterns.iter().map(|p| (*p).to_owned()).collect(),
            is_convert: true,
            is_push: false,
            message: None,
        }
    }

    fn storage(name: &str) -> Option<LfsStorageChoice> {
        Some(LfsStorageChoice::Storage(name.to_owned()))
    }

    fn plan(
        committed: &LfsCommittedFiles,
        choice: &LfsConfigureChoice,
    ) -> Result<LfsConfigurePlan, Refusal> {
        let prefix = RepositoryPrefix::new("acme", "atlas").unwrap();
        let storages = ["r2-main".to_owned(), "lab-nas".to_owned()];
        LfsConfigurePlan::new(committed, choice, Some(&prefix), &storages, PORT)
    }

    fn names(plan: &LfsConfigurePlan) -> Vec<&str> {
        plan.files.iter().map(|file| file.name).collect()
    }

    fn text(plan: &LfsConfigurePlan, name: &str) -> String {
        String::from_utf8(plan.file(name).unwrap().bytes.clone()).unwrap()
    }

    #[test]
    fn a_repository_with_no_lfs_and_a_storage_gets_both_files() {
        let plan = plan(
            &committed(None, None),
            &choice(storage("r2-main"), &["*.blend", "*.psd"]),
        )
        .unwrap();
        assert_eq!(names(&plan), [".lfsconfig", ".gitattributes"]);
        assert_eq!(text(&plan, ".lfsconfig"), LFS_CONFIG);
        assert_eq!(
            text(&plan, ".gitattributes"),
            "*.blend filter=lfs diff=lfs merge=lfs -text\n*.psd filter=lfs diff=lfs merge=lfs -text\n"
        );
        assert_eq!(plan.message, "LFS: track *.blend, *.psd in r2-main");
        assert_eq!(plan.added_patterns, ["*.blend", "*.psd"]);
        assert!(plan.removed_patterns.is_empty());
        assert_eq!(plan.storage, storage("r2-main"));
        assert_eq!(
            plan.convert_message,
            "LFS: convert the committed files of *.blend, *.psd"
        );
        let patterns = parse_tracked_patterns(&text(&plan, ".gitattributes"))
            .iter()
            .map(|pattern| TrackedPattern::top(pattern))
            .collect();
        let state = LfsState::new(Some(&text(&plan, ".lfsconfig")), patterns, PORT);
        assert_eq!(
            state,
            LfsState::Storage {
                storage: "r2-main".to_owned(),
                prefix: "acme/atlas".to_owned(),
                tracked_patterns: vec![
                    TrackedPattern::top("*.blend"),
                    TrackedPattern::top("*.psd")
                ],
            }
        );
    }

    #[test]
    fn a_storage_and_no_pattern_commit_lfsconfig_alone() {
        let plan = plan(&committed(None, None), &choice(storage("lab-nas"), &[])).unwrap();
        assert_eq!(names(&plan), [".lfsconfig"]);
        assert_eq!(plan.message, "LFS: store large files in lab-nas");
    }

    #[test]
    fn site_lfs_on_a_repository_with_no_lfs_writes_gitattributes_alone() {
        let plan = plan(
            &committed(None, Some("*.sh text\n")),
            &choice(Some(LfsStorageChoice::SiteLfs), &["*.png"]),
        )
        .unwrap();
        assert_eq!(names(&plan), [".gitattributes"]);
        assert_eq!(
            text(&plan, ".gitattributes"),
            "*.sh text\n*.png filter=lfs diff=lfs merge=lfs -text\n"
        );
        assert_eq!(plan.message, "LFS: track *.png in site LFS");
        assert_eq!(plan.storage, Some(LfsStorageChoice::SiteLfs));
    }

    #[test]
    fn a_configured_storage_keeps_its_lfsconfig_and_changes_patterns_alone() {
        let attributes = "*.blend filter=lfs diff=lfs merge=lfs -text\n";
        let files = committed(Some(LFS_CONFIG), Some(attributes));
        for chosen in [None, storage("r2-main")] {
            let plan = plan(&files, &choice(chosen, &["*.blend", "*.wav"])).unwrap();
            assert_eq!(names(&plan), [".gitattributes"]);
            assert_eq!(plan.message, "LFS: track *.wav in r2-main");
        }
        let plan = plan(&files, &choice(None, &[])).unwrap();
        assert_eq!(names(&plan), [".gitattributes"]);
        assert_eq!(text(&plan, ".gitattributes"), "");
        assert_eq!(plan.message, "LFS: untrack *.blend");
        assert_eq!(plan.removed_patterns, ["*.blend"]);
    }

    #[test]
    fn the_storage_of_a_configured_repository_cannot_change() {
        let files = committed(Some(LFS_CONFIG), Some("*.bin filter=lfs\n"));
        for chosen in [storage("lab-nas"), Some(LfsStorageChoice::SiteLfs)] {
            let refusal = plan(&files, &choice(chosen, &["*.bin"])).unwrap_err();
            assert_eq!(refusal.code(), RefusalCode::StorageFixed);
            assert_eq!(refusal.parameters(), [("storage", "r2-main".to_owned())]);
        }
        let site = committed(None, Some("*.bin filter=lfs\n"));
        let refusal = plan(&site, &choice(storage("r2-main"), &["*.bin"])).unwrap_err();
        assert_eq!(refusal.code(), RefusalCode::SiteLfsFixed);
        let plan = plan(&site, &choice(None, &["*.bin", "*.iso"])).unwrap();
        assert_eq!(names(&plan), [".gitattributes"]);
        assert_eq!(plan.storage, Some(LfsStorageChoice::SiteLfs));
    }

    #[test]
    fn a_sub_folder_s_pattern_makes_site_lfs_and_stays_out_of_the_top_file() {
        let mut files = committed(None, Some("*.sh text\n"));
        files.other_patterns = vec![TrackedPattern {
            pattern: "*.bin".to_owned(),
            file: "assets/.gitattributes".to_owned(),
        }];
        let refusal = plan(&files, &choice(storage("r2-main"), &[])).unwrap_err();
        assert_eq!(refusal.code(), RefusalCode::SiteLfsFixed);
        let kept = plan(&files, &choice(None, &[])).unwrap();
        assert!(kept.files.is_empty());
        assert_eq!(kept.storage, Some(LfsStorageChoice::SiteLfs));
        assert_eq!(kept.other_patterns, files.other_patterns);
        let added = plan(&files, &choice(None, &["*.psd"])).unwrap();
        assert_eq!(
            text(&added, ".gitattributes"),
            "*.sh text\n*.psd filter=lfs diff=lfs merge=lfs -text\n"
        );
        assert_eq!(added.message, "LFS: track *.psd in site LFS");
    }

    #[test]
    fn nothing_changed_plans_no_file() {
        let attributes = "*.blend filter=lfs diff=lfs merge=lfs -text\n";
        let plan = plan(
            &committed(Some(LFS_CONFIG), Some(attributes)),
            &choice(None, &["*.blend", "*.blend"]),
        )
        .unwrap();
        assert!(plan.files.is_empty());
        let empty = self::plan(&committed(None, None), &choice(None, &[])).unwrap();
        assert!(empty.files.is_empty());
        assert_eq!(empty.storage, None);
    }

    #[test]
    fn a_repository_with_no_lfs_needs_a_choice_a_known_storage_and_a_prefix() {
        let refusal = plan(&committed(None, None), &choice(None, &["*.bin"])).unwrap_err();
        assert_eq!(refusal.code(), RefusalCode::StorageNotChosen);
        let refusal = plan(&committed(None, None), &choice(storage("nas"), &[])).unwrap_err();
        assert_eq!(refusal.code(), RefusalCode::StorageUnknown);
        let refusal = LfsConfigurePlan::new(
            &committed(None, None),
            &choice(storage("r2-main"), &["*.bin"]),
            None,
            &["r2-main".to_owned()],
            PORT,
        )
        .unwrap_err();
        assert_eq!(refusal.code(), RefusalCode::RepositoryUnknown);
        let plan = LfsConfigurePlan::new(
            &committed(None, None),
            &choice(Some(LfsStorageChoice::SiteLfs), &["*.bin"]),
            None,
            &[],
            PORT,
        )
        .unwrap();
        assert_eq!(names(&plan), [".gitattributes"]);
    }

    #[test]
    fn an_lfsconfig_of_another_server_is_refused_and_other_settings_are_kept() {
        let other = "[lfs]\n\turl = https://lfs.example.com/acme/atlas\n";
        let refusal = plan(
            &committed(Some(other), None),
            &choice(storage("r2-main"), &["*.bin"]),
        )
        .unwrap_err();
        assert_eq!(refusal.code(), RefusalCode::LfsServerOther);
        assert_eq!(
            refusal.parameters(),
            [("address", "https://lfs.example.com/acme/atlas".to_owned())]
        );
        let settings = "[lfs]\r\n\tfetchexclude = docs/**";
        let plan = plan(
            &committed(Some(settings), None),
            &choice(storage("r2-main"), &["*.bin"]),
        )
        .unwrap();
        assert_eq!(
            text(&plan, ".lfsconfig"),
            "[lfs]\r\n\tfetchexclude = docs/**\r\n[lfs]\r\n\turl = http://127.0.0.1:23245/s/r2-main/acme/atlas\r\n"
        );
    }

    #[test]
    fn a_checkout_s_port_names_the_storage_in_its_address() {
        let prefix = RepositoryPrefix::new("acme", "atlas").unwrap();
        let plan = LfsConfigurePlan::new(
            &committed(None, None),
            &choice(storage("lab-nas"), &[]),
            Some(&prefix),
            &["lab-nas".to_owned()],
            23246,
        )
        .unwrap();
        assert_eq!(
            text(&plan, ".lfsconfig"),
            "[lfs]\n\turl = http://127.0.0.1:23246/s/lab-nas/acme/atlas\n"
        );
    }

    #[test]
    fn an_invalid_pattern_is_refused() {
        let refusal = plan(
            &committed(None, None),
            &choice(storage("r2-main"), &["*.bin", "assets/"]),
        )
        .unwrap_err();
        assert_eq!(refusal.code(), RefusalCode::PatternInvalid);
        assert_eq!(refusal.parameters(), [("pattern", "assets/".to_owned())]);
    }

    #[test]
    fn the_person_s_message_replaces_the_default() {
        let mut chosen = choice(storage("r2-main"), &["*.bin"]);
        chosen.message = Some("Store binaries in R2.".to_owned());
        assert_eq!(
            plan(&committed(None, None), &chosen).unwrap().message,
            "Store binaries in R2."
        );
        chosen.message = Some("  ".to_owned());
        assert_eq!(
            plan(&committed(None, None), &chosen).unwrap().message,
            "LFS: track *.bin in r2-main"
        );
    }
}
