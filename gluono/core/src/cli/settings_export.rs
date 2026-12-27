//! `gluono settings export`: encrypts this machine's sites and storages,
//! with their tokens and keys, with a passphrase the person types twice,
//! and prints the text or writes it to a file only this account reads.

use std::io::{self, BufRead, IsTerminal};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;

use crate::cli::entry::{Invocation, open_machine, print_error, print_lines};
use crate::cli::storage::address_text;
use crate::config::{ConfigExport, ExportPassphrase, Secret, StorageKey, write_owner_only};
use crate::errors::Refusal;
use crate::words::Words;

/// Asks the passphrase, encrypts the export and prints or writes it.
pub(super) fn run(invocation: &Invocation, arguments: &SettingsExportArguments) -> ExitCode {
    let (machine, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let refuse = |refusal: Refusal| {
        print_error(&words.refusal(&refusal));
        ExitCode::FAILURE
    };
    let export = ConfigExport::of_machine(&machine);
    if export.is_empty() {
        return refuse(Refusal::export_empty());
    }
    let passphrase = match ask_passphrase(&words) {
        Ok(passphrase) => passphrase,
        Err(code) => return code,
    };
    let text = match export.seal(&passphrase, None) {
        Ok(text) => text,
        Err(error) => {
            print_error(&words.word("failure.export_seal", &[("error", &error.to_string())]));
            return ExitCode::FAILURE;
        }
    };
    let mut summary = describe_export(&words, &export);
    let left_out = ConfigExport::left_out_of(&machine);
    if left_out > 0 {
        summary.push(words.word(
            "export.left_out_kind_unknown",
            &[("count", &left_out.to_string())],
        ));
    }
    match &arguments.output {
        Some(path) => {
            if let Err(error) = write_owner_only(path, &text, invocation.platform.as_ref()) {
                print_error(&words.word(
                    "failure.write",
                    &[
                        ("file", &path.display().to_string()),
                        ("error", &error.to_string()),
                    ],
                ));
                return ExitCode::FAILURE;
            }
            print_lines(&summary);
            print_lines(&[words.word("export.written", &[("path", &path.display().to_string())])]);
        }
        None => {
            print_lines(&[text.trim_end().to_owned()]);
            for line in &summary {
                print_error(line);
            }
        }
    }
    ExitCode::SUCCESS
}

/// Reads a passphrase: from a prompt with no echo on the terminal, or the
/// first line of the standard input.
///
/// # Arguments
///
/// * `prompt` - The prompt's words.
/// * `is_standard_input` - Whether the standard input holds the passphrase
///   when it is no terminal. Without it, the prompt reads the terminal.
pub(super) fn read_passphrase(prompt: &str, is_standard_input: bool) -> io::Result<Secret> {
    let stdin = io::stdin();
    let text = if is_standard_input && !stdin.is_terminal() {
        let mut line = String::new();
        stdin.lock().read_line(&mut line)?;
        line
    } else {
        rpassword::prompt_password(prompt)?
    };
    Ok(Secret::new(text.trim_end_matches(['\r', '\n']).to_owned()))
}

/// Asks the passphrase and judges it by the rule. On a terminal it asks a
/// second time. A passphrase that cannot be read, that the rule refuses or
/// whose repeat differs is printed and returned as the exit code.
fn ask_passphrase(words: &Words) -> Result<ExportPassphrase, ExitCode> {
    let read = |key: &str| {
        read_passphrase(&words.word(key, &[]), true).map_err(|error| {
            print_error(&words.word("failure.passphrase_read", &[("error", &error.to_string())]));
            ExitCode::FAILURE
        })
    };
    let passphrase = ExportPassphrase::new(read("export.passphrase")?).map_err(|refusal| {
        print_error(&words.refusal(&refusal));
        ExitCode::FAILURE
    })?;
    if io::stdin().is_terminal()
        && read("export.passphrase_again")?.expose() != passphrase.secret().expose()
    {
        print_error(&words.word("export.passphrase_mismatch", &[]));
        return Err(ExitCode::FAILURE);
    }
    Ok(passphrase)
}

/// Describes what an export holds, one line per site and storage.
fn describe_export(words: &Words, export: &ConfigExport) -> Vec<String> {
    let sites = export.sites.iter().map(|site| {
        let key = if export.site_token(site).is_some() {
            "export.site"
        } else {
            "export.site_signed_out"
        };
        words.word(key, &[("host", &site.host), ("account", &site.account)])
    });
    let storages = export.storages.iter().map(|storage| {
        let key = match export.storage_key(&storage.name) {
            Some(StorageKey::SftpPassword(_)) => "export.storage_password",
            Some(_) => "export.storage_key",
            None => "export.storage",
        };
        words.word(
            key,
            &[
                ("name", &storage.name),
                ("address", &address_text(&storage.address)),
            ],
        )
    });
    sites.chain(storages).collect()
}

/// The command line of `gluono settings export`.
#[derive(Args)]
pub(super) struct SettingsExportArguments {
    /// Write the text to this file, which only this account reads, and print what it holds.
    #[arg(long)]
    output: Option<PathBuf>,
}
