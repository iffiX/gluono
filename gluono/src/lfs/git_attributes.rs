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

/// Returns the last tracked pattern that matches a path, as git applies the
/// last line that names an attribute, or `None` when none matches.
///
/// # Arguments
///
/// * `patterns` - The tracked patterns, in the order of `.gitattributes`.
/// * `path` - The file's path from the top folder, with `/` between its
///   parts.
pub fn tracked_pattern_of<'a>(patterns: &'a [String], path: &str) -> Option<&'a str> {
    patterns
        .iter()
        .rev()
        .find(|pattern| is_pattern_match(pattern, path))
        .map(String::as_str)
}

/// Returns whether a `.gitattributes` pattern of the top folder matches a
/// file's path. A pattern with no `/` but a last one matches the file's
/// name at any depth. Any other is matched from the top folder, where `*`,
/// `?` and a class stay inside one part of the path and `**` spans parts.
/// A pattern that ends in `/` names a folder and matches no file.
fn is_pattern_match(pattern: &str, path: &str) -> bool {
    if pattern.is_empty() || pattern.ends_with('/') {
        return false;
    }
    let pattern: Vec<char> = pattern.chars().collect();
    let anchored = match pattern.split_first() {
        Some(('/', rest)) => rest.to_vec(),
        _ => pattern.clone(),
    };
    if pattern.contains(&'/') {
        let path: Vec<char> = path.chars().collect();
        wildmatch(&anchored, 0, &path)
    } else {
        let name: Vec<char> = path.rsplit('/').next().unwrap_or(path).chars().collect();
        wildmatch(&pattern, 0, &name)
    }
}

/// Returns whether `pattern[at..]` matches all of `text`, as git's
/// wildmatch with `WM_PATHNAME` does.
fn wildmatch(pattern: &[char], at: usize, text: &[char]) -> bool {
    let Some(&first) = pattern.get(at) else {
        return text.is_empty();
    };
    match first {
        '*' if pattern.get(at + 1) == Some(&'*') => {
            let after = at + 2;
            let is_after_slash = at == 0 || pattern.get(at - 1) == Some(&'/');
            match pattern.get(after) {
                None if is_after_slash => true,
                Some('/') if is_after_slash => (0..=text.len())
                    .filter(|start| *start == 0 || text.get(start - 1) == Some(&'/'))
                    .any(|start| {
                        wildmatch(pattern, after + 1, text.get(start..).unwrap_or_default())
                    }),
                _ => (0..=text.len())
                    .take_while(|end| *end == 0 || text.get(end - 1) != Some(&'/'))
                    .any(|end| wildmatch(pattern, after, text.get(end..).unwrap_or_default())),
            }
        }
        '*' => (0..=text.len())
            .take_while(|end| *end == 0 || text.get(end - 1) != Some(&'/'))
            .any(|end| wildmatch(pattern, at + 1, text.get(end..).unwrap_or_default())),
        '?' => match text.split_first() {
            Some((c, rest)) if *c != '/' => wildmatch(pattern, at + 1, rest),
            _ => false,
        },
        '[' => match (text.split_first(), class_end(pattern, at)) {
            (Some((c, rest)), Some(end)) if *c != '/' => {
                is_in_class(pattern.get(at + 1..end).unwrap_or_default(), *c)
                    && wildmatch(pattern, end + 1, rest)
            }
            (Some((c, rest)), None) => *c == '[' && wildmatch(pattern, at + 1, rest),
            _ => false,
        },
        '\\' => match (pattern.get(at + 1), text.split_first()) {
            (Some(escaped), Some((c, rest))) => c == escaped && wildmatch(pattern, at + 2, rest),
            _ => false,
        },
        literal => match text.split_first() {
            Some((c, rest)) => *c == literal && wildmatch(pattern, at + 1, rest),
            None => false,
        },
    }
}

/// Returns the index of the `]` that closes a class opened at `at`. A `]`
/// right after `[`, `[!` or `[^` is a member.
fn class_end(pattern: &[char], at: usize) -> Option<usize> {
    let mut index = at + 1;
    if matches!(pattern.get(index), Some('!' | '^')) {
        index += 1;
    }
    if pattern.get(index) == Some(&']') {
        index += 1;
    }
    while let Some(c) = pattern.get(index) {
        match c {
            ']' => return Some(index),
            '\\' => index += 2,
            _ => index += 1,
        }
    }
    None
}

/// Returns whether a character is in a class's members, as `a-z0` or
/// `!a-z` for every character outside them.
fn is_in_class(members: &[char], c: char) -> bool {
    let (is_negated, members) = match members.split_first() {
        Some(('!' | '^', rest)) => (true, rest),
        _ => (false, members),
    };
    let mut is_member = false;
    let mut index = 0;
    while let Some(&first) = members.get(index) {
        let (low, next) = if first == '\\' {
            (members.get(index + 1).copied().unwrap_or('\\'), index + 2)
        } else {
            (first, index + 1)
        };
        match (members.get(next), members.get(next + 1)) {
            (Some('-'), Some(&high)) => {
                is_member |= low <= c && c <= high;
                index = next + 2;
            }
            _ => {
                is_member |= low == c;
                index = next;
            }
        }
    }
    is_member != is_negated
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

    fn patterns(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|text| (*text).to_owned()).collect()
    }

    #[test]
    fn a_pattern_without_a_slash_matches_the_name_at_any_depth() {
        let tracked = patterns(&["*.blend", "model.bin", "tex?.png", "[a-c]*.npz"]);
        for (path, pattern) in [
            ("a.blend", Some("*.blend")),
            ("wolf/rig/a.blend", Some("*.blend")),
            ("textures/model.bin", Some("model.bin")),
            ("tex1.png", Some("tex?.png")),
            ("data/b-train.npz", Some("[a-c]*.npz")),
            ("data/d-train.npz", None),
            ("a.blend1", None),
            ("tex12.png", None),
            ("blend", None),
        ] {
            assert_eq!(tracked_pattern_of(&tracked, path), pattern, "{path}");
        }
    }

    #[test]
    fn a_pattern_with_a_slash_matches_from_the_top_folder() {
        let tracked = patterns(&[
            "assets/**",
            "/top.bin",
            "data/*.npz",
            "**/cache/*.bin",
            "a/**/b.bin",
        ]);
        for (path, pattern) in [
            ("assets/x.png", Some("assets/**")),
            ("assets/deep/x.png", Some("assets/**")),
            ("other/assets/x.png", None),
            ("top.bin", Some("/top.bin")),
            ("sub/top.bin", None),
            ("data/x.npz", Some("data/*.npz")),
            ("data/sub/x.npz", None),
            ("cache/1.bin", Some("**/cache/*.bin")),
            ("x/y/cache/1.bin", Some("**/cache/*.bin")),
            ("a/b.bin", Some("a/**/b.bin")),
            ("a/x/y/b.bin", Some("a/**/b.bin")),
            ("ab.bin", None),
        ] {
            assert_eq!(tracked_pattern_of(&tracked, path), pattern, "{path}");
        }
    }

    #[test]
    fn the_last_matching_pattern_names_the_file_and_a_folder_pattern_none() {
        let tracked = patterns(&["*.bin", "models/*.bin", "assets/"]);
        assert_eq!(
            tracked_pattern_of(&tracked, "models/a.bin"),
            Some("models/*.bin")
        );
        assert_eq!(tracked_pattern_of(&tracked, "a.bin"), Some("*.bin"));
        assert_eq!(tracked_pattern_of(&tracked, "assets/a.png"), None);
        assert_eq!(tracked_pattern_of(&[], "a.bin"), None);
    }

    #[test]
    fn classes_escapes_and_unicode_match_one_character() {
        let tracked = patterns(&["[!a]x", "\\*.lit", "图?.png", "[]]y", "z[0-9][a-f].bin"]);
        assert_eq!(tracked_pattern_of(&tracked, "bx"), Some("[!a]x"));
        assert_eq!(tracked_pattern_of(&tracked, "ax"), None);
        assert_eq!(tracked_pattern_of(&tracked, "*.lit"), Some("\\*.lit"));
        assert_eq!(tracked_pattern_of(&tracked, "a.lit"), None);
        assert_eq!(tracked_pattern_of(&tracked, "图片.png"), Some("图?.png"));
        assert_eq!(tracked_pattern_of(&tracked, "]y"), Some("[]]y"));
        assert_eq!(
            tracked_pattern_of(&tracked, "z5c.bin"),
            Some("z[0-9][a-f].bin")
        );
        assert_eq!(tracked_pattern_of(&tracked, "z5g.bin"), None);
    }

    #[test]
    fn an_empty_file_tracks_nothing() {
        assert!(parse_tracked_patterns("").is_empty());
        assert!(parse_tracked_patterns("*.bin\n").is_empty());
    }
}
