//! `gluono credential <operation>`: git's credential helper. `get` prints
//! the credential of this account's service address or of a site's host,
//! from the secrets file. A site's token that ends soon is refreshed first. `erase`
//! of a site's token checks it with the site's API. Every other operation
//! reads its input and does nothing.

use std::io::{self, BufRead};
use std::process::ExitCode;

use crate::cli::entry::{Invocation, print_error};
use crate::cli::repo_site::describe_site_error;
use crate::cli::settings::describe_config_error;
use crate::config::ConfigReader;
use crate::git_setup::{GitCredentialHelper, GitCredentialRequest};
use crate::sites::{check_rejected_token, site_kind_git_user, site_token_for_host};
use crate::words::Words;

/// Reads git's request and prints the credential for `get`.
pub(super) fn run(invocation: &Invocation, operation: &str) -> ExitCode {
    let input = read_request();
    let request = GitCredentialRequest::parse(&input);
    if operation == "erase" {
        erase(invocation, &request);
        return ExitCode::SUCCESS;
    }
    if operation != "get" {
        return ExitCode::SUCCESS;
    }
    if let (Some("https"), Some(host)) = (request.protocol.as_deref(), request.host.as_deref())
        && let Err(error) = site_token_for_host(
            &invocation.roots.config_root,
            invocation.platform.as_ref(),
            host,
            invocation.site_addresses.as_ref(),
        )
    {
        // git reports the missing credential, and this line names the fix.
        let words = Words::new();
        print_error(&describe_site_error(&words, host, &error));
        return ExitCode::SUCCESS;
    }
    let secrets = match ConfigReader::new(&invocation.roots.config_root).read_secrets() {
        Ok(Some(secrets)) => secrets,
        Ok(None) => return ExitCode::SUCCESS,
        Err(error) => {
            let words = Words::new();
            print_error(&describe_config_error(&words, &error));
            return ExitCode::FAILURE;
        }
    };
    let service_port = invocation.read_service_ports().own;
    let is_site = request.protocol.as_deref() == Some("https");
    let document = is_site
        .then(|| ConfigReader::new(&invocation.roots.config_root).read_document())
        .and_then(Result::ok)
        .flatten();
    let git_users = match document {
        Some(document) => document
            .sites
            .iter()
            .map(|site| {
                let user = site_kind_git_user(site.kind, &site.account);
                (site.host.clone(), user.to_owned())
            })
            .collect(),
        None => Vec::new(),
    };
    let helper = GitCredentialHelper::new(secrets.machine_key, secrets.sites, service_port)
        .with_git_users(git_users);
    if let Some(credential) = helper.get(&request) {
        // git reads a closed or failed output as no credential.
        let _ = credential.write_to(&mut io::stdout().lock());
    }
    ExitCode::SUCCESS
}

/// Checks with the site a site's token git found rejected. A token the
/// site's API rejects too is renewed or dropped, and a drop prints the line
/// that names the new sign-in.
fn erase(invocation: &Invocation, request: &GitCredentialRequest) {
    let (Some("https"), Some(host), Some(password)) = (
        request.protocol.as_deref(),
        request.host.as_deref(),
        request.password.as_ref(),
    ) else {
        return;
    };
    if let Err(error) = check_rejected_token(
        &invocation.roots.config_root,
        invocation.platform.as_ref(),
        host,
        password,
        invocation.site_addresses.as_ref(),
    ) {
        let words = Words::new();
        print_error(&describe_site_error(&words, host, &error));
    }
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
