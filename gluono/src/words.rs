//! The command line's words: the catalogs under `gluono/data/words/`, one
//! flat JSON object per language, values whole sentences with `{name}`
//! placeholders, and the text of a size.

use std::collections::BTreeMap;

use crate::config::LanguageSetting;
use crate::constants::{
    WORDS_CHINESE_CATALOG, WORDS_COUNT_PARAMETER, WORDS_ENGLISH_CATALOG, WORDS_ONE_SUFFIX,
    WORDS_SIZE_UNITS,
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

/// Returns a catalog's entries, or none when it does not parse.
fn parse_catalog(text: &str) -> BTreeMap<String, String> {
    serde_json::from_str(text).unwrap_or_default()
}

/// A language the command line speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    /// English, `en`.
    English,
    /// Simplified Chinese, `zh-CN`.
    Chinese,
}

impl Language {
    /// Returns the language the person chose, or the system's when the
    /// choice is the system's.
    ///
    /// # Arguments
    ///
    /// * `locale_tags` - The values of `LC_ALL`, `LC_MESSAGES` and `LANG`, in
    ///   that order, the unset ones left out.
    pub fn from_setting(setting: LanguageSetting, locale_tags: &[String]) -> Self {
        match setting {
            LanguageSetting::English => Self::English,
            LanguageSetting::Chinese => Self::Chinese,
            LanguageSetting::System => Self::from_locale_tags(locale_tags),
        }
    }

    /// Returns the language of the first locale tag that is set: Chinese for
    /// a `zh` tag, English for any other.
    ///
    /// # Arguments
    ///
    /// * `locale_tags` - The values of `LC_ALL`, `LC_MESSAGES` and `LANG`, in
    ///   that order, the unset ones left out.
    pub fn from_locale_tags(locale_tags: &[String]) -> Self {
        match locale_tags.iter().find(|tag| !tag.is_empty()) {
            Some(tag) if tag.starts_with("zh") => Self::Chinese,
            _ => Self::English,
        }
    }

    fn catalog(self) -> &'static str {
        match self {
            Self::English => WORDS_ENGLISH_CATALOG,
            Self::Chinese => WORDS_CHINESE_CATALOG,
        }
    }
}

/// The words of one language, English behind them.
#[derive(Debug, Clone)]
pub struct Words {
    chosen: BTreeMap<String, String>,
    english: BTreeMap<String, String>,
}

impl Words {
    /// Returns the words of a language.
    pub fn new(language: Language) -> Self {
        Self {
            chosen: parse_catalog(language.catalog()),
            english: parse_catalog(WORDS_ENGLISH_CATALOG),
        }
    }

    /// Returns the wording of a key with its placeholders filled. A key the
    /// language lacks is worded in English, and a key neither has is
    /// returned as it is. With a `count` of 1, the key's `_one` entry words
    /// it where the language has one: English has two forms, Chinese one.
    ///
    /// # Arguments
    ///
    /// * `parameters` - The value of each `{name}` placeholder, by name.
    pub fn word(&self, key: &str, parameters: &[(&str, &str)]) -> String {
        let is_one = parameters
            .iter()
            .any(|(name, value)| *name == WORDS_COUNT_PARAMETER && *value == "1");
        let one_key = format!("{key}{WORDS_ONE_SUFFIX}");
        let mut text = [&self.chosen, &self.english]
            .into_iter()
            .find_map(|catalog| {
                is_one
                    .then(|| catalog.get(&one_key))
                    .flatten()
                    .or_else(|| catalog.get(key))
            })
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

    // Each size, and its text as the page's `size` in frontend/app.js
    // writes it. tests/frontend/app.test.js checks the page against this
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
    fn a_size_is_written_as_the_page_writes_it() {
        for (bytes, text) in SIZE_TEXTS {
            assert_eq!(size_text(bytes), text, "{bytes}");
        }
    }

    #[test]
    fn a_key_of_one_catalog_is_in_the_other() {
        let english = keys_of(WORDS_ENGLISH_CATALOG);
        let chinese = keys_of(WORDS_CHINESE_CATALOG);
        let ones: BTreeSet<String> = english
            .iter()
            .filter(|key| key.ends_with(WORDS_ONE_SUFFIX))
            .cloned()
            .collect();
        for key in &ones {
            let base = key.trim_end_matches(WORDS_ONE_SUFFIX);
            assert!(english.contains(base), "{key} has no {base}");
        }
        let english_forms: BTreeSet<String> = english.difference(&ones).cloned().collect();
        assert_eq!(english_forms, chinese);
    }

    #[test]
    fn a_count_of_one_takes_the_english_form_of_one() {
        let english = Words::new(Language::English);
        assert_eq!(english.word("lfs.files", &[("count", "1")]), "1 file");
        assert_eq!(english.word("lfs.files", &[("count", "2")]), "2 files");
        let chinese = Words::new(Language::Chinese);
        assert_eq!(chinese.word("lfs.files", &[("count", "1")]), "1 个文件");
    }

    #[test]
    fn every_refusal_code_has_an_entry_in_every_catalog() {
        for catalog in [WORDS_ENGLISH_CATALOG, WORDS_CHINESE_CATALOG] {
            let keys = keys_of(catalog);
            for code in RefusalCode::ALL {
                let key = format!("code.{}", code.as_str());
                assert!(keys.contains(&key), "{key} missing");
            }
        }
    }

    #[test]
    fn a_refusal_is_worded_with_its_parameters() {
        let words = Words::new(Language::English);
        let text = words.refusal(&Refusal::config_file_newer(Path::new(
            "/scratch/config.json",
        )));
        assert!(text.contains("/scratch/config.json"), "{text}");
        assert!(!text.contains('{'), "{text}");
    }

    #[test]
    fn a_missing_key_is_returned_as_it_is() {
        let words = Words::new(Language::Chinese);
        assert_eq!(words.word("no.such_key", &[]), "no.such_key");
    }

    #[test]
    fn the_system_language_comes_from_the_first_locale_tag_set() {
        let tags = |values: &[&str]| values.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            Language::from_locale_tags(&tags(&["zh_CN.UTF-8"])),
            Language::Chinese
        );
        assert_eq!(
            Language::from_locale_tags(&tags(&["", "en_US.UTF-8", "zh_CN.UTF-8"])),
            Language::English
        );
        assert_eq!(Language::from_locale_tags(&tags(&["C"])), Language::English);
        assert_eq!(Language::from_locale_tags(&[]), Language::English);
        assert_eq!(
            Language::from_setting(LanguageSetting::Chinese, &tags(&["en_US.UTF-8"])),
            Language::Chinese
        );
    }
}
