//! The sites of this machine in `config.json` and their tokens in
//! `secrets.json`: adding a signed-in site, removing one, each one's state
//! and its missing scope, and the site a repository is on. Each change runs
//! inside the lock of the configuration root.

use std::path::Path;

use serde::Serialize;

use crate::config::{
    ConfigDocument, ConfigLock, ConfigReader, ConfigWriter, MachineConfig, SecretsDocument,
    Site as SiteEntry, SiteKind,
};
use crate::errors::{Refusal, SiteTokenError};
use crate::platforms::Platform;
use crate::sites::site_token::{is_token_of, token_of_grant, unix_now};
use crate::sites::{
    SiteAccount, SiteTokenGrant, site_kind_host, site_kind_name, site_kind_takes_path,
    site_kind_workflow_scope,
};

/// Returns the site a sign-in on a kind's host made: the account the token
/// signs in, and the scopes the site granted. The token answer's scopes
/// come first, and the scopes the account's answer names follow when the
/// token answer names none.
pub fn site_of_sign_in(kind: SiteKind, account: SiteAccount, grant: &SiteTokenGrant) -> SiteEntry {
    SiteEntry {
        kind,
        host: site_kind_host(kind).to_owned(),
        account: account.name,
        scopes: grant.scopes.clone().or(account.scopes),
        is_used_by_git: true,
    }
}

/// Records a signed-in site and its token, and replaces a site of the same
/// host. git's credential request names a host, and one token serves it.
///
/// # Arguments
///
/// * `platform` - Creates the secrets file owner-only.
/// * `site` - The site, with the account the token signs in.
/// * `grant` - The token the sign-in returned.
///
/// # Errors
///
/// * [`SiteTokenError::Config`] when a file cannot be read or written.
/// * [`SiteTokenError::Lock`] when the lock cannot be taken.
pub fn add_site(
    config_root: &Path,
    platform: &dyn Platform,
    site: SiteEntry,
    grant: SiteTokenGrant,
) -> Result<(), SiteTokenError> {
    let lock = ConfigLock::acquire(config_root).map_err(SiteTokenError::Lock)?;
    let reader = ConfigReader::new(config_root);
    let writer = ConfigWriter::new(config_root, platform);
    let mut machine = MachineConfig::open_in_lock(&reader, &writer, &lock)?;
    machine
        .secrets
        .sites
        .retain(|stored| stored.host != site.host);
    machine
        .secrets
        .sites
        .push(token_of_grant(&site, grant, unix_now()));
    writer.write_secrets(&machine.secrets)?;
    match machine
        .document
        .sites
        .iter_mut()
        .find(|known| known.host == site.host)
    {
        Some(known) => {
            *known = SiteEntry {
                is_used_by_git: known.is_used_by_git,
                ..site
            }
        }
        None => machine.document.sites.push(site),
    }
    writer.write_document(&machine.document)?;
    Ok(())
}

/// Sets whether git uses a site's sign-in, and returns whether the host is
/// a site of this machine. The caller writes Gluono's git configuration
/// file again from the sites.
///
/// # Arguments
///
/// * `platform` - Creates the files owner-only.
/// * `host` - The site's host.
/// * `is_used_by_git` - Whether git uses the sign-in.
///
/// # Errors
///
/// * [`SiteTokenError::Config`] when a file cannot be read or written.
/// * [`SiteTokenError::Lock`] when the lock cannot be taken.
pub fn set_site_used_by_git(
    config_root: &Path,
    platform: &dyn Platform,
    host: &str,
    is_used_by_git: bool,
) -> Result<bool, SiteTokenError> {
    let lock = ConfigLock::acquire(config_root).map_err(SiteTokenError::Lock)?;
    let reader = ConfigReader::new(config_root);
    let writer = ConfigWriter::new(config_root, platform);
    let mut machine = MachineConfig::open_in_lock(&reader, &writer, &lock)?;
    let Some(site) = machine
        .document
        .sites
        .iter_mut()
        .find(|site| site.host == host)
    else {
        return Ok(false);
    };
    site.is_used_by_git = is_used_by_git;
    writer.write_document(&machine.document)?;
    Ok(true)
}

/// Removes a site and its token from this machine, and returns the site, or
/// `None` when the host is no site of this machine. The token is dropped
/// first, so an interrupted removal leaves a site whose sign-in expired.
///
/// # Arguments
///
/// * `platform` - Creates the secrets file owner-only.
///
/// # Errors
///
/// * [`SiteTokenError::Config`] when a file cannot be read or written.
/// * [`SiteTokenError::Lock`] when the lock cannot be taken.
pub fn remove_site(
    config_root: &Path,
    platform: &dyn Platform,
    host: &str,
) -> Result<Option<SiteEntry>, SiteTokenError> {
    let lock = ConfigLock::acquire(config_root).map_err(SiteTokenError::Lock)?;
    let reader = ConfigReader::new(config_root);
    let writer = ConfigWriter::new(config_root, platform);
    let mut machine = MachineConfig::open_in_lock(&reader, &writer, &lock)?;
    let Some(index) = machine
        .document
        .sites
        .iter()
        .position(|site| site.host == host)
    else {
        return Ok(None);
    };
    let site = machine.document.sites.remove(index);
    machine
        .secrets
        .sites
        .retain(|stored| stored.host != site.host);
    writer.write_secrets(&machine.secrets)?;
    writer.write_document(&machine.document)?;
    Ok(Some(site))
}

/// Returns the state of a site: signed in while its token is stored.
pub fn site_state(secrets: &SecretsDocument, site: &SiteEntry) -> SiteState {
    if secrets.sites.iter().any(|stored| is_token_of(stored, site)) {
        SiteState::Ok
    } else {
        SiteState::SignInExpired
    }
}

/// Returns whether a signed-in site's token lacks the scope a push of a
/// workflow file needs. A site that stored no scopes signed in with Gluono
/// 0.1.0, and lacks it. A kind with no such scope lacks nothing.
pub fn is_workflow_scope_missing(secrets: &SecretsDocument, site: &SiteEntry) -> bool {
    let Some(workflow) = site_kind_workflow_scope(site.kind) else {
        return false;
    };
    site_state(secrets, site) == SiteState::Ok
        && !site
            .scopes
            .as_ref()
            .is_some_and(|scopes| scopes.iter().any(|scope| scope == workflow))
}

/// Checks that the site of a host is signed in, before an action that needs
/// the site: a clone, a push.
///
/// # Errors
///
/// Returns a [`Refusal`] with the code `sign_in_expired` when the site of
/// the host has no stored token. A host of no site passes.
pub fn check_signed_in(
    document: &ConfigDocument,
    secrets: &SecretsDocument,
    host: &str,
) -> Result<(), Refusal> {
    match document
        .sites
        .iter()
        .find(|site| site.host.eq_ignore_ascii_case(host))
    {
        Some(site) if site_state(secrets, site) == SiteState::SignInExpired => Err(
            Refusal::sign_in_expired(&site.host, site_kind_name(site.kind)),
        ),
        _ => Ok(()),
    }
}

/// Returns the site a repository the person named is on, and the
/// repository's path there. A name that starts with a site's host names
/// that site, as `gitlab.com/group/project`. Any other name is a path, and
/// its site is the one whose account is the path's first part among the
/// sites whose kind takes a path of its parts, else the first of them. It
/// returns `None` when no site takes the name.
pub fn site_of_repository<'a, 'b>(
    sites: &'a [SiteEntry],
    repository: &'b str,
) -> Option<(&'a SiteEntry, &'b str)> {
    let parts = |path: &str| path.split('/').count();
    if let Some((host, path)) = repository.split_once('/')
        && let Some(site) = sites.iter().find(|site| {
            site.host.eq_ignore_ascii_case(host) && site_kind_takes_path(site.kind, parts(path))
        })
    {
        return Some((site, path));
    }
    let owner = repository
        .split_once('/')
        .map_or(repository, |(owner, _)| owner);
    let mut taking = sites
        .iter()
        .filter(|site| site_kind_takes_path(site.kind, parts(repository)));
    let first = taking.clone().next()?;
    let site = taking
        .find(|site| site.account.eq_ignore_ascii_case(owner))
        .unwrap_or(first);
    Some((site, repository))
}

/// The state of a site's sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SiteState {
    /// The site's token is stored.
    Ok,
    /// The site has no stored token: the site refused it and its refresh,
    /// or `secrets.json` lacks it. Nothing sends a request to the site
    /// until the person signs in again.
    SignInExpired,
}

#[cfg(test)]
// A test fails by panicking.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::config::{Secret, SiteKind};
    use crate::platforms::{self, PlatformEnvironment};

    fn platform() -> Box<dyn Platform> {
        platforms::current(PlatformEnvironment {
            user_name: std::env::var("USERNAME").ok(),
            user_domain: std::env::var("USERDOMAIN").ok(),
            ..PlatformEnvironment::default()
        })
    }

    fn site(account: &str) -> SiteEntry {
        SiteEntry {
            kind: SiteKind::Github,
            host: "github.com".to_owned(),
            account: account.to_owned(),
            scopes: None,
            is_used_by_git: true,
        }
    }

    fn scoped_site(account: &str, scopes: &[&str]) -> SiteEntry {
        SiteEntry {
            scopes: Some(scopes.iter().map(|scope| (*scope).to_owned()).collect()),
            ..site(account)
        }
    }

    fn grant(value: &str) -> SiteTokenGrant {
        SiteTokenGrant {
            access_token: Secret::new(value.to_owned()),
            refresh_token: Some(Secret::new(format!("{value}-refresh"))),
            expires_in: Some(Duration::from_secs(28_800)),
            scopes: None,
        }
    }

    #[test]
    fn a_sign_in_adds_the_site_and_a_second_one_replaces_it() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let platform = platform();
        add_site(root, platform.as_ref(), site("first"), grant("token-one")).unwrap();
        add_site(root, platform.as_ref(), site("second"), grant("token-two")).unwrap();
        let reader = ConfigReader::new(root);
        let document = reader.read_document().unwrap().unwrap();
        let secrets = reader.read_secrets().unwrap().unwrap();
        assert_eq!(document.sites, vec![site("second")]);
        assert_eq!(secrets.sites.len(), 1);
        assert_eq!(secrets.sites[0].token.expose(), "token-two");
        assert!(secrets.sites[0].expires_at.is_some());
        assert_eq!(site_state(&secrets, &site("second")), SiteState::Ok);
        assert!(platforms::is_owner_only(&root.join("secrets.json")));
    }

    #[test]
    fn git_s_use_of_a_site_is_set_and_kept_across_a_new_sign_in() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let platform = platform();
        assert!(!set_site_used_by_git(root, platform.as_ref(), "github.com", false).unwrap());
        add_site(root, platform.as_ref(), site("first"), grant("token-one")).unwrap();
        assert!(set_site_used_by_git(root, platform.as_ref(), "github.com", false).unwrap());
        let read = || {
            ConfigReader::new(root)
                .read_document()
                .unwrap()
                .unwrap()
                .sites
        };
        assert!(!read()[0].is_used_by_git);
        add_site(root, platform.as_ref(), site("second"), grant("token-two")).unwrap();
        assert_eq!(read()[0].account, "second");
        assert!(!read()[0].is_used_by_git);
        assert!(set_site_used_by_git(root, platform.as_ref(), "github.com", true).unwrap());
        assert_eq!(read(), vec![site("second")]);
        assert!(!set_site_used_by_git(root, platform.as_ref(), "git.example.org", false).unwrap());
    }

    #[test]
    fn a_second_sign_in_replaces_the_stored_scopes() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let platform = platform();
        add_site(root, platform.as_ref(), site("first"), grant("token-one")).unwrap();
        let both = scoped_site("first", &["repo", "workflow"]);
        add_site(root, platform.as_ref(), both.clone(), grant("token-two")).unwrap();
        let reader = ConfigReader::new(root);
        let document = reader.read_document().unwrap().unwrap();
        let secrets = reader.read_secrets().unwrap().unwrap();
        assert_eq!(document.sites, vec![both.clone()]);
        assert_eq!(secrets.sites[0].token.expose(), "token-two");
        assert!(!is_workflow_scope_missing(&secrets, &both));
    }

    #[test]
    fn a_site_lacks_the_workflow_scope_without_it_or_without_stored_scopes() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let platform = platform();
        add_site(root, platform.as_ref(), site("first"), grant("token-one")).unwrap();
        let mut secrets = ConfigReader::new(root).read_secrets().unwrap().unwrap();
        assert!(is_workflow_scope_missing(&secrets, &site("first")));
        assert!(is_workflow_scope_missing(
            &secrets,
            &scoped_site("first", &["repo"])
        ));
        assert!(!is_workflow_scope_missing(
            &secrets,
            &scoped_site("first", &["repo", "workflow"])
        ));
        secrets.sites.clear();
        assert!(!is_workflow_scope_missing(&secrets, &site("first")));
    }

    #[test]
    fn a_sign_in_stores_the_granted_scopes_else_the_account_s() {
        let account = |scopes: Option<&[&str]>| SiteAccount {
            name: "first".to_owned(),
            scopes: scopes.map(|scopes| scopes.iter().map(|scope| (*scope).to_owned()).collect()),
        };
        let mut granted = grant("token-one");
        granted.scopes = Some(vec!["repo".to_owned()]);
        assert_eq!(
            site_of_sign_in(
                SiteKind::Github,
                account(Some(&["repo", "workflow"])),
                &granted
            ),
            scoped_site("first", &["repo"])
        );
        assert_eq!(
            site_of_sign_in(
                SiteKind::Github,
                account(Some(&["repo", "workflow"])),
                &grant("token-one")
            ),
            scoped_site("first", &["repo", "workflow"])
        );
        assert_eq!(
            site_of_sign_in(SiteKind::Github, account(None), &grant("token-one")),
            site("first")
        );
    }

    #[test]
    fn a_removal_drops_the_site_and_its_token() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let platform = platform();
        add_site(root, platform.as_ref(), site("first"), grant("token-one")).unwrap();
        assert_eq!(
            remove_site(root, platform.as_ref(), "gitlab.com").unwrap(),
            None
        );
        assert_eq!(
            remove_site(root, platform.as_ref(), "github.com").unwrap(),
            Some(site("first"))
        );
        let reader = ConfigReader::new(root);
        assert!(reader.read_document().unwrap().unwrap().sites.is_empty());
        let secrets = reader.read_secrets().unwrap().unwrap();
        assert!(secrets.sites.is_empty());
        assert_eq!(
            site_state(&secrets, &site("first")),
            SiteState::SignInExpired
        );
    }

    fn gitlab_site(account: &str) -> SiteEntry {
        SiteEntry {
            kind: SiteKind::Gitlab,
            host: "gitlab.com".to_owned(),
            ..site(account)
        }
    }

    #[test]
    fn a_repository_is_on_the_site_of_its_owner_else_the_first() {
        let sites = [site("first"), site("acme")];
        assert_eq!(
            site_of_repository(&sites, "Acme/atlas"),
            Some((&sites[1], "Acme/atlas"))
        );
        assert_eq!(
            site_of_repository(&sites, "other/atlas"),
            Some((&sites[0], "other/atlas"))
        );
        assert_eq!(site_of_repository(&[], "acme/atlas"), None);
    }

    #[test]
    fn a_path_of_three_parts_or_a_host_names_the_gitlab_site() {
        let sites = [site("acme"), gitlab_site("iris")];
        assert_eq!(
            site_of_repository(&sites, "group/sub/project"),
            Some((&sites[1], "group/sub/project"))
        );
        assert_eq!(
            site_of_repository(&sites, "acme/atlas"),
            Some((&sites[0], "acme/atlas"))
        );
        assert_eq!(
            site_of_repository(&sites, "iris/atlas"),
            Some((&sites[1], "iris/atlas"))
        );
        assert_eq!(
            site_of_repository(&sites, "gitlab.com/acme/atlas"),
            Some((&sites[1], "acme/atlas"))
        );
        assert_eq!(
            site_of_repository(&sites, "GitLab.com/group/sub/project"),
            Some((&sites[1], "group/sub/project"))
        );
        assert_eq!(site_of_repository(&sites[..1], "group/sub/project"), None);
        assert_eq!(site_of_repository(&sites, "atlas"), None);
    }

    #[test]
    fn an_action_on_a_site_without_its_token_is_refused() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let platform = platform();
        add_site(root, platform.as_ref(), site("first"), grant("token-one")).unwrap();
        let reader = ConfigReader::new(root);
        let document = reader.read_document().unwrap().unwrap();
        let mut secrets = reader.read_secrets().unwrap().unwrap();
        assert_eq!(check_signed_in(&document, &secrets, "GitHub.com"), Ok(()));
        assert_eq!(check_signed_in(&document, &secrets, "gitlab.com"), Ok(()));
        secrets.sites.clear();
        let refusal = check_signed_in(&document, &secrets, "github.com").unwrap_err();
        assert_eq!(refusal.code(), crate::errors::RefusalCode::SignInExpired);
        assert_eq!(
            refusal.parameters(),
            [
                ("host", "github.com".to_owned()),
                ("kind", "github".to_owned())
            ]
        );
        assert_eq!(check_signed_in(&document, &secrets, "gitlab.com"), Ok(()));
    }
}
