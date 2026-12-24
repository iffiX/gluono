//! The command line's words: the English catalog `gluono/core/data/words/en.json`,
//! one flat JSON object, values whole sentences with `{name}` placeholders,
//! and the text of a size. The service's message in an LFS answer takes its
//! words from it too.

use std::collections::BTreeMap;
use std::time::SystemTime;

use crate::backends::amz_stamps;
use crate::constants::{
    WORDS_COUNT_PARAMETER, WORDS_ENGLISH_CATALOG, WORDS_ONE_SUFFIX, WORDS_SIZE_UNITS,
};
use crate::errors::Refusal;

/// Returns a size in bytes as the page writes it: units of 1024, one decimal
/// under 100 and none from 100 up, no trailing `.0`, and `0` for nothing.
/// A half rounds up, as JavaScript's `toFixed` rounds the page's.
pub fn size_text(bytes: u64) -> String {
    if bytes == 0 {
        return "0".to_owned();
    }
    let mut divisor: u128 = 1;
    let mut unit_index = 0;
    while unit_index + 1 < WORDS_SIZE_UNITS.len() && u128::from(bytes) >= divisor * 1024 {
        divisor *= 1024;
        unit_index += 1;
    }
    let unit = WORDS_SIZE_UNITS
        .get(unit_index)
        .copied()
        .unwrap_or_default();
    let bytes = u128::from(bytes);
    if unit_index == 0 || bytes >= divisor * 100 {
        let whole = (2 * bytes + divisor) / (2 * divisor);
        return format!("{whole} {unit}");
    }
    let tenths = (20 * bytes + divisor) / (2 * divisor);
    match tenths % 10 {
        0 => format!("{} {unit}", tenths / 10),
        tenth => format!("{}.{tenth} {unit}", tenths / 10),
    }
}

/// Returns a moment as the command line writes it, in UTC:
/// `2026-12-28 06:05 UTC`.
pub fn utc_moment_text(moment: SystemTime) -> String {
    let (_, stamp) = amz_stamps(moment);
    let part = |range: std::ops::Range<usize>| stamp.get(range).unwrap_or_default();
    format!(
        "{}-{}-{} {}:{} UTC",
        part(0..4),
        part(4..6),
        part(6..8),
        part(9..11),
        part(11..13)
    )
}

/// Returns a catalog's entries, or none when it does not parse.
fn parse_catalog(text: &str) -> BTreeMap<String, String> {
    serde_json::from_str(text).unwrap_or_default()
}

/// The words of the command line.
#[derive(Debug, Clone)]
pub struct Words {
    catalog: BTreeMap<String, String>,
}

impl Words {
    /// Returns the words of the English catalog.
    pub fn new() -> Self {
        Self {
            catalog: parse_catalog(WORDS_ENGLISH_CATALOG),
        }
    }

    /// Returns the wording of a key with its placeholders filled. A key the
    /// catalog lacks is returned as it is. With a `count` of 1, the key's
    /// `_one` entry words it.
    ///
    /// # Arguments
    ///
    /// * `parameters` - The value of each `{name}` placeholder, by name.
    pub fn word(&self, key: &str, parameters: &[(&str, &str)]) -> String {
        let is_one = parameters
            .iter()
            .any(|(name, value)| *name == WORDS_COUNT_PARAMETER && *value == "1");
        let one_key = format!("{key}{WORDS_ONE_SUFFIX}");
        let mut text = is_one
            .then(|| self.catalog.get(&one_key))
            .flatten()
            .or_else(|| self.catalog.get(key))
            .cloned()
            .unwrap_or_else(|| key.to_owned());
        for (name, value) in parameters {
            text = text.replace(&format!("{{{name}}}"), value);
        }
        text
    }

    /// Returns the wording of a refusal, from its `code.<code>` entry.
    pub fn refusal(&self, refusal: &Refusal) -> String {
        let parameters: Vec<(&str, &str)> = refusal
            .parameters()
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        self.word(&format!("code.{}", refusal.code().as_str()), &parameters)
    }
}

impl Default for Words {
    fn default() -> Self {
        Self::new()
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
    use std::collections::BTreeSet;
    use std::path::Path;

    use super::*;
    use crate::errors::RefusalCode;

    fn keys_of(text: &str) -> BTreeSet<String> {
        let catalog: BTreeMap<String, String> = serde_json::from_str(text).unwrap();
        catalog.into_keys().collect()
    }

    // Each size, and its text as the page's `size` in gluono/frontend/app.js
    // writes it. gluono/frontend/tests/app.test.js checks the page against this
    // table.
    const SIZE_TEXTS: [(u64, &str); 24] = [
        (0, "0"),
        (1, "1 B"),
        (1023, "1023 B"),
        (1024, "1 KB"),
        (1126, "1.1 KB"),
        (1280, "1.3 KB"),
        (1331, "1.3 KB"),
        (10189, "10 KB"),
        (10240, "10 KB"),
        (102348, "99.9 KB"),
        (102349, "100 KB"),
        (102400, "100 KB"),
        (1048063, "1023 KB"),
        (1048064, "1024 KB"),
        (1048576, "1 MB"),
        (2726297, "2.6 MB"),
        (11953766, "11.4 MB"),
        (10485760, "10 MB"),
        (536870912, "512 MB"),
        (2791728742, "2.6 GB"),
        (29700000000, "27.7 GB"),
        (1099511627776, "1 TB"),
        (1125899906842624, "1024 TB"),
        (4503599627370496, "4096 TB"),
    ];

    #[test]
    fn a_moment_is_written_in_utc_to_the_minute() {
        let moment = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_798_351_559);
        assert_eq!(utc_moment_text(moment), "2026-12-27 06:05 UTC");
    }

    #[test]
    fn a_size_is_written_as_the_page_writes_it() {
        for (bytes, text) in SIZE_TEXTS {
            assert_eq!(size_text(bytes), text, "{bytes}");
        }
    }

    #[test]
    fn every_one_form_has_its_other_form() {
        let english = keys_of(WORDS_ENGLISH_CATALOG);
        for key in english.iter().filter(|key| key.ends_with(WORDS_ONE_SUFFIX)) {
            let base = key.trim_end_matches(WORDS_ONE_SUFFIX);
            assert!(english.contains(base), "{key} has no {base}");
        }
    }

    #[test]
    fn a_count_of_one_takes_the_form_of_one() {
        let words = Words::new();
        assert_eq!(words.word("lfs.files", &[("count", "1")]), "1 file");
        assert_eq!(words.word("lfs.files", &[("count", "2")]), "2 files");
    }

    #[test]
    fn every_value_is_english() {
        let catalog: BTreeMap<String, String> =
            serde_json::from_str(WORDS_ENGLISH_CATALOG).unwrap();
        for (key, value) in catalog {
            assert!(
                value.chars().all(|c| c.is_ascii() || "·’“”".contains(c)),
                "{key}: {value}"
            );
        }
    }

    #[test]
    fn every_refusal_code_has_an_entry_in_the_catalog() {
        let keys = keys_of(WORDS_ENGLISH_CATALOG);
        for code in RefusalCode::ALL {
            let key = format!("code.{}", code.as_str());
            assert!(keys.contains(&key), "{key} missing");
        }
    }

    #[test]
    fn a_refusal_is_worded_with_its_parameters() {
        let words = Words::new();
        let text = words.refusal(&Refusal::config_file_newer(Path::new(
            "/scratch/config.json",
        )));
        assert!(text.contains("/scratch/config.json"), "{text}");
        assert!(!text.contains('{'), "{text}");
    }

    #[test]
    fn a_missing_key_is_returned_as_it_is() {
        let words = Words::new();
        assert_eq!(words.word("no.such_key", &[]), "no.such_key");
    }
}
