//! The LFS lines of a `.gitattributes` file: the tracked patterns, and the
//! file rewritten to track a new set of them.

use std::collections::BTreeSet;

use crate::constants::LFS_TRACKED_ATTRIBUTES;

/// Returns the tracked patterns of a `.gitattributes` text, in the order
/// their lines come. A pattern is tracked when its last line sets
/// `filter=lfs`, directly or through a macro. A later line of the same
/// pattern that unsets the filter or sets another one drops it.
pub fn parse_tracked_patterns(text: &str) -> Vec<String> {
    tracked_patterns_of_lines(&filter_lines(text, &mut BTreeSet::new(), true))
}

/// Returns each line of an attributes text that names the filter, as its
/// pattern and whether it leaves the filter LFS, in the order of the text.
///
/// # Arguments
///
/// * `lfs_macros` - The macros whose definition sets `filter=lfs`.
/// * `is_defining` - Whether the text's macro definitions count, as they do
///   in the top folder's file and in `.git/info/attributes`. A definition
///   that sets `filter=lfs` then enters `lfs_macros`.
pub fn filter_lines(
    text: &str,
    lfs_macros: &mut BTreeSet<String>,
    is_defining: bool,
) -> Vec<(String, bool)> {
    text.lines()
        .filter_map(|line| match classify_line(line, lfs_macros, is_defining) {
            Some((pattern, Some(is_lfs))) => Some((pattern, is_lfs)),
            _ => None,
        })
        .collect()
}

/// Returns the patterns whose last line of [`filter_lines`] leaves the
/// filter LFS, in the order their lines come.
pub fn tracked_patterns_of_lines(lines: &[(String, bool)]) -> Vec<String> {
    let mut patterns: Vec<String> = Vec::new();
    for (pattern, is_lfs) in lines {
        if *is_lfs {
            if !patterns.contains(pattern) {
                patterns.push(pattern.clone());
            }
        } else {
            patterns.retain(|tracked| tracked != pattern);
        }
    }
    patterns
}

/// Returns a `.gitattributes` text that tracks exactly the patterns given.
/// Every line that tracks no removed pattern stays byte for byte and in its
/// place. A removed pattern loses each line that sets its filter to LFS, and
/// an added one gets a line at the end, in the text's line ending.
///
/// # Arguments
///
/// * `text` - The file's bytes, empty for a missing file.
/// * `tracked_patterns` - The patterns to track, in the order new lines are
///   added.
pub fn rewrite_tracked_patterns(text: &[u8], tracked_patterns: &[String]) -> Vec<u8> {
    let current = parse_tracked_patterns(&String::from_utf8_lossy(text));
    let removed: Vec<String> = current
        .iter()
        .filter(|pattern| !tracked_patterns.contains(pattern))
        .cloned()
        .collect();
    let mut rewritten = remove_tracked_patterns(text, &removed, &BTreeSet::new(), true);
    let line_end: &[u8] = if text.windows(2).any(|pair| pair == b"\r\n") {
        b"\r\n"
    } else {
        b"\n"
    };
    for pattern in tracked_patterns {
        if current.contains(pattern) {
            continue;
        }
        if rewritten.last().is_some_and(|last| *last != b'\n') {
            rewritten.extend_from_slice(line_end);
        }
        rewritten.extend_from_slice(tracking_line(pattern).as_bytes());
        rewritten.extend_from_slice(line_end);
    }
    rewritten
}

/// Returns an attributes text without each line of a removed pattern that
/// sets its filter to LFS, directly or through a macro. Every other line
/// stays byte for byte and in its place, a macro's definition among them.
///
/// # Arguments
///
/// * `text` - The file's bytes, empty for a missing file.
/// * `removed` - The patterns to stop tracking.
/// * `lfs_macros` - The macros of other files whose definition sets
///   `filter=lfs`.
/// * `is_defining` - Whether the text's own macro definitions count.
pub fn remove_tracked_patterns(
    text: &[u8],
    removed: &[String],
    lfs_macros: &BTreeSet<String>,
    is_defining: bool,
) -> Vec<u8> {
    let mut lfs_macros = lfs_macros.clone();
    let mut kept = Vec::with_capacity(text.len());
    for line in text.split_inclusive(|byte| *byte == b'\n') {
        let line_text = String::from_utf8_lossy(line);
        let line_text = line_text.trim_end_matches(['\n', '\r']);
        let is_dropped = matches!(
            classify_line(line_text, &mut lfs_macros, is_defining),
            Some((pattern, Some(true))) if removed.contains(&pattern)
        );
        if !is_dropped {
            kept.extend_from_slice(line);
        }
    }
    kept
}

/// Returns the line, without its end, that tracks a pattern.
pub fn tracking_line(pattern: &str) -> String {
    format!("{} {LFS_TRACKED_ATTRIBUTES}", line_pattern(pattern))
}

/// Returns a pattern as a line of `.gitattributes` starts with it. A
/// pattern with a blank or a leading `"` is quoted.
pub fn line_pattern(pattern: &str) -> String {
    let needs_quotes = pattern.starts_with('"') || pattern.chars().any(char::is_whitespace);
    if !needs_quotes {
        return pattern.to_owned();
    }
    let mut quoted = String::from('"');
    for c in pattern.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\t' => quoted.push_str("\\t"),
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

/// Returns whether a pattern can be a line of `.gitattributes` that matches
/// files: not empty, no line end or NUL, no leading `#` or `!`, and no
/// trailing `/`.
pub fn is_trackable_pattern(pattern: &str) -> bool {
    !pattern.trim().is_empty()
        && !pattern.contains(['\n', '\r', '\0'])
        && !pattern.starts_with(['#', '!'])
        && !pattern.ends_with('/')
}

/// Returns a line's pattern and whether its attributes leave the filter
/// LFS, as [`filter_is_lfs`] says, or `None` for a blank line, a comment and
/// a macro's definition. A definition that sets `filter=lfs` enters
/// `lfs_macros` when `is_defining`.
fn classify_line(
    line: &str,
    lfs_macros: &mut BTreeSet<String>,
    is_defining: bool,
) -> Option<(String, Option<bool>)> {
    let line = line.trim_start();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let (pattern, attributes) = split_pattern(line);
    let is_lfs = filter_is_lfs(attributes, lfs_macros);
    if let Some(name) = pattern.strip_prefix("[attr]") {
        if is_defining && is_lfs == Some(true) {
            lfs_macros.insert(name.to_owned());
        }
        return None;
    }
    Some((pattern, is_lfs))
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
    fn a_macro_of_another_file_counts_and_a_definition_outside_the_top_does_not() {
        let mut macros = BTreeSet::new();
        filter_lines("[attr]large filter=lfs\n", &mut macros, true);
        let lines = filter_lines(
            "[attr]small filter=lfs\n*.ckpt large\n*.npz small\n*.bin -filter\n",
            &mut macros,
            false,
        );
        assert_eq!(
            lines,
            [("*.ckpt".to_owned(), true), ("*.bin".to_owned(), false)]
        );
        assert!(!macros.contains("small"));
        assert_eq!(tracked_patterns_of_lines(&lines), ["*.ckpt"]);
    }

    fn patterns(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|text| (*text).to_owned()).collect()
    }

    #[test]
    fn an_empty_file_tracks_nothing() {
        assert!(parse_tracked_patterns("").is_empty());
        assert!(parse_tracked_patterns("*.bin\n").is_empty());
    }

    fn rewrite(text: &[u8], list: &[&str]) -> Vec<u8> {
        rewrite_tracked_patterns(text, &patterns(list))
    }

    #[test]
    fn a_missing_file_gets_one_line_per_pattern() {
        assert_eq!(
            rewrite(b"", &["*.blend", "assets/**"]),
            b"*.blend filter=lfs diff=lfs merge=lfs -text\nassets/** filter=lfs diff=lfs merge=lfs -text\n"
        );
        assert_eq!(rewrite(b"", &[]), b"");
    }

    #[test]
    fn comments_blank_lines_and_other_attributes_stay_in_place() {
        let text =
            b"# Text files\n*.sh text eol=lf\n\n*.psd filter=lfs diff=lfs merge=lfs -text\n# end\n";
        assert_eq!(
            rewrite(text, &["*.psd", "*.blend"]),
            b"# Text files\n*.sh text eol=lf\n\n*.psd filter=lfs diff=lfs merge=lfs -text\n# end\n*.blend filter=lfs diff=lfs merge=lfs -text\n"
        );
        assert_eq!(
            rewrite(text, &[]),
            b"# Text files\n*.sh text eol=lf\n\n# end\n"
        );
    }

    #[test]
    fn a_removed_pattern_loses_every_line_that_tracks_it_and_nothing_else() {
        let text = concat!(
            "*.mp4 filter=lfs\n",
            "*.mp4 -diff\n",
            "*.wav filter=lfs diff=lfs merge=lfs -text\n",
            "*.mp4 filter=lfs diff=lfs merge=lfs -text lockable\n",
        );
        assert_eq!(
            rewrite(text.as_bytes(), &["*.wav"]),
            b"*.mp4 -diff\n*.wav filter=lfs diff=lfs merge=lfs -text\n"
        );
    }

    #[test]
    fn a_macro_s_definition_stays_and_its_pattern_line_goes() {
        let text = b"[attr]large filter=lfs diff=lfs merge=lfs -text\n*.ckpt large\n*.npz large\n";
        assert_eq!(
            rewrite(text, &["*.npz"]),
            b"[attr]large filter=lfs diff=lfs merge=lfs -text\n*.npz large\n"
        );
        assert_eq!(
            parse_tracked_patterns(&String::from_utf8(rewrite(text, &["*.npz", "*.bin"])).unwrap()),
            ["*.npz", "*.bin"]
        );
    }

    #[test]
    fn crlf_lines_stay_crlf_and_new_lines_take_crlf() {
        let text = b"*.sh text\r\n*.psd filter=lfs\r\n";
        assert_eq!(
            rewrite(text, &["*.psd", "*.zip"]),
            b"*.sh text\r\n*.psd filter=lfs\r\n*.zip filter=lfs diff=lfs merge=lfs -text\r\n"
        );
        assert_eq!(
            rewrite(text, &["*.zip"]),
            b"*.sh text\r\n*.zip filter=lfs diff=lfs merge=lfs -text\r\n"
        );
    }

    #[test]
    fn a_last_line_without_its_end_gets_one_before_a_new_line() {
        assert_eq!(
            rewrite(b"*.sh text", &["*.bin"]),
            b"*.sh text\n*.bin filter=lfs diff=lfs merge=lfs -text\n"
        );
        assert_eq!(rewrite(b"*.sh text", &[]), b"*.sh text");
    }

    #[test]
    fn a_pattern_with_spaces_is_quoted_and_reads_back() {
        let text = rewrite(b"", &["my assets/*.blend", "a\"b c"]);
        assert_eq!(
            text,
            b"\"my assets/*.blend\" filter=lfs diff=lfs merge=lfs -text\n\"a\\\"b c\" filter=lfs diff=lfs merge=lfs -text\n"
        );
        assert_eq!(
            parse_tracked_patterns(&String::from_utf8(text.clone()).unwrap()),
            ["my assets/*.blend", "a\"b c"]
        );
        assert_eq!(
            rewrite(&text, &["a\"b c"]),
            b"\"a\\\"b c\" filter=lfs diff=lfs merge=lfs -text\n"
        );
    }

    #[test]
    fn a_pattern_unset_by_a_later_line_is_tracked_again_at_the_end() {
        let text = b"*.bin filter=lfs\n*.bin -filter\n";
        let rewritten = rewrite(text, &["*.bin"]);
        assert_eq!(
            rewritten,
            b"*.bin filter=lfs\n*.bin -filter\n*.bin filter=lfs diff=lfs merge=lfs -text\n"
        );
        assert_eq!(
            parse_tracked_patterns(&String::from_utf8(rewritten).unwrap()),
            ["*.bin"]
        );
    }

    #[test]
    fn bytes_that_are_no_utf8_stay_byte_for_byte() {
        let text = b"# caf\xe9\n*.\xff text\n*.psd filter=lfs\n";
        assert_eq!(
            rewrite(text, &["*.bin"]),
            b"# caf\xe9\n*.\xff text\n*.bin filter=lfs diff=lfs merge=lfs -text\n"
        );
    }

    #[test]
    fn a_pattern_that_matches_nothing_is_not_trackable() {
        for pattern in ["*.psd", "assets/**", "my assets/*.blend", "/model"] {
            assert!(is_trackable_pattern(pattern), "{pattern}");
        }
        for pattern in ["", "  ", "#x", "!*.psd", "assets/", "a\nb", "a\0b"] {
            assert!(!is_trackable_pattern(pattern), "{pattern:?}");
        }
    }
}
