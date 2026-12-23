//! `gluono uninstall`: removes the include of Gluono's git configuration
//! from the person's global git configuration, deletes Gluono's file, and
//! stops and removes the service's registration, or stops the service that
//! runs with none. It prints what it changes and asks once first.

use std::net::SocketAddrV4;
use std::process::ExitCode;

use crate::cli::entry::{Invocation, confirm, print_error, print_lines};
use crate::cli::settings::{describe_git_config_error, describe_registration_error, place_text};
use crate::cli::storage::block_on;
use crate::constants::{SERVICE_HOST, SERVICE_PROBE_TIMEOUT};
use crate::control::{ServiceProbe, probe_service};
use crate::errors::ServiceRegistrationError;
use crate::git_setup::IncludeState;
use crate::platforms::ServiceUnitPlace;
use crate::system::GitOperator;
use crate::words::Words;

/// Prints what an uninstall removes and, on the person's yes, removes it.
/// Under `--dry-run` it prints and stops.
///
/// # Arguments
///
/// * `is_yes` - Whether the uninstall goes ahead without a question.
/// * `is_dry_run` - Whether nothing is removed.
pub(super) fn run(invocation: &Invocation, is_yes: bool, is_dry_run: bool) -> ExitCode {
    let words = Words::new();
    let git = GitOperator::new(invocation.git_global_config.clone());
    let applier = match invocation.git_config_applier(&git) {
        Ok(applier) => applier,
        Err(refusal) => {
            print_error(&words.refusal(&refusal));
            return ExitCode::FAILURE;
        }
    };
    let state = match applier.include_state() {
        Ok(state) => state,
        Err(error) => {
            print_error(&describe_git_config_error(&words, &error));
            return ExitCode::FAILURE;
        }
    };
    let (service, is_service_left) = match registered_place(invocation) {
        Ok(service) => (service, false),
        Err(ServiceRegistrationError::Refused(refusal)) => {
            print_lines(&[words.refusal(&refusal)]);
            (None, true)
        }
        Err(error) => {
            print_error(&describe_registration_error(&words, &error));
            return ExitCode::FAILURE;
        }
    };
    let is_service_unregistered =
        service.is_none() && !is_service_left && invocation.dev_root.is_none();
    let is_service_running = is_service_unregistered
        && matches!(
            block_on(probe_service(
                invocation.service_port,
                SERVICE_PROBE_TIMEOUT
            )),
            Ok(ServiceProbe::Gluono { .. })
        );
    let has_gluono_config = applier.has_gluono_config();
    if state == IncludeState::Missing
        && !has_gluono_config
        && service.is_none()
        && !is_service_running
    {
        print_lines(&[words.word("uninstall.nothing", &[])]);
        return ExitCode::SUCCESS;
    }
    let mut lines = Vec::new();
    if state != IncludeState::Missing {
        lines.push(words.word(
            "uninstall.remove_include",
            &[("path", &applier.person_config().display().to_string())],
        ));
        lines.extend(
            applier
                .include_section()
                .lines()
                .map(|line| format!("    {line}")),
        );
    }
    if has_gluono_config {
        lines.push(words.word(
            "uninstall.delete_file",
            &[("path", &applier.gluono_config().display().to_string())],
        ));
    }
    if let Some(place) = &service {
        lines.push(words.word("uninstall.remove_service", &[("place", &place_text(place))]));
    }
    if is_service_running {
        let address = SocketAddrV4::new(SERVICE_HOST, invocation.service_port).to_string();
        lines.push(words.word("uninstall.stop_service", &[("address", &address)]));
    }
    print_lines(&lines);
    if is_dry_run {
        return ExitCode::SUCCESS;
    }
    if let Err(code) = confirm(&words, &words.word("uninstall.question", &[]), is_yes) {
        return code;
    }
    if let Err(error) = applier.uninstall() {
        print_error(&describe_git_config_error(&words, &error));
        return ExitCode::FAILURE;
    }
    print_lines(&[words.word("uninstall.done", &[])]);
    if service.is_some() {
        if let Err(error) = invocation.platform.unregister_service() {
            print_error(&describe_registration_error(&words, &error));
            return ExitCode::FAILURE;
        }
        print_lines(&[words.word("uninstall.service_removed", &[])]);
    }
    if is_service_running {
        if let Err(error) = invocation
            .platform
            .stop_service_process(invocation.service_port)
        {
            print_error(&words.word(
                "failure.service_process_stop",
                &[("error", &error.to_string())],
            ));
            return ExitCode::FAILURE;
        }
        print_lines(&[words.word("uninstall.service_stopped", &[])]);
    }
    if is_service_left {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Returns the place of the service's registration, or `None` when it is
/// not registered or under `--dev`.
///
/// # Errors
///
/// Returns the [`ServiceRegistrationError`] of a registration that cannot be
/// read.
fn registered_place(
    invocation: &Invocation,
) -> Result<Option<ServiceUnitPlace>, ServiceRegistrationError> {
    if invocation.dev_root.is_some() {
        return Ok(None);
    }
    let platform = &invocation.platform;
    let place = platform.service_unit_place()?;
    Ok(platform
        .service_registration()?
        .is_registered
        .then_some(place))
}
