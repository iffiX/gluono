//! The interface of a site kind, its values, and the one table from a kind
//! to its name, its host and its implementation.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use crate::config::{Secret, SiteKind};
use crate::constants::{
    GITHUB_API_ADDRESS, GITHUB_HOST, GITHUB_KIND_NAME, GITHUB_LABEL, GITHUB_WEB_ADDRESS,
};
use crate::errors::SiteRequestError;
use crate::sites::GithubSite;

/// The future a site's request returns.
pub type SiteFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Returns the kind a kind's name names, as `github`, or `None` for a name
/// of no kind.
pub fn site_kind_of(name: &str) -> Option<SiteKind> {
    [SiteKind::Github]
        .into_iter()
        .find(|kind| site_kind_name(*kind) == name)
}

/// Returns a kind's name, as `github`.
pub fn site_kind_name(kind: SiteKind) -> &'static str {
    match kind {
        SiteKind::Github => GITHUB_KIND_NAME,
    }
}

/// Returns the name the window shows for a kind, as `GitHub`.
pub fn site_kind_label(kind: SiteKind) -> &'static str {
    match kind {
        SiteKind::Github => GITHUB_LABEL,
    }
}

/// Returns the host a kind signs in to, as `github.com`.
pub fn site_kind_host(kind: SiteKind) -> &'static str {
    match kind {
        SiteKind::Github => GITHUB_HOST,
    }
}

/// Returns the implementation of a kind.
///
/// # Arguments
///
/// * `addresses` - The base addresses of a test's fake, or `None` for the
///   kind's own.
///
/// # Errors
///
/// Returns the [`reqwest::Error`] of building the HTTP client.
pub fn site_of(
    kind: SiteKind,
    addresses: Option<&SiteAddresses>,
) -> Result<Arc<dyn Site>, reqwest::Error> {
    match kind {
        SiteKind::Github => {
            let own = SiteAddresses {
                api: GITHUB_API_ADDRESS.to_owned(),
                web: GITHUB_WEB_ADDRESS.to_owned(),
            };
            Ok(Arc::new(GithubSite::new(addresses.unwrap_or(&own))?))
        }
    }
}

/// A kind of git hosting service: signing in, the account's repositories,
/// one file of a repository, and where the person revokes Gluono's access.
pub trait Site: Send + Sync {
    /// Returns the host, as `github.com`.
    fn host(&self) -> &str;

    /// Returns the site's page where the person revokes Gluono's access.
    /// Signing out drops the token on this machine alone.
    fn revoke_address(&self) -> String;

    /// Starts a sign-in: returns the one-time code and the address where the
    /// person enters it.
    ///
    /// # Errors
    ///
    /// Returns a [`SiteRequestError`] when the site gives no code.
    fn start_sign_in(&self) -> SiteFuture<'_, Result<SiteDeviceLogin, SiteRequestError>>;

    /// Waits for the person to enter the code, polling at the interval the
    /// site gives, and returns the token.
    ///
    /// # Errors
    ///
    /// * [`SiteRequestError::Refused`] with the code `sign_in_denied` when the
    ///   person refused, or `sign_in_code_expired` when the code expired.
    /// * Any other [`SiteRequestError`] when a poll failed.
    fn finish_sign_in<'a>(
        &'a self,
        login: &'a SiteDeviceLogin,
    ) -> SiteFuture<'a, Result<SiteTokenGrant, SiteRequestError>>;

    /// Returns a new token for a refresh token. The old token and the old
    /// refresh token stop working.
    ///
    /// # Errors
    ///
    /// * [`SiteRequestError::Refused`] with the code `sign_in_expired` when
    ///   the site refused the refresh token.
    /// * Any other [`SiteRequestError`] when the request failed.
    fn refresh<'a>(
        &'a self,
        refresh_token: &'a Secret,
    ) -> SiteFuture<'a, Result<SiteTokenGrant, SiteRequestError>>;

    /// Returns the account's name.
    ///
    /// # Errors
    ///
    /// * [`SiteRequestError::TokenRejected`] when the site rejected the token.
    /// * Any other [`SiteRequestError`] when the request failed.
    fn account<'a>(&'a self, token: &'a Secret)
    -> SiteFuture<'a, Result<String, SiteRequestError>>;

    /// Returns the repositories the account owns.
    ///
    /// # Errors
    ///
    /// * [`SiteRequestError::TokenRejected`] when the site rejected the token.
    /// * [`SiteRequestError::Refused`] with the code `site_rate_limited` when
    ///   the site's rate limit is reached.
    /// * Any other [`SiteRequestError`] when a request failed.
    fn repositories<'a>(
        &'a self,
        token: &'a Secret,
    ) -> SiteFuture<'a, Result<Vec<SiteRepository>, SiteRequestError>>;

    /// Returns a file of a repository at its default branch, or `None` when
    /// the branch has no such file.
    ///
    /// # Arguments
    ///
    /// * `repository` - The repository, as `owner/name`.
    /// * `path` - The file's path in the repository, as `.lfsconfig`.
    ///
    /// # Errors
    ///
    /// * [`SiteRequestError::TokenRejected`] when the site rejected the token.
    /// * [`SiteRequestError::Refused`] with the code `site_rate_limited` when
    ///   the site's rate limit is reached.
    /// * Any other [`SiteRequestError`] when the request failed.
    fn file<'a>(
        &'a self,
        token: &'a Secret,
        repository: &'a str,
        path: &'a str,
    ) -> SiteFuture<'a, Result<Option<String>, SiteRequestError>>;
}

/// The base addresses of a site: its API and its web pages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteAddresses {
    /// The API's base address, as `https://api.github.com`.
    pub api: String,
    /// The web pages' base address, as `https://github.com`.
    pub web: String,
}

/// A sign-in in progress: the one-time code the person enters on the
/// site's page.
#[derive(Debug, Clone)]
pub struct SiteDeviceLogin {
    /// The one-time code, as `ABCD-1234`.
    pub user_code: String,
    /// The page where the person enters the code.
    pub verification_address: String,
    /// The code the site exchanges for the token.
    pub device_code: Secret,
    /// The wait between two polls.
    pub interval: Duration,
    /// How long the code stays valid.
    pub expires_in: Duration,
}

/// A token a site granted at a sign-in or a refresh.
#[derive(Debug, Clone)]
pub struct SiteTokenGrant {
    /// The token git and the API sign in with.
    pub access_token: Secret,
    /// The token that renews the access token, for a site whose tokens
    /// expire.
    pub refresh_token: Option<Secret>,
    /// How long the access token stays valid from the grant, or `None` for a
    /// token that does not expire.
    pub expires_in: Option<Duration>,
}

/// A repository of a site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteRepository {
    /// The repository, as `owner/name`.
    pub name: String,
    /// Whether anyone can read the repository.
    pub is_public: bool,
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

    #[test]
    fn a_kind_is_found_by_its_name() {
        assert_eq!(site_kind_of("github"), Some(SiteKind::Github));
        assert_eq!(site_kind_of("gitlab"), None);
        assert_eq!(site_kind_name(SiteKind::Github), "github");
        assert_eq!(site_kind_host(SiteKind::Github), "github.com");
    }

    #[test]
    fn the_github_kind_signs_in_to_github() {
        let site = site_of(SiteKind::Github, None).unwrap();
        assert_eq!(site.host(), "github.com");
        assert!(
            site.revoke_address()
                .starts_with("https://github.com/settings/connections/applications/")
        );
    }

    #[test]
    fn no_secret_appears_in_a_debug() {
        let login = SiteDeviceLogin {
            user_code: "ABCD-1234".to_owned(),
            verification_address: "https://github.com/login/device".to_owned(),
            device_code: Secret::new("device-code-sample-value".to_owned()),
            interval: Duration::from_secs(5),
            expires_in: Duration::from_secs(900),
        };
        let grant = SiteTokenGrant {
            access_token: Secret::new("access-token-sample-value".to_owned()),
            refresh_token: Some(Secret::new("refresh-token-sample-value".to_owned())),
            expires_in: Some(Duration::from_secs(28_800)),
        };
        let text = format!("{login:?} {grant:?} {grant:#?}");
        for value in [
            "device-code-sample-value",
            "access-token-sample-value",
            "refresh-token-sample-value",
        ] {
            assert!(!text.contains(value), "{value} in {text}");
        }
        assert!(text.contains("ABCD-1234"));
    }
}
