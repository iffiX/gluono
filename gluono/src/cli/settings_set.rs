//! `gluono settings set`: what the window's Settings card changes, the
//! language, the theme and the service's start at login, after a `[y/N]`
//! question.

use std::process::ExitCode;

use clap::Args;

use crate::cli::entry::{Invocation, confirm, open_machine, print_error, print_lines};
use crate::cli::settings::{
    describe_config_error, describe_language, describe_start_at_login, describe_theme,
    language_name, theme_name,
};
use crate::config::{LanguageSetting, Theme};
use crate::control::apply_start_at_login;
use crate::words::{Language, Words};

/// Prints what changes, asks, then changes the language, the theme and the
/// start at login, and prints each one as it is after.
pub(super) fn run(invocation: &Invocation, arguments: &SettingsSetArguments) -> ExitCode {
    let (mut machine, reader, writer, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let language = arguments.language.as_deref().and_then(language_setting);
    let theme = arguments.theme.as_deref().and_then(theme_setting);
    let is_on = arguments
        .start_at_login
        .as_deref()
        .map(|state| state == "on");
    let mut lines = Vec::new();
    if let Some(language) = language {
        let name = language_name(&words, language);
        lines.push(words.word("settings.set_language", &[("language", &name)]));
    }
    if let Some(theme) = theme {
        let name = theme_name(&words, theme);
        lines.push(words.word("settings.set_theme", &[("theme", &name)]));
    }
    match is_on {
        Some(true) => lines.push(words.word("settings.set_start_at_login_on", &[])),
        Some(false) => lines.push(words.word("settings.set_start_at_login_off", &[])),
        None => {}
    }
    print_lines(&lines);
    if let Err(code) = confirm(
        &words,
        &words.word("settings.question", &[]),
        arguments.is_yes,
    ) {
        return code;
    }
    let mut words = words;
    if language.is_some() || theme.is_some() {
        let changed = machine.change_appearance(
            |appearance| {
                if let Some(language) = language {
                    appearance.language = language;
                }
                if let Some(theme) = theme {
                    appearance.theme = theme;
                }
            },
            &reader,
            &writer,
        );
        if let Err(error) = changed {
            print_error(&describe_config_error(&words, &error));
            return ExitCode::FAILURE;
        }
    }
    if let Some(language) = language {
        words = Words::new(Language::from_setting(language, &invocation.locale_tags));
        print_lines(&[describe_language(&words, language)]);
    }
    if let Some(theme) = theme {
        print_lines(&[describe_theme(&words, theme)]);
    }
    if let Some(is_on) = is_on {
        let is_dev = invocation.dev_root.is_some();
        let config_root = &invocation.roots.config_root;
        match apply_start_at_login(config_root, invocation.platform.as_ref(), is_dev, is_on) {
            Ok(is_on) => print_lines(&[describe_start_at_login(&words, is_on)]),
            Err(refusal) => {
                print_error(&words.refusal(&refusal));
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}

/// Returns the setting a `--language` value names.
fn language_setting(value: &str) -> Option<LanguageSetting> {
    match value {
        "system" => Some(LanguageSetting::System),
        "en" => Some(LanguageSetting::English),
        "zh-CN" => Some(LanguageSetting::Chinese),
        _ => None,
    }
}

/// Returns the theme a `--theme` value names.
fn theme_setting(value: &str) -> Option<Theme> {
    match value {
        "system" => Some(Theme::System),
        "dark" => Some(Theme::Dark),
        "light" => Some(Theme::Light),
        _ => None,
    }
}

/// The command line of `gluono settings set`.
#[derive(Args)]
pub(super) struct SettingsSetArguments {
    /// The language of the window and the command line.
    #[arg(
        long = "language",
        value_parser = ["system", "en", "zh-CN"],
        required_unless_present_any = ["theme", "start_at_login"]
    )]
    language: Option<String>,
    /// The window's theme.
    #[arg(long = "theme", value_parser = ["system", "dark", "light"])]
    theme: Option<String>,
    /// Whether the service starts at login.
    #[arg(long = "start-at-login", value_parser = ["on", "off"])]
    start_at_login: Option<String>,
    /// Change without asking.
    #[arg(long = "yes")]
    is_yes: bool,
}
