//! The GitLab kind of gitlab.com: the device sign-in, the refresh of a
//! token of two hours, the projects the account pushes to with the head
//! commit of each default branch, the files of a project's default branch,
//! and the switch of a project's own LFS, over GitLab's OAuth endpoints, its
//! REST API and its GraphQL API.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderMap, LINK, RETRY_AFTER};
use reqwest::{Client, RequestBuilder, Response, StatusCode};
use serde::Deserialize;

use crate::backends::Oid;
use crate::config::Secret;
use crate::constants::{
    GITLAB_APPLICATIONS_PATH, GITLAB_CLIENT_ID, GITLAB_GIT_USER, GITLAB_HEADS_QUERY, GITLAB_HOST,
    GITLAB_KIND_NAME, GITLAB_PROJECT_ACCESS_MIN, GITLAB_PROJECT_GID_PREFIX,
    GITLAB_PROJECTS_PER_PAGE, GITLAB_RATE_LIMIT_HEADERS, GITLAB_RATE_RESERVE, GITLAB_RATE_WAIT_MAX,
    GITLAB_RATE_WINDOW_SECONDS, GITLAB_REQUESTS_PER_MINUTE, GITLAB_SCOPE, GITLAB_TREE_PAGE_SIZE,
    GITLAB_TREE_PAGES_MAX, GITLAB_TREE_QUERY, GLUONO_COMMAND, GLUONO_VERSION,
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

/// Returns a project's path as one component of a REST address: each `/`
/// written `%2F`. A path's parts hold no other character to encode.
fn encoded_path(repository: &str) -> String {
    repository.replace('/', "%2F")
}

/// GitLab of gitlab.com, signed in to through the OAuth application Gluono.
#[derive(Debug, Clone)]
pub struct GitlabSite {
    client: Client,
    api: String,
    web: String,
    budget: Arc<Mutex<RateBudget>>,
}

impl GitlabSite {
    /// Returns GitLab at the base addresses.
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
            budget: Arc::new(Mutex::new(RateBudget::default())),
        })
    }

    /// Posts a form to an OAuth endpoint and returns the status and the
    /// answer. GitLab answers an error with a status of 400 or 401 and a
    /// JSON body.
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

    /// Waits while the requests left in GitLab's minute are at most
    /// `GITLAB_RATE_RESERVE`, or while this process sent
    /// `GITLAB_REQUESTS_PER_MINUTE` in the last minute.
    async fn wait_for_budget(&self) {
        let wait = match self.budget.lock() {
            Ok(mut budget) => budget.take(unix_now()),
            Err(_) => None,
        };
        if let Some(wait) = wait {
            tokio::time::sleep(wait).await;
        }
    }

    /// Records the requests left in GitLab's minute an answer names.
    fn note_budget(&self, headers: &HeaderMap) {
        let (remaining, reset) = GITLAB_RATE_LIMIT_HEADERS;
        let remaining = header_text(headers, remaining).and_then(|text| text.trim().parse().ok());
        let reset = header_text(headers, reset).and_then(|text| text.trim().parse().ok());
        if let (Some(remaining), Ok(mut budget)) = (remaining, self.budget.lock()) {
            budget.remaining = Some(remaining);
            budget.reset = reset;
        }
    }

    /// Sends a request of the API with a token. A rejected token and a rate
    /// limit are returned as errors, and any other answer as it is.
    async fn send_api(
        &self,
        token: &Secret,
        request: RequestBuilder,
    ) -> Result<Response, SiteRequestError> {
        self.wait_for_budget().await;
        let response = request
            .bearer_auth(token.expose())
            .header(ACCEPT, "application/json")
            .send()
            .await?;
        self.note_budget(response.headers());
        match response.status() {
            StatusCode::UNAUTHORIZED => Err(SiteRequestError::TokenRejected),
            StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
                let headers = response.headers();
                let (remaining, reset) = GITLAB_RATE_LIMIT_HEADERS;
                let minutes = rate_limit_minutes(
                    header_text(headers, remaining),
                    header_text(headers, reset),
                    header_text(headers, RETRY_AFTER.as_str()),
                    unix_now(),
                );
                match minutes {
                    Some(minutes) if response.status() == StatusCode::TOO_MANY_REQUESTS => {
                        Err(Refusal::site_rate_limited(GITLAB_HOST, minutes).into())
                    }
                    _ => Ok(response),
                }
            }
            _ => Ok(response),
        }
    }

    /// Returns a successful API answer, and fails on any other.
    async fn send_api_success(
        &self,
        token: &Secret,
        request: RequestBuilder,
    ) -> Result<Response, SiteRequestError> {
        let response = self.send_api(token, request).await?;
        if response.status().is_success() {
            Ok(response)
        } else {
            Err(SiteRequestError::UnexpectedAnswer {
                status: response.status().as_u16(),
            })
        }
    }

    /// Sends a GraphQL query and returns its `data`. An answer with
    /// `errors` is an answer of an unknown shape.
    async fn query<T: for<'de> Deserialize<'de>>(
        &self,
        token: &Secret,
        query: &str,
        variables: serde_json::Value,
    ) -> Result<T, SiteRequestError> {
        let body = serde_json::json!({ "query": query, "variables": variables });
        let request = self
            .client
            .post(format!("{}/graphql", self.api))
            .header(CONTENT_TYPE, "application/json")
            .body(body.to_string());
        let response = self.send_api_success(token, request).await?;
        let answer: GraphqlAnswer<T> = read_json(response).await?;
        match (answer.data, answer.errors) {
            (Some(data), None) => Ok(data),
            _ => Err(SiteRequestError::UnexpectedAnswer { status: 200 }),
        }
    }

    async fn request_device_code(&self) -> Result<SiteDeviceLogin, SiteRequestError> {
        let (status, answer) = self
            .post_oauth(
                "/oauth/authorize_device",
                &[("client_id", GITLAB_CLIENT_ID), ("scope", GITLAB_SCOPE)],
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
                    "/oauth/token",
                    &[
                        ("client_id", GITLAB_CLIENT_ID),
                        ("device_code", login.device_code.expose()),
                        ("grant_type", SITES_DEVICE_GRANT_TYPE),
                    ],
                )
                .await?;
            match answer.error.as_deref() {
                None => return Self::grant_of(status, answer),
                Some("authorization_pending") => {}
                Some("slow_down") => interval = next_poll_interval(interval, answer.interval),
                Some("access_denied") => return Err(Refusal::sign_in_denied(GITLAB_HOST).into()),
                Some("expired_token") => {
                    return Err(Refusal::sign_in_code_expired(GITLAB_HOST).into());
                }
                Some(_) => return Self::grant_of(status, answer),
            }
            if started.elapsed() >= login.expires_in {
                return Err(Refusal::sign_in_code_expired(GITLAB_HOST).into());
            }
        }
    }

    async fn refresh_token(
        &self,
        refresh_token: &Secret,
    ) -> Result<SiteTokenGrant, SiteRequestError> {
        let (status, answer) = self
            .post_oauth(
                "/oauth/token",
                &[
                    ("client_id", GITLAB_CLIENT_ID),
                    ("grant_type", "refresh_token"),
                    ("refresh_token", refresh_token.expose()),
                ],
            )
            .await?;
        if answer.error.is_some() {
            return Err(Refusal::sign_in_expired(GITLAB_HOST, GITLAB_KIND_NAME).into());
        }
        Self::grant_of(status, answer)
    }

    async fn fetch_account(&self, token: &Secret) -> Result<SiteAccount, SiteRequestError> {
        let request = self.client.get(format!("{}/v4/user", self.api));
        let response = self.send_api_success(token, request).await?;
        let answer: AccountAnswer = read_json(response).await?;
        Ok(SiteAccount {
            name: answer.username,
            scopes: None,
        })
    }

    async fn fetch_repositories(
        &self,
        token: &Secret,
    ) -> Result<Vec<SiteRepository>, SiteRequestError> {
        let mut address = format!(
            "{}/v4/projects?membership=true&min_access_level={GITLAB_PROJECT_ACCESS_MIN}\
             &order_by=id&sort=asc&per_page={GITLAB_PROJECTS_PER_PAGE}",
            self.api
        );
        let mut repositories = Vec::new();
        loop {
            let response = self
                .send_api_success(token, self.client.get(&address))
                .await?;
            let next = header_text(response.headers(), LINK.as_str())
                .and_then(next_page_address)
                .filter(|next| next.starts_with(&self.api) && *next != address);
            let page: Vec<ProjectAnswer> = read_json(response).await?;
            let heads = self.fetch_heads(token, &page).await?;
            repositories.extend(page.into_iter().map(|project| {
                let head = heads
                    .iter()
                    .find(|(id, _)| *id == project.id)
                    .map(|(_, sha)| sha.clone());
                SiteRepository {
                    name: project.path_with_namespace,
                    is_public: project.visibility == "public",
                    revision: SiteRevision {
                        pushed_at: None,
                        default_branch: project.default_branch,
                        head,
                    },
                    is_lfs_check_on: project.lfs_enabled,
                }
            }));
            match next {
                Some(next) => address = next,
                None => return Ok(repositories),
            }
        }
    }

    /// Returns the head commit of the default branch of each project of a
    /// page that has one, by the project's number, in one GraphQL request.
    async fn fetch_heads(
        &self,
        token: &Secret,
        page: &[ProjectAnswer],
    ) -> Result<Vec<(u64, String)>, SiteRequestError> {
        if page.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<String> = page
            .iter()
            .map(|project| format!("{GITLAB_PROJECT_GID_PREFIX}{}", project.id))
            .collect();
        let data: HeadsData = self
            .query(
                token,
                GITLAB_HEADS_QUERY,
                serde_json::json!({ "ids": ids, "first": GITLAB_PROJECTS_PER_PAGE }),
            )
            .await?;
        Ok(data
            .projects
            .nodes
            .into_iter()
            .filter_map(|node| {
                let id = node
                    .id
                    .strip_prefix(GITLAB_PROJECT_GID_PREFIX)?
                    .parse()
                    .ok()?;
                let sha = node.repository?.tree?.last_commit?.sha;
                Some((id, sha))
            })
            .collect())
    }

    async fn fetch_tree(
        &self,
        token: &Secret,
        repository: &str,
    ) -> Result<SiteTree, SiteRequestError> {
        let mut tree = SiteTree::default();
        let mut after: Option<String> = None;
        for _ in 0..GITLAB_TREE_PAGES_MAX {
            let data: TreeData = self
                .query(
                    token,
                    GITLAB_TREE_QUERY,
                    serde_json::json!({
                        "path": repository,
                        "after": after,
                        "first": GITLAB_TREE_PAGE_SIZE,
                    }),
                )
                .await?;
            let Some(blobs) = data
                .project
                .and_then(|project| project.repository)
                .and_then(|repository| repository.tree)
                .map(|tree| tree.blobs)
            else {
                return Ok(tree);
            };
            tree.files.extend(
                blobs
                    .nodes
                    .into_iter()
                    .filter(|blob| blob.mode.as_deref() != Some(SITES_LINK_MODE))
                    .map(|blob| SiteTreeFile {
                        path: blob.path,
                        id: blob.sha,
                        size: None,
                        is_lfs_pointer: blob.lfs_oid.is_some(),
                    }),
            );
            match (blobs.page_info.has_next_page, blobs.page_info.end_cursor) {
                (true, Some(cursor)) => after = Some(cursor),
                _ => return Ok(tree),
            }
        }
        tree.is_truncated = true;
        Ok(tree)
    }

    async fn fetch_blob(
        &self,
        token: &Secret,
        repository: &str,
        id: &str,
    ) -> Result<String, SiteRequestError> {
        let address = format!(
            "{}/v4/projects/{}/repository/blobs/{id}/raw",
            self.api,
            encoded_path(repository)
        );
        let response = self
            .send_api_success(token, self.client.get(address))
            .await?;
        let bytes = response.bytes().await?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    async fn fetch_lfs_check(
        &self,
        token: &Secret,
        repository: &str,
    ) -> Result<bool, SiteRequestError> {
        let address = format!("{}/v4/projects/{}", self.api, encoded_path(repository));
        let response = self
            .send_api_success(token, self.client.get(address))
            .await?;
        let answer: ProjectSettingsAnswer = read_json(response).await?;
        Ok(answer.lfs_enabled)
    }

    async fn put_lfs_off(&self, token: &Secret, repository: &str) -> Result<(), SiteRequestError> {
        let address = format!("{}/v4/projects/{}", self.api, encoded_path(repository));
        let request = self.client.put(address).form(&[("lfs_enabled", "false")]);
        let response = self.send_api(token, request).await?;
        match response.status() {
            status if status.is_success() => Ok(()),
            StatusCode::FORBIDDEN => {
                Err(Refusal::site_lfs_off_refused(GITLAB_HOST, repository).into())
            }
            status => Err(SiteRequestError::UnexpectedAnswer {
                status: status.as_u16(),
            }),
        }
    }
}

impl Site for GitlabSite {
    fn host(&self) -> &str {
        GITLAB_HOST
    }

    fn revoke_address(&self) -> String {
        format!("{}{GITLAB_APPLICATIONS_PATH}", self.web)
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
            user: GITLAB_GIT_USER,
            token,
            objects,
            host: GITLAB_HOST,
            rate_limit_headers: GITLAB_RATE_LIMIT_HEADERS,
            is_missing_none: true,
        }))
    }

    fn is_lfs_check_on<'a>(
        &'a self,
        token: &'a Secret,
        repository: &'a str,
    ) -> SiteFuture<'a, Result<bool, SiteRequestError>> {
        Box::pin(self.fetch_lfs_check(token, repository))
    }

    fn turn_off_lfs<'a>(
        &'a self,
        token: &'a Secret,
        repository: &'a str,
    ) -> SiteFuture<'a, Result<(), SiteRequestError>> {
        Box::pin(self.put_lfs_off(token, repository))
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

/// The requests left in GitLab's minute, as the last answer named them,
/// and this process's requests of the last minute.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct RateBudget {
    /// `ratelimit-remaining` of the last answer.
    remaining: Option<u64>,
    /// `ratelimit-reset` of the last answer, in seconds since the Unix epoch.
    reset: Option<u64>,
    /// The moments of this process's requests of the last minute, oldest
    /// first, in seconds since the Unix epoch.
    sent: VecDeque<u64>,
}

impl RateBudget {
    /// Returns the wait before the next request, or `None` for no wait: until
    /// the minute's reset while the requests left are at most
    /// `GITLAB_RATE_RESERVE`, and until the oldest request of the last
    /// minute leaves it while there are `GITLAB_REQUESTS_PER_MINUTE`.
    ///
    /// # Arguments
    ///
    /// * `now` - The current time, in seconds since the Unix epoch.
    fn wait(&self, now: u64) -> Option<Duration> {
        let header_wait = match (self.remaining, self.reset) {
            (Some(remaining), Some(reset)) if remaining <= GITLAB_RATE_RESERVE && reset > now => {
                Some(reset - now)
            }
            _ => None,
        };
        let window_wait = self
            .sent
            .iter()
            .rev()
            .nth(GITLAB_REQUESTS_PER_MINUTE.saturating_sub(1))
            .map(|oldest| (oldest + GITLAB_RATE_WINDOW_SECONDS).saturating_sub(now))
            .filter(|wait| *wait > 0);
        header_wait.max(window_wait).map(Duration::from_secs)
    }

    /// Returns the wait before a request, at most `GITLAB_RATE_WAIT_MAX`,
    /// and records the request at its moment after the wait.
    ///
    /// # Arguments
    ///
    /// * `now` - The current time, in seconds since the Unix epoch.
    fn take(&mut self, now: u64) -> Option<Duration> {
        let wait = self.wait(now).map(|wait| wait.min(GITLAB_RATE_WAIT_MAX));
        if wait.is_some() {
            self.remaining = None;
            self.reset = None;
        }
        let sent_at = now + wait.map_or(0, |wait| wait.as_secs());
        while self
            .sent
            .front()
            .is_some_and(|oldest| oldest + GITLAB_RATE_WINDOW_SECONDS <= sent_at)
        {
            self.sent.pop_front();
        }
        self.sent.push_back(sent_at);
        wait
    }
}

/// An answer of GitLab's OAuth endpoints: a device code, a token, or an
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
    username: String,
}

/// The fields of a project of `GET /projects` Gluono reads.
#[derive(Deserialize)]
struct ProjectAnswer {
    id: u64,
    path_with_namespace: String,
    visibility: String,
    #[serde(default)]
    default_branch: Option<String>,
    #[serde(default)]
    lfs_enabled: bool,
}

/// The field of `GET /projects/:id` Gluono reads.
#[derive(Deserialize)]
struct ProjectSettingsAnswer {
    #[serde(default)]
    lfs_enabled: bool,
}

/// A GraphQL answer: its data, or its errors.
#[derive(Deserialize)]
struct GraphqlAnswer<T> {
    data: Option<T>,
    errors: Option<serde::de::IgnoredAny>,
}

/// The data of the query of the head commits.
#[derive(Deserialize)]
struct HeadsData {
    projects: Nodes<HeadsProject>,
}

/// A list of GraphQL nodes.
#[derive(Deserialize)]
struct Nodes<T> {
    nodes: Vec<T>,
}

/// A project of the query of the head commits.
#[derive(Deserialize)]
struct HeadsProject {
    id: String,
    repository: Option<HeadsRepository>,
}

/// A project's repository, with the tree of its default branch.
#[derive(Deserialize)]
struct HeadsRepository {
    tree: Option<HeadsTree>,
}

/// The tree of a default branch, with its last commit.
#[derive(Deserialize)]
struct HeadsTree {
    #[serde(rename = "lastCommit")]
    last_commit: Option<HeadsCommit>,
}

/// A commit of the query of the head commits.
#[derive(Deserialize)]
struct HeadsCommit {
    sha: String,
}

/// The data of the query of a project's tree.
#[derive(Deserialize)]
struct TreeData {
    project: Option<TreeProject>,
}

/// The project of the query of a tree.
#[derive(Deserialize)]
struct TreeProject {
    repository: Option<TreeRepository>,
}

/// The repository of the query of a tree.
#[derive(Deserialize)]
struct TreeRepository {
    tree: Option<TreeAnswer>,
}

/// A tree, with a page of its blobs.
#[derive(Deserialize)]
struct TreeAnswer {
    blobs: TreeBlobs,
}

/// A page of a tree's blobs.
#[derive(Deserialize)]
struct TreeBlobs {
    #[serde(rename = "pageInfo")]
    page_info: PageInfo,
    nodes: Vec<TreeBlob>,
}

/// Where a GraphQL page ends.
#[derive(Deserialize)]
struct PageInfo {
    #[serde(rename = "endCursor")]
    end_cursor: Option<String>,
    #[serde(rename = "hasNextPage")]
    has_next_page: bool,
}

/// A blob of a tree.
#[derive(Deserialize)]
struct TreeBlob {
    path: String,
    sha: String,
    #[serde(default)]
    mode: Option<String>,
    #[serde(rename = "lfsOid", default)]
    lfs_oid: Option<String>,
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
    fn the_sign_in_asks_for_the_api_and_the_repositories() {
        assert_eq!(
            GITLAB_SCOPE,
            "api read_user read_repository write_repository"
        );
    }

    #[test]
    fn the_granted_scopes_are_read_from_a_token_answer() {
        let answer: OauthAnswer = serde_json::from_str(
            r#"{"access_token": "sample-access", "token_type": "Bearer", "expires_in": 7200,
                "refresh_token": "sample-refresh", "scope": "api read_user read_repository write_repository",
                "created_at": 1798000000}"#,
        )
        .unwrap();
        let grant = GitlabSite::grant_of(200, answer).unwrap();
        assert_eq!(
            grant.scopes.unwrap(),
            ["api", "read_user", "read_repository", "write_repository"]
        );
        assert_eq!(grant.expires_in, Some(Duration::from_secs(7200)));
        assert!(grant.refresh_token.is_some());
    }

    #[test]
    fn a_path_is_one_component_of_an_address() {
        assert_eq!(encoded_path("group/sub/project"), "group%2Fsub%2Fproject");
    }

    #[test]
    fn the_budget_waits_for_the_reset_when_few_requests_are_left() {
        let budget = RateBudget {
            remaining: Some(GITLAB_RATE_RESERVE),
            reset: Some(1_030),
            sent: VecDeque::new(),
        };
        assert_eq!(budget.wait(1_000), Some(Duration::from_secs(30)));
        assert_eq!(budget.wait(1_030), None);
        let plenty = RateBudget {
            remaining: Some(GITLAB_RATE_RESERVE + 1),
            reset: Some(1_030),
            sent: VecDeque::new(),
        };
        assert_eq!(plenty.wait(1_000), None);
        assert_eq!(RateBudget::default().wait(1_000), None);
    }

    #[test]
    fn a_process_sends_at_most_ninety_requests_a_minute() {
        let mut budget = RateBudget::default();
        for second in 0..GITLAB_REQUESTS_PER_MINUTE as u64 {
            assert_eq!(budget.take(1_000 + second / 3), None);
        }
        assert_eq!(budget.take(1_030), Some(Duration::from_secs(30)));
        assert_eq!(budget.sent.len(), GITLAB_REQUESTS_PER_MINUTE - 2);
        assert_eq!(budget.sent.back(), Some(&1_060));
        assert_eq!(budget.take(1_100), None);
        assert_eq!(budget.sent, [1_060, 1_100]);
    }
}
