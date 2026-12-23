//! The LFS lines of a `.gitattributes` file: the tracked patterns.

use std::collections::BTreeSet;

/// Returns the tracked patterns of a `.gitattributes` text, in the order
/// their lines come. A pattern is tracked when its last line sets
/// `filter=lfs`, directly or through a macro. A later line of the same
/// pattern that unsets the filter or sets another one drops it.
pub fn parse_tracked_patterns(text: &str) -> Vec<String> {
    let mut lfs_macros = BTreeSet::new();
    let mut patterns: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim_start();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (pattern, attributes) = split_pattern(line);
        let is_lfs = filter_is_lfs(attributes, &lfs_macros);
        if let Some(name) = pattern.strip_prefix("[attr]") {
            if is_lfs == Some(true) {
                lfs_macros.insert(name.to_owned());
            }
            continue;
        }
        match is_lfs {
            Some(true) if !patterns.contains(&pattern) => patterns.push(pattern),
            Some(false) => patterns.retain(|tracked| *tracked != pattern),
            _ => {}
        }
    }
    patterns
}

/// Returns a line's pattern, unquoted, and the rest of the line.
fn split_pattern(line: &str) -> (String, &str) {
    if let Some(quoted) = line.strip_prefix('"') {
        let mut pattern = String::new();
        let mut chars = quoted.char_indices();
        while let Some((index, c)) = chars.next() {
            match c {
                '"' => return (pattern, quoted.get(index + 1..).unwrap_or_default()),
                '\\' => match chars.next() {
                    Some((_, 'n')) => pattern.push('\n'),
                    Some((_, 't')) => pattern.push('\t'),
                    Some((_, other)) => pattern.push(other),
                    None => break,
                },
                other => pattern.push(other),
            }
        }
        return (pattern, "");
    }
    match line.split_once(char::is_whitespace) {
        Some((pattern, rest)) => (pattern.to_owned(), rest),
        None => (line.to_owned(), ""),
    }
}

/// Returns whether a line's attributes leave the filter LFS: `Some(true)`
/// when the last one that names the filter sets `filter=lfs`, `Some(false)`
/// when it unsets the filter or sets another, `None` when none names it.
///
/// # Arguments
///
/// * `lfs_macros` - The macros whose definition sets `filter=lfs`.
fn filter_is_lfs(attributes: &str, lfs_macros: &BTreeSet<String>) -> Option<bool> {
    let mut is_lfs = None;
    for attribute in attributes.split_whitespace() {
        if let Some(value) = attribute.strip_prefix("filter=") {
            is_lfs = Some(value == "lfs");
        } else if attribute == "-filter" || attribute == "!filter" {
            is_lfs = Some(false);
        } else if lfs_macros.contains(attribute) {
            is_lfs = Some(true);
        } else if let Some(name) = attribute
            .strip_prefix('-')
            .or_else(|| attribute.strip_prefix('!'))
            && lfs_macros.contains(name)
        {
            is_lfs = Some(false);
        }
    }
    is_lfs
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

    #[test]
    fn the_lines_git_lfs_track_writes_are_tracked_patterns() {
        let text = "*.blend filter=lfs diff=lfs merge=lfs -text\r\nassets/** filter=lfs diff=lfs merge=lfs -text\n";
        assert_eq!(parse_tracked_patterns(text), ["*.blend", "assets/**"]);
    }

    #[test]
    fn other_attributes_comments_and_blank_lines_are_skipped() {
        let text = "# LFS\n\n*.sh text eol=lf\n*.png binary\n   *.psd filter=lfs -text\n";
        assert_eq!(parse_tracked_patterns(text), ["*.psd"]);
    }

    #[test]
    fn a_later_line_unsets_or_replaces_the_filter() {
        let text = concat!(
            "*.png filter=lfs diff=lfs merge=lfs -text\n",
            "*.psd filter=lfs\n",
            "*.zip filter=lfs\n",
            "*.png -filter\n",
            "*.psd !filter\n",
            "*.zip filter=crypt\n",
            "*.mp4 filter=lfs\n",
            "*.mp4 filter=lfs diff=lfs\n",
        );
        assert_eq!(parse_tracked_patterns(text), ["*.mp4"]);
    }

    #[test]
    fn a_quoted_pattern_is_unquoted() {
        let text = "\"my assets/*.blend\" filter=lfs\n\"a\\\"b.bin\" filter=lfs\n";
        assert_eq!(
            parse_tracked_patterns(text),
            ["my assets/*.blend", "a\"b.bin"]
        );
    }

    #[test]
    fn a_macro_that_sets_the_filter_tracks_its_patterns() {
        let text = "[attr]large filter=lfs diff=lfs merge=lfs -text\n*.ckpt large\n*.npz large\n*.npz -large\n";
        assert_eq!(parse_tracked_patterns(text), ["*.ckpt"]);
    }

    #[test]
    fn an_empty_file_tracks_nothing() {
        assert!(parse_tracked_patterns("").is_empty());
        assert!(parse_tracked_patterns("*.bin\n").is_empty());
    }
}
