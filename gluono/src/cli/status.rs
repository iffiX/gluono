//! `gluono status`: prints one fact per line, in the order of the window's
//! About card, then the service's registration, then git's setup: Gluono's
//! include, the helper git uses for each of Gluono's addresses, and a
//! generic helper read after the include. It exits 0 whenever it could read
//! the configuration.

use std::net::SocketAddrV4;
use std::process::ExitCode;

use crate::cli::entry::{Invocation, print_error, print_lines};
use crate::cli::storage::block_on;
use crate::config::{ConfigReader, ConfigWriter, MachineConfig};
use crate::constants::{GLUONO_VERSION, SERVICE_HOST, SERVICE_PROBE_TIMEOUT};
use crate::control::{ServiceProbe, probe_service};
use crate::errors::{
    ConfigFileError, GitConfigFileError, ProgramRunError, ServiceRegistrationError,
};
use crate::git_setup::{
    GitConfigApplier, IncludeState, credential_helpers_for, credential_urls, generic_helpers_after,
};
use crate::platforms::ServiceUnitPlace;
use crate::system::{GitConfigEntry, GitLfsOperator, GitOperator};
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
    let probe = block_on(probe_service(
        invocation.service_port,
        SERVICE_PROBE_TIMEOUT,
    ))
    .unwrap_or(ServiceProbe::Other);
    let service_line = match probe {
        ServiceProbe::Gluono { version } => words.word(
            "status.service_gluono",
            &[("address", &address), ("version", &version)],
        ),
        ServiceProbe::Other => words.word("status.service_other", &[("address", &address)]),
        ServiceProbe::Nothing => {
            words.word("status.service_not_listening", &[("address", &address)])
        }
    };
    let git = GitOperator::new(invocation.git_global_config.clone());
    let git_lfs = GitLfsOperator::new(invocation.git_global_config.clone());
    let helpers = git.credential_helpers(&format!("http://{address}"));
    let urls = credential_urls(&machine.document.sites, invocation.service_port);
    let setup_lines = match invocation.git_config_applier(&git) {
        Ok(applier) => describe_setup(&words, &git, &applier, &urls),
        Err(refusal) => vec![words.refusal(&refusal)],
    };
    print_lines(&[
        words.word("status.version", &[("version", GLUONO_VERSION)]),
        service_line,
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
        describe_registration(invocation, &words),
    ]);
    print_lines(&setup_lines);
    ExitCode::SUCCESS
}

/// Returns a registration's place as a line names it: the file's path, or
/// the task's name.
pub(super) fn place_text(place: &ServiceUnitPlace) -> String {
    match place {
        ServiceUnitPlace::File(path) => path.display().to_string(),
        ServiceUnitPlace::Task(name) => name.clone(),
    }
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
        ServiceRegistrationError::File { path, source } => words.word(
            "failure.write",
            &[
                ("file", &path.display().to_string()),
                ("error", &source.to_string()),
            ],
        ),
    }
}

/// Describes the service's registration: none under `--dev`, else its place
/// and whether it starts at log in.
fn describe_registration(invocation: &Invocation, words: &Words) -> String {
    if invocation.dev_root.is_some() {
        return words.word("status.registration_dev", &[]);
    }
    let platform = &invocation.platform;
    let place = match platform.service_unit_place() {
        Ok(place) => place_text(&place),
        Err(refusal) => {
            return words.word(
                "status.registration_unknown",
                &[("reason", &words.refusal(&refusal))],
            );
        }
    };
    match platform.service_registration() {
        Ok(registration) if !registration.is_registered => {
            words.word("status.registration_absent", &[])
        }
        Ok(registration) if registration.is_start_at_login => {
            words.word("status.registration_on", &[("place", &place)])
        }
        Ok(_) => words.word("status.registration_off", &[("place", &place)]),
        Err(error) => words.word(
            "status.registration_unknown",
            &[("reason", &describe_registration_error(words, &error))],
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

/// Describes git's setup: where Gluono's include is, the helpers git
/// uses for each address, and each generic helper read after the include.
fn describe_setup(
    words: &Words,
    git: &GitOperator,
    applier: &GitConfigApplier,
    urls: &[String],
) -> Vec<String> {
    let path = applier.person_config().display().to_string();
    let include_line = match applier.include_state() {
        Ok(IncludeState::Last) => words.word("status.include_in_place", &[("path", &path)]),
        Ok(IncludeState::NotLast) => words.word("status.include_not_last", &[("path", &path)]),
        Ok(IncludeState::Missing) => words.word("status.include_missing", &[("path", &path)]),
        Err(_) => words.word("status.include_unknown", &[("path", &path)]),
    };
    let entries: Result<Vec<GitConfigEntry>, ProgramRunError> = if applier.person_config().is_file()
    {
        git.global_config_entries()
    } else {
        Ok(Vec::new())
    };
    let mut lines = vec![include_line];
    let Ok(entries) = entries else {
        lines.extend(
            urls.iter()
                .map(|url| words.word("status.credentials_unknown", &[("url", url)])),
        );
        return lines;
    };
    let gluono_origin = applier.gluono_origin();
    for url in urls {
        let helpers = credential_helpers_for(&entries, url);
        let line = match helpers.as_slice() {
            [] => words.word("status.credentials_unset", &[("url", url)]),
            [helper] if helper.origin == gluono_origin => {
                words.word("status.credentials_gluono", &[("url", url)])
            }
            _ => words.word(
                "status.credentials_other",
                &[("url", url), ("helpers", &helper_values(&helpers))],
            ),
        };
        lines.push(line);
    }
    let generic = generic_helpers_after(&entries, &gluono_origin);
    if !generic.is_empty() {
        lines.push(words.word(
            "status.generic_helper_after",
            &[("helpers", &helper_values(&generic))],
        ));
    }
    lines
}

/// Returns the values of helper entries, joined with commas.
fn helper_values(helpers: &[&GitConfigEntry]) -> String {
    helpers
        .iter()
        .filter_map(|helper| helper.value.as_deref())
        .collect::<Vec<_>>()
        .join(", ")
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
