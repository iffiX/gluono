//! `gluono settings show` and `set`: what the window's Settings card
//! changes and a command can, the language and the service's start at
//! login. The theme is the window's alone.

use std::process::ExitCode;

use clap::{Args, Subcommand};

use crate::cli::entry::{Invocation, confirm, open_machine, print_error, print_lines};
use crate::cli::status::describe_config_error;
use crate::config::LanguageSetting;
use crate::control::{apply_start_at_login, read_start_at_login};
use crate::words::{Language, Words};

/// Runs a `settings` subcommand.
pub(super) fn run(invocation: &Invocation, command: &SettingsCommand) -> ExitCode {
    match command {
        SettingsCommand::Show => show(invocation),
        SettingsCommand::Set(arguments) => set(invocation, arguments),
    }
}

/// Prints the language and whether the service starts at login.
fn show(invocation: &Invocation) -> ExitCode {
    let (machine, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let is_dev = invocation.dev_root.is_some();
    let start_at_login = match read_start_at_login(invocation.platform.as_ref(), is_dev) {
        Ok(is_on) => describe_start_at_login(&words, is_on),
        Err(refusal) => words.word(
            "settings.start_at_login_unknown",
            &[("reason", &words.refusal(&refusal))],
        ),
    };
    print_lines(&[
        describe_language(&words, machine.document.appearance.language),
        start_at_login,
    ]);
    ExitCode::SUCCESS
}

/// Prints what changes, asks, then changes the language and the start at
/// login, and prints each one as it is after.
fn set(invocation: &Invocation, arguments: &SettingsSetArguments) -> ExitCode {
    let (mut machine, reader, writer, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let language = arguments.language.as_deref().and_then(language_setting);
    let is_on = arguments
        .start_at_login
        .as_deref()
        .map(|state| state == "on");
    let mut lines = Vec::new();
    if let Some(language) = language {
        let name = language_name(&words, language);
        lines.push(words.word("settings.set_language", &[("language", &name)]));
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
    if let Some(language) = language {
        let changed = machine.change_appearance(
            |appearance| appearance.language = language,
            &reader,
            &writer,
        );
        if let Err(error) = changed {
            print_error(&describe_config_error(&words, &error));
            return ExitCode::FAILURE;
        }
        words = Words::new(Language::from_setting(language, &invocation.locale_tags));
        print_lines(&[describe_language(&words, language)]);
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

/// Returns a language setting's name.
fn language_name(words: &Words, language: LanguageSetting) -> String {
    let key = match language {
        LanguageSetting::System => "settings.language_system",
        LanguageSetting::English => "settings.language_en",
        LanguageSetting::Chinese => "settings.language_zh_cn",
    };
    words.word(key, &[])
}

/// Describes the language setting.
fn describe_language(words: &Words, language: LanguageSetting) -> String {
    let name = language_name(words, language);
    words.word("settings.language", &[("language", &name)])
}

/// Describes whether the service starts at login.
fn describe_start_at_login(words: &Words, is_on: bool) -> String {
    let key = if is_on {
        "settings.start_at_login_on"
    } else {
        "settings.start_at_login_off"
    };
    words.word(key, &[])
}

/// The subcommands of `gluono settings`.
#[derive(Subcommand)]
pub(super) enum SettingsCommand {
    /// Print the language and whether the service starts at login.
    Show,
    /// Change the language, the service's start at login, or both.
    Set(SettingsSetArguments),
}

/// The command line of `gluono settings set`.
#[derive(Args)]
pub(super) struct SettingsSetArguments {
    /// The language of the window and the command line.
    #[arg(
        long = "language",
        value_parser = ["system", "en", "zh-CN"],
        required_unless_present = "start_at_login"
    )]
    language: Option<String>,
    /// Whether the service starts at login.
    #[arg(long = "start-at-login", value_parser = ["on", "off"])]
    start_at_login: Option<String>,
    /// Change without asking.
    #[arg(long = "yes")]
    is_yes: bool,
}
