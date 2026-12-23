//! `gluono status`: prints one fact per line, in the order of the window's
//! About card. It exits 0 whenever it could read the configuration.

use std::net::SocketAddrV4;
use std::process::ExitCode;

use crate::cli::entry::{Invocation, print_error, print_lines};
use crate::config::{ConfigReader, ConfigWriter, MachineConfig};
use crate::constants::{GLUONO_VERSION, SERVICE_HOST, SERVICE_PROBE_TIMEOUT};
use crate::control::is_service_listening;
use crate::errors::{ConfigFileError, ProgramRunError};
use crate::system::{GitLfsOperator, GitOperator};
use crate::words::{Language, Words};

/// Prints the facts, after creating the configuration files a new machine
/// lacks.
pub(super) fn run(invocation: &Invocation) -> ExitCode {
    let config_root = &invocation.roots.config_root;
    let reader = ConfigReader::new(config_root);
    let writer = ConfigWriter::new(config_root, invocation.platform.as_ref());
    let machine = match MachineConfig::open(&reader, &writer) {
        Ok(machine) => machine,
        Err(error) => {
            let words = Words::new(Language::from_locale_tags(&invocation.locale_tags));
            print_error(&describe_config_error(&words, &error));
            return ExitCode::FAILURE;
        }
    };
    let words = Words::new(Language::from_setting(
        machine.document.appearance.language,
        &invocation.locale_tags,
    ));
    let address = SocketAddrV4::new(SERVICE_HOST, invocation.service_port).to_string();
    let service_key = if is_service_listening(invocation.service_port, SERVICE_PROBE_TIMEOUT) {
        "status.service_listening"
    } else {
        "status.service_not_listening"
    };
    let git = GitOperator::new(invocation.git_global_config.clone());
    let git_lfs = GitLfsOperator::new(invocation.git_global_config.clone());
    let helpers = git.credential_helpers(&format!("http://{address}"));
    print_lines(&[
        words.word("status.version", &[("version", GLUONO_VERSION)]),
        words.word(service_key, &[("address", &address)]),
        words.word(
            "status.config_dir",
            &[("path", &config_root.display().to_string())],
        ),
        describe_version(&words, "status.git", git.version()),
        describe_version(&words, "status.git_lfs", git_lfs.version()),
        match helpers {
            Ok(helpers) if helpers.is_empty() => words.word("status.helper_unset", &[]),
            Ok(helpers) => words.word("status.helper", &[("helper", &helpers.join(", "))]),
            Err(_) => words.word("status.helper_unknown", &[]),
        },
    ]);
    ExitCode::SUCCESS
}

/// Describes a program's version, or that it is missing or failed.
///
/// # Arguments
///
/// * `key` - The line's key. `<key>_missing` and `<key>_failed` word the two
///   failures.
fn describe_version(words: &Words, key: &str, version: Result<String, ProgramRunError>) -> String {
    match version {
        Ok(version) => words.word(key, &[("version", &version)]),
        Err(ProgramRunError::NotInstalled { .. }) => words.word(&format!("{key}_missing"), &[]),
        Err(_) => words.word(&format!("{key}_failed"), &[]),
    }
}

/// Describes a failure to read or write the configuration files.
fn describe_config_error(words: &Words, error: &ConfigFileError) -> String {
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
