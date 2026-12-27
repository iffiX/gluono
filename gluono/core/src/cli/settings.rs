//! `gluono settings`: what the window's **设置** page shows and changes.
//! Each subcommand is a file of its own, and this file has the parts they
//! share and the words of failures other subcommands print too.

use std::process::ExitCode;

use clap::Subcommand;

use crate::cli::entry::Invocation;
use crate::cli::settings_export::{self, SettingsExportArguments};
use crate::cli::settings_import::{self, SettingsImportArguments};
use crate::cli::settings_set::{self, SettingsSetArguments};
use crate::cli::{settings_show, settings_update};
use crate::config::{LanguageSetting, Theme};
use crate::errors::{
    AccountSetupError, ConfigFileError, GitConfigFileError, ServiceRegistrationError,
};
use crate::platforms::ServiceUnitPlace;
use crate::words::Words;

/// Runs a `settings` subcommand.
pub(super) fn run(invocation: &Invocation, command: &SettingsCommand) -> ExitCode {
    match command {
        SettingsCommand::Show => settings_show::run(invocation),
        SettingsCommand::Set(arguments) => settings_set::run(invocation, arguments),
        SettingsCommand::Update => settings_update::run(invocation),
        SettingsCommand::Export(arguments) => settings_export::run(invocation, arguments),
        SettingsCommand::Import(arguments) => settings_import::run(invocation, arguments),
    }
}

/// Describes the language setting.
pub(super) fn describe_language(words: &Words, language: &LanguageSetting) -> String {
    let name = language_name(words, language);
    words.word("settings.language", &[("language", &name)])
}

/// Returns a language setting's name.
pub(super) fn language_name(words: &Words, language: &LanguageSetting) -> String {
    let key = match language {
        LanguageSetting::System => "settings.language_system",
        LanguageSetting::English => "settings.language_en",
        LanguageSetting::Chinese => "settings.language_zh_cn",
        LanguageSetting::Unknown(text) => return text.clone(),
    };
    words.word(key, &[])
}

/// Describes the theme setting.
pub(super) fn describe_theme(words: &Words, theme: &Theme) -> String {
    let name = theme_name(words, theme);
    words.word("settings.theme", &[("theme", &name)])
}

/// Returns a theme's name.
pub(super) fn theme_name(words: &Words, theme: &Theme) -> String {
    let key = match theme {
        Theme::System => "settings.theme_system",
        Theme::Dark => "settings.theme_dark",
        Theme::Light => "settings.theme_light",
        Theme::Unknown(text) => return text.clone(),
    };
    words.word(key, &[])
}

/// Describes whether the service starts at login.
pub(super) fn describe_start_at_login(words: &Words, is_on: bool) -> String {
    let key = if is_on {
        "settings.start_at_login_on"
    } else {
        "settings.start_at_login_off"
    };
    words.word(key, &[])
}

/// Returns a registration's place as a line names it: the file's path, or
/// the registry value's key and name.
pub(super) fn place_text(place: &ServiceUnitPlace) -> String {
    place.text()
}

/// Describes a failure to register, change, read or remove the service's
/// registration.
pub(super) fn describe_registration_error(
    words: &Words,
    error: &ServiceRegistrationError,
) -> String {
    match error {
        ServiceRegistrationError::Refused(refusal) => words.refusal(refusal),
        ServiceRegistrationError::Program(source) => {
            words.word("failure.service_manager", &[("error", &source.to_string())])
        }
        ServiceRegistrationError::Stop(source) => {
            words.word("failure.service_stop", &[("error", &source.to_string())])
        }
        ServiceRegistrationError::File { path, source } => words.word(
            "failure.write",
            &[
                ("file", &path.display().to_string()),
                ("error", &source.to_string()),
            ],
        ),
    }
}

/// Describes a failure to read or write the person's git configuration or
/// Gluono's own.
pub(super) fn describe_git_config_error(words: &Words, error: &GitConfigFileError) -> String {
    let (key, path, source) = match error {
        GitConfigFileError::Read { path, source } => ("failure.read", path, source),
        GitConfigFileError::Write { path, source } => ("failure.write", path, source),
    };
    words.word(
        key,
        &[
            ("file", &path.display().to_string()),
            ("error", &source.to_string()),
        ],
    )
}

/// Describes a failure to read or apply the plan of an init or a deinit.
pub(super) fn describe_setup_error(words: &Words, error: &AccountSetupError) -> String {
    match error {
        AccountSetupError::Refused(refusal) => words.refusal(refusal),
        AccountSetupError::GitConfig(error) => describe_git_config_error(words, error),
        AccountSetupError::Registration(error) => describe_registration_error(words, error),
    }
}

/// Describes a failure to read or write the configuration files.
pub(super) fn describe_config_error(words: &Words, error: &ConfigFileError) -> String {
    match error {
        ConfigFileError::Refused(refusal) => words.refusal(refusal),
        ConfigFileError::Read { path, source } => words.word(
            "failure.read",
            &[
                ("file", &path.display().to_string()),
                ("error", &source.to_string()),
            ],
        ),
        ConfigFileError::Write { path, source } => words.word(
            "failure.write",
            &[
                ("file", &path.display().to_string()),
                ("error", &source.to_string()),
            ],
        ),
        ConfigFileError::MachineKey(source) => {
            words.word("failure.machine_key", &[("error", &source.to_string())])
        }
    }
}

/// The subcommands of `gluono settings`, one file of `cli/` each.
#[derive(Subcommand)]
pub(super) enum SettingsCommand {
    /// Print Gluono's version, the service, the configuration directory, git's setup, the language, the theme and start at login.
    Show,
    /// Change the language, the theme, the service's start at login, or several.
    Set(SettingsSetArguments),
    /// Print this machine's version and the latest release of Gluono on GitHub.
    Update,
    /// Encrypt this machine's sites and storages, with their tokens and keys, into a text with a passphrase.
    Export(SettingsExportArguments),
    /// Add the sites and storages of an export to this machine. The passphrase is read from standard input when the export is in a file, or asked for with no echo.
    Import(SettingsImportArguments),
}
