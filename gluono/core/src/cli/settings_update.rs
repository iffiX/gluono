//! `gluono settings update`: prints this machine's version and the latest
//! release of Gluono on GitHub with its page, as the window's update check
//! does. It installs nothing.

use std::process::ExitCode;

use crate::cli::entry::{Invocation, open_machine, print_error, print_lines};
use crate::cli::repo_site::describe_request_error;
use crate::cli::storage::block_on;
use crate::config::SiteKind;
use crate::constants::{GITHUB_API_ADDRESS, GLUONO_VERSION};
use crate::service::{is_newer_version, latest_release};
use crate::sites::site_kind_host;

/// Reads the latest release and prints whether it is newer.
pub(super) fn run(invocation: &Invocation) -> ExitCode {
    let (_, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let api = invocation
        .site_addresses
        .as_ref()
        .and_then(|book| book.of(SiteKind::Github))
        .map_or(GITHUB_API_ADDRESS, |addresses| addresses.api.as_str());
    let this_machine = words.word("update.this_machine", &[("version", GLUONO_VERSION)]);
    let state = match block_on(latest_release(api)) {
        Ok(Ok(Some(release))) if is_newer_version(&release.version, GLUONO_VERSION) => words.word(
            "update.newer",
            &[("version", &release.version), ("address", &release.address)],
        ),
        Ok(Ok(Some(_))) => words.word("update.latest", &[]),
        Ok(Ok(None)) => words.word("update.none", &[]),
        Ok(Err(error)) => {
            print_lines(&[this_machine]);
            let host = site_kind_host(SiteKind::Github);
            print_error(&describe_request_error(&words, host, &error));
            return ExitCode::FAILURE;
        }
        Err(error) => {
            print_error(&words.word("failure.runtime", &[("error", &error.to_string())]));
            return ExitCode::FAILURE;
        }
    };
    print_lines(&[this_machine, state]);
    ExitCode::SUCCESS
}
