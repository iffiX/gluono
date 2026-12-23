//! `gluono import`: opens an export with its passphrase, prints what it
//! adds and skips, asks once, then adds the sites and storages, writes
//! git's setup again and checks each storage it wrote.

use std::fs;
use std::io::{self, BufRead, IsTerminal};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;
use tokio::task::JoinSet;

use crate::backends::{check_backend, open_backend};
use crate::cli::entry::{Invocation, confirm, open_machine, print_error, print_lines};
use crate::cli::export::read_passphrase;
use crate::cli::install::helper_command_of;
use crate::cli::status::describe_git_config_error;
use crate::cli::storage::{address_text, block_on, describe_request_error, fail_config};
use crate::config::{ConfigExport, ConfigImport, MachineConfig, Storage};
use crate::constants::EXPORT_ARMOR_END;
use crate::git_setup::GitConfigRenderer;
use crate::sites::site_kind_name;
use crate::system::GitOperator;
use crate::words::Words;

/// Opens the export, asks, imports it and checks its storages.
pub(super) fn run(invocation: &Invocation, arguments: &ImportArguments) -> ExitCode {
    let (mut machine, reader, writer, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let text = match read_text(&words, arguments) {
        Ok(text) => text,
        Err(code) => return code,
    };
    let passphrase = match read_passphrase(
        &words.word("export.passphrase", &[]),
        arguments.file.is_some(),
    ) {
        Ok(passphrase) => passphrase,
        Err(error) => {
            print_error(&words.word("failure.passphrase_read", &[("error", &error.to_string())]));
            return ExitCode::FAILURE;
        }
    };
    let export = match ConfigExport::open(&text, &passphrase) {
        Ok(export) => export,
        Err(refusal) => {
            print_error(&words.refusal(&refusal));
            return ExitCode::FAILURE;
        }
    };
    let plan = ConfigImport::plan(&machine, &export, arguments.is_replace);
    print_lines(&describe_plan(&words, &plan));
    if plan.is_unchanged() {
        print_lines(&[words.word("import.nothing", &[])]);
        return ExitCode::SUCCESS;
    }
    if let Err(code) = confirm(
        &words,
        &words.word("import.question", &[]),
        arguments.is_yes,
    ) {
        return code;
    }
    let import = match machine.import(&export, arguments.is_replace, &reader, &writer) {
        Ok(import) => import,
        Err(error) => return fail_config(&words, &error),
    };
    let mut code = ExitCode::SUCCESS;
    if !(import.added_sites.is_empty() && import.replaced_sites.is_empty())
        && let Err(failed) = rewrite_git_setup(invocation, &words, &machine)
    {
        code = failed;
    }
    for site in import.added_sites.iter().chain(&import.replaced_sites) {
        if export.site_token(site).is_none() {
            print_lines(&[words.word(
                "import.site_signed_out",
                &[("host", &site.host), ("kind", site_kind_name(site.kind))],
            )]);
        }
    }
    print_lines(&check_storages(&words, &machine, &import));
    print_lines(&[words.word("import.done", &[])]);
    code
}

/// Returns the export's text: the file's, or the standard input's up to
/// the armor's last line. A terminal is asked to paste it.
fn read_text(words: &Words, arguments: &ImportArguments) -> Result<String, ExitCode> {
    if let Some(path) = &arguments.file {
        return fs::read_to_string(path).map_err(|error| {
            print_error(&words.word(
                "failure.read",
                &[
                    ("file", &path.display().to_string()),
                    ("error", &error.to_string()),
                ],
            ));
            ExitCode::FAILURE
        });
    }
    let stdin = io::stdin();
    if stdin.is_terminal() {
        print_lines(&[words.word("import.paste", &[])]);
    }
    let mut text = String::new();
    for line in stdin.lock().lines() {
        let line = line.map_err(|error| {
            print_error(&words.word(
                "failure.read",
                &[("file", "-"), ("error", &error.to_string())],
            ));
            ExitCode::FAILURE
        })?;
        let is_end = line.trim() == EXPORT_ARMOR_END;
        text.push_str(&line);
        text.push('\n');
        if is_end {
            break;
        }
    }
    Ok(text)
}

/// Describes what an import adds, replaces and skips, one line each.
fn describe_plan(words: &Words, plan: &ConfigImport) -> Vec<String> {
    let site_lines = [
        ("import.add_site", &plan.added_sites),
        ("import.replace_site", &plan.replaced_sites),
        ("import.skip_site", &plan.skipped_sites),
    ];
    let storage_lines = [
        ("import.add_storage", &plan.added_storages),
        ("import.replace_storage", &plan.replaced_storages),
        ("import.skip_storage", &plan.skipped_storages),
    ];
    let mut lines = Vec::new();
    for (key, sites) in site_lines {
        lines.extend(
            sites
                .iter()
                .map(|site| words.word(key, &[("host", &site.host), ("account", &site.account)])),
        );
    }
    for (key, storages) in storage_lines {
        lines.extend(storages.iter().map(|storage| {
            words.word(
                key,
                &[
                    ("name", &storage.name),
                    ("address", &address_text(&storage.address)),
                ],
            )
        }));
    }
    lines
}

/// Writes Gluono's git configuration file again from the machine's sites,
/// when `gluono install` wrote it. A failure is printed and returned as
/// the exit code.
fn rewrite_git_setup(
    invocation: &Invocation,
    words: &Words,
    machine: &MachineConfig,
) -> Result<(), ExitCode> {
    let fail = |line: String| {
        print_error(&line);
        ExitCode::FAILURE
    };
    let program = std::env::current_exe().map_err(|error| {
        fail(words.word("failure.program_path", &[("error", &error.to_string())]))
    })?;
    let git = GitOperator::new(invocation.git_global_config.clone());
    let (applier, helper) = invocation
        .git_config_applier(&git)
        .and_then(|applier| Ok((applier, helper_command_of(invocation, &program)?)))
        .map_err(|refusal| fail(words.refusal(&refusal)))?;
    let rendered =
        GitConfigRenderer::new(&machine.document.sites, helper, invocation.service_port).render();
    let is_rewritten = applier
        .rewrite(&rendered)
        .map_err(|error| fail(describe_git_config_error(words, &error)))?;
    if is_rewritten {
        print_lines(&[words.word(
            "import.git_setup",
            &[("path", &applier.gluono_config().display().to_string())],
        )]);
    }
    Ok(())
}

/// Checks each storage the import wrote, all at once, as `storage add`
/// checks one, and describes each result. A storage that fails its check
/// stays imported.
fn check_storages(words: &Words, machine: &MachineConfig, import: &ConfigImport) -> Vec<String> {
    let storages: Vec<Storage> = import.written_storages().cloned().collect();
    let checked = block_on(async {
        let mut tasks = JoinSet::new();
        for (index, storage) in storages.iter().enumerate() {
            let backend = open_backend(storage, machine.secrets.storage_key(&storage.name));
            tasks.spawn(async move {
                let checked = match backend {
                    Ok(backend) => check_backend(backend.as_ref())
                        .await
                        .map_err(|error| (error.step, error.source)),
                    Err(error) => Err(("put", error)),
                };
                (index, checked)
            });
        }
        let mut results: Vec<_> = storages.iter().map(|_| None).collect();
        while let Some(joined) = tasks.join_next().await {
            if let Ok((index, checked)) = joined
                && let Some(slot) = results.get_mut(index)
            {
                *slot = Some(checked);
            }
        }
        results
    });
    let results = match checked {
        Ok(results) => results,
        Err(error) => return vec![error.to_string()],
    };
    storages
        .iter()
        .zip(results)
        .map(|(storage, result)| {
            let address = address_text(&storage.address);
            match result {
                Some(Ok(())) => words.word(
                    "import.storage_checked",
                    &[("name", &storage.name), ("address", &address)],
                ),
                Some(Err((step, error))) => words.word(
                    "import.storage_unreachable",
                    &[
                        ("name", &storage.name),
                        ("step", step),
                        ("error", &describe_request_error(words, &error)),
                    ],
                ),
                None => words.word(
                    "import.storage_unreachable",
                    &[("name", &storage.name), ("step", "put"), ("error", "")],
                ),
            }
        })
        .collect()
}

/// The command line of `gluono import`.
#[derive(Args)]
pub(super) struct ImportArguments {
    /// The file that holds the export. Without it, the export is read from standard input.
    file: Option<PathBuf>,
    /// Replace the sites and storages this machine has under the export's names.
    #[arg(long = "replace")]
    is_replace: bool,
    /// Import without asking.
    #[arg(long = "yes")]
    is_yes: bool,
}
