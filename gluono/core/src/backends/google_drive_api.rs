//! The requests of a Google Drive storage to the Drive API: the access
//! token kept in memory and refreshed, the repeats of a small request, and
//! the files, folders, uploads and copies the kind is made of.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bytes::Bytes;
use reqwest::header::{CONTENT_LENGTH, CONTENT_TYPE, LOCATION};
use reqwest::{Body, Client, Method, Response, StatusCode, Url};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::Mutex;

use crate::backends::google_oauth::{GoogleAccessToken, GoogleGrant, GoogleOauth};
use crate::backends::{GoogleClient, GoogleEndpoints, ObjectBody};
use crate::config::Secret;
use crate::constants::{
    GLUONO_COMMAND, GLUONO_VERSION, GOOGLE_DRIVE_FILE_FIELDS, GOOGLE_DRIVE_FOLDER_TYPE,
    GOOGLE_DRIVE_OBJECT_TYPE, GOOGLE_DRIVE_PAGE_SIZE, GOOGLE_DRIVE_QUOTA_REASON,
    GOOGLE_DRIVE_RATE_ATTEMPTS, GOOGLE_DRIVE_RATE_JITTER_MS, GOOGLE_DRIVE_RATE_PAUSE,
    GOOGLE_DRIVE_RATE_REASONS, GOOGLE_DRIVE_UPLOAD_RATE_MIN, GOOGLE_REFRESH_REFUSED_ERROR,
    GOOGLE_TOKEN_REFRESH_MARGIN, S3_CONNECT_TIMEOUT, S3_READ_TIMEOUT, S3_REQUEST_ATTEMPTS,
    S3_REQUEST_TIMEOUT, S3_RETRY_PAUSE,
};
use crate::errors::{Refusal, StorageRequestError};

/// Returns the text of a name inside a quoted term of a Drive query: each
/// `\` and `'` escaped with a `\`.
pub(super) fn query_text(name: &str) -> String {
    name.replace('\\', "\\\\").replace('\'', "\\'")
}

/// Returns the query of the files under any of the folders, of one name
/// when one is given, and of one type when one is given. Files in Drive's
/// trash are left out.
pub(super) fn children_query(
    parents: &[&str],
    name: Option<&str>,
    kind: Option<DriveKind>,
) -> String {
    let parents: Vec<String> = parents
        .iter()
        .map(|parent| format!("'{}' in parents", query_text(parent)))
        .collect();
    let mut terms = vec![if parents.len() == 1 {
        parents.join("")
    } else {
        format!("({})", parents.join(" or "))
    }];
    if let Some(name) = name {
        terms.push(format!("name = '{}'", query_text(name)));
    }
    match kind {
        Some(DriveKind::Folder) => terms.push(format!("mimeType = '{GOOGLE_DRIVE_FOLDER_TYPE}'")),
        Some(DriveKind::File) => terms.push(format!("mimeType != '{GOOGLE_DRIVE_FOLDER_TYPE}'")),
        None => {}
    }
    terms.push("trashed = false".to_owned());
    terms.join(" and ")
}

/// The Drive API of one storage, signed in with the storage's refresh
/// token.
pub(super) struct DriveApi {
    http: Client,
    upload_http: Client,
    oauth: GoogleOauth,
    api: String,
    storage: String,
    refresh_token: Secret,
    token: Mutex<Option<GoogleAccessToken>>,
    is_ended: AtomicBool,
}

impl DriveApi {
    /// Returns the API of a storage.
    ///
    /// # Arguments
    ///
    /// * `storage` - The storage's name, for the refusals.
    /// * `grant` - The tokens of a sign-in that just ended, whose access
    ///   token serves until it ends, or `None`.
    ///
    /// # Errors
    ///
    /// Returns [`StorageRequestError::Transport`] when the HTTP client cannot
    /// start.
    pub(super) fn new(
        storage: &str,
        refresh_token: Secret,
        grant: Option<&GoogleGrant>,
        client: GoogleClient,
        endpoints: &GoogleEndpoints,
    ) -> Result<Self, StorageRequestError> {
        let http = Client::builder()
            .user_agent(format!("{GLUONO_COMMAND}/{GLUONO_VERSION}"))
            .connect_timeout(S3_CONNECT_TIMEOUT)
            .read_timeout(S3_READ_TIMEOUT)
            .build()?;
        let upload_http = Client::builder()
            .user_agent(format!("{GLUONO_COMMAND}/{GLUONO_VERSION}"))
            .connect_timeout(S3_CONNECT_TIMEOUT)
            .build()?;
        let token = grant.map(|grant| GoogleAccessToken {
            token: grant.access_token.clone(),
            ends_at: Instant::now() + grant.expires_in,
        });
        Ok(Self {
            http,
            upload_http,
            oauth: GoogleOauth::new(client, endpoints)?,
            api: endpoints.api.trim_end_matches('/').to_owned(),
            storage: storage.to_owned(),
            refresh_token,
            token: Mutex::new(token),
            is_ended: AtomicBool::new(false),
        })
    }

    /// Returns the e-mail address of the account the token signs in.
    pub(super) async fn account(&self) -> Result<String, StorageRequestError> {
        let url = self.url("/drive/v3/about", &[("fields", "user(emailAddress)")])?;
        let about: AboutAnswer = read_json(self.send(DriveRequest::get(url)).await?).await?;
        Ok(about.user.email_address)
    }

    /// Returns a file or a folder by its id.
    pub(super) async fn file(&self, id: &str) -> Result<DriveFile, StorageRequestError> {
        let url = self.url(
            &format!("/drive/v3/files/{}", path_part(id)),
            &[("fields", GOOGLE_DRIVE_FILE_FIELDS)],
        )?;
        read_json(self.send(DriveRequest::get(url)).await?).await
    }

    /// Returns the files under any of the folders, page after page, of one
    /// name and one type when they are given.
    pub(super) async fn children(
        &self,
        parents: &[&str],
        name: Option<&str>,
        kind: Option<DriveKind>,
    ) -> Result<Vec<DriveFile>, StorageRequestError> {
        let query = children_query(parents, name, kind);
        let fields = format!("nextPageToken,files({GOOGLE_DRIVE_FILE_FIELDS})");
        let page_size = GOOGLE_DRIVE_PAGE_SIZE.to_string();
        let mut files = Vec::new();
        let mut page_token: Option<String> = None;
        loop {
            let mut query_pairs = vec![
                ("q", query.as_str()),
                ("fields", fields.as_str()),
                ("pageSize", page_size.as_str()),
                ("spaces", "drive"),
            ];
            if let Some(token) = &page_token {
                query_pairs.push(("pageToken", token.as_str()));
            }
            let url = self.url("/drive/v3/files", &query_pairs)?;
            let page: FileListAnswer = read_json(self.send(DriveRequest::get(url)).await?).await?;
            files.extend(page.files);
            match page.next_page_token {
                Some(token) if Some(&token) != page_token.as_ref() => page_token = Some(token),
                Some(_) => return Err(StorageRequestError::AnswerInvalid),
                None => return Ok(files),
            }
        }
    }

    /// Makes a folder under a parent.
    pub(super) async fn create_folder(
        &self,
        name: &str,
        parent: &str,
    ) -> Result<DriveFile, StorageRequestError> {
        let url = self.url("/drive/v3/files", &[("fields", GOOGLE_DRIVE_FILE_FIELDS)])?;
        let body =
            json!({ "name": name, "mimeType": GOOGLE_DRIVE_FOLDER_TYPE, "parents": [parent] });
        read_json(
            self.send(DriveRequest::with_json(Method::POST, url, &body))
                .await?,
        )
        .await
    }

    /// Starts a resumable upload of a new file under a parent, or of new
    /// bytes of an existing file, and returns the session's address.
    pub(super) async fn start_upload(
        &self,
        target: UploadTarget<'_>,
        length: u64,
    ) -> Result<String, StorageRequestError> {
        let query = [
            ("uploadType", "resumable"),
            ("fields", GOOGLE_DRIVE_FILE_FIELDS),
        ];
        let (method, url, body) = match target {
            UploadTarget::New { name, parent } => (
                Method::POST,
                self.url("/upload/drive/v3/files", &query)?,
                json!({ "name": name, "parents": [parent] }),
            ),
            UploadTarget::Existing { id } => (
                Method::PATCH,
                self.url(&format!("/upload/drive/v3/files/{}", path_part(id)), &query)?,
                json!({}),
            ),
        };
        let mut request = DriveRequest::with_json(method, url, &body);
        request
            .headers
            .push(("X-Upload-Content-Type", GOOGLE_DRIVE_OBJECT_TYPE.to_owned()));
        request
            .headers
            .push(("X-Upload-Content-Length", length.to_string()));
        let response = self.send(request).await?;
        response
            .headers()
            .get(LOCATION)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
            .ok_or(StorageRequestError::AnswerInvalid)
    }

    /// Sends an object's bytes to an upload session in one request, and
    /// returns the file. The session's address is its credential, so the
    /// request carries no token, and an error drops the address. It is sent
    /// once.
    pub(super) async fn upload(
        &self,
        session: &str,
        body: ObjectBody,
    ) -> Result<DriveFile, StorageRequestError> {
        let length = body.length();
        let response = self
            .upload_http
            .put(session)
            .timeout(upload_timeout(length))
            .header(CONTENT_LENGTH, length)
            .header(CONTENT_TYPE, GOOGLE_DRIVE_OBJECT_TYPE)
            .body(Body::wrap_stream(body))
            .send()
            .await
            .map_err(reqwest::Error::without_url)?;
        if !response.status().is_success() {
            return Err(self.error_of(response).await);
        }
        let bytes = response
            .bytes()
            .await
            .map_err(reqwest::Error::without_url)?;
        serde_json::from_slice(&bytes).map_err(|_| StorageRequestError::AnswerInvalid)
    }

    /// Reads a file's bytes, or a range of them, as an answer whose body
    /// streams.
    pub(super) async fn media(
        &self,
        id: &str,
        range: Option<(u64, Option<u64>)>,
    ) -> Result<Response, StorageRequestError> {
        let url = self.url(
            &format!("/drive/v3/files/{}", path_part(id)),
            &[("alt", "media")],
        )?;
        let mut request = DriveRequest::get(url);
        request.is_streamed_answer = true;
        if let Some((start, last)) = range {
            let last = last.map(|last| last.to_string()).unwrap_or_default();
            request
                .headers
                .push(("Range", format!("bytes={start}-{last}")));
        }
        self.send(request).await
    }

    /// Deletes a file or a folder for good, a folder with everything under
    /// it. Returns whether it existed.
    pub(super) async fn delete_file(&self, id: &str) -> Result<bool, StorageRequestError> {
        let url = self.url(&format!("/drive/v3/files/{}", path_part(id)), &[])?;
        match self.send(DriveRequest::new(Method::DELETE, url)).await {
            Ok(_) => Ok(true),
            Err(StorageRequestError::Provider { status: 404, .. }) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Copies a file into a folder under a name, and returns the copy.
    pub(super) async fn copy_file(
        &self,
        id: &str,
        name: &str,
        parent: &str,
    ) -> Result<DriveFile, StorageRequestError> {
        let url = self.url(
            &format!("/drive/v3/files/{}/copy", path_part(id)),
            &[("fields", GOOGLE_DRIVE_FILE_FIELDS)],
        )?;
        let body = json!({ "name": name, "parents": [parent] });
        read_json(
            self.send(DriveRequest::with_json(Method::POST, url, &body))
                .await?,
        )
        .await
    }

    /// Moves a file or a folder from one folder into another.
    pub(super) async fn move_into(
        &self,
        id: &str,
        from: &str,
        to: &str,
    ) -> Result<(), StorageRequestError> {
        let url = self.url(
            &format!("/drive/v3/files/{}", path_part(id)),
            &[
                ("addParents", to),
                ("removeParents", from),
                ("fields", "id"),
            ],
        )?;
        self.send(DriveRequest::with_json(Method::PATCH, url, &json!({})))
            .await
            .map(|_| ())
    }

    /// Returns the address of an API path and its query.
    fn url(&self, path: &str, query: &[(&str, &str)]) -> Result<Url, StorageRequestError> {
        let mut url = Url::parse(&format!("{}{path}", self.api))
            .map_err(|_| Refusal::storage_field_invalid("api"))?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        Ok(url)
    }

    /// Returns an access token that ends no sooner than the margin. A token
    /// that ends within it, or `force`, is refreshed. A refresh Google
    /// refused ends the storage's sign-in for the life of this process.
    async fn access_token(&self, is_forced: bool) -> Result<Secret, StorageRequestError> {
        let mut held = self.token.lock().await;
        if self.is_ended.load(Ordering::SeqCst) {
            return Err(Refusal::drive_sign_in_expired(&self.storage).into());
        }
        if let Some(token) = held.as_ref()
            && !is_forced
            && token.ends_at > Instant::now() + GOOGLE_TOKEN_REFRESH_MARGIN
        {
            return Ok(token.token.clone());
        }
        match self.oauth.refresh(&self.refresh_token).await {
            Ok(token) => {
                let secret = token.token.clone();
                *held = Some(token);
                Ok(secret)
            }
            Err(StorageRequestError::Provider { code, .. })
                if code == GOOGLE_REFRESH_REFUSED_ERROR =>
            {
                self.is_ended.store(true, Ordering::SeqCst);
                *held = None;
                Err(Refusal::drive_sign_in_expired(&self.storage).into())
            }
            Err(error) => Err(error),
        }
    }

    /// Sends a request with the access token. A 401 refreshes the token
    /// once and repeats the request once. A request without a streamed
    /// answer is repeated after a failed connection, a timeout, a status
    /// 5xx, a 429 or a 403 of a rate limit, up to 3 attempts in all.
    ///
    /// # Errors
    ///
    /// Returns the error of the last attempt, an error status read into
    /// Google's reason.
    async fn send(&self, request: DriveRequest) -> Result<Response, StorageRequestError> {
        let mut token = self.access_token(false).await?;
        let mut is_refreshed = false;
        let mut failures = 0;
        let mut rate_limits = 0;
        loop {
            let mut builder = self
                .http
                .request(request.method.clone(), request.url.clone())
                .bearer_auth(token.expose());
            for (name, value) in &request.headers {
                builder = builder.header(*name, value);
            }
            builder = match &request.body {
                Some(body) => builder
                    .header(CONTENT_TYPE, "application/json; charset=UTF-8")
                    .header(CONTENT_LENGTH, body.len())
                    .body(body.clone()),
                None if request.method == Method::GET || request.method == Method::DELETE => {
                    builder
                }
                None => builder.header(CONTENT_LENGTH, 0),
            };
            if !request.is_streamed_answer {
                builder = builder.timeout(S3_REQUEST_TIMEOUT);
            }
            let repeat = match builder.send().await {
                Ok(response) if response.status().is_success() => return Ok(response),
                Ok(response) if response.status() == StatusCode::UNAUTHORIZED && !is_refreshed => {
                    is_refreshed = true;
                    token = self.access_token(true).await?;
                    continue;
                }
                Ok(response) => {
                    let status = response.status();
                    let error = self.error_of(response).await;
                    match repeat_of(status, &error) {
                        Some(repeat) => (repeat, error),
                        None => return Err(error),
                    }
                }
                Err(error) if error.is_connect() || error.is_timeout() => {
                    (Repeat::Failure, error.into())
                }
                Err(error) => return Err(error.into()),
            };
            let pause = match repeat {
                (Repeat::RateLimit, error) => {
                    rate_limits += 1;
                    if rate_limits >= GOOGLE_DRIVE_RATE_ATTEMPTS {
                        return Err(error);
                    }
                    let jitter = getrandom::u32().unwrap_or(0) % GOOGLE_DRIVE_RATE_JITTER_MS;
                    GOOGLE_DRIVE_RATE_PAUSE * 2_u32.pow(rate_limits - 1)
                        + Duration::from_millis(u64::from(jitter))
                }
                (Repeat::Failure, error) => {
                    failures += 1;
                    if failures >= S3_REQUEST_ATTEMPTS {
                        return Err(error);
                    }
                    S3_RETRY_PAUSE * 2_u32.pow(failures - 1)
                }
            };
            tokio::time::sleep(pause).await;
        }
    }

    /// Reads an error answer into Google's reason. A 403 of a full account
    /// is the refusal `drive_quota_exceeded`.
    async fn error_of(&self, response: Response) -> StorageRequestError {
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let answer: Option<ErrorAnswer> = serde_json::from_str(&text).ok();
        let (reason, message) = match answer {
            Some(ErrorAnswer {
                error: ErrorBody::Api(body),
            }) => (
                body.errors
                    .into_iter()
                    .find_map(|item| item.reason)
                    .or(body.status)
                    .unwrap_or_default(),
                body.message.unwrap_or_default(),
            ),
            Some(ErrorAnswer {
                error: ErrorBody::Oauth(error),
            }) => (error, String::new()),
            None => (String::new(), String::new()),
        };
        if status == StatusCode::FORBIDDEN && reason == GOOGLE_DRIVE_QUOTA_REASON {
            return Refusal::drive_quota_exceeded(&self.storage).into();
        }
        let code = if reason.is_empty() {
            status.canonical_reason().unwrap_or_default().to_owned()
        } else {
            reason
        };
        StorageRequestError::Provider {
            status: status.as_u16(),
            code,
            message,
        }
    }
}

/// Returns how long an upload of `length` bytes takes at most: 60 s, and
/// 1 s more for each `GOOGLE_DRIVE_UPLOAD_RATE_MIN` bytes.
fn upload_timeout(length: u64) -> Duration {
    S3_READ_TIMEOUT + Duration::from_secs(length / GOOGLE_DRIVE_UPLOAD_RATE_MIN)
}

/// Returns how a failed answer is repeated: a 429 or a 403 of a rate limit
/// after a pause of up to a minute, a status 5xx as any other failure, and
/// any other status not at all.
fn repeat_of(status: StatusCode, error: &StorageRequestError) -> Option<Repeat> {
    let is_rate_limit = matches!(error, StorageRequestError::Provider { code, .. }
        if GOOGLE_DRIVE_RATE_REASONS.contains(&code.as_str()));
    if status == StatusCode::TOO_MANY_REQUESTS || (status == StatusCode::FORBIDDEN && is_rate_limit)
    {
        Some(Repeat::RateLimit)
    } else if status.is_server_error() {
        Some(Repeat::Failure)
    } else {
        None
    }
}

/// Returns an id as a part of a path. Drive's ids are letters, digits, `-`
/// and `_`, and any other character is encoded.
fn path_part(id: &str) -> String {
    id.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

/// Returns an answer's body as JSON of a type.
async fn read_json<T: for<'de> Deserialize<'de>>(
    response: Response,
) -> Result<T, StorageRequestError> {
    let bytes = response.bytes().await?;
    serde_json::from_slice(&bytes).map_err(|_| StorageRequestError::AnswerInvalid)
}

/// A file or a folder of Drive, with the fields Gluono reads.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DriveFile {
    /// The file's id.
    pub(super) id: String,
    /// The file's name.
    #[serde(default)]
    pub(super) name: String,
    /// The file's media type.
    #[serde(default)]
    pub(super) mime_type: String,
    /// The folders the file is in.
    #[serde(default)]
    pub(super) parents: Vec<String>,
    /// The size in bytes, as Drive writes it, a decimal text. A folder has
    /// none.
    #[serde(default)]
    pub(super) size: Option<String>,
    /// When the file was made, as `2026-12-27T01:11:11.383Z`.
    #[serde(default)]
    pub(super) created_time: Option<String>,
    /// When the file's bytes were last written.
    #[serde(default)]
    pub(super) modified_time: Option<String>,
    /// The SHA-256 of the file's bytes in hex, when Drive computed it.
    #[serde(default)]
    pub(super) sha256_checksum: Option<String>,
    /// Whether the file is in Drive's trash.
    #[serde(default)]
    pub(super) trashed: bool,
}

impl DriveFile {
    /// Returns whether the file is a folder.
    pub(super) fn is_folder(&self) -> bool {
        self.mime_type == GOOGLE_DRIVE_FOLDER_TYPE
    }

    /// Returns the size in bytes, 0 when Drive names none.
    pub(super) fn byte_size(&self) -> Option<u64> {
        self.size
            .as_deref()
            .map_or(Some(0), |size| size.parse().ok())
    }
}

/// What a query looks for: folders, or anything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DriveKind {
    /// Folders.
    Folder,
    /// Files that are no folder.
    File,
}

/// Where an upload writes.
#[derive(Debug, Clone, Copy)]
pub(super) enum UploadTarget<'a> {
    /// A new file of a name under a parent.
    New {
        /// The file's name.
        name: &'a str,
        /// The parent's id.
        parent: &'a str,
    },
    /// New bytes of an existing file.
    Existing {
        /// The file's id.
        id: &'a str,
    },
}

/// A request to the Drive API.
struct DriveRequest {
    method: Method,
    url: Url,
    headers: Vec<(&'static str, String)>,
    body: Option<Bytes>,
    is_streamed_answer: bool,
}

impl DriveRequest {
    fn new(method: Method, url: Url) -> Self {
        Self {
            method,
            url,
            headers: Vec::new(),
            body: None,
            is_streamed_answer: false,
        }
    }

    fn get(url: Url) -> Self {
        Self::new(Method::GET, url)
    }

    fn with_json(method: Method, url: Url, body: &serde_json::Value) -> Self {
        let mut request = Self::new(method, url);
        request.body = Some(Bytes::from(body.to_string()));
        request
    }
}

/// The answer of `about.get`.
#[derive(Deserialize)]
struct AboutAnswer {
    user: AboutUser,
}

/// The account of `about.get`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AboutUser {
    email_address: String,
}

/// A page of `files.list`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileListAnswer {
    #[serde(default)]
    files: Vec<DriveFile>,
    next_page_token: Option<String>,
}

/// An error answer of the Drive API, or of the OAuth endpoints.
#[derive(Deserialize)]
struct ErrorAnswer {
    error: ErrorBody,
}

/// The error of an error answer.
#[derive(Deserialize)]
#[serde(untagged)]
enum ErrorBody {
    Api(ApiError),
    Oauth(String),
}

/// The Drive API's error.
#[derive(Deserialize)]
struct ApiError {
    message: Option<String>,
    status: Option<String>,
    #[serde(default)]
    errors: Vec<ApiErrorItem>,
}

/// One item of the Drive API's error.
#[derive(Deserialize)]
struct ApiErrorItem {
    reason: Option<String>,
}

/// How a failed request is repeated.
enum Repeat {
    /// After a pause from 1 s doubling, up to `GOOGLE_DRIVE_RATE_ATTEMPTS`.
    RateLimit,
    /// After a pause from 0.5 s doubling, up to `S3_REQUEST_ATTEMPTS`.
    Failure,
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
    fn a_name_in_a_query_has_its_quotes_and_backslashes_escaped() {
        assert_eq!(query_text(r"it's a\b"), r"it\'s a\\b");
        assert_eq!(
            children_query(&["p1"], Some("o'k"), Some(DriveKind::Folder)),
            format!(
                "'p1' in parents and name = 'o\\'k' and mimeType = '{GOOGLE_DRIVE_FOLDER_TYPE}' \
                 and trashed = false"
            )
        );
        assert_eq!(
            children_query(&["a", "b"], None, None),
            "('a' in parents or 'b' in parents) and trashed = false"
        );
    }

    #[test]
    fn an_id_is_kept_in_a_path_and_anything_else_encoded() {
        assert_eq!(path_part("1aZ-_9"), "1aZ-_9");
        assert_eq!(path_part("a/b c"), "a%2Fb%20c");
    }

    #[test]
    fn a_rate_limit_and_a_429_wait_longer_than_a_5xx_and_nothing_else_repeats() {
        let provider = |code: &str| StorageRequestError::Provider {
            status: 403,
            code: code.to_owned(),
            message: String::new(),
        };
        let repeat = |status, code| repeat_of(status, &provider(code));
        assert!(matches!(
            repeat(StatusCode::FORBIDDEN, "userRateLimitExceeded"),
            Some(Repeat::RateLimit)
        ));
        assert!(matches!(
            repeat(StatusCode::FORBIDDEN, "rateLimitExceeded"),
            Some(Repeat::RateLimit)
        ));
        assert!(matches!(
            repeat(StatusCode::TOO_MANY_REQUESTS, "rateLimitExceeded"),
            Some(Repeat::RateLimit)
        ));
        assert!(matches!(
            repeat(StatusCode::SERVICE_UNAVAILABLE, ""),
            Some(Repeat::Failure)
        ));
        assert!(repeat(StatusCode::FORBIDDEN, "insufficientPermissions").is_none());
        assert!(repeat(StatusCode::NOT_FOUND, "notFound").is_none());
    }

    #[test]
    fn an_upload_has_a_minute_and_a_second_for_each_64_kib() {
        assert_eq!(upload_timeout(0), Duration::from_secs(60));
        assert_eq!(upload_timeout(1 << 30), Duration::from_secs(60 + 16_384));
    }

    #[test]
    fn a_file_reads_its_size_from_drive_s_text() {
        let file: DriveFile = serde_json::from_str(
            r#"{"id": "1", "name": "x", "mimeType": "application/octet-stream", "size": "42",
                "createdTime": "2026-12-27T01:11:11.383Z", "sha256Checksum": "ab"}"#,
        )
        .unwrap();
        assert_eq!(file.byte_size(), Some(42));
        assert!(!file.is_folder());
    }
}
