//! `gluono storage list`: prints each storage's name, kind and address,
//! and whether it is reachable now, or that it needs a newer Gluono.

use std::process::ExitCode;

use tokio::task::JoinSet;

use crate::backends::open_backend;
use crate::cli::entry::{Invocation, open_machine, print_error, print_lines};
use crate::cli::storage::{address_text, block_on, describe_request_error, kind_text};
use crate::constants::STORAGE_PROBE_TIMEOUT;
use crate::errors::StorageRequestError;

/// Probes every storage at once and prints one line per storage, in the
/// order they were added.
pub(super) fn run(invocation: &Invocation) -> ExitCode {
    let (machine, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let storages = &machine.document.storages;
    if storages.is_empty() {
        print_lines(&[words.word("storage.list_empty", &[])]);
        return ExitCode::SUCCESS;
    }
    let probes = block_on(async {
        let mut tasks = JoinSet::new();
        for (index, storage) in storages.iter().enumerate() {
            if machine.storage_kind_unknown(storage).is_some() {
                continue;
            }
            let backend = open_backend(storage, machine.secrets.storage_key(&storage.name));
            tasks.spawn(async move {
                let probed = match backend {
                    Ok(backend) => {
                        match tokio::time::timeout(STORAGE_PROBE_TIMEOUT, backend.probe()).await {
                            Ok(probed) => probed.map_err(Some),
                            Err(_) => Err(None),
                        }
                    }
                    Err(error) => Err(Some(error)),
                };
                (index, probed)
            });
        }
        let mut probes: Vec<Option<Result<(), Option<StorageRequestError>>>> =
            storages.iter().map(|_| None).collect();
        while let Some(joined) = tasks.join_next().await {
            if let Ok((index, probed)) = joined
                && let Some(slot) = probes.get_mut(index)
            {
                *slot = Some(probed);
            }
        }
        probes
    });
    let probes = match probes {
        Ok(probes) => probes,
        Err(error) => {
            print_error(&error.to_string());
            return ExitCode::FAILURE;
        }
    };
    let lines = storages
        .iter()
        .zip(probes)
        .map(|(storage, probe)| {
            if let Some(kind) = machine.storage_kind_unknown(storage) {
                return words.word(
                    "storage.list_line_kind_unknown",
                    &[("name", &storage.name), ("kind", kind)],
                );
            }
            let state = match probe {
                Some(Ok(())) => words.word("storage.reachable", &[]),
                Some(Err(Some(error))) => words.word(
                    "storage.unreachable",
                    &[("error", &describe_request_error(&words, &error))],
                ),
                Some(Err(None)) | None => words.word("storage.probe_timed_out", &[]),
            };
            let kind = kind_text(&storage.address);
            words.word(
                "storage.list_line",
                &[
                    ("name", &storage.name),
                    ("kind", &kind),
                    ("address", &address_text(&storage.address)),
                    ("state", &state),
                ],
            )
        })
        .collect::<Vec<_>>();
    print_lines(&lines);
    ExitCode::SUCCESS
}
