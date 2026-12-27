//! What a configure run the system stopped left in a repository, and the
//! record a run keeps in the git directory so the next run tells its
//! leftover from the person's changes. A file is the stopped run's when its
//! version at HEAD is the one the run started from, and it holds its bytes
//! from before the run or the bytes the run wrote with their moment.

use std::path::PathBuf;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::constants::{
    LFS_CONVERT_INDEX_FILE_NAME, LFS_INFO_ATTRIBUTES_LABEL, LFS_TEMPORARY_FILE_INFIX,
    LFS_TEMPORARY_FILE_SUFFIX,
};
use crate::system::GitIndexEntry;

/// Returns the name of the temporary file a configure writes beside a file
/// of a name: `<name>.gluono-<process id>.tmp`.
pub(crate) fn temporary_name(name: &str, process: u32) -> String {
    format!("{name}{LFS_TEMPORARY_FILE_INFIX}{process}{LFS_TEMPORARY_FILE_SUFFIX}")
}

/// Returns whether a file name is a temporary file a configure writes
/// beside a file of a name.
pub(crate) fn is_temporary_of(file_name: &str, name: &str) -> bool {
    file_name
        .strip_prefix(name)
        .and_then(|rest| rest.strip_prefix(LFS_TEMPORARY_FILE_INFIX))
        .and_then(|rest| rest.strip_suffix(LFS_TEMPORARY_FILE_SUFFIX))
        .is_some_and(is_process_number)
}

/// Returns whether a file name of the git directory is the temporary index
/// of a conversion, or git's lock of it.
pub(crate) fn is_convert_index(file_name: &str) -> bool {
    file_name
        .strip_prefix(LFS_CONVERT_INDEX_FILE_NAME)
        .map(|rest| rest.strip_suffix(".lock").unwrap_or(rest))
        .is_some_and(is_process_number)
}

/// Returns whether a text is a process id in decimal.
fn is_process_number(text: &str) -> bool {
    !text.is_empty() && text.len() <= 10 && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// What a configure run the system stopped left: the files to put back and
/// the temporary files to remove. A plan names it, and the run that applies
/// the plan removes it before its own writes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LfsConfigureLeftover {
    /// What puts back each file of the stopped run that differs from its
    /// state before that run, in the record's order.
    pub(crate) put_backs: Vec<LfsPutBack>,
    /// The temporary files to remove.
    pub(crate) temporary_files: Vec<LfsTemporaryFile>,
    /// Whether a record of the stopped run is there to remove.
    pub(crate) is_recorded: bool,
    /// git's lock of the index, which a git the stopped run started left,
    /// or `None`.
    pub(crate) index_lock: Option<LfsTemporaryFile>,
}

impl LfsConfigureLeftover {
    /// Returns the files put back, then the temporary files removed, as
    /// paths from the top folder or as git's directory names them.
    pub fn named_files(&self) -> Vec<String> {
        self.put_backs
            .iter()
            .map(|put_back| put_back.name.clone())
            .chain(self.temporary_files.iter().map(|file| file.name.clone()))
            .collect()
    }

    /// Returns git's lock of the index that the run removes, as a path from
    /// the top folder, or `None`.
    pub fn index_lock_name(&self) -> Option<&str> {
        self.index_lock.as_ref().map(|lock| lock.name.as_str())
    }

    /// Returns whether the run removes or puts back anything.
    pub fn is_named(&self) -> bool {
        !self.put_backs.is_empty() || !self.temporary_files.is_empty() || self.index_lock.is_some()
    }
}

/// A temporary file a stopped configure run left, its own or its git's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LfsTemporaryFile {
    /// The path from the top folder with `/` between its parts, or the whole
    /// path outside it.
    pub(crate) name: String,
    /// The file.
    pub(crate) path: PathBuf,
}

/// What puts a file of a stopped run back as it was before that run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LfsPutBack {
    /// The file, as the plan names it.
    pub(crate) name: String,
    /// The file's bytes before the run, or `None` for no file, when the
    /// file holds the run's bytes.
    pub(crate) bytes: Option<Option<Vec<u8>>>,
    /// The file's index entries now and before the run, when the run
    /// added the file.
    pub(crate) entries: Option<(Vec<GitIndexEntry>, Vec<GitIndexEntry>)>,
}

/// The record of a configure run: each file the plan writes, as it was
/// before the run, as the run writes it, and the index entries before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LfsRunRecord {
    /// Each file the plan writes, in the plan's order.
    pub(crate) files: Vec<LfsRunFile>,
    /// The index entries of the files the first commit holds, before the
    /// run.
    pub(crate) entries: Vec<GitIndexEntry>,
    /// Whether the run started to add the files to the index.
    pub(crate) is_adding: bool,
}

impl LfsRunRecord {
    /// Returns what puts each file back, or `None` when a file holds a
    /// change the record does not explain: the person's.
    ///
    /// # Arguments
    ///
    /// * `found` - Each file of the record as it is now, in the record's
    ///   order.
    pub(crate) fn put_backs(&self, found: &[LfsFoundFile]) -> Option<Vec<LfsPutBack>> {
        if found.len() != self.files.len() {
            return None;
        }
        let mut put_backs = Vec::new();
        for (file, now) in self.files.iter().zip(found) {
            if now.head != file.head {
                continue;
            }
            let bytes = if now.bytes == file.before {
                None
            } else if now.bytes.as_deref() == Some(file.planned.as_slice())
                && file.written_at.is_some()
                && now.modified == file.written_at
            {
                Some(file.before.clone())
            } else {
                return None;
            };
            let before: Vec<GitIndexEntry> = self
                .entries
                .iter()
                .filter(|entry| entry.path == file.name)
                .cloned()
                .collect();
            let entries = if !file.is_committed() || now.entries == before {
                None
            } else if self.is_adding && now.is_added_as_planned(&file.name) {
                Some((now.entries.clone(), before))
            } else {
                return None;
            };
            if bytes.is_some() || entries.is_some() {
                put_backs.push(LfsPutBack {
                    name: file.name.clone(),
                    bytes,
                    entries,
                });
            }
        }
        Some(put_backs)
    }
}

/// A file of a configure run's record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LfsRunFile {
    /// The file, as the plan names it.
    pub(crate) name: String,
    /// Its bytes at HEAD when the run started, or `None` for no such file
    /// and for `.git/info/attributes`.
    pub(crate) head: Option<Vec<u8>>,
    /// Its bytes before the run, or `None` for no file.
    pub(crate) before: Option<Vec<u8>>,
    /// The bytes the run writes.
    pub(crate) planned: Vec<u8>,
    /// The moment of the file the run wrote, as the file system keeps it,
    /// or `None` before the run wrote it.
    pub(crate) written_at: Option<SystemTime>,
}

impl LfsRunFile {
    /// Returns whether the first commit holds the file.
    pub(crate) fn is_committed(&self) -> bool {
        self.name != LFS_INFO_ATTRIBUTES_LABEL
    }
}

/// A file of a record as the next run finds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LfsFoundFile {
    /// Its bytes at HEAD, or `None` for no such file and for
    /// `.git/info/attributes`.
    pub(crate) head: Option<Vec<u8>>,
    /// Its bytes, or `None` for no file.
    pub(crate) bytes: Option<Vec<u8>>,
    /// The moment the file system keeps for it, or `None` for no file.
    pub(crate) modified: Option<SystemTime>,
    /// Its index entries.
    pub(crate) entries: Vec<GitIndexEntry>,
    /// The blob `git add` gives the run's bytes at its path, or `None` when
    /// the run had not started to add.
    pub(crate) planned_oid: Option<String>,
}

impl LfsFoundFile {
    /// Returns whether the index holds the file as `git add` of the run's
    /// bytes leaves it: one entry with no conflict, of the run's blob.
    fn is_added_as_planned(&self, name: &str) -> bool {
        match self.entries.as_slice() {
            [entry] => {
                entry.path == name
                    && entry.stage == "0"
                    && Some(&entry.oid) == self.planned_oid.as_ref()
            }
            _ => false,
        }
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
    use std::time::Duration;

    use super::*;

    fn entry(path: &str, oid: &str) -> GitIndexEntry {
        GitIndexEntry {
            mode: "100644".to_owned(),
            oid: oid.to_owned(),
            stage: "0".to_owned(),
            path: path.to_owned(),
        }
    }

    fn moment() -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000)
    }

    /// A record of `.gitattributes`, committed as `head`, written as `new`.
    fn record(is_written: bool, is_adding: bool) -> LfsRunRecord {
        LfsRunRecord {
            files: vec![LfsRunFile {
                name: ".gitattributes".to_owned(),
                head: Some(b"head".to_vec()),
                before: Some(b"head".to_vec()),
                planned: b"new".to_vec(),
                written_at: is_written.then(moment),
            }],
            entries: vec![entry(".gitattributes", "h1")],
            is_adding,
        }
    }

    fn found(bytes: &[u8], modified: SystemTime, oid: &str) -> LfsFoundFile {
        LfsFoundFile {
            head: Some(b"head".to_vec()),
            bytes: Some(bytes.to_vec()),
            modified: Some(modified),
            entries: vec![entry(".gitattributes", oid)],
            planned_oid: Some("n1".to_owned()),
        }
    }

    #[test]
    fn a_file_as_before_the_run_needs_nothing() {
        let put_backs = record(true, true)
            .put_backs(&[found(b"head", moment(), "h1")])
            .unwrap();
        assert!(put_backs.is_empty());
    }

    #[test]
    fn the_run_s_bytes_with_their_moment_and_its_add_are_put_back() {
        let put_backs = record(true, true)
            .put_backs(&[found(b"new", moment(), "n1")])
            .unwrap();
        assert_eq!(
            put_backs,
            [LfsPutBack {
                name: ".gitattributes".to_owned(),
                bytes: Some(Some(b"head".to_vec())),
                entries: Some((
                    vec![entry(".gitattributes", "n1")],
                    vec![entry(".gitattributes", "h1")]
                )),
            }]
        );
    }

    #[test]
    fn a_change_the_record_does_not_explain_is_the_person_s() {
        let later = moment() + Duration::from_secs(1);
        for (record, found) in [
            // The bytes the run writes, with another moment.
            (record(true, true), found(b"new", later, "h1")),
            // Other bytes.
            (record(true, true), found(b"other", moment(), "h1")),
            // The bytes the run writes, before the record names their moment.
            (record(false, false), found(b"new", moment(), "h1")),
            // An entry of another blob.
            (record(true, true), found(b"new", moment(), "x1")),
            // The run's blob, before the record says the run adds.
            (record(true, false), found(b"new", moment(), "n1")),
        ] {
            assert_eq!(
                record.put_backs(std::slice::from_ref(&found)),
                None,
                "{found:?}"
            );
        }
    }

    #[test]
    fn a_file_whose_version_at_head_moved_is_left_alone() {
        let mut moved = found(b"new", moment(), "n1");
        moved.head = Some(b"new".to_vec());
        assert_eq!(record(true, true).put_backs(&[moved]), Some(Vec::new()));
    }

    #[test]
    fn the_names_of_temporary_files_are_gluono_s_alone() {
        assert_eq!(temporary_name(".lfsconfig", 42), ".lfsconfig.gluono-42.tmp");
        assert!(is_temporary_of(".lfsconfig.gluono-42.tmp", ".lfsconfig"));
        for name in [
            ".lfsconfig.gluono-.tmp",
            ".lfsconfig.gluono-4x.tmp",
            ".lfsconfig.gluono-42.tmp.bak",
            "x.lfsconfig.gluono-42.tmp",
            ".gitattributes.gluono-42.tmp",
        ] {
            assert!(!is_temporary_of(name, ".lfsconfig"), "{name}");
        }
        assert!(is_convert_index("gluono-convert-index-42"));
        assert!(is_convert_index("gluono-convert-index-42.lock"));
        assert!(!is_convert_index("gluono-convert-index-"));
        assert!(!is_convert_index("gluono-convert-index-42x"));
    }
}
