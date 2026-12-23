//! `gluono site add`, `list` and `remove`: signs in to a site through the
//! browser with a one-time code, lists the sites, and removes one from this
//! machine.

use std::error::Error;
use std::process::ExitCode;

use clap::{Args, Subcommand};

use crate::cli::entry::{Invocation, ask_yes, print_error, print_lines};
use crate::cli::status::describe_config_error;
use crate::config::{ConfigReader, ConfigWriter, MachineConfig, Site as SiteEntry};
use crate::errors::{Refusal, SiteRequestError, SiteTokenError};
use crate::sites::{
    SiteCache, SiteState, add_site, remove_site, site_kind_host, site_kind_of, site_of, site_state,
};
use crate::words::{Language, Words};

/// Runs a `site` subcommand.
pub(super) fn run(invocation: &Invocation, arguments: &SiteArguments) -> ExitCode {
    let (machine, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    match &arguments.command {
        SiteCommand::Add { kind } => add(invocation, &words, kind),
        SiteCommand::List => list(&machine, &words),
        SiteCommand::Remove { host, is_yes } => remove(invocation, &machine, &words, host, *is_yes),
    }
}

/// Opens this machine's two files, creating the ones a new machine lacks,
/// and returns them with the words of the configured language. A failure is
/// printed and returned as the exit code.
pub(super) fn open_machine(invocation: &Invocation) -> Result<(MachineConfig, Words), ExitCode> {
    let config_root = &invocation.roots.config_root;
    let reader = ConfigReader::new(config_root);
    let writer = ConfigWriter::new(config_root, invocation.platform.as_ref());
    match MachineConfig::open(&reader, &writer) {
        Ok(machine) => {
            let words = Words::new(Language::from_setting(
                machine.document.appearance.language,
                &invocation.locale_tags,
            ));
            Ok((machine, words))
        }
        Err(error) => {
            let words = Words::new(Language::from_locale_tags(&invocation.locale_tags));
            print_error(&describe_config_error(&words, &error));
            Err(ExitCode::FAILURE)
        }
    }
}

/// Describes a failure to keep a site's token or to reach the site.
pub(super) fn describe_site_error(words: &Words, host: &str, error: &SiteTokenError) -> String {
    match error {
        SiteTokenError::Refused(refusal) => words.refusal(refusal),
        SiteTokenError::Request(error) => describe_request_error(words, host, error),
        SiteTokenError::Config(error) => describe_config_error(words, error),
        SiteTokenError::Lock(source) => {
            words.word("failure.lock", &[("error", &describe_chain(source))])
        }
        SiteTokenError::Runtime(source) => {
            words.word("failure.runtime", &[("error", &describe_chain(source))])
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
            &[("host", host), ("error", &describe_chain(source))],
        ),
    }
}

/// Returns an error and each of its causes, joined by `: `.
fn describe_chain(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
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
    let site = SiteEntry {
        kind,
        host: host.to_owned(),
        account: account.clone(),
    };
    let config_root = &invocation.roots.config_root;
    if let Err(error) = add_site(config_root, invocation.platform.as_ref(), site, grant) {
        print_error(&describe_site_error(words, host, &error));
        return ExitCode::FAILURE;
    }
    print_lines(&[words.word("site.signed_in", &[("host", host), ("account", &account)])]);
    ExitCode::SUCCESS
}

/// Prints each site and the state of its sign-in.
fn list(machine: &MachineConfig, words: &Words) -> ExitCode {
    if machine.document.sites.is_empty() {
        print_lines(&[words.word("site.none", &[])]);
        return ExitCode::SUCCESS;
    }
    let lines: Vec<String> = machine
        .document
        .sites
        .iter()
        .map(|site| {
            let key = match site_state(&machine.secrets, site) {
                SiteState::Ok => "site.line_ok",
                SiteState::SignInExpired => "site.line_sign_in_expired",
            };
            words.word(key, &[("host", &site.host), ("account", &site.account)])
        })
        .collect();
    print_lines(&lines);
    ExitCode::SUCCESS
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
    if !is_yes {
        let question = words.word(
            "site.remove_question",
            &[("host", &site.host), ("account", &site.account)],
        );
        if !ask_yes(&question) {
            print_lines(&[words.word("site.remove_declined", &[])]);
            return ExitCode::SUCCESS;
        }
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
    ExitCode::SUCCESS
}

/// The arguments of `gluono site`.
#[derive(Args)]
pub(super) struct SiteArguments {
    #[command(subcommand)]
    command: SiteCommand,
}

/// The subcommands of `gluono site`.
#[derive(Subcommand)]
enum SiteCommand {
    /// Sign in to a site through the browser with a one-time code.
    Add {
        /// The site's kind: github.
        kind: String,
    },
    /// List the sites and the state of each one's sign-in.
    List,
    /// Remove a site and its token from this machine.
    Remove {
        /// The site's host, as github.com.
        host: String,
        /// Remove without asking.
        #[arg(long = "yes")]
        is_yes: bool,
    },
}
