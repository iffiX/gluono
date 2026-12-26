//! `gluono serve`: runs the service in the foreground until SIGINT or
//! SIGTERM, or Ctrl+C on Windows, and exits 0 after its stop. Each log line
//! is also written to the standard error.

use std::process::ExitCode;
use std::sync::Arc;

use crate::cli::entry::{Invocation, open_machine, print_error};
use crate::cli::init::account_setup;
use crate::cli::settings::describe_config_error;
use crate::constants::{SERVICE_PURGE_INTERVAL, SERVICE_STOP_GRACE};
use crate::errors::ServiceStartError;
use crate::platforms::StopSignal;
use crate::service::{ControlServer, ControlServerOptions};
use crate::words::Words;

/// Runs the service, after creating the configuration files a new machine
/// lacks.
pub(super) fn run(invocation: &Invocation) -> ExitCode {
    let (_, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            print_error(&words.word("failure.runtime", &[("error", &error.to_string())]));
            return ExitCode::FAILURE;
        }
    };
    let options = ControlServerOptions {
        named_port: invocation.named_port,
        spare_ports: invocation.spare_ports.clone(),
        config_root: invocation.roots.config_root.clone(),
        state_root: invocation.roots.state_root.clone(),
        cache_root: invocation.roots.cache_root.clone(),
        platform: Arc::clone(&invocation.platform),
        git_global_config: invocation.git_global_config.clone(),
        site_addresses: invocation.site_addresses.clone(),
        is_dev: invocation.dev_root.is_some(),
        stop_grace: SERVICE_STOP_GRACE,
        purge_interval: SERVICE_PURGE_INTERVAL,
        is_log_on_stderr: true,
        // A setup that cannot be made is printed, and the service runs
        // without one.
        account_setup: account_setup(invocation, &words).ok(),
        known_hosts: invocation.known_hosts.clone(),
    };
    runtime.block_on(async {
        let stop = match StopSignal::install() {
            Ok(stop) => stop,
            Err(error) => return fail(&words, &ServiceStartError::Signal(error)),
        };
        let server = match ControlServer::bind(options).await {
            Ok(server) => server,
            Err(error) => return fail(&words, &error),
        };
        match server.run(stop.received()).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                print_error(&error.to_string());
                ExitCode::FAILURE
            }
        }
    })
}

/// Prints why the service did not start and returns the failure's exit
/// code.
fn fail(words: &Words, error: &ServiceStartError) -> ExitCode {
    let line = match error {
        ServiceStartError::Refused(refusal) => words.refusal(refusal),
        ServiceStartError::Bind { source, .. }
        | ServiceStartError::Lock { source, .. }
        | ServiceStartError::Signal(source) => format!("{error}: {source}"),
        ServiceStartError::Record(source) => describe_config_error(words, source),
    };
    print_error(&line);
    ExitCode::FAILURE
}
