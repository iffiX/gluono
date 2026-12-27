//! `gluono deinit`: removes the include of Gluono's git configuration
//! from the person's global git configuration, deletes Gluono's file, asks
//! this account's service to quit, and removes the service's registration
//! and stops what did not quit, or stops the service that runs with none.
//! It prints each place with the lines it removes and asks once first.

use std::net::SocketAddrV4;
use std::process::ExitCode;

use crate::cli::entry::{Invocation, confirm, is_color_shown, print_error, print_lines};
use crate::cli::init::{account_setup, plan_lines};
use crate::cli::settings::{
    describe_git_config_error, describe_registration_error, describe_setup_error,
};
use crate::constants::{SERVICE_HOST, SERVICE_QUIT_STEP, SERVICE_QUIT_WAIT};
use crate::errors::ServiceRegistrationError;
use crate::platforms::ServiceRegistration;
use crate::service::{ServiceQuit, ask_service_to_quit, is_service_running};
use crate::words::Words;

/// Prints what a deinit removes and, on the person's yes, removes it.
/// Under `--dry-run` it prints and stops.
///
/// # Arguments
///
/// * `is_yes` - Whether the deinit goes ahead without a question.
/// * `is_dry_run` - Whether nothing is removed.
pub(super) fn run(invocation: &Invocation, is_yes: bool, is_dry_run: bool) -> ExitCode {
    let words = Words::new();
    let setup = match account_setup(invocation, &words) {
        Ok(setup) => setup,
        Err(code) => return code,
    };
    let (registration, is_service_left) = match registration_of(invocation) {
        Ok(registration) => (registration, false),
        Err(ServiceRegistrationError::Refused(refusal)) => {
            print_lines(&[words.refusal(&refusal)]);
            (None, true)
        }
        Err(error) => {
            print_error(&describe_registration_error(&words, &error));
            return ExitCode::FAILURE;
        }
    };
    let is_registered = registration.is_some_and(|found| found.is_registered);
    let is_service_unregistered =
        !is_registered && !is_service_left && invocation.dev_root.is_none();
    let is_lock_held =
        invocation.dev_root.is_none() && is_service_running(&invocation.roots.state_root);
    let is_service_running = is_service_unregistered && is_lock_held;
    let service_port = invocation.read_service_ports().own;
    let plan = match setup.read_deinit_plan(invocation.platform.as_ref(), registration) {
        Ok(plan) => plan,
        Err(error) => {
            print_error(&describe_setup_error(&words, &error));
            return ExitCode::FAILURE;
        }
    };
    if plan.changes.is_empty() && !is_registered && !is_service_running {
        print_lines(&[words.word("deinit.nothing", &[])]);
        return ExitCode::SUCCESS;
    }
    let mut lines = plan_lines(&plan.changes, is_color_shown());
    if is_registered {
        lines.push(words.word("deinit.remove_service", &[]));
    }
    if is_service_running {
        let address = SocketAddrV4::new(SERVICE_HOST, service_port).to_string();
        lines.push(words.word("deinit.stop_service", &[("address", &address)]));
    }
    print_lines(&lines);
    if is_dry_run {
        return ExitCode::SUCCESS;
    }
    if let Err(code) = confirm(&words, &words.word("deinit.question", &[]), is_yes) {
        return code;
    }
    if let Err(error) = setup.rewriter.applier.deinit() {
        print_error(&describe_git_config_error(&words, &error));
        return ExitCode::FAILURE;
    }
    print_lines(&[words.word("deinit.done", &[])]);
    let quit = if is_lock_held && (is_registered || is_service_running) {
        ask_service_to_quit(
            &invocation.roots.state_root,
            |process| invocation.platform.request_quit(process),
            SERVICE_QUIT_WAIT,
            SERVICE_QUIT_STEP,
        )
    } else {
        ServiceQuit::NotRunning
    };
    if is_registered {
        if let Err(error) = invocation.platform.unregister_service(service_port) {
            print_error(&describe_registration_error(&words, &error));
            return ExitCode::FAILURE;
        }
        print_lines(&[words.word("deinit.service_removed", &[])]);
    }
    if is_service_running
        && quit != ServiceQuit::Ended
        && let Err(error) = invocation.platform.stop_service_process(service_port)
    {
        print_error(&words.word(
            "failure.service_process_stop",
            &[("error", &error.to_string())],
        ));
        return ExitCode::FAILURE;
    }
    if is_service_running {
        print_lines(&[words.word("deinit.service_stopped", &[])]);
    }
    if is_service_left {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Returns the service's registration as the service manager reads it, or
/// `None` under `--dev`.
///
/// # Errors
///
/// Returns the [`ServiceRegistrationError`] of a registration that cannot be
/// read.
fn registration_of(
    invocation: &Invocation,
) -> Result<Option<ServiceRegistration>, ServiceRegistrationError> {
    if invocation.dev_root.is_some() {
        return Ok(None);
    }
    Ok(Some(invocation.platform.service_registration()?))
}
