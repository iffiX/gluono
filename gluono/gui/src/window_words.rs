//! The words of the tray and the window program's screens: the page's
//! catalogs under `gluono/frontend/locales/`, in the window's language, English
//! behind them.

use std::collections::BTreeMap;

use gluono::config::LanguageSetting;
use gluono::constants::{PAGE_CHINESE_CATALOG, PAGE_ENGLISH_CATALOG};
use gluono::errors::Refusal;

/// Returns a catalog's entries, or none when it does not parse.
fn parse_catalog(text: &str) -> BTreeMap<String, String> {
    serde_json::from_str(text).unwrap_or_default()
}

/// A language of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowLanguage {
    /// English, `en`.
    English,
    /// Simplified Chinese, `zh-CN`.
    Chinese,
}

impl WindowLanguage {
    /// Returns the language the person chose, or the system's when the
    /// choice is the system's.
    ///
    /// # Arguments
    ///
    /// * `system_locale` - The system's locale, as `zh-CN` or `en_US.UTF-8`.
    pub fn from_setting(setting: LanguageSetting, system_locale: Option<&str>) -> Self {
        match setting {
            LanguageSetting::English => Self::English,
            LanguageSetting::Chinese => Self::Chinese,
            LanguageSetting::System | LanguageSetting::Unknown(_) => match system_locale {
                Some(locale) if locale.starts_with("zh") => Self::Chinese,
                _ => Self::English,
            },
        }
    }

    /// Returns the language's tag, as the page names it.
    pub fn tag(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Chinese => "zh-CN",
        }
    }

    fn catalog(self) -> &'static str {
        match self {
            Self::English => PAGE_ENGLISH_CATALOG,
            Self::Chinese => PAGE_CHINESE_CATALOG,
        }
    }
}

/// The window's words in one language, English behind them.
#[derive(Debug, Clone)]
pub struct WindowWords {
    chosen: BTreeMap<String, String>,
    english: BTreeMap<String, String>,
}

impl WindowWords {
    /// Returns the words of a language.
    pub fn new(language: WindowLanguage) -> Self {
        Self {
            chosen: parse_catalog(language.catalog()),
            english: parse_catalog(PAGE_ENGLISH_CATALOG),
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
    use super::*;

    #[test]
    fn the_system_language_comes_from_the_system_locale() {
        let from = |locale| WindowLanguage::from_setting(LanguageSetting::System, locale);
        assert_eq!(from(Some("zh-CN")), WindowLanguage::Chinese);
        assert_eq!(from(Some("zh_CN.UTF-8")), WindowLanguage::Chinese);
        assert_eq!(from(Some("en-US")), WindowLanguage::English);
        assert_eq!(from(None), WindowLanguage::English);
        assert_eq!(
            WindowLanguage::from_setting(LanguageSetting::Chinese, Some("en-US")),
            WindowLanguage::Chinese
        );
        assert_eq!(
            WindowLanguage::from_setting(LanguageSetting::Unknown("ja".to_owned()), Some("zh-CN")),
            WindowLanguage::Chinese
        );
    }

    #[test]
    fn the_tray_and_the_screens_are_worded_in_both_languages() {
        for key in ["tray.open", "tray.quit", "button.retry"] {
            for language in [WindowLanguage::English, WindowLanguage::Chinese] {
                assert_ne!(WindowWords::new(language).word(key, &[]), key, "{key}");
            }
        }
        let chinese = WindowWords::new(WindowLanguage::Chinese);
        assert_eq!(chinese.word("tray.quit", &[]), "退出");
        assert_eq!(chinese.word("no.such_key", &[]), "no.such_key");
    }
}
