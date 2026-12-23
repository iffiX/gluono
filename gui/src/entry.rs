//! Reads the window program's arguments and environment, and runs it.

use std::env::consts::EXE_SUFFIX;
use std::io::Write;
use std::process::ExitCode;

use gluono::cli::read_window_invocation;
use gluono::config::{Appearance, ConfigReader, LanguageSetting, Theme};
use gluono::constants::GLUONO_COMMAND;
use gluono::words::{Language, Words};

use crate::constants::WINDOW_DEV_ARGUMENT;
use crate::errors::WindowStartError;
use crate::window::{WindowOptions, run};

/// Runs the window program with this process's arguments and environment.
/// `--dev` runs it against the `--dev` root and its port.
pub fn entry() -> ExitCode {
    let is_dev = std::env::args_os()
        .skip(1)
        .any(|argument| argument == WINDOW_DEV_ARGUMENT);
    match start(is_dev) {
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Err(error) => {
            let line = match &error {
                WindowStartError::Refused(refusal) => {
                    Words::new(Language::from_locale_tags(&system_locale_tags(&[])))
                        .refusal(refusal)
                }
                _ => error.to_string(),
            };
            // A closed standard error leaves nothing to report to.
            let _ = writeln!(std::io::stderr().lock(), "{line}");
            ExitCode::FAILURE
        }
    }
}

/// Reads the environment and the appearance of `config.json`, and runs the
/// window program.
///
/// # Errors
///
/// Returns the [`WindowStartError`] of an environment that places no root,
/// or of a window that cannot open.
fn start(is_dev: bool) -> Result<i32, WindowStartError> {
    let invocation = read_window_invocation(is_dev)?;
    let config_root = invocation.roots.config_root;
    let appearance = match ConfigReader::new(&config_root).read_document() {
        Ok(Some(document)) => document.appearance,
        _ => Appearance {
            language: LanguageSetting::System,
            theme: Theme::System,
        },
    };
    let locale_tags = system_locale_tags(&invocation.locale_tags);
    let program = std::env::current_exe()
        .map(|program| program.with_file_name(format!("{GLUONO_COMMAND}{EXE_SUFFIX}")))
        .unwrap_or_default();
    run(WindowOptions {
        port: invocation.service_port,
        config_root,
        program,
        platform_environment: invocation.platform_environment,
        dev_root: invocation.dev_root,
        language: Language::from_setting(appearance.language, &locale_tags),
        theme: appearance.theme,
    })
}

/// Returns the locale variables that are set, or the system's own locale
/// when none is, as on Windows and macOS.
fn system_locale_tags(locale_tags: &[String]) -> Vec<String> {
    if locale_tags.is_empty() {
        sys_locale::get_locale().into_iter().collect()
    } else {
        locale_tags.to_vec()
    }
}
