//! The GitHub kind: the device sign-in, the refresh of an expiring token,
//! the account's own repositories, and the files of a repository's default
//! branch with one tree listing, over GitHub's OAuth endpoints and its REST
//! API.

use std::time::{Duration, Instant};

use reqwest::header::{ACCEPT, LINK, RETRY_AFTER};
use reqwest::{Client, Response, StatusCode};
use serde::Deserialize;

use crate::backends::Oid;
use crate::config::Secret;
use crate::constants::{
    GITHUB_API_VERSION, GITHUB_CLIENT_ID, GITHUB_HOST, GITHUB_KIND_NAME, GITHUB_LFS_USER,
    GITHUB_RATE_LIMIT_HEADERS, GITHUB_REPOSITORIES_PER_PAGE, GITHUB_SCOPE, GITHUB_TREE_REF,
    GITHUB_WORKFLOW_REFUSAL_END, GITHUB_WORKFLOW_REFUSAL_START, GLUONO_COMMAND, GLUONO_VERSION,
    SITES_DEVICE_GRANT_TYPE, SITES_LFS_BATCH_PATH, SITES_LINK_MODE, SITES_REQUEST_TIMEOUT,
};
use crate::errors::{Refusal, SiteRequestError};
use crate::lfs::LfsPointer;
use crate::sites::site_http::{
    SiteLfsQuestion, ask_site_lfs, granted_scopes, header_text, next_page_address,
    next_poll_interval, rate_limit_minutes, read_json, unix_now,
};
use crate::sites::{
    Site, SiteAccount, SiteAddresses, SiteDeviceLogin, SiteFuture, SiteRepository, SiteRevision,
    SiteTokenGrant, SiteTree, SiteTreeFile,
};

/// Returns the workflow file of GitHub's refusal of a push by a token
/// without the scope `workflow`, or `None` for any other output of git.
///
/// # Arguments
///
/// * `output` - What git printed for the push, as
///   ``! [remote rejected] main -> main (refusing to allow an OAuth App to
///   create or update workflow `.github/workflows/ci.yml` without
///   `workflow` scope)``.
pub(crate) fn refused_workflow_file(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let (_, rest) = line.split_once(GITHUB_WORKFLOW_REFUSAL_START)?;
        let (file, _) = rest.split_once(GITHUB_WORKFLOW_REFUSAL_END)?;
        Some(file.to_owned())
    })
}

/// GitHub, signed in to through the OAuth application Gluono.
#[derive(Debug, Clone)]
pub struct GithubSite {
    client: Client,
    api: String,
    web: String,
}

impl GithubSite {
    /// Returns GitHub at the base addresses.
    ///
    /// # Errors
    ///
    /// Returns the [`reqwest::Error`] of building the HTTP client.
    pub fn new(addresses: &SiteAddresses) -> Result<Self, reqwest::Error> {
        let client = Client::builder()
            .user_agent(format!("{GLUONO_COMMAND}/{GLUONO_VERSION}"))
            .timeout(SITES_REQUEST_TIMEOUT)
            .build()?;
        Ok(Self {
            client,
            api: addresses.api.trim_end_matches('/').to_owned(),
            web: addresses.web.trim_end_matches('/').to_owned(),
        })
    }

    /// Posts a form to an OAuth endpoint and returns the status and the
    /// answer.
    async fn post_oauth(
        &self,
        path: &str,
        form: &[(&str, &str)],
    ) -> Result<(u16, OauthAnswer), SiteRequestError> {
        let response = self
            .client
            .post(format!("{}{path}", self.web))
            .header(ACCEPT, "application/json")
            .form(form)
            .send()
            .await?;
        let status = response.status().as_u16();
        Ok((status, read_json(response).await?))
    }

    /// Returns the token of a successful token answer.
    fn grant_of(status: u16, answer: OauthAnswer) -> Result<SiteTokenGrant, SiteRequestError> {
        if let Some(error) = answer.error {
            return Err(SiteRequestError::Oauth { error });
        }
        let access_token = answer
            .access_token
            .ok_or(SiteRequestError::UnexpectedAnswer { status })?;
        Ok(SiteTokenGrant {
            access_token,
            refresh_token: answer.refresh_token,
            expires_in: answer.expires_in.map(Duration::from_secs),
            scopes: answer.scope.as_deref().map(granted_scopes),
        })
    }

    /// Sends a GET to the API with a token. A rejected token and a rate limit
    /// are returned as errors, and any other answer as it is.
    async fn get_api(
        &self,
        token: &Secret,
        address: &str,
        accept: &str,
    ) -> Result<Response, SiteRequestError> {
        let response = self
            .client
            .get(address)
            .bearer_auth(token.expose())
            .header(ACCEPT, accept)
            .header("X-GitHub-Api-Version", GITHUB_API_VERSION)
            .send()
            .await?;
        match response.status() {
            StatusCode::UNAUTHORIZED => Err(SiteRequestError::TokenRejected),
            StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
                let headers = response.headers();
                let minutes = rate_limit_minutes(
                    header_text(headers, GITHUB_RATE_LIMIT_HEADERS.0),
                    header_text(headers, GITHUB_RATE_LIMIT_HEADERS.1),
                    header_text(headers, RETRY_AFTER.as_str()),
                    unix_now(),
                );
                match minutes {
                    Some(minutes) => Err(Refusal::site_rate_limited(GITHUB_HOST, minutes).into()),
                    None => Err(SiteRequestError::UnexpectedAnswer {
                        status: response.status().as_u16(),
                    }),
                }
            }
            _ => Ok(response),
        }
    }

    /// Returns a successful API answer, and fails on any other.
    async fn get_api_success(
        &self,
        token: &Secret,
        address: &str,
    ) -> Result<Response, SiteRequestError> {
        let response = self
            .get_api(token, address, "application/vnd.github+json")
            .await?;
        if response.status().is_success() {
            Ok(response)
        } else {
            Err(SiteRequestError::UnexpectedAnswer {
                status: response.status().as_u16(),
            })
        }
    }

    async fn request_device_code(&self) -> Result<SiteDeviceLogin, SiteRequestError> {
        let (status, answer) = self
            .post_oauth(
                "/login/device/code",
                &[("client_id", GITHUB_CLIENT_ID), ("scope", GITHUB_SCOPE)],
            )
            .await?;
        if let Some(error) = answer.error {
            return Err(SiteRequestError::Oauth { error });
        }
        match (
            answer.device_code,
            answer.user_code,
            answer.verification_uri,
            answer.expires_in,
        ) {
            (Some(device_code), Some(user_code), Some(verification_address), Some(expires_in)) => {
                Ok(SiteDeviceLogin {
                    user_code,
                    verification_address,
                    device_code,
                    interval: Duration::from_secs(answer.interval.unwrap_or(0)),
                    expires_in: Duration::from_secs(expires_in),
                })
            }
            _ => Err(SiteRequestError::UnexpectedAnswer { status }),
        }
    }

    async fn poll_token(
        &self,
        login: &SiteDeviceLogin,
    ) -> Result<SiteTokenGrant, SiteRequestError> {
        let started = Instant::now();
        let mut interval = login.interval;
        loop {
            tokio::time::sleep(interval).await;
            let (status, answer) = self
                .post_oauth(
                    "/login/oauth/access_token",
                    &[
                        ("client_id", GITHUB_CLIENT_ID),
                        ("device_code", login.device_code.expose()),
                        ("grant_type", SITES_DEVICE_GRANT_TYPE),
                    ],
                )
                .await?;
            match answer.error.as_deref() {
                None => return Self::grant_of(status, answer),
                Some("authorization_pending") => {}
                Some("slow_down") => interval = next_poll_interval(interval, answer.interval),
                Some("access_denied") => return Err(Refusal::sign_in_denied(GITHUB_HOST).into()),
                Some("expired_token") => {
                    return Err(Refusal::sign_in_code_expired(GITHUB_HOST).into());
                }
                Some(_) => return Self::grant_of(status, answer),
            }
            if started.elapsed() >= login.expires_in {
                return Err(Refusal::sign_in_code_expired(GITHUB_HOST).into());
            }
        }
    }

    async fn refresh_token(
        &self,
        refresh_token: &Secret,
    ) -> Result<SiteTokenGrant, SiteRequestError> {
        let (status, answer) = self
            .post_oauth(
                "/login/oauth/access_token",
                &[
                    ("client_id", GITHUB_CLIENT_ID),
                    ("grant_type", "refresh_token"),
                    ("refresh_token", refresh_token.expose()),
                ],
            )
            .await?;
        if answer.error.is_some() {
            return Err(Refusal::sign_in_expired(GITHUB_HOST, GITHUB_KIND_NAME).into());
        }
        Self::grant_of(status, answer)
    }

    async fn fetch_account(&self, token: &Secret) -> Result<SiteAccount, SiteRequestError> {
        let response = self
            .get_api_success(token, &format!("{}/user", self.api))
            .await?;
        let scopes = header_text(response.headers(), "x-oauth-scopes").map(granted_scopes);
        let answer: AccountAnswer = read_json(response).await?;
        Ok(SiteAccount {
            name: answer.login,
            scopes,
        })
    }

    async fn fetch_repositories(
        &self,
        token: &Secret,
    ) -> Result<Vec<SiteRepository>, SiteRequestError> {
        let mut address = format!(
            "{}/user/repos?affiliation=owner&per_page={GITHUB_REPOSITORIES_PER_PAGE}",
            self.api
        );
        let mut repositories = Vec::new();
        loop {
            let response = self.get_api_success(token, &address).await?;
            let next = header_text(response.headers(), LINK.as_str())
                .and_then(next_page_address)
                .filter(|next| next.starts_with(&self.api) && *next != address);
            let page: Vec<RepositoryAnswer> = read_json(response).await?;
            repositories.extend(page.into_iter().map(|repository| SiteRepository {
                name: repository.full_name,
                is_public: !repository.private,
                revision: SiteRevision {
                    pushed_at: repository.pushed_at,
                    default_branch: repository.default_branch,
                    head: None,
                },
                is_lfs_check_on: false,
            }));
            match next {
                Some(next) => address = next,
                None => return Ok(repositories),
            }
        }
    }

    async fn fetch_tree(
        &self,
        token: &Secret,
        repository: &str,
    ) -> Result<SiteTree, SiteRequestError> {
        let address = format!(
            "{}/repos/{repository}/git/trees/{GITHUB_TREE_REF}?recursive=1",
            self.api
        );
        let response = self
            .get_api(token, &address, "application/vnd.github+json")
            .await?;
        match response.status() {
            StatusCode::NOT_FOUND | StatusCode::CONFLICT => Ok(SiteTree::default()),
            status if status.is_success() => {
                let answer: TreeAnswer = read_json(response).await?;
                Ok(SiteTree {
                    files: answer
                        .tree
                        .into_iter()
                        .filter(|entry| entry.kind == "blob" && entry.mode != SITES_LINK_MODE)
                        .map(|entry| SiteTreeFile {
                            path: entry.path,
                            id: entry.sha,
                            size: entry.size,
                            is_lfs_pointer: false,
                        })
                        .collect(),
                    is_truncated: answer.truncated,
                })
            }
            status => Err(SiteRequestError::UnexpectedAnswer {
                status: status.as_u16(),
            }),
        }
    }

    async fn fetch_blob(
        &self,
        token: &Secret,
        repository: &str,
        id: &str,
    ) -> Result<String, SiteRequestError> {
        let address = format!("{}/repos/{repository}/git/blobs/{id}", self.api);
        let response = self
            .get_api(token, &address, "application/vnd.github.raw+json")
            .await?;
        let status = response.status();
        if !status.is_success() {
            return Err(SiteRequestError::UnexpectedAnswer {
                status: status.as_u16(),
            });
        }
        let bytes = response.bytes().await?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

impl Site for GithubSite {
    fn host(&self) -> &str {
        GITHUB_HOST
    }

    fn revoke_address(&self) -> String {
        format!(
            "{}/settings/connections/applications/{GITHUB_CLIENT_ID}",
            self.web
        )
    }

    fn start_sign_in(&self) -> SiteFuture<'_, Result<SiteDeviceLogin, SiteRequestError>> {
        Box::pin(self.request_device_code())
    }

    fn finish_sign_in<'a>(
        &'a self,
        login: &'a SiteDeviceLogin,
    ) -> SiteFuture<'a, Result<SiteTokenGrant, SiteRequestError>> {
        Box::pin(self.poll_token(login))
    }

    fn refresh<'a>(
        &'a self,
        refresh_token: &'a Secret,
    ) -> SiteFuture<'a, Result<SiteTokenGrant, SiteRequestError>> {
        Box::pin(self.refresh_token(refresh_token))
    }

    fn account<'a>(
        &'a self,
        token: &'a Secret,
    ) -> SiteFuture<'a, Result<SiteAccount, SiteRequestError>> {
        Box::pin(self.fetch_account(token))
    }

    fn repositories<'a>(
        &'a self,
        token: &'a Secret,
    ) -> SiteFuture<'a, Result<Vec<SiteRepository>, SiteRequestError>> {
        Box::pin(self.fetch_repositories(token))
    }

    fn tree<'a>(
        &'a self,
        token: &'a Secret,
        repository: &'a str,
    ) -> SiteFuture<'a, Result<SiteTree, SiteRequestError>> {
        Box::pin(self.fetch_tree(token, repository))
    }

    fn lfs_held_object<'a>(
        &'a self,
        token: &'a Secret,
        repository: &'a str,
        objects: &'a [LfsPointer],
    ) -> SiteFuture<'a, Result<Option<Oid>, SiteRequestError>> {
        Box::pin(ask_site_lfs(SiteLfsQuestion {
            client: &self.client,
            address: format!("{}/{repository}{SITES_LFS_BATCH_PATH}", self.web),
            user: GITHUB_LFS_USER,
            token,
            objects,
            host: GITHUB_HOST,
            rate_limit_headers: GITHUB_RATE_LIMIT_HEADERS,
            is_missing_none: false,
        }))
    }

    fn is_lfs_check_on<'a>(
        &'a self,
        _token: &'a Secret,
        _repository: &'a str,
    ) -> SiteFuture<'a, Result<bool, SiteRequestError>> {
        Box::pin(async { Ok(false) })
    }

    fn turn_off_lfs<'a>(
        &'a self,
        _token: &'a Secret,
        _repository: &'a str,
    ) -> SiteFuture<'a, Result<(), SiteRequestError>> {
        Box::pin(async { Ok(()) })
    }

    fn blob<'a>(
        &'a self,
        token: &'a Secret,
        repository: &'a str,
        id: &'a str,
    ) -> SiteFuture<'a, Result<String, SiteRequestError>> {
        Box::pin(self.fetch_blob(token, repository, id))
    }
}

/// An answer of GitHub's OAuth endpoints: a device code, a token, or an
/// error. Its tokens are [`Secret`]s.
#[derive(Deserialize)]
struct OauthAnswer {
    error: Option<String>,
    device_code: Option<Secret>,
    user_code: Option<String>,
    verification_uri: Option<String>,
    expires_in: Option<u64>,
    interval: Option<u64>,
    access_token: Option<Secret>,
    refresh_token: Option<Secret>,
    scope: Option<String>,
}

/// The fields of `GET /user` Gluono reads.
#[derive(Deserialize)]
struct AccountAnswer {
    login: String,
}

/// The fields of a repository of `GET /user/repos` Gluono reads.
#[derive(Deserialize)]
struct RepositoryAnswer {
    full_name: String,
    private: bool,
    #[serde(default)]
    pushed_at: Option<String>,
    #[serde(default)]
    default_branch: Option<String>,
}

/// The fields of `GET /repos/{repository}/git/trees/{ref}` Gluono reads.
#[derive(Deserialize)]
struct TreeAnswer {
    tree: Vec<TreeEntryAnswer>,
    #[serde(default)]
    truncated: bool,
}

/// The fields of an entry of a tree Gluono reads.
#[derive(Deserialize)]
struct TreeEntryAnswer {
    path: String,
    mode: String,
    #[serde(rename = "type")]
    kind: String,
    sha: String,
    #[serde(default)]
    size: Option<u64>,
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
    fn the_sign_in_asks_for_repo_and_workflow() {
        assert_eq!(GITHUB_SCOPE, "repo workflow");
    }

    #[test]
    fn the_granted_scopes_are_read_from_a_token_answer() {
        let answer: OauthAnswer = serde_json::from_str(
            r#"{"access_token": "sample-access", "token_type": "bearer", "scope": "repo,workflow"}"#,
        )
        .unwrap();
        let grant = GithubSite::grant_of(200, answer).unwrap();
        assert_eq!(
            grant.scopes,
            Some(vec!["repo".to_owned(), "workflow".to_owned()])
        );
        let narrower: OauthAnswer =
            serde_json::from_str(r#"{"access_token": "sample-access", "scope": "repo"}"#).unwrap();
        let grant = GithubSite::grant_of(200, narrower).unwrap();
        assert_eq!(grant.scopes, Some(vec!["repo".to_owned()]));
        let none: OauthAnswer =
            serde_json::from_str(r#"{"access_token": "sample-access"}"#).unwrap();
        assert_eq!(GithubSite::grant_of(200, none).unwrap().scopes, None);
    }

    #[test]
    fn github_s_refusal_of_a_workflow_file_names_the_file() {
        let output = "To https://github.com/acme/atlas.git\n \
            ! [remote rejected] main -> main (refusing to allow an OAuth App to create or \
            update workflow `.github/workflows/demo.yml` without `workflow` scope)\n\
            error: failed to push some refs to 'https://github.com/acme/atlas.git'\n";
        assert_eq!(
            refused_workflow_file(output).as_deref(),
            Some(".github/workflows/demo.yml")
        );
        let other = " ! [rejected] main -> main (fetch first)\nerror: failed to push some refs\n";
        assert_eq!(refused_workflow_file(other), None);
    }
}
