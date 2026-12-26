//! The service's registration with the system's service manager: a systemd
//! user unit or a LaunchAgent, rendered from the templates under
//! `gluono/core/data/services/`, or the command line of a value of the
//! account's `Run` key on Windows. Rendering is pure, and each system's
//! platform applies the text.

use std::path::PathBuf;

use crate::constants::{
    SERVICE_LAUNCHD_LABEL, SERVICE_LAUNCHD_TEMPLATE, SERVICE_SUBCOMMAND, SERVICE_SYSTEMD_TEMPLATE,
};

/// Returns a word of a systemd unit's command line: in double quotes, with
/// `\` and `"` escaped by a backslash and `%` and `$` doubled.
fn systemd_word(text: &str) -> String {
    let mut word = String::from("\"");
    for character in text.chars() {
        match character {
            '\\' => word.push_str("\\\\"),
            '"' => word.push_str("\\\""),
            '%' => word.push_str("%%"),
            '$' => word.push_str("$$"),
            _ => word.push(character),
        }
    }
    word.push('"');
    word
}

/// Returns a text with the five characters XML reserves escaped.
fn xml_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

/// The renderer of the service's registration on one system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceUnitRenderer {
    /// A systemd user unit on Linux.
    Systemd {
        /// The absolute path of the program `gluono`.
        program: String,
    },
    /// A LaunchAgent on macOS.
    Launchd {
        /// The absolute path of the program `gluono`.
        program: String,
    },
    /// A value of the account's `Run` key on Windows, which Windows starts
    /// at the account's log on. It starts `gluonow.exe`, which opens no
    /// console.
    RunValue {
        /// The absolute path of the program `gluonow.exe`.
        program: String,
    },
}

impl ServiceUnitRenderer {
    /// Returns the registration's whole text.
    pub fn render(&self) -> String {
        match self {
            Self::Systemd { program } => {
                SERVICE_SYSTEMD_TEMPLATE.replace("{program}", &systemd_word(program))
            }
            Self::Launchd { program } => SERVICE_LAUNCHD_TEMPLATE
                .replace("{label}", SERVICE_LAUNCHD_LABEL)
                .replace("{program}", &xml_text(program)),
            Self::RunValue { program } => format!("\"{program}\" {SERVICE_SUBCOMMAND}"),
        }
    }
}

/// Where the service's registration is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceUnitPlace {
    /// A file: the systemd user unit or the LaunchAgent.
    File(PathBuf),
    /// A value of the registry: its key and its name.
    RunValue(String),
}

impl ServiceUnitPlace {
    /// Returns the place as a line names it: the file's path, or the
    /// registry value's key and name.
    pub fn text(&self) -> String {
        match self {
            Self::File(path) => path.display().to_string(),
            Self::RunValue(name) => name.clone(),
        }
    }
}

/// The service's registration as the system's service manager reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServiceRegistration {
    /// Whether the service is registered.
    pub is_registered: bool,
    /// Whether the service manager starts the service at the account's log
    /// in.
    pub is_start_at_login: bool,
}

impl ServiceRegistration {
    /// Returns the state of a service that is not registered.
    pub fn absent() -> Self {
        Self {
            is_registered: false,
            is_start_at_login: false,
        }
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
    fn the_systemd_unit_runs_the_quoted_program() {
        let unit = ServiceUnitRenderer::Systemd {
            program: "/home/sample/My Tools/50%$/gluono".to_owned(),
        }
        .render();
        assert_eq!(
            unit,
            "# Gluono's service. `gluono init` writes this file, and `gluono deinit` deletes it.\n\
             [Unit]\n\
             Description=Gluono service on 127.0.0.1\n\
             \n\
             [Service]\n\
             ExecStart=\"/home/sample/My Tools/50%%$$/gluono\" serve\n\
             Restart=on-abnormal\n\
             \n\
             [Install]\n\
             WantedBy=default.target\n"
        );
    }

    #[test]
    fn a_backslash_and_a_quote_are_escaped_for_systemd() {
        assert_eq!(systemd_word(r#"/a\b"c"#), r#""/a\\b\"c""#);
    }

    #[test]
    fn the_launch_agent_names_its_label_and_the_escaped_program() {
        let plist = ServiceUnitRenderer::Launchd {
            program: "/Users/sample/A&B <tools>/gluono".to_owned(),
        }
        .render();
        assert!(plist.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"));
        assert!(
            plist.contains("<string>com.gluono.service</string>"),
            "{plist}"
        );
        assert!(
            plist.contains(
                "\t\t<string>/Users/sample/A&amp;B &lt;tools&gt;/gluono</string>\n\t\t<string>serve</string>\n"
            ),
            "{plist}"
        );
        assert!(plist.contains("<key>RunAtLoad</key>\n\t<true/>"), "{plist}");
        assert!(!plist.contains('{'), "{plist}");
    }

    #[test]
    fn the_run_value_starts_the_windowless_program_at_the_account_s_log_on() {
        let value = ServiceUnitRenderer::RunValue {
            program: r"C:\Program Files\Gluono & Co\gluonow.exe".to_owned(),
        }
        .render();
        assert_eq!(value, r#""C:\Program Files\Gluono & Co\gluonow.exe" serve"#);
    }
}
