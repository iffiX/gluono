//! The plan of configuring a repository's LFS: from the two files of the
//! commit at HEAD, the other attributes files and what the person chose,
//! the files to write with their bytes and the commits to make. It is pure.

use crate::backends::RepositoryPrefix;
use crate::constants::{
    LFS_ATTRIBUTES_FILE_NAME, LFS_CONFIG_FILE_NAME, LFS_INFO_ATTRIBUTES_LABEL, LFS_LOCAL_SCOPE,
    LFS_SITE_LFS_WORDS, LFS_STORAGE_PATH_PREFIX, SERVICE_HOST,
};
use crate::errors::Refusal;
use crate::lfs::git_attributes::remove_tracked_patterns;
use crate::lfs::{
    LfsAttributeFiles, LfsConfig, LfsConfigureLeftover, LfsState, TrackedPattern,
    is_trackable_pattern, parse_tracked_patterns, rewrite_tracked_patterns,
};

/// Returns the text of a pair of bytes the parsers read, invalid UTF-8
/// replaced.
fn text_of(bytes: Option<&[u8]>) -> Option<String> {
    bytes.map(|bytes| String::from_utf8_lossy(bytes).into_owned())
}

/// Returns `.lfsconfig` with a section that names a storage through the
/// service appended, in the text's line ending. A text whose last line is
/// an empty `[lfs]` header gets the address under it.
fn lfs_config_with_storage(
    text: &[u8],
    named_port: u16,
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
    let last_line = String::from_utf8_lossy(&bytes)
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .map(|line| line.trim().to_ascii_lowercase());
    if last_line.as_deref() != Some("[lfs]") {
        bytes.extend_from_slice(b"[lfs]");
        bytes.extend_from_slice(line_end);
    }
    let address = format!(
        "\turl = http://{SERVICE_HOST}:{named_port}{LFS_STORAGE_PATH_PREFIX}{storage}/{}",
        prefix.as_str()
    );
    bytes.extend_from_slice(address.as_bytes());
    bytes.extend_from_slice(line_end);
    bytes
}

/// Returns `.lfsconfig` without its `url` and `pushurl` lines of the
/// `[lfs]` section. A value continued with `\` loses its continued lines
/// too, and every other byte stays.
fn lfs_config_without_addresses(text: &[u8]) -> Vec<u8> {
    let mut kept = Vec::with_capacity(text.len());
    let mut section = String::new();
    let mut is_continued_drop = false;
    for line in text.split_inclusive(|byte| *byte == b'\n') {
        let trimmed = String::from_utf8_lossy(line);
        let content = trimmed.trim_end_matches(['\r', '\n']);
        let is_continued = content.ends_with('\\');
        if is_continued_drop {
            is_continued_drop = is_continued;
            continue;
        }
        let start = content.trim_start();
        if let Some(header) = start.strip_prefix('[') {
            section = header
                .split(']')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
        } else if section == "lfs" {
            let key: String = start
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                .collect::<String>()
                .to_ascii_lowercase();
            if key == "url" || key == "pushurl" {
                is_continued_drop = is_continued;
                continue;
            }
        }
        kept.extend_from_slice(line);
    }
    kept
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

/// A setting of git's configuration that gives git-lfs an LFS address
/// before `.lfsconfig`: `lfs.url`, `lfs.pushurl`, or a remote's `lfsurl`
/// or `lfspushurl`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsAddressSetting {
    /// The scope git reads it from, as `local` or `global`.
    pub scope: String,
    /// The key, as `lfs.url`.
    pub key: String,
    /// The address.
    pub value: String,
}

impl LfsAddressSetting {
    /// Returns whether the clone's own configuration holds it.
    pub fn is_local(&self) -> bool {
        self.scope == LFS_LOCAL_SCOPE
    }

    /// Returns the address with the password of its user part masked, as
    /// `https://user:***@host/path`.
    pub fn shown_value(&self) -> String {
        shown_address(&self.value)
    }
}

/// Returns an address with the password of its user part masked.
pub fn shown_address(address: &str) -> String {
    let Some((scheme, rest)) = address.split_once("://") else {
        return address.to_owned();
    };
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let (authority, path) = rest.split_at(authority_end);
    match authority.rsplit_once('@') {
        Some((user, host)) if user.contains(':') => {
            let name = user.split(':').next().unwrap_or_default();
            format!("{scheme}://{name}:***@{host}{path}")
        }
        _ => address.to_owned(),
    }
}

/// What the person chose for a repository's LFS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsConfigureChoice {
    /// The storage, or `None` to keep the repository's.
    pub storage: Option<LfsStorageChoice>,
    /// Every tracked pattern after, as [`TrackedPattern::label`] shows it,
    /// in the order new lines are added. A pattern of another attributes
    /// file left out is removed from that file. Any text that is no label
    /// of another file is a pattern of the top folder's `.gitattributes`.
    pub tracked_patterns: Vec<String>,
    /// Whether the files already committed are converted in a second commit.
    pub is_convert: bool,
    /// Whether the current branch is pushed after the commits.
    pub is_push: bool,
    /// The message of the first commit, or `None` for the default.
    pub message: Option<String>,
}

/// The two files of a repository's commit at HEAD, and its other
/// attributes files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LfsCommittedFiles {
    /// `.lfsconfig`, or `None` without one.
    pub lfs_config: Option<Vec<u8>>,
    /// `.gitattributes`, or `None` without one.
    pub git_attributes: Option<Vec<u8>>,
    /// Every attributes file but the top folder's `.gitattributes`, in
    /// git's order, with the bytes a removal rewrites.
    pub other_files: Vec<LfsAttributesBytes>,
    /// The tracked patterns of every attributes file but the top folder's
    /// `.gitattributes` in the working tree, in git's order.
    pub other_patterns: Vec<TrackedPattern>,
    /// The settings of git's configuration that give git-lfs an LFS address
    /// before `.lfsconfig`, in every scope, in git's order.
    pub address_settings: Vec<LfsAddressSetting>,
    /// What a configure run the system stopped left, or `None`.
    /// `.git/info/attributes` of [`LfsCommittedFiles::other_files`] has its
    /// bytes from before that run.
    pub leftover: Option<LfsConfigureLeftover>,
}

impl LfsCommittedFiles {
    /// Returns every tracked pattern as [`TrackedPattern::label`] shows it:
    /// the top file's at HEAD, then those of
    /// [`LfsCommittedFiles::other_tracked_patterns`].
    pub fn tracked_labels(&self) -> Vec<String> {
        self.top_patterns()
            .into_iter()
            .chain(
                self.other_tracked_patterns()
                    .iter()
                    .map(TrackedPattern::label),
            )
            .collect()
    }

    /// Returns the tracked patterns as [`LfsCommittedFiles::tracked_labels`]
    /// shows them, without those to stop tracking.
    ///
    /// # Errors
    ///
    /// Returns a [`Refusal`] with the code `pattern_unknown` for the first
    /// pattern to stop tracking that names no tracked pattern.
    pub fn labels_without(&self, untracked: &[String]) -> Result<Vec<String>, Refusal> {
        let mut labels = self.tracked_labels();
        if let Some(unknown) = untracked.iter().find(|pattern| !labels.contains(pattern)) {
            return Err(Refusal::pattern_unknown(unknown));
        }
        labels.retain(|label| !untracked.contains(label));
        Ok(labels)
    }

    /// Returns the tracked patterns of the other attributes files: those of
    /// the working tree, then those only the bytes of
    /// [`LfsCommittedFiles::other_files`] hold.
    pub fn other_tracked_patterns(&self) -> Vec<TrackedPattern> {
        let mut patterns = self.other_patterns.clone();
        for pattern in self.base_files().tracked_patterns() {
            if !pattern.is_top() && !patterns.contains(&pattern) {
                patterns.push(pattern);
            }
        }
        patterns
    }

    /// Returns the address of another LFS server that `.lfsconfig` names, its
    /// push address before its address, or `None` when it names none or the
    /// service's.
    ///
    /// # Arguments
    ///
    /// * `named_port` - The port repositories name, 23246 under `--dev`.
    pub fn other_server_address(&self, named_port: u16) -> Option<String> {
        if matches!(self.state(named_port), LfsState::Storage { .. }) {
            return None;
        }
        let config = LfsConfig::parse(&text_of(self.lfs_config.as_deref())?);
        config.push_url.or(config.url)
    }

    /// Returns the state of the files at HEAD, before the site's LFS is
    /// asked.
    fn state(&self, named_port: u16) -> LfsState {
        let every_pattern = self
            .top_patterns()
            .iter()
            .map(|pattern| TrackedPattern::top(pattern))
            .chain(self.other_patterns.iter().cloned())
            .collect();
        LfsState::new(
            text_of(self.lfs_config.as_deref()).as_deref(),
            every_pattern,
            named_port,
        )
    }

    /// Returns the tracked patterns of the top folder's `.gitattributes` at
    /// HEAD.
    fn top_patterns(&self) -> Vec<String> {
        text_of(self.git_attributes.as_deref())
            .as_deref()
            .map(parse_tracked_patterns)
            .unwrap_or_default()
    }

    /// Returns the attributes files as a removal rewrites them: the top
    /// file at HEAD and each of [`LfsCommittedFiles::other_files`].
    fn base_files(&self) -> LfsAttributeFiles {
        let mut files: Vec<(String, String)> = text_of(self.git_attributes.as_deref())
            .map(|text| (LFS_ATTRIBUTES_FILE_NAME.to_owned(), text))
            .into_iter()
            .collect();
        let mut info = None;
        for file in &self.other_files {
            let Some(text) = text_of(file.bytes.as_deref()) else {
                continue;
            };
            if file.is_info() {
                info = Some(text);
            } else {
                files.push((file.path.clone(), text));
            }
        }
        LfsAttributeFiles::new(files, info)
    }
}

/// An attributes file other than the top folder's `.gitattributes`, and
/// the bytes a removal of one of its patterns rewrites.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsAttributesBytes {
    /// The file, as [`TrackedPattern::file`] names it.
    pub path: String,
    /// A `.gitattributes` at HEAD, or `None` when HEAD has none.
    /// `.git/info/attributes` as it is.
    pub bytes: Option<Vec<u8>>,
}

impl LfsAttributesBytes {
    /// Returns whether it is `.git/info/attributes`.
    pub fn is_info(&self) -> bool {
        self.path == LFS_INFO_ATTRIBUTES_LABEL
    }
}

/// A file the plan writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsPlannedFile {
    /// The file, from the top folder: `.lfsconfig`, `.gitattributes`,
    /// `design/.gitattributes` or `.git/info/attributes`.
    pub name: String,
    /// The file's whole new bytes.
    pub bytes: Vec<u8>,
}

impl LfsPlannedFile {
    /// Returns whether the first commit holds it. `.git/info/attributes` is
    /// written alone.
    pub fn is_committed(&self) -> bool {
        self.name != LFS_INFO_ATTRIBUTES_LABEL
    }
}

/// The plan of configuring a repository's LFS: the files the first commit
/// holds, the conversion and the push.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsConfigurePlan {
    /// Where the repository keeps its objects after, or `None` for no LFS.
    pub storage: Option<LfsStorageChoice>,
    /// Every pattern of the top folder's `.gitattributes` after.
    pub tracked_patterns: Vec<String>,
    /// The tracked patterns of the other attributes files after.
    pub other_patterns: Vec<TrackedPattern>,
    /// The patterns the top folder's `.gitattributes` starts to track, in
    /// order.
    pub added_patterns: Vec<String>,
    /// The patterns the plan stops tracking, each with its file, in order.
    pub removed_patterns: Vec<TrackedPattern>,
    /// The files the plan writes, `.lfsconfig` first, then `.gitattributes`
    /// and the other attributes files in git's order. The first commit
    /// holds each but `.git/info/attributes`, and no such file means no
    /// first commit.
    pub files: Vec<LfsPlannedFile>,
    /// The first commit's message.
    pub message: String,
    /// Whether the files already committed are converted in a second commit.
    pub is_convert: bool,
    /// The second commit's message.
    pub convert_message: String,
    /// Whether the current branch is pushed after the commits.
    pub is_push: bool,
    /// The settings of the clone's own configuration the run removes, in
    /// git's order.
    pub removed_settings: Vec<LfsAddressSetting>,
    /// The address of another LFS server that `.lfsconfig` names and the
    /// plan replaces, or `None`.
    pub replaced_address: Option<String>,
    /// Whether the push also uploads the objects the site's branches use,
    /// those the clone has. A repository whose patterns had nothing on the
    /// site's LFS gets a storage with it.
    pub is_upload_site_objects: bool,
    /// What a configure run the system stopped left, which the run removes
    /// before its writes, or `None`.
    pub leftover: Option<LfsConfigureLeftover>,
    /// Whether the run turns the repository's own LFS off on its site before
    /// its writes. The repository has a storage after, and its site refuses
    /// a push that adds a pointer whose object its own LFS lacks.
    pub is_site_lfs_off: bool,
}

impl LfsConfigurePlan {
    /// Returns whether a plan of a choice needs to know whether the site's
    /// LFS holds the repository's objects: a storage chosen for a repository
    /// with tracked patterns and no address of the service.
    ///
    /// # Arguments
    ///
    /// * `named_port` - The port repositories name, 23246 under `--dev`.
    pub fn needs_site_objects(
        committed: &LfsCommittedFiles,
        choice: &LfsConfigureChoice,
        named_port: u16,
    ) -> bool {
        matches!(choice.storage, Some(LfsStorageChoice::Storage(_)))
            && committed.state(named_port).is_site_lfs_read()
    }

    /// Returns whether a plan of a choice leaves the repository on a
    /// storage: a storage chosen, or the storage the repository has kept.
    ///
    /// # Arguments
    ///
    /// * `named_port` - The port repositories name, 23246 under `--dev`.
    pub fn has_storage_after(
        committed: &LfsCommittedFiles,
        choice: &LfsConfigureChoice,
        named_port: u16,
    ) -> bool {
        match &choice.storage {
            Some(LfsStorageChoice::Storage(_)) => true,
            Some(LfsStorageChoice::SiteLfs) => false,
            None => matches!(committed.state(named_port), LfsState::Storage { .. }),
        }
    }

    /// Returns the plan for a repository's committed files and the
    /// person's choice.
    ///
    /// # Arguments
    ///
    /// * `committed` - The two files of the commit at HEAD and the other
    ///   attributes files.
    /// * `choice` - What the person chose.
    /// * `prefix` - The repository's prefix in a storage, or `None` when the
    ///   folder is no clone of a site's repository.
    /// * `storages` - The names of this machine's storages.
    /// * `named_port` - The port repositories name, 23246 under `--dev`.
    /// * `is_site_holding` - Whether the site's LFS holds an object of the
    ///   repository, as [`LfsConfigurePlan::needs_site_objects`] asks for,
    ///   or `None` when it was not asked.
    ///
    /// # Errors
    ///
    /// Returns a [`Refusal`] with the code:
    ///
    /// * `pattern_invalid` for a pattern `.gitattributes` cannot hold.
    /// * `storage_fixed` when the repository uses a storage and another one
    ///   or site LFS was chosen.
    /// * `site_lfs_fixed` when the repository uses site LFS and a storage was
    ///   chosen: tracked patterns with no address of the service, and a
    ///   site's LFS that holds an object or was not asked.
    /// * `lfs_setting_outside` when a storage was chosen and a setting
    ///   outside the clone's own configuration gives an LFS address.
    /// * `storage_not_chosen` when a repository with no LFS gets tracked
    ///   patterns and neither a storage nor site LFS.
    /// * `storage_unknown` for a storage this machine does not have.
    /// * `repository_unknown` when a storage needs a prefix and there is none.
    pub fn new(
        committed: &LfsCommittedFiles,
        choice: &LfsConfigureChoice,
        prefix: Option<&RepositoryPrefix>,
        storages: &[String],
        named_port: u16,
        is_site_holding: Option<bool>,
    ) -> Result<Self, Refusal> {
        let chosen = unique(&choice.tracked_patterns);
        let others = committed.other_tracked_patterns();
        let (kept_others, removed_others): (Vec<TrackedPattern>, Vec<TrackedPattern>) = others
            .into_iter()
            .partition(|other| chosen.contains(&other.label()));
        let tracked_patterns: Vec<String> = chosen
            .into_iter()
            .filter(|pattern| !kept_others.iter().any(|other| other.label() == *pattern))
            .collect();
        if let Some(pattern) = tracked_patterns
            .iter()
            .find(|pattern| !is_trackable_pattern(pattern))
        {
            return Err(Refusal::pattern_invalid(pattern));
        }
        let current_patterns = committed.top_patterns();
        let state = committed.state(named_port);
        let mut files = Vec::new();
        let mut removed_settings = Vec::new();
        let mut replaced_address = None;
        let mut is_upload_site_objects = false;
        let mut choose_storage = |name: &String, files: &mut Vec<LfsPlannedFile>| {
            if !storages.contains(name) {
                return Err(Refusal::storage_unknown(name));
            }
            if let Some(outside) = committed
                .address_settings
                .iter()
                .find(|setting| !setting.is_local())
            {
                return Err(Refusal::lfs_setting_outside(&outside.key, &outside.scope));
            }
            replaced_address = committed.other_server_address(named_port);
            let prefix = prefix.ok_or_else(Refusal::repository_unknown)?;
            let kept =
                lfs_config_without_addresses(committed.lfs_config.as_deref().unwrap_or_default());
            files.push(LfsPlannedFile {
                name: LFS_CONFIG_FILE_NAME.to_owned(),
                bytes: lfs_config_with_storage(&kept, named_port, name, prefix),
            });
            removed_settings = committed.address_settings.clone();
            Ok(Some(LfsStorageChoice::Storage(name.clone())))
        };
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
            (LfsState::SiteLfs { .. }, Some(LfsStorageChoice::Storage(name)))
                if is_site_holding == Some(false) =>
            {
                is_upload_site_objects = true;
                choose_storage(name, &mut files)?
            }
            (LfsState::SiteLfs { .. }, Some(LfsStorageChoice::Storage(_))) => {
                return Err(Refusal::site_lfs_fixed());
            }
            (LfsState::NoLfs { .. }, None) if tracked_patterns.is_empty() => None,
            (LfsState::NoLfs { .. }, None) => return Err(Refusal::storage_not_chosen()),
            (LfsState::NoLfs { .. }, Some(LfsStorageChoice::SiteLfs)) => {
                Some(LfsStorageChoice::SiteLfs)
            }
            (LfsState::NoLfs { .. }, Some(LfsStorageChoice::Storage(name))) => {
                choose_storage(name, &mut files)?
            }
        };
        let attributes = committed.git_attributes.as_deref().unwrap_or_default();
        let rewritten = rewrite_tracked_patterns(attributes, &tracked_patterns);
        if rewritten != attributes {
            files.push(LfsPlannedFile {
                name: LFS_ATTRIBUTES_FILE_NAME.to_owned(),
                bytes: rewritten,
            });
        }
        let lfs_macros = committed.base_files().lfs_macros();
        for file in &committed.other_files {
            let removed: Vec<String> = removed_others
                .iter()
                .filter(|pattern| pattern.file == file.path)
                .map(|pattern| pattern.pattern.clone())
                .collect();
            if removed.is_empty() {
                continue;
            }
            files.push(LfsPlannedFile {
                name: file.path.clone(),
                bytes: remove_tracked_patterns(
                    file.bytes.as_deref().unwrap_or_default(),
                    &removed,
                    &lfs_macros,
                    file.is_info(),
                ),
            });
        }
        let added_patterns: Vec<String> = tracked_patterns
            .iter()
            .filter(|pattern| !current_patterns.contains(pattern))
            .cloned()
            .collect();
        let removed_patterns: Vec<TrackedPattern> = current_patterns
            .iter()
            .filter(|pattern| !tracked_patterns.contains(pattern))
            .map(|pattern| TrackedPattern::top(pattern))
            .chain(removed_others)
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
            let labels: Vec<String> = removed_patterns.iter().map(TrackedPattern::label).collect();
            format!("LFS: untrack {}", labels.join(", "))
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
            other_patterns: kept_others,
            added_patterns,
            removed_patterns,
            files,
            message,
            is_convert: choice.is_convert,
            convert_message,
            is_push: choice.is_push,
            removed_settings,
            replaced_address,
            is_upload_site_objects,
            leftover: committed.leftover.clone(),
            is_site_lfs_off: false,
        })
    }

    /// Returns the plan with the repository's own LFS turned off on its
    /// site when the plan leaves it on a storage and the site refuses a
    /// push that adds a pointer whose object its own LFS lacks.
    ///
    /// # Arguments
    ///
    /// * `is_site_lfs_check_on` - What [`crate::sites::site_lfs_check_of_plan`]
    ///   returned.
    #[must_use]
    pub fn with_site_lfs_check(mut self, is_site_lfs_check_on: bool) -> Self {
        self.is_site_lfs_off =
            is_site_lfs_check_on && matches!(self.storage, Some(LfsStorageChoice::Storage(_)));
        self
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
            other_files: Vec::new(),
            other_patterns: Vec::new(),
            address_settings: Vec::new(),
            leftover: None,
        }
    }

    fn setting(scope: &str, key: &str, value: &str) -> LfsAddressSetting {
        LfsAddressSetting {
            scope: scope.to_owned(),
            key: key.to_owned(),
            value: value.to_owned(),
        }
    }

    fn plan_held(
        committed: &LfsCommittedFiles,
        choice: &LfsConfigureChoice,
        is_site_holding: Option<bool>,
    ) -> Result<LfsConfigurePlan, Refusal> {
        let prefix = RepositoryPrefix::new("acme", "atlas").unwrap();
        let storages = ["r2-main".to_owned(), "lab-nas".to_owned()];
        LfsConfigurePlan::new(
            committed,
            choice,
            Some(&prefix),
            &storages,
            PORT,
            is_site_holding,
        )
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
        LfsConfigurePlan::new(committed, choice, Some(&prefix), &storages, PORT, None)
    }

    fn names(plan: &LfsConfigurePlan) -> Vec<&str> {
        plan.files.iter().map(|file| file.name.as_str()).collect()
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
        assert_eq!(plan.removed_patterns, [TrackedPattern::top("*.blend")]);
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
    fn a_sub_folder_s_pattern_makes_site_lfs_and_a_kept_one_stays_out_of_the_top_file() {
        let mut files = committed(None, Some("*.sh text\n"));
        files.other_patterns = vec![TrackedPattern {
            pattern: "*.bin".to_owned(),
            file: "assets/.gitattributes".to_owned(),
        }];
        let refusal = plan(&files, &choice(storage("r2-main"), &["*.bin (assets/)"])).unwrap_err();
        assert_eq!(refusal.code(), RefusalCode::SiteLfsFixed);
        let kept = plan(&files, &choice(None, &["*.bin (assets/)"])).unwrap();
        assert!(kept.files.is_empty());
        assert_eq!(kept.storage, Some(LfsStorageChoice::SiteLfs));
        assert_eq!(kept.other_patterns, files.other_patterns);
        let added = plan(&files, &choice(None, &["*.bin (assets/)", "*.psd"])).unwrap();
        assert_eq!(
            text(&added, ".gitattributes"),
            "*.sh text\n*.psd filter=lfs diff=lfs merge=lfs -text\n"
        );
        assert_eq!(added.message, "LFS: track *.psd in site LFS");
    }

    /// Returns committed files with other attributes files, each at HEAD
    /// and in the working tree as the same text.
    fn with_others(top: Option<&str>, others: &[(&str, &str)]) -> LfsCommittedFiles {
        let mut files = committed(Some(LFS_CONFIG), top);
        files.other_files = others
            .iter()
            .map(|(path, text)| LfsAttributesBytes {
                path: (*path).to_owned(),
                bytes: Some(text.as_bytes().to_vec()),
            })
            .collect();
        files.other_patterns = files.other_tracked_patterns();
        files
    }

    #[test]
    fn a_pattern_of_another_file_left_out_is_removed_from_that_file_alone() {
        let files = with_others(
            Some("*.png filter=lfs\n"),
            &[
                (
                    "design/.gitattributes",
                    "# Art.\r\n*.psd filter=lfs\r\n*.ai text\r\n",
                ),
                (".git/info/attributes", "*.dat filter=lfs\n"),
            ],
        );
        assert_eq!(
            files.tracked_labels(),
            ["*.png", "*.psd (design/)", "*.dat (.git/info/attributes)"]
        );
        let plan = plan(
            &files,
            &choice(None, &["*.dat (.git/info/attributes)", "*.png"]),
        )
        .unwrap();
        assert_eq!(names(&plan), ["design/.gitattributes"]);
        assert_eq!(
            text(&plan, "design/.gitattributes"),
            "# Art.\r\n*.ai text\r\n"
        );
        assert_eq!(plan.message, "LFS: untrack *.psd (design/)");
        assert_eq!(plan.tracked_patterns, ["*.png"]);
        assert_eq!(plan.other_patterns.len(), 1);
        assert!(plan.file("design/.gitattributes").unwrap().is_committed());

        let both = self::plan(&files, &choice(None, &["*.dat (.git/info/attributes)"])).unwrap();
        assert_eq!(
            names(&both),
            [".gitattributes", "design/.gitattributes"],
            "one plan, two files"
        );
        assert_eq!(both.message, "LFS: untrack *.png, *.psd (design/)");

        let info = self::plan(&files, &choice(None, &["*.png", "*.psd (design/)"])).unwrap();
        assert_eq!(names(&info), [".git/info/attributes"]);
        assert_eq!(text(&info, ".git/info/attributes"), "");
        assert!(!info.file(".git/info/attributes").unwrap().is_committed());
    }

    #[test]
    fn a_macro_line_of_a_sub_folder_goes_and_the_top_definition_stays() {
        let files = with_others(
            Some("[attr]big filter=lfs diff=lfs merge=lfs -text\n"),
            &[("models/.gitattributes", "*.ckpt big\n*.npz -big\n")],
        );
        assert_eq!(files.tracked_labels(), ["*.ckpt (models/)"]);
        let plan = plan(&files, &choice(None, &[])).unwrap();
        assert_eq!(names(&plan), ["models/.gitattributes"]);
        assert_eq!(text(&plan, "models/.gitattributes"), "*.npz -big\n");
    }

    #[test]
    fn a_label_only_head_holds_is_removed_and_a_working_tree_label_kept_is_no_new_pattern() {
        let mut files = with_others(None, &[("art/.gitattributes", "*.psd filter=lfs\n")]);
        files.other_patterns = Vec::new();
        let plan = plan(&files, &choice(None, &[])).unwrap();
        assert_eq!(names(&plan), ["art/.gitattributes"]);
        assert_eq!(text(&plan, "art/.gitattributes"), "");

        let mut untracked = with_others(None, &[]);
        untracked.other_files = vec![LfsAttributesBytes {
            path: "art/.gitattributes".to_owned(),
            bytes: None,
        }];
        untracked.other_patterns = vec![TrackedPattern {
            pattern: "*.psd".to_owned(),
            file: "art/.gitattributes".to_owned(),
        }];
        let kept = self::plan(&untracked, &choice(None, &["*.psd (art/)"])).unwrap();
        assert!(kept.files.is_empty());
        assert!(kept.tracked_patterns.is_empty());
        let removed = self::plan(&untracked, &choice(None, &[])).unwrap();
        assert_eq!(names(&removed), ["art/.gitattributes"]);
        assert_eq!(text(&removed, "art/.gitattributes"), "");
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
            None,
        )
        .unwrap_err();
        assert_eq!(refusal.code(), RefusalCode::RepositoryUnknown);
        let plan = LfsConfigurePlan::new(
            &committed(None, None),
            &choice(Some(LfsStorageChoice::SiteLfs), &["*.bin"]),
            None,
            &[],
            PORT,
            None,
        )
        .unwrap();
        assert_eq!(names(&plan), [".gitattributes"]);
    }

    #[test]
    fn an_lfsconfig_of_another_server_is_replaced_and_other_settings_are_kept() {
        let other = "[lfs]\n\turl = https://lfs.example.com/acme/atlas\n\tpushurl = https://user:secret@lfs.example.com/p\n\tfetchexclude = docs/**\n";
        let plan = plan(
            &committed(Some(other), None),
            &choice(storage("r2-main"), &[]),
        )
        .unwrap();
        assert_eq!(
            plan.replaced_address.as_deref(),
            Some("https://user:secret@lfs.example.com/p")
        );
        assert_eq!(
            shown_address(plan.replaced_address.as_deref().unwrap()),
            "https://user:***@lfs.example.com/p"
        );
        assert_eq!(
            text(&plan, ".lfsconfig"),
            "[lfs]\n\tfetchexclude = docs/**\n[lfs]\n\turl = http://127.0.0.1:23245/s/r2-main/acme/atlas\n"
        );
        let alone = self::plan(
            &committed(Some("[lfs]\n\turl = https://lfs.example.com/a\n"), None),
            &choice(storage("r2-main"), &[]),
        )
        .unwrap();
        assert_eq!(text(&alone, ".lfsconfig"), LFS_CONFIG);
        let settings = "[lfs]\r\n\tfetchexclude = docs/**";
        let kept = self::plan(
            &committed(Some(settings), None),
            &choice(storage("r2-main"), &["*.bin"]),
        )
        .unwrap();
        assert_eq!(kept.replaced_address, None);
        assert_eq!(
            text(&kept, ".lfsconfig"),
            "[lfs]\r\n\tfetchexclude = docs/**\r\n[lfs]\r\n\turl = http://127.0.0.1:23245/s/r2-main/acme/atlas\r\n"
        );
    }

    #[test]
    fn patterns_with_nothing_on_the_site_take_a_storage_and_upload_the_site_s_objects() {
        let files = committed(None, Some("*.bin filter=lfs diff=lfs merge=lfs -text\n"));
        let chosen = choice(storage("lab-nas"), &["*.bin"]);
        assert!(LfsConfigurePlan::needs_site_objects(&files, &chosen, PORT));
        assert!(!LfsConfigurePlan::needs_site_objects(
            &files,
            &choice(Some(LfsStorageChoice::SiteLfs), &["*.bin"]),
            PORT
        ));
        assert!(!LfsConfigurePlan::needs_site_objects(
            &committed(None, None),
            &chosen,
            PORT
        ));
        let plan = plan_held(&files, &chosen, Some(false)).unwrap();
        assert_eq!(plan.storage, storage("lab-nas"));
        assert_eq!(names(&plan), [".lfsconfig"]);
        assert!(plan.is_upload_site_objects);
        for asked in [Some(true), None] {
            let refusal = plan_held(&files, &chosen, asked).unwrap_err();
            assert_eq!(refusal.code(), RefusalCode::SiteLfsFixed);
        }
        let kept = plan_held(&files, &choice(None, &["*.bin", "*.png"]), Some(false)).unwrap();
        assert_eq!(kept.storage, Some(LfsStorageChoice::SiteLfs));
        assert!(!kept.is_upload_site_objects);
    }

    #[test]
    fn the_clone_s_own_lfs_settings_are_removed_and_others_refuse_a_storage() {
        let mut files = committed(None, None);
        files.address_settings = vec![
            setting(
                "local",
                "lfs.url",
                "http://127.0.0.1:9/no-lfs-storage-until-gluono",
            ),
            setting(
                "local",
                "remote.origin.lfspushurl",
                "https://lfs.example.com/p",
            ),
        ];
        let plan = plan(&files, &choice(storage("lab-nas"), &["*.bin"])).unwrap();
        assert_eq!(plan.removed_settings, files.address_settings);
        assert!(!plan.is_upload_site_objects);
        let site = plan_held(
            &files,
            &choice(Some(LfsStorageChoice::SiteLfs), &["*.bin"]),
            None,
        )
        .unwrap();
        assert!(site.removed_settings.is_empty());
        files
            .address_settings
            .push(setting("global", "lfs.url", "https://lfs.example.com/all"));
        let refusal = self::plan(&files, &choice(storage("lab-nas"), &["*.bin"])).unwrap_err();
        assert_eq!(refusal.code(), RefusalCode::LfsSettingOutside);
        assert_eq!(
            refusal.parameters(),
            [
                ("key", "lfs.url".to_owned()),
                ("scope", "global".to_owned())
            ]
        );
    }

    #[test]
    fn an_lfsconfig_loses_its_addresses_and_their_continued_lines_alone() {
        let text = b"# note\n[lfs]\n\tURL = https://a/b \\\n\t  c\n\tconcurrenttransfers = 3\n[lfs \"https://x\"]\n\turl = keep\n";
        assert_eq!(
            String::from_utf8(lfs_config_without_addresses(text)).unwrap(),
            "# note\n[lfs]\n\tconcurrenttransfers = 3\n[lfs \"https://x\"]\n\turl = keep\n"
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
            None,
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

    #[test]
    fn a_pattern_to_stop_tracking_must_name_a_tracked_pattern() {
        let files = with_others(
            Some("*.psd filter=lfs diff=lfs merge=lfs -text\n"),
            &[(
                "design/.gitattributes",
                "*.psd filter=lfs diff=lfs merge=lfs -text\n",
            )],
        );
        let kept = files.labels_without(&["*.psd".to_owned()]).unwrap();
        assert_eq!(kept, ["*.psd (design/)"]);
        let refusal = files.labels_without(&["*.ps".to_owned()]).unwrap_err();
        assert_eq!(refusal.code(), RefusalCode::PatternUnknown);
        assert_eq!(refusal.parameters(), [("pattern", "*.ps".to_owned())]);
    }
}
