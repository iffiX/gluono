//! `gluono repo list`: prints each site's repositories, each with public or
//! private, its LFS state and its local folder. A site that cannot be
//! reached is listed from the cache, and so is a site whose sign-in expired,
//! with no request.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use crate::cli::entry::{Invocation, open_machine, print_error, print_lines};
use crate::cli::init::site_git;
use crate::cli::repo_site::{describe_site_error, unknown_site_line};
use crate::constants::{SITES_CACHE_AGE_IN_DAYS_FROM, SITES_CACHE_AGE_IN_HOURS_FROM};
use crate::errors::{Refusal, SiteRequestError, SiteTokenError};
use crate::lfs::LfsState;
use crate::sites::{
    ListedRepository, RepositoryListing, SiteState, fetch_site, is_workflow_scope_missing,
    list_repositories, site_kind_name, site_of, site_state,
};
use crate::words::Words;

/// Prints the repositories of every site. It exits 1 when a site's list
/// came from the cache, a site whose sign-in expired among them.
pub(super) fn run(invocation: &Invocation) -> ExitCode {
    let (machine, _, _, words) = match open_machine(invocation) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let words = &words;
    let document = &machine.document;
    if document.sites.is_empty() && document.unknown_sites.is_empty() {
        print_lines(&[words.word("site.none", &[])]);
        return ExitCode::SUCCESS;
    }
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            print_error(&words.word("failure.runtime", &[("error", &error.to_string())]));
            return ExitCode::FAILURE;
        }
    };
    let git = site_git(invocation, &document.sites);
    let mut is_failed = false;
    for site in &document.sites {
        let local_folders: Vec<(String, PathBuf)> = document
            .repositories
            .iter()
            .filter(|record| record.host == site.host && record.folder.is_dir())
            .map(|record| (record.name.clone(), record.folder.clone()))
            .collect();
        let is_signed_out = site_state(&machine.secrets, site) == SiteState::SignInExpired;
        let fetched = match site_of(site.kind, invocation.site_addresses.as_ref()) {
            _ if is_signed_out => {
                Err(Refusal::sign_in_expired(&site.host, site_kind_name(site.kind)).into())
            }
            Ok(implementation) => runtime.block_on(fetch_site(
                &git,
                &invocation.roots.config_root,
                &invocation.roots.cache_root,
                invocation.platform.as_ref(),
                site,
                implementation,
                &local_folders,
                invocation.named_port,
            )),
            Err(error) => Err(SiteTokenError::from(SiteRequestError::from(error))),
        };
        let listing = list_repositories(
            &git,
            &invocation.roots.cache_root,
            site,
            fetched,
            &document.repositories,
            invocation.named_port,
        );
        is_failed |= listing.failure.is_some();
        print_listing(
            words,
            &listing,
            is_workflow_scope_missing(&machine.secrets, site),
        );
    }
    for entry in &document.unknown_sites {
        print_lines(&[unknown_site_line(words, entry)]);
    }
    if is_failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Prints a site's line with an expired sign-in or a missing workflow
/// scope, the failure and the cache's age when the list came from the
/// cache, and one aligned line per repository.
fn print_listing(words: &Words, listing: &RepositoryListing, is_workflow_scope_missing: bool) {
    let site = &listing.site;
    let site_key = match listing.state {
        SiteState::Ok if is_workflow_scope_missing => "site.line_workflow_scope_missing",
        SiteState::Ok => "repo.site_line",
        SiteState::SignInExpired => "site.line_sign_in_expired",
    };
    let mut lines = vec![words.word(
        site_key,
        &[("host", &site.host), ("account", &site.account)],
    )];
    if let Some(failure) = &listing.failure {
        print_error(&describe_site_error(words, &site.host, failure));
        lines.push(match listing.fetched_at {
            Some(fetched_at) => describe_age(words, fetched_at),
            None => words.word("repo.not_cached", &[("host", &site.host)]),
        });
    }
    if listing.repositories.is_empty() && listing.fetched_at.is_some() {
        lines.push(words.word("repo.empty", &[]));
    }
    let rows: Vec<[String; 4]> = listing
        .repositories
        .iter()
        .map(|repository| describe_repository(words, repository))
        .collect();
    let mut widths = [0_usize; 3];
    for row in &rows {
        for (width, cell) in widths.iter_mut().zip(row.iter()) {
            *width = (*width).max(cell.chars().count());
        }
    }
    for [name, visibility, lfs, folder] in rows {
        let [name_width, visibility_width, lfs_width] = widths;
        lines.push(format!(
            "  {name:<name_width$}  {visibility:<visibility_width$}  {lfs:<lfs_width$}  {folder}"
        ));
    }
    print_lines(&lines);
}

/// Describes a repository's four cells: its name, public or private, its
/// LFS state and its local folder, or `folder_missing` for a recorded folder
/// not on disk.
fn describe_repository(words: &Words, repository: &ListedRepository) -> [String; 4] {
    let visibility = if repository.is_public {
        words.word("repo.public", &[])
    } else {
        words.word("repo.private", &[])
    };
    let lfs = match &repository.lfs_state {
        Some(LfsState::NoLfs { .. }) => words.word("repo.lfs_none", &[]),
        Some(LfsState::SiteLfs { .. }) => words.word("repo.lfs_site", &[]),
        Some(LfsState::Storage { storage, .. }) => {
            words.word("repo.lfs_storage", &[("name", storage)])
        }
        None => words.word("repo.lfs_unknown", &[]),
    };
    let folder = match &repository.folder {
        Some(folder) if !folder.is_dir() => words.refusal(&Refusal::folder_missing(folder)),
        Some(folder) => folder.display().to_string(),
        None => words.word("repo.no_folder", &[]),
    };
    [repository.name.clone(), visibility, lfs, folder]
}

/// Describes how old a cached list is, in minutes, hours or days.
///
/// # Arguments
///
/// * `fetched_at` - When the site answered, in seconds since the Unix epoch.
fn describe_age(words: &Words, fetched_at: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let age = Duration::from_secs(now.saturating_sub(fetched_at));
    let (key, count) = if age < SITES_CACHE_AGE_IN_HOURS_FROM {
        ("repo.cached_minutes", age.as_secs() / 60)
    } else if age < SITES_CACHE_AGE_IN_DAYS_FROM {
        ("repo.cached_hours", age.as_secs() / 3600)
    } else {
        ("repo.cached_days", age.as_secs() / 86_400)
    };
    words.word(key, &[("count", &count.to_string())])
}
