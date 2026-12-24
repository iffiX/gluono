//! The suggestion of tracked patterns: the files of the working tree over
//! 10 MB that LFS does not track yet, grouped by extension. git lists the
//! files and a stat reads their sizes. No file's contents are read.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::constants::LFS_SUGGESTION_SIZE_MIN;
use crate::errors::GitCommandError;
use crate::system::GitOperator;

/// Returns the suggestion for the large files of a repository's working
/// tree: its tracked files and the untracked ones no ignore rule names, over
/// 10 MB, that no tracked pattern matches yet.
///
/// # Errors
///
/// Returns a [`GitCommandError`] when git failed.
pub fn scan_suggestions(
    git: &GitOperator,
    folder: &Path,
) -> Result<Vec<LfsSuggestion>, GitCommandError> {
    let mut large: BTreeMap<String, u64> = BTreeMap::new();
    for path in git.files(folder, true)? {
        let Ok(metadata) = fs::symlink_metadata(folder.join(&path)) else {
            continue;
        };
        if metadata.is_file() && metadata.len() > LFS_SUGGESTION_SIZE_MIN {
            large.insert(path, metadata.len());
        }
    }
    let paths: Vec<String> = large.keys().cloned().collect();
    for (path, value) in git.attribute_values(folder, "filter", &paths, None)? {
        if value == "lfs" {
            large.remove(&path);
        }
    }
    let files: Vec<(String, u64)> = large.into_iter().collect();
    Ok(suggest_patterns(&files))
}

/// Returns the suggestion for large files: one pattern per extension, as
/// `*.blend`, and a file with no extension by its own path. The largest
/// total comes first.
///
/// # Arguments
///
/// * `files` - Each file's path from the top of the working tree, with `/`
///   between its parts, and its size in bytes.
pub fn suggest_patterns(files: &[(String, u64)]) -> Vec<LfsSuggestion> {
    let mut by_pattern: BTreeMap<String, LfsSuggestion> = BTreeMap::new();
    for (path, size) in files {
        let pattern = pattern_of(path);
        let suggestion = by_pattern
            .entry(pattern.clone())
            .or_insert_with(|| LfsSuggestion {
                pattern,
                count: 0,
                size: 0,
            });
        suggestion.count += 1;
        suggestion.size += size;
    }
    let mut suggestions: Vec<LfsSuggestion> = by_pattern.into_values().collect();
    suggestions.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.pattern.cmp(&b.pattern)));
    suggestions
}

/// Returns the pattern that suggests a file: `*.<extension>`, or the path
/// for a name with no extension. A character a pattern reads as a wildcard
/// is escaped.
fn pattern_of(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 && dot + 1 < name.len() => {
            format!(
                "*.{}",
                escape_wildcards(name.get(dot + 1..).unwrap_or_default())
            )
        }
        _ => {
            let escaped = escape_wildcards(path);
            if escaped.starts_with(['#', '!']) {
                format!("\\{escaped}")
            } else {
                escaped
            }
        }
    }
}

/// Returns a text with a backslash before each `*`, `?`, `[` and `\`.
fn escape_wildcards(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '*' | '?' | '[' | '\\') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

/// A pattern the suggestion offers, with the files it matches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LfsSuggestion {
    /// The pattern, as `*.blend`.
    pub pattern: String,
    /// The number of files it matches.
    pub count: u64,
    /// The files' total size in bytes.
    pub size: u64,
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

    fn suggestion(pattern: &str, count: u64, size: u64) -> LfsSuggestion {
        LfsSuggestion {
            pattern: pattern.to_owned(),
            count,
            size,
        }
    }

    #[test]
    fn files_are_grouped_by_extension_the_largest_total_first() {
        let files = [
            ("scenes/a.blend".to_owned(), 20),
            ("b.psd".to_owned(), 90),
            ("scenes/deep/c.blend".to_owned(), 30),
            ("d.PSD".to_owned(), 15),
        ];
        assert_eq!(
            suggest_patterns(&files),
            [
                suggestion("*.psd", 1, 90),
                suggestion("*.blend", 2, 50),
                suggestion("*.PSD", 1, 15),
            ]
        );
    }

    #[test]
    fn a_file_with_no_extension_is_suggested_by_its_path() {
        assert_eq!(pattern_of("data/model"), "data/model");
        assert_eq!(pattern_of("data/.cache"), "data/.cache");
        assert_eq!(pattern_of("weights."), "weights.");
        assert_eq!(pattern_of("#notes"), "\\#notes");
        assert_eq!(pattern_of("archive.tar.gz"), "*.gz");
    }

    #[test]
    fn wildcards_in_a_name_are_escaped() {
        assert_eq!(pattern_of("c[1].d?t"), "*.d\\?t");
        assert_eq!(pattern_of("a*b"), "a\\*b");
        assert_eq!(pattern_of("my files/clip.mov"), "*.mov");
    }

    #[test]
    fn no_file_suggests_nothing() {
        assert!(suggest_patterns(&[]).is_empty());
    }
}
