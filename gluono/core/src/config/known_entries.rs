//! The lists of a stored file whose entries each name their `kind`: the
//! sites, the storages and the storage keys. Before the file is read by its
//! types, an entry of a kind this Gluono does not know is left out, and
//! every other entry is read in its place, so that a fault inside it names
//! its own line and column.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::iter;
use std::ops::Range;

use serde::de::DeserializeOwned;
use serde_json::Value;
use serde_json::value::RawValue;

use crate::config::older_shape::StoredFile;
use crate::config::{Site, Storage, StorageKey};
use crate::constants::CONFIG_KIND_FIELD;

/// A list of a stored file whose entries name a kind.
struct KindList {
    /// The list's field at the top of the file.
    name: &'static str,
    /// Returns whether an entry, as the file holds it, is of a kind this
    /// Gluono does not know.
    is_kind_unknown: fn(&Value) -> bool,
    /// Reads an entry's text by the entry's type.
    read: fn(&str) -> Result<(), serde_json::Error>,
}

/// Returns the lists of a stored file whose entries name a kind.
fn kind_lists(file: StoredFile) -> &'static [KindList] {
    const SITES: KindList = KindList {
        name: "sites",
        is_kind_unknown: Site::is_kind_unknown,
        read: read_as::<Site>,
    };
    const STORAGES: KindList = KindList {
        name: "storages",
        is_kind_unknown: Storage::is_kind_unknown,
        read: read_as::<Storage>,
    };
    const STORAGE_KEYS: KindList = KindList {
        name: "storages",
        is_kind_unknown: StorageKey::is_kind_unknown,
        read: read_as::<StorageKey>,
    };
    const EXPORT_STORAGE_KEYS: KindList = KindList {
        name: "storage_keys",
        ..STORAGE_KEYS
    };
    match file {
        StoredFile::Config => &[SITES, STORAGES],
        StoredFile::Secrets => &[STORAGE_KEYS],
        StoredFile::Export => &[SITES, STORAGES, EXPORT_STORAGE_KEYS],
    }
}

/// Reads a text as a list of `T` and drops it.
///
/// # Errors
///
/// Returns the [`serde_json::Error`] of a text that does not read as a list
/// of `T`.
fn read_as<T: DeserializeOwned>(text: &str) -> Result<(), serde_json::Error> {
    serde_json::from_str::<Vec<T>>(text).map(drop)
}

/// Returns whether an object's `kind` is a text outside the kinds `known`.
/// A `kind` that is missing or no text returns false, and the entry's own
/// reading refuses it.
pub(crate) fn is_kind_outside(object: Option<&Value>, known: &[&str]) -> bool {
    match object.and_then(|object| object.get(CONFIG_KIND_FIELD)) {
        Some(Value::String(kind)) => !known.contains(&kind.as_str()),
        _ => false,
    }
}

/// Returns the text of a stored file with each entry of a kind this Gluono
/// does not know, and the comma that joined it, turned to spaces. Line
/// breaks stay, so every other entry keeps its line and column. A text
/// whose lists do not read is returned as it is, and its reading reports
/// the fault.
///
/// # Errors
///
/// Returns the [`serde_json::Error`] of an entry of a known kind that does
/// not read by its type, at its line and column in the file.
pub(crate) fn without_unknown_entries(
    file: StoredFile,
    text: &str,
) -> Result<Cow<'_, str>, serde_json::Error> {
    let Ok(top) = serde_json::from_str::<BTreeMap<String, &RawValue>>(text) else {
        return Ok(Cow::Borrowed(text));
    };
    let mut blanks = Vec::new();
    for list in kind_lists(file) {
        if let Some(entries) = top.get(list.name) {
            blanks.extend(list_blanks(text, entries.get(), list)?);
        }
    }
    if blanks.is_empty() {
        return Ok(Cow::Borrowed(text));
    }
    let mut bytes = text.as_bytes().to_vec();
    for blank in blanks {
        for byte in bytes.get_mut(blank).into_iter().flatten() {
            if !matches!(*byte, b'\n' | b'\r') {
                *byte = b' ';
            }
        }
    }
    Ok(String::from_utf8(bytes).map_or(Cow::Borrowed(text), Cow::Owned))
}

/// Leaves out each entry of a kind this Gluono does not know from the lists
/// of a file's JSON.
pub(crate) fn remove_unknown_entries(file: StoredFile, value: &mut Value) {
    for list in kind_lists(file) {
        if let Some(Value::Array(entries)) = value.get_mut(list.name) {
            entries.retain(|entry| !(list.is_kind_unknown)(entry));
        }
    }
}

/// Returns the byte ranges of a list to turn to spaces: each entry of a
/// kind this Gluono does not know, and each comma that no longer stands
/// between two entries that stay.
///
/// # Arguments
///
/// * `text` - The whole file, of which `entries` is a part.
///
/// # Errors
///
/// Returns the [`serde_json::Error`] of an entry of a known kind that does
/// not read by its type, at its line and column in the file.
fn list_blanks(
    text: &str,
    entries: &str,
    list: &KindList,
) -> Result<Vec<Range<usize>>, serde_json::Error> {
    let Ok(entries) = serde_json::from_str::<Vec<&RawValue>>(entries) else {
        return Ok(Vec::new());
    };
    let mut spans = Vec::with_capacity(entries.len());
    for entry in &entries {
        let Some(span) = span_in(text, entry.get()) else {
            return Ok(Vec::new());
        };
        let is_unknown = serde_json::from_str::<Value>(entry.get())
            .is_ok_and(|value| (list.is_kind_unknown)(&value));
        if !is_unknown {
            read_in_place(text, span.start, entry.get(), list.read)?;
        }
        spans.push((span, is_unknown));
    }
    let mut blanks = Vec::new();
    let mut is_kept_before = false;
    for (index, (span, is_unknown)) in spans.iter().enumerate() {
        if *is_unknown {
            blanks.push(span.clone());
        }
        // The comma before an entry stays when the entry stays and another
        // entry that stays comes before it.
        let is_comma_kept = !is_unknown && is_kept_before;
        if index > 0 && !is_comma_kept {
            blanks.extend(comma_before(text, span.start).map(|comma| comma..comma + 1));
        }
        is_kept_before |= !is_unknown;
    }
    Ok(blanks)
}

/// Reads an entry by its type as the one entry of a list, with the newlines
/// and spaces before it that put it at its line and column in the file. The
/// list's `[` opens the first line, and a fault inside the entry is then
/// placed by `serde_json` as it is in a list of the file.
///
/// # Arguments
///
/// * `start` - The entry's first byte in `text`.
///
/// # Errors
///
/// Returns the [`serde_json::Error`] of `read`, at the entry's place.
fn read_in_place(
    text: &str,
    start: usize,
    entry: &str,
    read: fn(&str) -> Result<(), serde_json::Error>,
) -> Result<(), serde_json::Error> {
    let before = text.get(..start).unwrap_or_default();
    let lines = before.matches('\n').count();
    let column = before.len() - before.rfind('\n').map_or(0, |newline| newline + 1);
    let column = if lines == 0 {
        column.saturating_sub(1)
    } else {
        column
    };
    let placed: String = iter::once('[')
        .chain(iter::repeat_n('\n', lines))
        .chain(iter::repeat_n(' ', column))
        .chain(entry.chars())
        .chain(iter::once(']'))
        .collect();
    read(&placed)
}

/// Returns the byte range of a part of a text, which `serde_json` borrowed
/// from it.
fn span_in(text: &str, part: &str) -> Option<Range<usize>> {
    let start = (part.as_ptr() as usize).checked_sub(text.as_ptr() as usize)?;
    let end = start.checked_add(part.len())?;
    (end <= text.len()).then_some(start..end)
}

/// Returns the position of the comma before an entry of a list, past the
/// space between them.
fn comma_before(text: &str, start: usize) -> Option<usize> {
    let before = text.get(..start)?;
    let comma = before
        .trim_end_matches([' ', '\t', '\n', '\r'])
        .len()
        .checked_sub(1)?;
    (before.as_bytes().get(comma) == Some(&b',')).then_some(comma)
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
    use crate::config::{ConfigDocument, ConfigExport, SecretsDocument, read_stored};

    /// Returns the line and the column, from 1, of the first byte of
    /// `found` in the line of `text` that holds `line_part`.
    fn place(text: &str, line_part: &str, found: &str) -> (usize, usize) {
        let (index, line) = text
            .lines()
            .enumerate()
            .find(|(_, line)| line.contains(line_part))
            .unwrap();
        (index + 1, line.find(found).unwrap() + 1)
    }

    fn fault_place(error: &serde_json::Error) -> (usize, usize) {
        (error.line(), error.column())
    }

    fn left(text: &str) -> String {
        without_unknown_entries(StoredFile::Config, text)
            .unwrap()
            .into_owned()
    }

    #[test]
    fn each_place_of_an_unknown_entry_leaves_a_list_that_reads() {
        let known = r#"{"kind": "github", "host": "h", "account": "a"}"#;
        let unknown = r#"{"kind": "gitlab", "host": "g", "account": "b"}"#;
        for (entries, kept) in [
            (vec![unknown], 0),
            (vec![unknown, known], 1),
            (vec![known, unknown], 1),
            (vec![known, unknown, unknown, known], 2),
            (vec![unknown, unknown, known, unknown], 1),
            (vec![known, known], 2),
        ] {
            let text = format!("{{\"sites\": [\n  {}\n]}}", entries.join(",\n  "));
            let written = left(&text);
            assert_eq!(written.len(), text.len(), "{text}");
            assert_eq!(
                written.matches('\n').count(),
                text.matches('\n').count(),
                "{text}"
            );
            let value: Value = serde_json::from_str(&written).unwrap();
            assert_eq!(value["sites"].as_array().unwrap().len(), kept, "{written}");
        }
    }

    #[test]
    fn a_text_whose_lists_do_not_read_is_left_as_it_is() {
        for text in ["[1, 2]", r#"{"sites": "github"}"#, "{\"sites\": [", "7"] {
            assert_eq!(left(text), text);
        }
    }

    #[test]
    fn a_storage_s_kind_is_its_address_s_and_a_key_s_its_own() {
        let text = r#"{"storages": [{"name": "drive", "address": {"kind": "onedrive"}},
                          {"name": "nas", "address": {"kind": "directory", "path": "/srv"}}]}"#;
        let value: Value = serde_json::from_str(&left(text)).unwrap();
        assert_eq!(value["storages"][0]["name"], "nas");
        let keys = r#"{"storages": [{"kind": "onedrive_token", "name": "drive"},
                       {"kind": "s3", "name": "r2", "access_key_id": "i",
                        "secret_access_key": "s"}]}"#;
        let value: Value =
            serde_json::from_str(&without_unknown_entries(StoredFile::Secrets, keys).unwrap())
                .unwrap();
        assert_eq!(value["storages"][0]["name"], "r2");
        assert_eq!(value["storages"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_fault_in_the_third_of_five_sites_names_its_own_place() {
        let text = r#"{
  "gluono": "0.2.0",
  "sites": [
    { "kind": "github", "host": "a.example", "account": "a" },
    { "kind": "gitlab", "host": "gitlab.com", "account": "b",
      "group": { "id": 12, "path": "g/h" } },
    { "kind": "github", "host": "c.example", "account": 7 },
    { "kind": "github", "host": "d.example", "account": "d" },
    { "kind": "github", "host": "e.example", "account": "e" }
  ],
  "storages": [],
  "repositories": [],
  "appearance": { "language": "system", "theme": "system" },
  "is_start_at_login": true
}"#;
        let error = read_stored::<ConfigDocument>(StoredFile::Config, text).unwrap_err();
        assert_eq!(fault_place(&error), place(text, "c.example", "7"));
        let without_unknown = text.replace("{ \"kind\": \"gitlab\"", "{ \"kind\": \"github\"");
        let error =
            read_stored::<ConfigDocument>(StoredFile::Config, &without_unknown).unwrap_err();
        assert_eq!(fault_place(&error), place(text, "c.example", "7"));
    }

    #[test]
    fn a_fault_in_a_storage_s_address_names_the_address_s_line() {
        let text = r#"{
  "gluono": "0.2.0",
  "sites": [],
  "storages": [
    { "name": "drive", "address": { "kind": "onedrive", "folder": "f" } },
    { "name": "nas", "address": { "kind": "directory", "path": 7 }, "note": "x" },
    { "name": "nas-2", "address": { "kind": "directory", "path": "/srv" } }
  ],
  "repositories": [],
  "appearance": { "language": "system", "theme": "system" },
  "is_start_at_login": true
}"#;
        let error = read_stored::<ConfigDocument>(StoredFile::Config, text).unwrap_err();
        // An address is read whole before its kind is known, so its fault
        // is placed at its closing brace.
        let (line, column) = place(text, "\"nas\"", "7 }");
        assert_eq!(fault_place(&error), (line, column + 2));
    }

    #[test]
    fn a_fault_in_a_storage_s_key_names_the_key_s_line() {
        let text = r#"{
  "gluono": "0.2.0",
  "machine_key": "machine-key-sample-value",
  "sites": [],
  "storages": [
    { "kind": "onedrive_token", "name": "drive", "refresh_token": "t" },
    { "kind": "s3", "name": "r2", "access_key_id": 7, "secret_access_key": "s" }
  ]
}"#;
        let error = read_stored::<SecretsDocument>(StoredFile::Secrets, text).unwrap_err();
        // A key is read whole before its kind is known, so its fault is
        // placed just past its closing brace.
        let (line, brace) = place(text, "\"r2\"", "}");
        assert_eq!(fault_place(&error), (line, brace + 1));
    }

    #[test]
    fn a_fault_in_an_export_s_entry_names_its_own_place() {
        let text = r#"{"format": "gluono-export", "gluono": "0.2.0",
  "sites": [{"kind": "gitlab", "host": "gitlab.com", "account": "b"},
            {"kind": "github", "host": "github.com", "account": 7}],
  "storages": [], "site_tokens": [], "storage_keys": []}"#;
        let error = read_stored::<ConfigExport>(StoredFile::Export, text).unwrap_err();
        assert_eq!(fault_place(&error), place(text, "github.com", "7"));
    }

    #[test]
    fn the_json_of_an_older_shape_loses_its_entries_of_an_unknown_kind() {
        let mut value: Value = serde_json::from_str(
            r#"{"sites": [{"kind": "gitlab"}, {"kind": "github"}],
                "storages": [{"address": {"kind": "onedrive"}}, {"address": {"kind": "s3"}}],
                "storage_keys": [{"kind": "onedrive_token"}, {"kind": "s3"}]}"#,
        )
        .unwrap();
        remove_unknown_entries(StoredFile::Export, &mut value);
        for list in ["sites", "storages", "storage_keys"] {
            assert_eq!(value[list].as_array().unwrap().len(), 1, "{list}");
        }
        assert_eq!(value["sites"][0]["kind"], "github");
    }
}
