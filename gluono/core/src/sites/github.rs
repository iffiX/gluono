//! The GitHub kind: the device sign-in, the refresh of an expiring token,
//! the account's own repositories, and the files of a repository's default
//! branch with one tree listing, over GitHub's OAuth endpoints and its REST
//! API.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderMap, LINK, RETRY_AFTER};
use reqwest::{Client, Response, StatusCode};
use serde::Deserialize;
use serde::de::{DeserializeOwned, IgnoredAny};

use crate::backends::Oid;
use crate::config::Secret;
use crate::constants::{
    GITHUB_API_VERSION, GITHUB_CLIENT_ID, GITHUB_DEVICE_GRANT_TYPE, GITHUB_HOST, GITHUB_KIND_NAME,
    GITHUB_LFS_BATCH_PATH, GITHUB_LFS_USER, GITHUB_LINK_MODE, GITHUB_REPOSITORIES_PER_PAGE,
    GITHUB_SCOPE, GITHUB_TREE_REF, GITHUB_WORKFLOW_REFUSAL_END, GITHUB_WORKFLOW_REFUSAL_START,
    GLUONO_COMMAND, GLUONO_VERSION, LFS_MEDIA_TYPE, LFS_TRANSFER_BASIC,
    SITES_LFS_OBJECTS_PER_REQUEST, SITES_REQUEST_TIMEOUT, SITES_SLOW_DOWN_STEP,
};
use crate::errors::{Refusal, SiteRequestError};
use crate::lfs::LfsPointer;
use crate::sites::{
    Site, SiteAccount, SiteAddresses, SiteDeviceLogin, SiteFuture, SiteRepository, SiteRevision,
    SiteTokenGrant, SiteTree, SiteTreeFile,
};

/// Returns the wait between two polls after a `slow_down` answer: the
/// interval the answer names, else the last one and five seconds more.
fn next_poll_interval(current: Duration, named_seconds: Option<u64>) -> Duration {
    match named_seconds {
        Some(seconds) => Duration::from_secs(seconds).max(current),
        None => current.saturating_add(SITES_SLOW_DOWN_STEP),
    }
}

/// Returns the minutes until a rate limit resets, at least 1, or `None` when
/// the answer is no rate limit.
///
/// # Arguments
///
/// * `remaining` - `x-ratelimit-remaining`.
/// * `reset` - `x-ratelimit-reset`, in seconds since the Unix epoch.
/// * `retry_after` - `retry-after`, in seconds.
/// * `now` - The current time, in seconds since the Unix epoch.
fn rate_limit_minutes(
    remaining: Option<&str>,
    reset: Option<&str>,
    retry_after: Option<&str>,
    now: u64,
) -> Option<u64> {
    let seconds = if remaining == Some("0") {
        reset?.trim().parse::<u64>().ok()?.saturating_sub(now)
    } else {
        retry_after?.trim().parse::<u64>().ok()?
    };
    Some(seconds.div_ceil(60).max(1))
}

/// Returns the address of the `rel="next"` entry of a `Link` header.
fn next_page_address(link: &str) -> Option<String> {
    link.split(',').find_map(|entry| {
        let (address, parameters) = entry.split_once(';')?;
        let is_next = parameters
            .split(';')
            .any(|parameter| parameter.trim() == "rel=\"next\"");
        let address = address.trim().strip_prefix('<')?.strip_suffix('>')?;
        is_next.then(|| address.to_owned())
    })
}

/// Returns the scopes of a token answer's `scope` or of `X-OAuth-Scopes`.
/// GitHub separates them with commas, and the header adds a space after
/// each.
fn granted_scopes(text: &str) -> Vec<String> {
    text.split([',', ' '])
        .filter(|scope| !scope.is_empty())
        .map(str::to_owned)
        .collect()
}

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

/// Returns a header's text, or `None` when it is absent or not text.
fn header_text<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

/// Returns the seconds since the Unix epoch.
fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Returns an answer's body as JSON of a type.
///
/// # Errors
///
/// * [`SiteRequestError::UnexpectedAnswer`] when the body is no JSON of the
///   type.
/// * [`SiteRequestError::Request`] when the body did not arrive.
async fn read_json<T: DeserializeOwned>(response: Response) -> Result<T, SiteRequestError> {
    let status = response.status().as_u16();
    let bytes = response.bytes().await?;
    serde_json::from_slice(&bytes).map_err(|_| SiteRequestError::UnexpectedAnswer { status })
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
                    header_text(headers, "x-ratelimit-remaining"),
                    header_text(headers, "x-ratelimit-reset"),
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
                        ("grant_type", GITHUB_DEVICE_GRANT_TYPE),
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
                },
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
                        .filter(|entry| entry.kind == "blob" && entry.mode != GITHUB_LINK_MODE)
                        .map(|entry| SiteTreeFile {
                            path: entry.path,
                            id: entry.sha,
                            size: entry.size,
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

    /// Asks the repository's LFS Batch API for a download of objects, and
    /// returns the first of them it holds. An action's address is never
    /// read into a value.
    async fn ask_lfs(
        &self,
        token: &Secret,
        repository: &str,
        objects: &[LfsPointer],
    ) -> Result<Option<Oid>, SiteRequestError> {
        let address = format!("{}/{repository}{GITHUB_LFS_BATCH_PATH}", self.web);
        for chunk in objects.chunks(SITES_LFS_OBJECTS_PER_REQUEST) {
            let body = serde_json::json!({
                "operation": "download",
                "transfers": [LFS_TRANSFER_BASIC],
                "objects": chunk
                    .iter()
                    .map(|pointer| serde_json::json!({
                        "oid": pointer.oid.as_str(),
                        "size": pointer.size,
                    }))
                    .collect::<Vec<_>>(),
            });
            let response = self
                .client
                .post(&address)
                .basic_auth(GITHUB_LFS_USER, Some(token.expose()))
                .header(ACCEPT, LFS_MEDIA_TYPE)
                .header(CONTENT_TYPE, LFS_MEDIA_TYPE)
                .body(body.to_string())
                .send()
                .await?;
            let status = response.status();
            // A 401 of the LFS endpoint is a failed request: only the API
            // tells that the site rejected a token.
            if !status.is_success() {
                let headers = response.headers();
                let minutes = rate_limit_minutes(
                    header_text(headers, "x-ratelimit-remaining"),
                    header_text(headers, "x-ratelimit-reset"),
                    header_text(headers, RETRY_AFTER.as_str()),
                    unix_now(),
                );
                return Err(match minutes {
                    Some(minutes)
                        if status == StatusCode::FORBIDDEN
                            || status == StatusCode::TOO_MANY_REQUESTS =>
                    {
                        Refusal::site_rate_limited(GITHUB_HOST, minutes).into()
                    }
                    _ => SiteRequestError::UnexpectedAnswer {
                        status: status.as_u16(),
                    },
                });
            }
            let answer: LfsBatchAnswer = read_json(response).await?;
            let held = answer
                .objects
                .iter()
                .filter(|object| object.actions.is_some() && object.error.is_none())
                .find_map(|object| {
                    chunk
                        .iter()
                        .find(|pointer| object.oid.as_deref() == Some(pointer.oid.as_str()))
                });
            if let Some(pointer) = held {
                return Ok(Some(pointer.oid.clone()));
            }
        }
        Ok(None)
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
        Box::pin(self.ask_lfs(token, repository, objects))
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

/// The fields of an LFS Batch API answer Gluono reads.
#[derive(Deserialize)]
struct LfsBatchAnswer {
    #[serde(default)]
    objects: Vec<LfsBatchObjectAnswer>,
}

/// The fields of an object of an LFS Batch API answer Gluono reads. The
/// actions and the error are skipped unread.
#[derive(Deserialize)]
struct LfsBatchObjectAnswer {
    #[serde(default)]
    oid: Option<String>,
    #[serde(default)]
    actions: Option<IgnoredAny>,
    #[serde(default)]
    error: Option<IgnoredAny>,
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
    fn slow_down_takes_the_named_interval_else_five_seconds_more() {
        let five = Duration::from_secs(5);
        assert_eq!(next_poll_interval(five, Some(10)), Duration::from_secs(10));
        assert_eq!(next_poll_interval(five, None), Duration::from_secs(10));
        assert_eq!(next_poll_interval(five, Some(1)), five);
    }

    #[test]
    fn a_rate_limit_counts_minutes_to_its_reset() {
        assert_eq!(
            rate_limit_minutes(Some("0"), Some("1000"), None, 1000 - 61),
            Some(2)
        );
        assert_eq!(rate_limit_minutes(Some("0"), Some("10"), None, 20), Some(1));
        assert_eq!(rate_limit_minutes(Some("12"), None, Some("90"), 0), Some(2));
        assert_eq!(rate_limit_minutes(None, None, Some("5"), 0), Some(1));
        assert_eq!(rate_limit_minutes(Some("12"), Some("1000"), None, 0), None);
        assert_eq!(rate_limit_minutes(None, None, None, 0), None);
    }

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
    fn the_granted_scopes_are_read_from_the_scopes_header() {
        assert_eq!(granted_scopes("repo, workflow"), ["repo", "workflow"]);
        assert_eq!(granted_scopes("repo"), ["repo"]);
        assert!(granted_scopes("").is_empty());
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

    #[test]
    fn the_next_page_is_read_from_the_link_header() {
        let link = "<https://api.github.com/user/repos?page=2>; rel=\"next\", <https://api.github.com/user/repos?page=5>; rel=\"last\"";
        assert_eq!(
            next_page_address(link).as_deref(),
            Some("https://api.github.com/user/repos?page=2")
        );
        let last = "<https://api.github.com/user/repos?page=1>; rel=\"prev\", <https://api.github.com/user/repos?page=1>; rel=\"first\"";
        assert_eq!(next_page_address(last), None);
        assert_eq!(next_page_address(""), None);
    }
}
