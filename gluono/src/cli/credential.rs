//! `gluono credential <operation>`: git's credential helper. `get` prints
//! the credential of the service's address or of a site's host, from the
//! secrets file. A site's token that ends soon is refreshed first. Every
//! other operation reads its input and does nothing.

use std::io::{self, BufRead};
use std::process::ExitCode;

use crate::cli::entry::{Invocation, print_error};
use crate::cli::site::describe_site_error;
use crate::cli::status::describe_config_error;
use crate::config::ConfigReader;
use crate::git_setup::{GitCredentialHelper, GitCredentialRequest};
use crate::sites::site_token_for_host;
use crate::words::{Language, Words};

/// Reads git's request and prints the credential for `get`.
pub(super) fn run(invocation: &Invocation, operation: &str) -> ExitCode {
    let input = read_request();
    if operation != "get" {
        return ExitCode::SUCCESS;
    }
    let request = GitCredentialRequest::parse(&input);
    if let (Some("https"), Some(host)) = (request.protocol.as_deref(), request.host.as_deref())
        && let Err(error) = site_token_for_host(
            &invocation.roots.config_root,
            invocation.platform.as_ref(),
            host,
            invocation.site_addresses.as_ref(),
        )
    {
        // git reports the missing credential, and this line names the fix.
        let words = Words::new(Language::from_locale_tags(&invocation.locale_tags));
        print_error(&describe_site_error(&words, host, &error));
        return ExitCode::SUCCESS;
    }
    let secrets = match ConfigReader::new(&invocation.roots.config_root).read_secrets() {
        Ok(Some(secrets)) => secrets,
        Ok(None) => return ExitCode::SUCCESS,
        Err(error) => {
            let words = Words::new(Language::from_locale_tags(&invocation.locale_tags));
            print_error(&describe_config_error(&words, &error));
            return ExitCode::FAILURE;
        }
    };
    let helper =
        GitCredentialHelper::new(secrets.machine_key, secrets.sites, invocation.service_port);
    if let Some(credential) = helper.get(&request) {
        // git reads a closed or failed output as no credential.
        let _ = credential.write_to(&mut io::stdout().lock());
    }
    ExitCode::SUCCESS
}

/// Returns git's request: the standard input up to an empty line or its end.
fn read_request() -> String {
    let mut input = String::new();
    for line in io::stdin().lock().lines() {
        let Ok(line) = line else {
            break;
        };
        if line.is_empty() {
            break;
        }
        input.push_str(&line);
        input.push('\n');
    }
    input
}
