//! The command line's words: the catalogs under `gluono/data/words/`, one
//! flat JSON object per language, values whole sentences with `{name}`
//! placeholders.

use std::collections::BTreeMap;

use crate::config::LanguageSetting;
use crate::constants::{WORDS_CHINESE_CATALOG, WORDS_ENGLISH_CATALOG};
use crate::errors::Refusal;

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
    /// returned as it is.
    ///
    /// # Arguments
    ///
    /// * `parameters` - The value of each `{name}` placeholder, by name.
    pub fn word(&self, key: &str, parameters: &[(&str, &str)]) -> String {
        let mut text = self
            .chosen
            .get(key)
            .or_else(|| self.english.get(key))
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

    #[test]
    fn both_catalogs_parse_and_have_the_same_keys() {
        assert_eq!(
            keys_of(WORDS_ENGLISH_CATALOG),
            keys_of(WORDS_CHINESE_CATALOG)
        );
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
