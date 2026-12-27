//! `gluono repo site list`, `add`, `remove` and `git`: lists the sites,
//! signs in to a site through the browser with a one-time code, removes one
//! from this machine, and sets whether git uses a site's sign-in. An add, a
//! remove and a change of git's use write Gluono's git configuration file
//! again.

use std::process::ExitCode;

use clap::{Args, Subcommand};

use crate::cli::entry::{Invocation, confirm, error_chain, open_machine, print_error, print_lines};
use crate::cli::init::rewrite_git_setup;
use crate::cli::settings::describe_config_error;
use crate::config::{ConfigReader, MachineConfig, UnknownKind};
use crate::errors::{Refusal, SiteRequestError, SiteTokenError};
use crate::sites::{
    SiteCache, SiteState, add_site, is_workflow_scope_missing, remove_site, set_site_used_by_git,
    site_kind_host, site_kind_of, site_of, site_of_sign_in, site_state,
};
use crate::words::Words;

/// Runs a `repo site` subcommand.
pub(super) fn run(invocation: &Invocation, arguments: &RepoSiteArguments) -> ExitCode {
    let (machine, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    match &arguments.command {
        RepoSiteCommand::List => list(&machine, &words),
        RepoSiteCommand::Add { kind } => add(invocation, &words, kind),
        RepoSiteCommand::Remove { host, is_yes } => {
            remove(invocation, &machine, &words, host, *is_yes)
        }
        RepoSiteCommand::Git {
            host,
            state,
            is_yes,
        } => set_git(invocation, &machine, &words, host, state == "on", *is_yes),
    }
}

/// Sets whether git uses a site's sign-in after the person confirms, and
/// writes Gluono's git configuration file again.
fn set_git(
    invocation: &Invocation,
    machine: &MachineConfig,
    words: &Words,
    host: &str,
    is_used_by_git: bool,
    is_yes: bool,
) -> ExitCode {
    let Some(site) = machine.document.sites.iter().find(|site| site.host == host) else {
        print_error(&words.refusal(&Refusal::site_unknown(host)));
        return ExitCode::FAILURE;
    };
    let state = if is_used_by_git { "on" } else { "off" };
    let question = words.word(
        "site.git_question",
        &[
            ("host", &site.host),
            ("account", &site.account),
            ("state", state),
        ],
    );
    if let Err(code) = confirm(words, &question, is_yes) {
        return code;
    }
    let config_root = &invocation.roots.config_root;
    match set_site_used_by_git(
        config_root,
        invocation.platform.as_ref(),
        host,
        is_used_by_git,
    ) {
        Ok(true) => {}
        Ok(false) => {
            print_error(&words.refusal(&Refusal::site_unknown(host)));
            return ExitCode::FAILURE;
        }
        Err(error) => {
            print_error(&describe_site_error(words, host, &error));
            return ExitCode::FAILURE;
        }
    }
    let key = if is_used_by_git {
        "site.git_on"
    } else {
        "site.git_off"
    };
    print_lines(&[words.word(key, &[("host", &site.host), ("account", &site.account)])]);
    rewrite_sites(invocation, words)
}

/// Describes a failure to keep a site's token or to reach the site.
pub(super) fn describe_site_error(words: &Words, host: &str, error: &SiteTokenError) -> String {
    match error {
        SiteTokenError::Refused(refusal) => words.refusal(refusal),
        SiteTokenError::Request(error) => describe_request_error(words, host, error),
        SiteTokenError::Config(error) => describe_config_error(words, error),
        SiteTokenError::Lock(source) => {
            words.word("failure.lock", &[("error", &error_chain(source))])
        }
        SiteTokenError::Runtime(source) => {
            words.word("failure.runtime", &[("error", &error_chain(source))])
        }
    }
}

/// Describes a failed request to a site.
pub(super) fn describe_request_error(
    words: &Words,
    host: &str,
    error: &SiteRequestError,
) -> String {
    match error {
        SiteRequestError::Refused(refusal) => words.refusal(refusal),
        SiteRequestError::TokenRejected => words.word("failure.token_rejected", &[("host", host)]),
        SiteRequestError::Oauth { error } => {
            words.word("failure.site_oauth", &[("host", host), ("error", error)])
        }
        SiteRequestError::UnexpectedAnswer { status } => words.word(
            "failure.site_answer",
            &[("host", host), ("status", &status.to_string())],
        ),
        SiteRequestError::Request(source) => words.word(
            "failure.site_request",
            &[("host", host), ("error", &error_chain(source))],
        ),
    }
}

/// Signs in to a site of a kind: prints the code and the address, waits for
/// the person, and records the site and its token.
fn add(invocation: &Invocation, words: &Words, kind_name: &str) -> ExitCode {
    let Some(kind) = site_kind_of(kind_name) else {
        print_error(&words.refusal(&Refusal::site_kind_unknown(kind_name)));
        return ExitCode::FAILURE;
    };
    let host = site_kind_host(kind);
    let implementation = match site_of(kind, invocation.site_addresses.as_ref()) {
        Ok(implementation) => implementation,
        Err(error) => {
            print_error(&describe_request_error(words, host, &error.into()));
            return ExitCode::FAILURE;
        }
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            print_error(&describe_site_error(
                words,
                host,
                &SiteTokenError::Runtime(error),
            ));
            return ExitCode::FAILURE;
        }
    };
    let signed_in = runtime.block_on(async {
        let login = implementation.start_sign_in().await?;
        print_lines(&[
            words.word(
                "site.sign_in_code",
                &[
                    ("address", &login.verification_address),
                    ("code", &login.user_code),
                ],
            ),
            words.word("site.waiting", &[]),
        ]);
        let grant = implementation.finish_sign_in(&login).await?;
        let account = implementation.account(&grant.access_token).await?;
        Ok::<_, SiteRequestError>((account, grant))
    });
    let (account, grant) = match signed_in {
        Ok(signed_in) => signed_in,
        Err(error) => {
            print_error(&describe_request_error(words, host, &error));
            return ExitCode::FAILURE;
        }
    };
    let site = site_of_sign_in(kind, account, &grant);
    let account = site.account.clone();
    let config_root = &invocation.roots.config_root;
    if let Err(error) = add_site(config_root, invocation.platform.as_ref(), site, grant) {
        print_error(&describe_site_error(words, host, &error));
        return ExitCode::FAILURE;
    }
    print_lines(&[words.word("site.signed_in", &[("host", host), ("account", &account)])]);
    rewrite_sites(invocation, words)
}

/// Writes Gluono's git configuration file again from this machine's sites,
/// when `gluono init` wrote it, and returns the exit code.
fn rewrite_sites(invocation: &Invocation, words: &Words) -> ExitCode {
    let reader = ConfigReader::new(&invocation.roots.config_root);
    let document = match reader.read_document() {
        Ok(document) => document.unwrap_or_default(),
        Err(error) => {
            print_error(&describe_config_error(words, &error));
            return ExitCode::FAILURE;
        }
    };
    match rewrite_git_setup(invocation, words, &document.sites) {
        Ok(_) => ExitCode::SUCCESS,
        Err(code) => code,
    }
}

/// Prints each site and the state of its sign-in.
fn list(machine: &MachineConfig, words: &Words) -> ExitCode {
    if machine.document.sites.is_empty() && machine.document.unknown_sites.is_empty() {
        print_lines(&[words.word("site.none", &[])]);
        return ExitCode::SUCCESS;
    }
    let lines: Vec<String> = machine
        .document
        .sites
        .iter()
        .map(|site| {
            let key = match site_state(&machine.secrets, site) {
                SiteState::Ok if is_workflow_scope_missing(&machine.secrets, site) => {
                    "site.line_workflow_scope_missing"
                }
                SiteState::Ok => "site.line_ok",
                SiteState::SignInExpired => "site.line_sign_in_expired",
            };
            let line = words.word(key, &[("host", &site.host), ("account", &site.account)]);
            if site.is_used_by_git {
                line
            } else {
                words.word("site.line_git_off", &[("line", &line)])
            }
        })
        .chain(
            machine
                .document
                .unknown_sites
                .iter()
                .map(|entry| unknown_site_line(words, entry)),
        )
        .collect();
    print_lines(&lines);
    ExitCode::SUCCESS
}

/// Returns the line of a site of a kind this Gluono does not know: its
/// host, its account and its kind, as the file writes them.
pub(super) fn unknown_site_line(words: &Words, entry: &UnknownKind) -> String {
    words.word(
        "site.line_kind_unknown",
        &[
            ("host", entry.fields.text("host").unwrap_or_default()),
            ("account", entry.fields.text("account").unwrap_or_default()),
            ("kind", &entry.kind),
        ],
    )
}

/// Removes a site and its token after the person confirms, and names the
/// site's page where Gluono's access is revoked.
fn remove(
    invocation: &Invocation,
    machine: &MachineConfig,
    words: &Words,
    host: &str,
    is_yes: bool,
) -> ExitCode {
    let Some(site) = machine.document.sites.iter().find(|site| site.host == host) else {
        print_error(&words.refusal(&Refusal::site_unknown(host)));
        return ExitCode::FAILURE;
    };
    let question = words.word(
        "site.remove_question",
        &[("host", &site.host), ("account", &site.account)],
    );
    if let Err(code) = confirm(words, &question, is_yes) {
        return code;
    }
    let config_root = &invocation.roots.config_root;
    let removed = match remove_site(config_root, invocation.platform.as_ref(), host) {
        Ok(Some(removed)) => removed,
        Ok(None) => {
            print_error(&words.refusal(&Refusal::site_unknown(host)));
            return ExitCode::FAILURE;
        }
        Err(error) => {
            print_error(&describe_site_error(words, host, &error));
            return ExitCode::FAILURE;
        }
    };
    if let Err(error) = SiteCache::new(&invocation.roots.cache_root).remove(host) {
        print_error(&words.word(
            "failure.cache_remove",
            &[("host", host), ("error", &error.to_string())],
        ));
    }
    let mut lines = vec![words.word("site.removed", &[("host", host)])];
    if let Ok(implementation) = site_of(removed.kind, invocation.site_addresses.as_ref()) {
        lines.push(words.word(
            "site.revoke",
            &[
                ("account", &removed.account),
                ("address", &implementation.revoke_address()),
            ],
        ));
    }
    print_lines(&lines);
    rewrite_sites(invocation, words)
}

/// The arguments of `gluono repo site`.
#[derive(Args)]
pub(super) struct RepoSiteArguments {
    #[command(subcommand)]
    command: RepoSiteCommand,
}

/// The subcommands of `gluono repo site`.
#[derive(Subcommand)]
enum RepoSiteCommand {
    /// List the sites and the state of each one's sign-in.
    List,
    /// Sign in to a site through the browser with a one-time code.
    Add {
        /// The site's kind: github.
        kind: String,
    },
    /// Remove a site and its token from this machine.
    Remove {
        /// The site's host, as github.com.
        host: String,
        /// Remove without asking.
        #[arg(long = "yes")]
        is_yes: bool,
    },
    /// Set whether git uses a site's sign-in: on, or off for your own SSH keys and credential helper.
    Git {
        /// The site's host, as github.com.
        host: String,
        /// on or off.
        #[arg(value_parser = ["on", "off"])]
        state: String,
        /// Change without asking.
        #[arg(long = "yes")]
        is_yes: bool,
    },
}
