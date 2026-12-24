//! The `.lfsconfig` file, in git's configuration format, and the storage its
//! LFS address names.

use std::iter::Peekable;
use std::str::Chars;

use crate::constants::{LFS_STORAGE_PATH_PREFIX, SERVICE_HOST};

/// Returns the entries of a text in git's configuration format, in order.
/// Each entry is the section, then the key, then the value. A section and a
/// key are lowercase, and a subsection follows its section after a dot. A key
/// with no `=` has the value `true`.
fn parse_entries(text: &str) -> Vec<(String, String, String)> {
    let mut chars = text.chars().peekable();
    let mut section = String::new();
    let mut entries = Vec::new();
    while let Some(&first) = chars.peek() {
        match first {
            '#' | ';' => skip_line(&mut chars),
            '[' => {
                chars.next();
                section = parse_section(&mut chars);
            }
            c if c.is_ascii_alphabetic() => {
                if let Some((key, value)) = parse_entry(&mut chars) {
                    entries.push((section.clone(), key, value));
                }
            }
            c if c.is_whitespace() => {
                chars.next();
            }
            _ => skip_line(&mut chars),
        }
    }
    entries
}

/// Skips the characters up to and including the next line end.
fn skip_line(chars: &mut Peekable<Chars<'_>>) {
    for c in chars.by_ref() {
        if c == '\n' {
            return;
        }
    }
}

/// Returns the section of a header whose `[` was read: `lfs`,
/// `remote.origin` for `[remote "origin"]`. The header ends at its `]`, and
/// a header the line ends in first is the empty section.
fn parse_section(chars: &mut Peekable<Chars<'_>>) -> String {
    let mut name = String::new();
    while let Some(c) = chars.next() {
        match c {
            ']' => return name.trim().to_ascii_lowercase(),
            '\n' => return String::new(),
            '"' => {
                let mut subsection = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' | '\n' => break,
                        '\\' => subsection.extend(chars.next()),
                        other => subsection.push(other),
                    }
                }
                for c in chars.by_ref() {
                    if c == ']' || c == '\n' {
                        break;
                    }
                }
                return format!("{}.{subsection}", name.trim().to_ascii_lowercase());
            }
            other => name.push(other),
        }
    }
    String::new()
}

/// Returns the key and the value of an entry line, or `None` for a line of
/// an unknown shape.
fn parse_entry(chars: &mut Peekable<Chars<'_>>) -> Option<(String, String)> {
    let mut key = String::new();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_alphanumeric() || c == '-' {
            key.push(c.to_ascii_lowercase());
            chars.next();
        } else {
            break;
        }
    }
    while chars.next_if(|c| *c == ' ' || *c == '\t').is_some() {}
    match chars.peek() {
        None | Some('\n' | '\r' | '#' | ';') => {
            skip_line(chars);
            Some((key, "true".to_owned()))
        }
        Some('=') => {
            chars.next();
            Some((key, parse_value(chars)))
        }
        Some(_) => {
            skip_line(chars);
            None
        }
    }
}

/// Returns a value after its `=`: quotes removed, escapes resolved, a
/// comment and the surrounding blanks dropped, continued lines joined.
fn parse_value(chars: &mut Peekable<Chars<'_>>) -> String {
    let mut value = String::new();
    let mut kept = 0;
    let mut is_quoted = false;
    while chars.next_if(|c| *c == ' ' || *c == '\t').is_some() {}
    while let Some(c) = chars.next() {
        match c {
            '\n' => break,
            '\r' if chars.peek() == Some(&'\n') => {}
            '"' => {
                is_quoted = !is_quoted;
                kept = value.len();
            }
            '#' | ';' if !is_quoted => {
                skip_line(chars);
                break;
            }
            '\\' => {
                match chars.next() {
                    Some('\n') => continue,
                    Some('\r') if chars.peek() == Some(&'\n') => {
                        chars.next();
                        continue;
                    }
                    Some('n') => value.push('\n'),
                    Some('t') => value.push('\t'),
                    Some('b') => value.push('\u{8}'),
                    Some(other) => value.push(other),
                    None => break,
                }
                kept = value.len();
            }
            ' ' | '\t' if !is_quoted => value.push(c),
            other => {
                value.push(other);
                kept = value.len();
            }
        }
    }
    value.truncate(kept);
    value
}

/// The LFS addresses of a `.lfsconfig` file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LfsConfig {
    /// `lfs.url`, the address git-lfs downloads from and uploads to.
    pub url: Option<String>,
    /// `lfs.pushurl`, the address git-lfs uploads to when it is set.
    pub push_url: Option<String>,
}

impl LfsConfig {
    /// Returns the LFS addresses of a `.lfsconfig` text. The last value of a
    /// key is the one git uses.
    pub fn parse(text: &str) -> Self {
        let mut config = Self::default();
        for (section, key, value) in parse_entries(text) {
            if section != "lfs" {
                continue;
            }
            match key.as_str() {
                "url" => config.url = Some(value),
                "pushurl" => config.push_url = Some(value),
                _ => {}
            }
        }
        config
    }

    /// Returns the storage the file names through the service, from
    /// `lfs.pushurl` first and `lfs.url` after it, or `None` when neither is
    /// an address of the service.
    ///
    /// # Arguments
    ///
    /// * `named_port` - The port repositories name, 23246 under `--dev`.
    pub fn storage_address(&self, named_port: u16) -> Option<LfsStorageAddress> {
        [&self.push_url, &self.url]
            .into_iter()
            .flatten()
            .find_map(|address| LfsStorageAddress::parse(address, named_port))
    }
}

/// A storage and a prefix, as an address of the service names them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsStorageAddress {
    /// The storage's name.
    pub storage: String,
    /// The repository's prefix in the storage, as `account/repository`.
    pub prefix: String,
}

impl LfsStorageAddress {
    /// Returns the storage and the prefix of
    /// `http://127.0.0.1:<port>/s/<storage>/<prefix>`, or `None` for any
    /// other address.
    ///
    /// # Arguments
    ///
    /// * `named_port` - The port repositories name, 23246 under `--dev`.
    pub fn parse(address: &str, named_port: u16) -> Option<Self> {
        let base = format!("http://{SERVICE_HOST}:{named_port}{LFS_STORAGE_PATH_PREFIX}");
        let rest = address.strip_prefix(&base)?.trim_end_matches('/');
        let (storage, prefix) = rest.split_once('/')?;
        if storage.is_empty() || prefix.is_empty() {
            return None;
        }
        Some(Self {
            storage: storage.to_owned(),
            prefix: prefix.to_owned(),
        })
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

    fn address(storage: &str, prefix: &str) -> Option<LfsStorageAddress> {
        Some(LfsStorageAddress {
            storage: storage.to_owned(),
            prefix: prefix.to_owned(),
        })
    }

    #[test]
    fn the_file_gluono_commits_names_its_storage() {
        let config =
            LfsConfig::parse("[lfs]\n\turl = http://127.0.0.1:23245/s/r2-main/acme/atlas\n");
        assert_eq!(
            config.url.as_deref(),
            Some("http://127.0.0.1:23245/s/r2-main/acme/atlas")
        );
        assert_eq!(
            config.storage_address(23245),
            address("r2-main", "acme/atlas")
        );
        assert_eq!(config.storage_address(23246), None);
    }

    #[test]
    fn the_push_address_names_the_storage_before_the_download_address() {
        let text = "[lfs]\n  url = https://lfs.example.com/acme/atlas\n  pushurl = http://127.0.0.1:23245/s/r2-main/acme/atlas\n";
        let config = LfsConfig::parse(text);
        assert_eq!(
            config.storage_address(23245),
            address("r2-main", "acme/atlas")
        );
        let text = "[lfs]\n  url = http://127.0.0.1:23245/s/lab-nas-down/acme/atlas\n  pushurl = http://127.0.0.1:23245/s/lab-nas/acme/atlas\n";
        assert_eq!(
            LfsConfig::parse(text).storage_address(23245),
            address("lab-nas", "acme/atlas")
        );
    }

    #[test]
    fn git_s_syntax_is_read_as_git_reads_it() {
        let text = concat!(
            "# a comment\r\n",
            "[core]\n",
            "  url = http://127.0.0.1:23245/s/wrong/section\n",
            "[LFS] URL = \"http://127.0.0.1:23245/s/lab-nas/acme/ti\\\n",
            "de\" ; a comment\n",
            "[lfs \"https://other\"]\n",
            "  url = http://127.0.0.1:23245/s/sub/section\n",
            "[lfs]\n",
            "  locksverify\n",
            "  setlockablereadonly = false # trailing\n",
        );
        let config = LfsConfig::parse(text);
        assert_eq!(
            config.url.as_deref(),
            Some("http://127.0.0.1:23245/s/lab-nas/acme/tide")
        );
        assert_eq!(config.push_url, None);
        let entries = parse_entries(text);
        assert!(entries.contains(&(
            "lfs".to_owned(),
            "locksverify".to_owned(),
            "true".to_owned()
        )));
        assert!(entries.contains(&(
            "lfs".to_owned(),
            "setlockablereadonly".to_owned(),
            "false".to_owned()
        )));
        assert!(entries.contains(&(
            "lfs.https://other".to_owned(),
            "url".to_owned(),
            "http://127.0.0.1:23245/s/sub/section".to_owned()
        )));
    }

    #[test]
    fn the_last_value_of_a_key_wins() {
        let text = "[lfs]\nurl = http://127.0.0.1:23245/s/a/x/y\n[lfs]\nurl = http://127.0.0.1:23245/s/b/x/y\n";
        assert_eq!(
            LfsConfig::parse(text).storage_address(23245),
            address("b", "x/y")
        );
    }

    #[test]
    fn an_address_of_another_server_names_no_storage() {
        for url in [
            "https://lfs.example.com/s/r2-main/acme/atlas",
            "http://localhost:23245/s/r2-main/acme/atlas",
            "http://127.0.0.1:23245/s/r2-main",
            "http://127.0.0.1:23245/s//acme/atlas",
            "http://127.0.0.1:23245/objects/batch",
        ] {
            assert_eq!(LfsStorageAddress::parse(url, 23245), None, "{url}");
        }
        assert_eq!(
            LfsStorageAddress::parse("http://127.0.0.1:23245/s/r2-main/acme/atlas/", 23245),
            address("r2-main", "acme/atlas")
        );
    }

    #[test]
    fn an_empty_or_broken_file_has_no_address() {
        assert_eq!(LfsConfig::parse(""), LfsConfig::default());
        assert_eq!(LfsConfig::parse("[lfs\nurl"), LfsConfig::default());
        assert_eq!(LfsConfig::parse("= value\n%%\n"), LfsConfig::default());
    }
}
