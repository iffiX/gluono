//! Keeps each site's token usable. A token that ends within the margin is
//! refreshed first, and a token the site refused is dropped. A refresh runs
//! inside the lock of the configuration root, after the secrets are read
//! again, so two processes never refresh with one refresh token.

use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::UnknownFields;
use crate::config::{
    ConfigLock, ConfigReader, ConfigWriter, Secret, SecretsDocument, Site as SiteEntry, SiteToken,
};
use crate::constants::SITES_TOKEN_REFRESH_MARGIN;
use crate::errors::{Refusal, RefusalCode, SiteRequestError, SiteTokenError};
use crate::platforms::Platform;
use crate::sites::{Site, SiteAddresses, SiteTokenGrant, site_kind_name, site_of};

/// Returns the token git uses for a host now, or `None` when the host is no
/// site of this machine. Hosts compare without case. When the token ends within the margin, it is
/// refreshed first. Without a refresh this reads `config.json` and
/// `secrets.json` alone, and starts no async runtime.
///
/// # Arguments
///
/// * `config_root` - The configuration root of the two files.
/// * `platform` - Creates the secrets file owner-only.
/// * `host` - The host of git's credential request, as `github.com`.
/// * `addresses` - The base addresses of a test's fake, or `None` for the
///   site's own.
///
/// # Errors
///
/// * [`SiteTokenError::Refused`] with the code `sign_in_expired` when the
///   site has no token, or when the site refused its refresh. The token is
///   dropped then.
/// * [`SiteTokenError::Request`] when a refresh failed and the token has
///   ended.
/// * [`SiteTokenError::Config`] when a file cannot be read or written.
/// * [`SiteTokenError::Lock`] or [`SiteTokenError::Runtime`] when a refresh
///   cannot start.
pub fn site_token_for_host(
    config_root: &Path,
    platform: &dyn Platform,
    host: &str,
    addresses: Option<&SiteAddresses>,
) -> Result<Option<Secret>, SiteTokenError> {
    let reader = ConfigReader::new(config_root);
    let Some(document) = reader.read_document()? else {
        return Ok(None);
    };
    let Some(site) = document
        .sites
        .into_iter()
        .find(|site| site.host.eq_ignore_ascii_case(host))
    else {
        return Ok(None);
    };
    let secrets = reader.read_secrets()?;
    let token = stored_token(secrets.as_ref(), &site).ok_or_else(|| expired(&site))?;
    if !needs_refresh(token, unix_now()) {
        return Ok(Some(token.token.clone()));
    }
    let _lock = ConfigLock::acquire(config_root).map_err(SiteTokenError::Lock)?;
    let secrets = reader.read_secrets()?;
    let now = unix_now();
    match plan_renewal(secrets.as_ref(), &site, now, None) {
        Renewal::Ready(token) => Ok(Some(token)),
        Renewal::Drop => Err(drop_token(config_root, platform, secrets, &site)),
        Renewal::Refresh(refresh) => {
            let implementation = site_of(site.kind, addresses)
                .map_err(|error| SiteTokenError::from(SiteRequestError::from(error)))?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(SiteTokenError::Runtime)?;
            let answer = runtime.block_on(implementation.refresh(&refresh.refresh_token));
            finish_refresh(config_root, platform, secrets, &site, refresh, answer, now).map(Some)
        }
    }
}

/// Checks with the site's API a token git reported rejected for a host. A
/// token the API rejects too goes through [`site_token_after_rejection`],
/// which drops a token it cannot renew. A token that is no longer the
/// stored one, or a host of no site, sends no request.
///
/// # Arguments
///
/// * `config_root` - The configuration root of the two files.
/// * `platform` - Creates the secrets file owner-only.
/// * `host` - The host of git's credential request, as `github.com`.
/// * `rejected` - The password git reported rejected.
/// * `addresses` - The base addresses of a test's fake, or `None` for the
///   site's own.
///
/// # Errors
///
/// * [`SiteTokenError::Refused`] with the code `sign_in_expired` when the
///   token was dropped.
/// * The other errors of [`site_token_for_host`].
pub fn check_rejected_token(
    config_root: &Path,
    platform: &dyn Platform,
    host: &str,
    rejected: &Secret,
    addresses: Option<&SiteAddresses>,
) -> Result<(), SiteTokenError> {
    let reader = ConfigReader::new(config_root);
    let Some(document) = reader.read_document()? else {
        return Ok(());
    };
    let Some(site) = document
        .sites
        .into_iter()
        .find(|site| site.host.eq_ignore_ascii_case(host))
    else {
        return Ok(());
    };
    let secrets = reader.read_secrets()?;
    if stored_token(secrets.as_ref(), &site).is_none_or(|stored| stored.token != *rejected) {
        return Ok(());
    }
    let implementation = site_of(site.kind, addresses)
        .map_err(|error| SiteTokenError::from(SiteRequestError::from(error)))?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(SiteTokenError::Runtime)?;
    runtime.block_on(async {
        match implementation.account(rejected).await {
            Err(SiteRequestError::TokenRejected) => site_token_after_rejection(
                config_root,
                platform,
                &site,
                implementation.as_ref(),
                rejected,
            )
            .await
            .map(|_| ()),
            _ => Ok(()),
        }
    })
}

/// Returns a site's token, refreshed first when it ends within the margin.
///
/// # Arguments
///
/// * `platform` - Creates the secrets file owner-only.
/// * `site` - The site, as `config.json` records it.
/// * `implementation` - The site's kind.
///
/// # Errors
///
/// The errors of [`site_token_for_host`].
pub async fn usable_site_token(
    config_root: &Path,
    platform: &dyn Platform,
    site: &SiteEntry,
    implementation: &dyn Site,
) -> Result<Secret, SiteTokenError> {
    let reader = ConfigReader::new(config_root);
    let secrets = reader.read_secrets()?;
    let token = stored_token(secrets.as_ref(), site).ok_or_else(|| expired(site))?;
    if !needs_refresh(token, unix_now()) {
        return Ok(token.token.clone());
    }
    renew(config_root, platform, site, implementation, None).await
}

/// Returns the token to use after the site rejected one: the token another
/// process stored meanwhile, else a refreshed one. A site whose token cannot
/// be refreshed loses it.
///
/// # Arguments
///
/// * `platform` - Creates the secrets file owner-only.
/// * `site` - The site, as `config.json` records it.
/// * `implementation` - The site's kind.
/// * `rejected` - The token the site rejected.
///
/// # Errors
///
/// The errors of [`site_token_for_host`].
pub async fn site_token_after_rejection(
    config_root: &Path,
    platform: &dyn Platform,
    site: &SiteEntry,
    implementation: &dyn Site,
    rejected: &Secret,
) -> Result<Secret, SiteTokenError> {
    renew(config_root, platform, site, implementation, Some(rejected)).await
}

/// Returns the token of a site after a refresh in the lock, when another
/// process has not refreshed it meanwhile.
async fn renew(
    config_root: &Path,
    platform: &dyn Platform,
    site: &SiteEntry,
    implementation: &dyn Site,
    rejected: Option<&Secret>,
) -> Result<Secret, SiteTokenError> {
    let root = config_root.to_path_buf();
    let _lock = tokio::task::spawn_blocking(move || ConfigLock::acquire(&root))
        .await
        .map_err(|error| SiteTokenError::Lock(io::Error::other(error)))?
        .map_err(SiteTokenError::Lock)?;
    let secrets = ConfigReader::new(config_root).read_secrets()?;
    let now = unix_now();
    match plan_renewal(secrets.as_ref(), site, now, rejected) {
        Renewal::Ready(token) => Ok(token),
        Renewal::Drop => Err(drop_token(config_root, platform, secrets, site)),
        Renewal::Refresh(refresh) => {
            let answer = implementation.refresh(&refresh.refresh_token).await;
            finish_refresh(config_root, platform, secrets, site, refresh, answer, now)
        }
    }
}

/// Returns what the lock's holder does with a site's token, from the
/// secrets read inside the lock.
///
/// # Arguments
///
/// * `rejected` - The token the site rejected, or `None` when the token
///   ends within the margin.
fn plan_renewal(
    secrets: Option<&SecretsDocument>,
    site: &SiteEntry,
    now: u64,
    rejected: Option<&Secret>,
) -> Renewal {
    let Some(token) = stored_token(secrets, site) else {
        return Renewal::Drop;
    };
    let is_usable = match rejected {
        Some(rejected) => token.token != *rejected,
        None => !needs_refresh(token, now),
    };
    if is_usable {
        return Renewal::Ready(token.token.clone());
    }
    match &token.refresh_token {
        Some(refresh_token) => Renewal::Refresh(PlannedRefresh {
            refresh_token: refresh_token.clone(),
            current: (rejected.is_none() && !has_ended(token, now)).then(|| token.token.clone()),
        }),
        None if rejected.is_none() && !has_ended(token, now) => Renewal::Ready(token.token.clone()),
        None => Renewal::Drop,
    }
}

/// Stores a refresh's new token and returns it. A refused refresh drops the
/// token. A failed one returns the current token while it has not ended.
fn finish_refresh(
    config_root: &Path,
    platform: &dyn Platform,
    secrets: Option<SecretsDocument>,
    site: &SiteEntry,
    refresh: PlannedRefresh,
    answer: Result<SiteTokenGrant, SiteRequestError>,
    now: u64,
) -> Result<Secret, SiteTokenError> {
    match answer {
        Ok(grant) => {
            let token = grant.access_token.clone();
            let mut secrets = secrets.ok_or_else(|| expired(site))?;
            secrets.sites.retain(|stored| !is_token_of(stored, site));
            secrets.sites.push(token_of_grant(site, grant, now));
            ConfigWriter::new(config_root, platform).write_secrets(&secrets)?;
            Ok(token)
        }
        Err(SiteRequestError::Refused(refusal)) if refusal.code() == RefusalCode::SignInExpired => {
            Err(drop_token(config_root, platform, secrets, site))
        }
        Err(error) => match refresh.current {
            Some(current) => Ok(current),
            None => Err(error.into()),
        },
    }
}

/// Drops a site's token from the secrets, and returns the refusal of its
/// expired sign-in, or the failure to write the secrets.
fn drop_token(
    config_root: &Path,
    platform: &dyn Platform,
    secrets: Option<SecretsDocument>,
    site: &SiteEntry,
) -> SiteTokenError {
    if let Some(mut secrets) = secrets
        && secrets.sites.iter().any(|stored| is_token_of(stored, site))
    {
        secrets.sites.retain(|stored| !is_token_of(stored, site));
        if let Err(error) = ConfigWriter::new(config_root, platform).write_secrets(&secrets) {
            return error.into();
        }
    }
    expired(site)
}

/// Returns the stored token of a site.
fn stored_token<'a>(
    secrets: Option<&'a SecretsDocument>,
    site: &SiteEntry,
) -> Option<&'a SiteToken> {
    secrets?
        .sites
        .iter()
        .find(|stored| is_token_of(stored, site))
}

/// Returns whether a stored token is the token of a site.
pub(crate) fn is_token_of(token: &SiteToken, site: &SiteEntry) -> bool {
    token.host == site.host && token.account == site.account
}

/// Returns the stored token of a site's grant.
///
/// # Arguments
///
/// * `now` - The time of the grant, in seconds since the Unix epoch.
pub(crate) fn token_of_grant(site: &SiteEntry, grant: SiteTokenGrant, now: u64) -> SiteToken {
    SiteToken {
        host: site.host.clone(),
        account: site.account.clone(),
        token: grant.access_token,
        refresh_token: grant.refresh_token,
        expires_at: grant
            .expires_in
            .map(|lifetime| now.saturating_add(lifetime.as_secs())),
        unknown_fields: UnknownFields::default(),
    }
}

/// Returns whether a token ends within the margin.
fn needs_refresh(token: &SiteToken, now: u64) -> bool {
    token
        .expires_at
        .is_some_and(|end| now.saturating_add(SITES_TOKEN_REFRESH_MARGIN.as_secs()) >= end)
}

/// Returns whether a token has ended.
fn has_ended(token: &SiteToken, now: u64) -> bool {
    token.expires_at.is_some_and(|end| now >= end)
}

/// Returns the refusal of a site whose sign-in expired.
fn expired(site: &SiteEntry) -> SiteTokenError {
    Refusal::sign_in_expired(&site.host, site_kind_name(site.kind)).into()
}

/// Returns the seconds since the Unix epoch.
pub(crate) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// What the lock's holder does with a site's token.
enum Renewal {
    /// The stored token is usable.
    Ready(Secret),
    /// The token is refreshed.
    Refresh(PlannedRefresh),
    /// The token cannot be renewed and is dropped.
    Drop,
}

/// A refresh about to be sent.
struct PlannedRefresh {
    /// The refresh token the request sends.
    refresh_token: Secret,
    /// The current token while it has not ended and the site has not
    /// rejected it. A failed refresh returns it.
    current: Option<Secret>,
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
    use super::*;
    use crate::config::SiteKind;

    const NOW: u64 = 1_800_000_000;

    fn site() -> SiteEntry {
        SiteEntry {
            kind: SiteKind::Github,
            host: "github.com".to_owned(),
            account: "sample-account".to_owned(),
            scopes: None,
            is_used_by_git: true,
            unknown_fields: UnknownFields::default(),
        }
    }

    fn secrets_with(expires_at: Option<u64>, refresh_token: Option<&str>) -> SecretsDocument {
        let mut secrets = SecretsDocument::for_new_machine().unwrap();
        secrets.sites.push(SiteToken {
            host: "github.com".to_owned(),
            account: "sample-account".to_owned(),
            token: Secret::new("access-sample".to_owned()),
            refresh_token: refresh_token.map(|value| Secret::new(value.to_owned())),
            expires_at,
            unknown_fields: UnknownFields::default(),
        });
        secrets
    }

    fn ready(renewal: Renewal) -> Option<String> {
        match renewal {
            Renewal::Ready(token) => Some(token.expose().to_owned()),
            _ => None,
        }
    }

    #[test]
    fn a_token_far_from_its_end_is_ready() {
        let secrets = secrets_with(Some(NOW + 8 * 3600), Some("refresh-sample"));
        assert_eq!(
            ready(plan_renewal(Some(&secrets), &site(), NOW, None)).as_deref(),
            Some("access-sample")
        );
        let lasting = secrets_with(None, None);
        assert_eq!(
            ready(plan_renewal(Some(&lasting), &site(), NOW, None)).as_deref(),
            Some("access-sample")
        );
    }

    #[test]
    fn a_token_within_the_margin_is_refreshed_and_kept_for_a_failure() {
        let secrets = secrets_with(Some(NOW + 60), Some("refresh-sample"));
        match plan_renewal(Some(&secrets), &site(), NOW, None) {
            Renewal::Refresh(refresh) => {
                assert_eq!(refresh.refresh_token.expose(), "refresh-sample");
                assert_eq!(refresh.current.unwrap().expose(), "access-sample");
            }
            _ => panic!("no refresh"),
        }
        let ended = secrets_with(Some(NOW - 1), Some("refresh-sample"));
        match plan_renewal(Some(&ended), &site(), NOW, None) {
            Renewal::Refresh(refresh) => assert!(refresh.current.is_none()),
            _ => panic!("no refresh"),
        }
    }

    #[test]
    fn a_rejected_token_is_replaced_by_a_newer_one_or_refreshed() {
        let secrets = secrets_with(Some(NOW + 8 * 3600), Some("refresh-sample"));
        let older = Secret::new("older-sample".to_owned());
        assert_eq!(
            ready(plan_renewal(Some(&secrets), &site(), NOW, Some(&older))).as_deref(),
            Some("access-sample")
        );
        let same = Secret::new("access-sample".to_owned());
        match plan_renewal(Some(&secrets), &site(), NOW, Some(&same)) {
            Renewal::Refresh(refresh) => assert!(refresh.current.is_none()),
            _ => panic!("no refresh"),
        }
        let lasting = secrets_with(None, None);
        assert!(matches!(
            plan_renewal(Some(&lasting), &site(), NOW, Some(&same)),
            Renewal::Drop
        ));
    }

    #[test]
    fn a_missing_or_ended_token_without_refresh_is_dropped() {
        assert!(matches!(
            plan_renewal(None, &site(), NOW, None),
            Renewal::Drop
        ));
        let ended = secrets_with(Some(NOW - 1), None);
        assert!(matches!(
            plan_renewal(Some(&ended), &site(), NOW, None),
            Renewal::Drop
        ));
        let ending = secrets_with(Some(NOW + 60), None);
        assert!(ready(plan_renewal(Some(&ending), &site(), NOW, None)).is_some());
    }

    #[test]
    fn a_grant_ends_after_its_lifetime() {
        let grant = SiteTokenGrant {
            access_token: Secret::new("access-sample".to_owned()),
            refresh_token: None,
            expires_in: Some(std::time::Duration::from_secs(28_800)),
            scopes: None,
        };
        let token = token_of_grant(&site(), grant, NOW);
        assert_eq!(token.expires_at, Some(NOW + 28_800));
        assert!(is_token_of(&token, &site()));
    }
}
