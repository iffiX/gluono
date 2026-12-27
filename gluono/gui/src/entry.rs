//! Reads the window program's arguments and environment, and runs it.

use std::env::consts::EXE_SUFFIX;
use std::io::Write;
use std::process::ExitCode;

use gluono::cli::read_window_invocation;
use gluono::config::{Appearance, ConfigReader, LanguageSetting, Theme};
use gluono::constants::GLUONO_COMMAND;
use gluono::words::Words;

use crate::constants::{WINDOW_DEV_ARGUMENT, WINDOW_RETURN_ARGUMENT, WINDOW_WEBVIEW_DIR_NAME};
use crate::errors::WindowStartError;
use crate::window::{WindowOptions, run};
use crate::window_return::take_hidden;
use crate::window_words::WindowLanguage;

/// Runs the window program with this process's arguments and environment.
/// `--dev` runs it against the `--dev` root and its port. `--return` starts
/// the window an upgrade asked to quit, hidden when it was hidden.
pub fn entry() -> ExitCode {
    let is_dev = std::env::args_os()
        .skip(1)
        .any(|argument| argument == WINDOW_DEV_ARGUMENT);
    let is_return = std::env::args_os()
        .skip(1)
        .any(|argument| argument == WINDOW_RETURN_ARGUMENT);
    match start(is_dev, is_return) {
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Err(error) => {
            let line = match &error {
                WindowStartError::Refused(refusal) => Words::new().refusal(refusal),
                _ => error.to_string(),
            };
            // A closed standard error leaves nothing to report to.
            let _ = writeln!(std::io::stderr().lock(), "{line}");
            ExitCode::FAILURE
        }
    }
}

/// Reads the environment and the appearance of `config.json`, takes the
/// record of a hidden window, and runs the window program. Only a start
/// with `--return` starts hidden.
///
/// # Errors
///
/// Returns the [`WindowStartError`] of an environment that places no root,
/// or of a window that cannot open.
fn start(is_dev: bool, is_return: bool) -> Result<i32, WindowStartError> {
    let invocation = read_window_invocation(is_dev)?;
    // A record that cannot be removed starts the window shown.
    let is_hidden = take_hidden(&invocation.roots.state_root).unwrap_or(false) && is_return;
    let webview_root = invocation.roots.cache_root.join(WINDOW_WEBVIEW_DIR_NAME);
    let appearance = match ConfigReader::new(&invocation.roots.config_root).read_document() {
        Ok(Some(document)) => document.appearance,
        _ => Appearance {
            language: LanguageSetting::System,
            theme: Theme::System,
        },
    };
    let program = std::env::current_exe()
        .map(|program| program.with_file_name(format!("{GLUONO_COMMAND}{EXE_SUFFIX}")))
        .unwrap_or_default();
    run(WindowOptions {
        named_port: invocation.named_port,
        spare_ports: invocation.spare_ports,
        roots: invocation.roots,
        webview_root,
        program,
        platform_environment: invocation.platform_environment,
        dev_root: invocation.dev_root,
        language: WindowLanguage::from_setting(
            appearance.language,
            sys_locale::get_locale().as_deref(),
        ),
        theme: appearance.theme,
        is_hidden,
    })
}
