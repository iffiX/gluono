//! `gluono settings show`: prints one fact per line, in the order of the
//! window's About card, then the service's registration, then git's setup:
//! Gluono's include, the helper git uses for each of Gluono's addresses, and
//! a generic helper read after the include. The language, the theme and
//! start at login of the Settings card follow. It exits 0 whenever it could
//! read the configuration.

use std::net::SocketAddrV4;
use std::process::ExitCode;

use crate::cli::entry::{Invocation, open_machine, print_lines};
use crate::cli::settings::{
    describe_language, describe_registration_error, describe_start_at_login, describe_theme,
    place_text,
};
use crate::cli::storage::block_on;
use crate::constants::{GLUONO_VERSION, SERVICE_HOST, SERVICE_PROBE_TIMEOUT};
use crate::errors::{ProgramRunError, ServiceRegistrationError};
use crate::git_setup::{
    GitConfigApplier, IncludeState, credential_helpers_for, credential_urls, generic_helpers_after,
};
use crate::service::{ServiceProbe, is_service_running, probe_service, read_start_at_login};
use crate::system::{GitConfigEntry, GitLfsOperator, GitOperator};
use crate::words::Words;

/// Prints the facts and the settings, after creating the configuration files a new machine
/// lacks.
pub(super) fn run(invocation: &Invocation) -> ExitCode {
    let (machine, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let config_root = &invocation.roots.config_root;
    let service_port = machine.document.service_ports(invocation.named_port).own;
    let address = SocketAddrV4::new(SERVICE_HOST, service_port).to_string();
    let probe = match block_on(probe_service(service_port, SERVICE_PROBE_TIMEOUT)) {
        // Gluono's service of another account answers on a port of this one
        // while this one's is stopped.
        Ok(ServiceProbe::Gluono { .. }) if !is_service_running(&invocation.roots.state_root) => {
            ServiceProbe::Other
        }
        Ok(probe) => probe,
        Err(_) => ServiceProbe::Other,
    };
    let service_line = match probe {
        ServiceProbe::Gluono { version } => words.word(
            "status.service_gluono",
            &[("address", &address), ("version", &version)],
        ),
        ServiceProbe::Other | ServiceProbe::Silent => {
            words.word("status.service_other", &[("address", &address)])
        }
        ServiceProbe::Nothing => {
            words.word("status.service_not_listening", &[("address", &address)])
        }
    };
    let git = GitOperator::new(invocation.git_global_config.clone());
    let git_lfs = GitLfsOperator::new(invocation.git_global_config.clone());
    let helpers = git.credential_helpers(&format!("http://{address}"));
    let urls = credential_urls(&machine.document.sites, service_port);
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
    let is_dev = invocation.dev_root.is_some();
    let start_at_login = match read_start_at_login(invocation.platform.as_ref(), is_dev) {
        Ok(is_on) => describe_start_at_login(&words, is_on),
        Err(refusal) => words.word(
            "settings.start_at_login_unknown",
            &[("reason", &words.refusal(&refusal))],
        ),
    };
    let appearance = &machine.document.appearance;
    print_lines(&[
        describe_language(&words, &appearance.language),
        describe_theme(&words, &appearance.theme),
        start_at_login,
    ]);
    ExitCode::SUCCESS
}

/// Describes the service's registration: none under `--dev`, else its place
/// and whether it starts at log in, or none with the service manager the
/// account lacks.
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
        Ok(registration) if !registration.is_registered => match platform.check_service_manager() {
            Err(ServiceRegistrationError::Refused(refusal)) => words.word(
                "status.registration_no_manager",
                &[("reason", &words.refusal(&refusal))],
            ),
            _ => words.word("status.registration_absent", &[]),
        },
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
