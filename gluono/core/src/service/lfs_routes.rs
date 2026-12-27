//! The LFS routes under `/s/<storage>/<prefix>`: git-lfs's batch request,
//! the objects the service relays, and the check after an upload. A prefix
//! has two parts or more, so the route is read from the end of the path:
//! `objects/batch`, `objects/verify` or `objects/<oid>`. Every answer that
//! fails has a JSON `message` git-lfs prints.

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use axum::Router;
use axum::body::{Body, BodyDataStream, Bytes};
use axum::extract::{DefaultBodyLimit, Extension, State};
use axum::http::header::{AUTHORIZATION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use futures_core::Stream;

use crate::backends::{ObjectRange, Oid, RepositoryPrefix};
use crate::config::{Secret, is_storage_name};
use crate::constants::{
    LFS_BATCH_BODY_MAX, LFS_BATCH_NAME, LFS_MEDIA_TYPE, LFS_OBJECTS_NAME, LFS_ROUTE,
    LFS_STORAGE_PATH_PREFIX, LFS_VERIFY_NAME,
};
use crate::errors::{GitLfsRequestError, Refusal, RefusalCode};
use crate::lfs::{
    LfsBatchRequest, LfsBatchResponse, LfsEndpoint, LfsVerifyRequest, RelayedDownload,
    relay_download, relay_upload, verify_object,
};
use crate::service::server::{ServiceContext, message_response};
use crate::service::service_config::ServiceConfig;
use crate::service::service_log::error_chain;
use crate::service::trash_purge::take_back_line;

/// Returns the LFS routes.
pub(super) fn routes() -> Router<Arc<ServiceContext>> {
    Router::new().route(
        LFS_ROUTE,
        post(answer_post)
            .layer(DefaultBodyLimit::max(LFS_BATCH_BODY_MAX))
            .put(upload)
            .get(download),
    )
}

/// Returns the route of a request's method and path, or `None` for a path
/// of no route. The path's parts after `/s/` are the storage, the prefix,
/// then `objects` and the route's last part, each part percent-decoded. A
/// `POST` of `<storage>/<account>/<repository>/verify` is the check an
/// earlier Gluono's batch named.
fn lfs_route(method: &Method, path: &str) -> Option<LfsRoutePath> {
    let rest = path.strip_prefix(LFS_STORAGE_PATH_PREFIX)?;
    let parts: Vec<String> = rest.split('/').map(percent_decoded).collect();
    let (storage, parts) = parts.split_first()?;
    let route = |prefix: &[String], target: LfsTarget| LfsRoutePath {
        storage: storage.clone(),
        prefix: prefix.to_vec(),
        target,
    };
    if let [prefix @ .., objects, last] = parts
        && objects == LFS_OBJECTS_NAME
        && prefix.len() >= 2
    {
        return match (method, last.as_str()) {
            (&Method::POST, LFS_BATCH_NAME) => Some(route(prefix, LfsTarget::Batch)),
            (&Method::POST, LFS_VERIFY_NAME) => Some(route(prefix, LfsTarget::Verify)),
            (&Method::PUT | &Method::GET, oid) => {
                Some(route(prefix, LfsTarget::Object(oid.to_owned())))
            }
            _ => None,
        };
    }
    match parts {
        [account, repository, verify] if verify == LFS_VERIFY_NAME && method == Method::POST => {
            Some(route(
                &[account.clone(), repository.clone()],
                LfsTarget::Verify,
            ))
        }
        _ => None,
    }
}

/// Returns a part of a path with each `%XX` decoded. A part that decodes to
/// no UTF-8 is kept as written.
fn percent_decoded(part: &str) -> String {
    let bytes = part.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        let hex = bytes
            .get(index + 1..index + 3)
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match (byte, hex) {
            (b'%', Some(value)) => {
                decoded.push(value);
                index += 3;
            }
            _ => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(decoded).unwrap_or_else(|_| part.to_owned())
}

/// Answers a `POST` of the LFS routes: a batch request or the check after
/// an upload.
async fn answer_post(
    State(context): State<Arc<ServiceContext>>,
    Extension(config): Extension<Arc<ServiceConfig>>,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    match lfs_route(&Method::POST, uri.path()) {
        Some(LfsRoutePath {
            storage,
            prefix,
            target: LfsTarget::Batch,
        }) => batch(&context, &config, &storage, &prefix, &headers, &body).await,
        Some(LfsRoutePath {
            storage,
            prefix,
            target: LfsTarget::Verify,
        }) => verify(&context, &config, &storage, &prefix, &body).await,
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Answers a batch request.
async fn batch(
    context: &ServiceContext,
    config: &ServiceConfig,
    storage: &str,
    prefix: &[String],
    headers: &HeaderMap,
    body: &Bytes,
) -> Response {
    let authorization = Secret::new(
        headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned(),
    );
    let answered = async {
        let endpoint = endpoint_of(context, config, storage, prefix)?;
        let request = LfsBatchRequest::parse(body)?;
        let describe = |refusal: &Refusal| config.words.refusal(refusal);
        endpoint
            .answer_batch(&request, &authorization, &describe)
            .await
    };
    match answered.await {
        Ok(answer) => {
            if let Ok(prefix) = prefix_of_parts(prefix) {
                for oid in &answer.taken_back {
                    context.log.write(&take_back_line(storage, &prefix, oid));
                }
            }
            batch_response(&answer)
        }
        Err(error) => failure_response(context, config, &error, LfsRoute::Batch),
    }
}

/// Writes an upload into the storage.
async fn upload(
    State(context): State<Arc<ServiceContext>>,
    Extension(config): Extension<Arc<ServiceConfig>>,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let Some(LfsRoutePath {
        storage,
        prefix,
        target: LfsTarget::Object(oid),
    }) = lfs_route(&Method::PUT, uri.path())
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let uploaded = async {
        let endpoint = endpoint_of(&context, &config, &storage, &prefix)?;
        let oid = Oid::parse(&oid).ok_or_else(|| Refusal::oid_invalid(&oid))?;
        let declared = headers
            .get(CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok());
        let size = uri
            .query()
            .and_then(query_size)
            .or(declared)
            .ok_or_else(|| Refusal::upload_length_mismatch(oid.as_str(), 0))?;
        if declared.is_some_and(|declared| declared != size) {
            return Err(Refusal::upload_length_mismatch(oid.as_str(), size).into());
        }
        let chunks = RequestChunks(body.into_data_stream());
        relay_upload(&endpoint, &oid, size, chunks).await
    };
    match uploaded.await {
        Ok(()) => StatusCode::OK.into_response(),
        Err(error) => failure_response(&context, &config, &error, LfsRoute::Upload),
    }
}

/// Reads an object, or the range a `Range` header names, from the storage.
async fn download(
    State(context): State<Arc<ServiceContext>>,
    Extension(config): Extension<Arc<ServiceConfig>>,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    let Some(LfsRoutePath {
        storage,
        prefix,
        target: LfsTarget::Object(oid),
    }) = lfs_route(&Method::GET, uri.path())
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let range = headers
        .get(RANGE)
        .and_then(|value| value.to_str().ok())
        .and_then(parse_range);
    let downloaded = async {
        let endpoint = endpoint_of(&context, &config, &storage, &prefix)?;
        let oid = Oid::parse(&oid).ok_or_else(|| Refusal::oid_invalid(&oid))?;
        relay_download(&endpoint, &oid, range).await
    };
    let (status, body, length, content_range) = match downloaded.await {
        Ok(RelayedDownload::Whole { body, size }) => (StatusCode::OK, Some(body), size, None),
        Ok(RelayedDownload::Part {
            body,
            start,
            end,
            size,
        }) => (
            StatusCode::PARTIAL_CONTENT,
            Some(body),
            end - start,
            Some(format!("bytes {start}-{}/{size}", end - 1)),
        ),
        Ok(RelayedDownload::RangeInvalid { size }) => (
            StatusCode::RANGE_NOT_SATISFIABLE,
            None,
            0,
            Some(format!("bytes */{size}")),
        ),
        Err(error) => return failure_response(&context, &config, &error, LfsRoute::Download),
    };
    let mut response = match body {
        Some(body) => Response::new(Body::from_stream(body)),
        None => Response::new(Body::empty()),
    };
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(CONTENT_LENGTH, HeaderValue::from(length));
    if status != StatusCode::RANGE_NOT_SATISFIABLE {
        headers.insert(
            CONTENT_TYPE,
            HeaderValue::from_static("application/octet-stream"),
        );
    }
    if let Some(content_range) = content_range.and_then(|text| HeaderValue::try_from(text).ok()) {
        headers.insert(CONTENT_RANGE, content_range);
    }
    response
}

/// Checks the storage's object after an upload.
async fn verify(
    context: &ServiceContext,
    config: &ServiceConfig,
    storage: &str,
    prefix: &[String],
    body: &Bytes,
) -> Response {
    let verified = async {
        let endpoint = endpoint_of(context, config, storage, prefix)?;
        let request = LfsVerifyRequest::parse(body)?;
        verify_object(&endpoint, &request).await
    };
    match verified.await {
        Ok(()) => (StatusCode::OK, [(CONTENT_TYPE, LFS_MEDIA_TYPE)], "{}").into_response(),
        Err(error) => failure_response(context, config, &error, LfsRoute::Verify),
    }
}

/// Returns the endpoint of a route's storage and prefix.
///
/// # Errors
///
/// A [`GitLfsRequestError`] with the code `storage_name_invalid`,
/// `prefix_invalid` or `storage_unknown`, or the refusal of the storage's
/// configuration.
fn endpoint_of(
    context: &ServiceContext,
    config: &ServiceConfig,
    storage: &str,
    prefix: &[String],
) -> Result<LfsEndpoint, GitLfsRequestError> {
    if !is_storage_name(storage) {
        return Err(Refusal::storage_name_invalid(storage).into());
    }
    let prefix = prefix_of_parts(prefix)?;
    let backend = config
        .backend(storage)
        .ok_or_else(|| Refusal::storage_unknown(storage))??;
    Ok(LfsEndpoint::new(storage, prefix, backend, context.port))
}

/// Returns the prefix of a route's parts.
///
/// # Errors
///
/// Returns a [`Refusal`] with the code `prefix_invalid` for parts that are
/// no prefix, a part that decoded to a `/` among them.
fn prefix_of_parts(parts: &[String]) -> Result<RepositoryPrefix, Refusal> {
    let text = parts.join("/");
    parts
        .iter()
        .all(|part| !part.contains('/'))
        .then(|| RepositoryPrefix::parse(&text))
        .flatten()
        .ok_or_else(|| Refusal::prefix_invalid(&text))
}

/// Returns a batch answer as JSON.
fn batch_response(answer: &LfsBatchResponse) -> Response {
    match serde_json::to_string(answer) {
        Ok(body) => (StatusCode::OK, [(CONTENT_TYPE, LFS_MEDIA_TYPE)], body).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// Returns the answer of a failed request on a route, and logs the
/// storage's failure behind it.
fn failure_response(
    context: &ServiceContext,
    config: &ServiceConfig,
    error: &GitLfsRequestError,
    route: LfsRoute,
) -> Response {
    if let Some(cause) = &error.cause {
        context.log.write(&format!(
            "failure {}: {}",
            error.refusal.code().as_str(),
            error_chain(cause)
        ));
    }
    message_response(
        status_of(error.refusal.code(), route),
        &config.words.refusal(&error.refusal),
    )
}

/// The storage, the prefix's parts and the target of an LFS route's path,
/// each percent-decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LfsRoutePath {
    storage: String,
    prefix: Vec<String>,
    target: LfsTarget,
}

/// What an LFS route's path ends in.
#[derive(Debug, Clone, PartialEq, Eq)]
enum LfsTarget {
    /// `objects/batch`.
    Batch,
    /// `objects/verify`, or `verify` of an earlier Gluono.
    Verify,
    /// `objects/<oid>`, the oid as written.
    Object(String),
}

/// The LFS route a refusal is returned on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum LfsRoute {
    Batch,
    Upload,
    Download,
    Verify,
}

/// Returns the HTTP status of a refusal of an LFS route. A refusal of a
/// request's content is 422 on a batch and a download, and 400 on an
/// upload and a verify.
fn status_of(code: RefusalCode, route: LfsRoute) -> StatusCode {
    match code {
        RefusalCode::StorageUnknown | RefusalCode::ObjectMissing => StatusCode::NOT_FOUND,
        RefusalCode::StorageUnreachable
        | RefusalCode::StorageRefused
        | RefusalCode::StorageAnswerInvalid
        | RefusalCode::DriveSignInExpired
        | RefusalCode::DriveQuotaExceeded
        | RefusalCode::DriveFolderMissing => StatusCode::BAD_GATEWAY,
        RefusalCode::StorageKeyMissing
        | RefusalCode::StorageFieldInvalid
        | RefusalCode::DriveClientMissing => StatusCode::INTERNAL_SERVER_ERROR,
        _ if matches!(route, LfsRoute::Upload | LfsRoute::Verify) => StatusCode::BAD_REQUEST,
        _ => StatusCode::UNPROCESSABLE_ENTITY,
    }
}

/// Returns the `size` of an upload address's query.
fn query_size(query: &str) -> Option<u64> {
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix("size="))
        .and_then(|size| size.parse().ok())
}

/// Returns the range of a `Range` header of one range, `bytes=<start>-` or
/// `bytes=<start>-<last>`. Any other value is `None`, and the whole object
/// is sent.
fn parse_range(value: &str) -> Option<ObjectRange> {
    let (start, last) = value.trim().strip_prefix("bytes=")?.split_once('-')?;
    let start = start.trim().parse().ok()?;
    let end = match last.trim() {
        "" => None,
        last => Some(last.parse::<u64>().ok()?.checked_add(1)?),
    };
    Some(ObjectRange { start, end })
}

/// A request's body as chunks, its failure as an [`io::Error`].
struct RequestChunks(BodyDataStream);

impl Stream for RequestChunks {
    type Item = io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Pin::new(&mut self.0)
            .poll_next(context)
            .map(|chunk| chunk.map(|chunk| chunk.map_err(io::Error::other)))
    }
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
    fn a_range_of_one_span_is_read_and_any_other_is_ignored() {
        assert_eq!(
            parse_range("bytes=100-"),
            Some(ObjectRange {
                start: 100,
                end: None
            })
        );
        assert_eq!(
            parse_range("bytes=0-99"),
            Some(ObjectRange {
                start: 0,
                end: Some(100)
            })
        );
        for value in ["bytes=-500", "bytes=1-2,4-5", "items=0-1", "bytes=a-", ""] {
            assert_eq!(parse_range(value), None, "{value}");
        }
    }

    fn parts(text: &str) -> Vec<String> {
        text.split('/').map(str::to_owned).collect()
    }

    fn routed(method: &Method, path: &str) -> Option<(String, String, LfsTarget)> {
        lfs_route(method, path).map(|route| (route.storage, route.prefix.join("/"), route.target))
    }

    #[test]
    fn a_prefix_of_any_depth_ends_where_the_route_s_last_two_parts_start() {
        const OID: &str = "01ecf47a5b5b4b0b6d3a4f0f0c1e8a5c2d7e9f1a3b4c5d6e7f8091a2b3c4d5e6";
        for prefix in [
            "sample-account/atlas-assets",
            "gitlab.com/group/project",
            "gitlab.com/objects/objects",
            "gitlab.com/info/lfs",
            "gitlab.com/lfs/locks",
            "gitlab.com/s/objects/info/lfs/locks/s",
            "gitlab.com/group/verify",
            "gitlab.com/group/batch",
            "objects/verify",
        ] {
            let base = format!("/s/lab-nas/{prefix}");
            assert_eq!(
                routed(&Method::POST, &format!("{base}/objects/batch")),
                Some(("lab-nas".to_owned(), prefix.to_owned(), LfsTarget::Batch)),
                "{prefix}"
            );
            assert_eq!(
                routed(&Method::POST, &format!("{base}/objects/verify")),
                Some(("lab-nas".to_owned(), prefix.to_owned(), LfsTarget::Verify)),
                "{prefix}"
            );
            for method in [Method::PUT, Method::GET] {
                assert_eq!(
                    routed(&method, &format!("{base}/objects/{OID}")),
                    Some((
                        "lab-nas".to_owned(),
                        prefix.to_owned(),
                        LfsTarget::Object(OID.to_owned())
                    )),
                    "{prefix}"
                );
            }
            for no_route in [
                format!("{base}/locks/verify"),
                format!("{base}/locks"),
                format!("{base}/info/lfs/objects/batch/x"),
            ] {
                assert_eq!(routed(&Method::POST, &no_route), None, "{no_route}");
            }
            assert_eq!(
                routed(&Method::POST, &format!("{base}/objects/{OID}")),
                None,
                "{prefix}"
            );
        }
    }

    #[test]
    fn a_locks_route_of_git_lfs_is_no_route() {
        for path in [
            "/s/lab-nas/sample-account/atlas-assets/locks/verify",
            "/s/lab-nas/gitlab.com/group/project/locks/verify",
            "/s/lab-nas/gitlab.com/group/locks/locks/verify",
            "/s/lab-nas/gitlab.com/group/project/locks",
        ] {
            assert_eq!(routed(&Method::POST, path), None, "{path}");
            assert_eq!(routed(&Method::GET, path), None, "{path}");
        }
        assert_eq!(
            routed(
                &Method::POST,
                "/s/lab-nas/gitlab.com/group/locks/objects/verify"
            ),
            Some((
                "lab-nas".to_owned(),
                "gitlab.com/group/locks".to_owned(),
                LfsTarget::Verify
            ))
        );
    }

    #[test]
    fn the_verify_of_an_earlier_gluono_has_a_prefix_of_two_parts() {
        assert_eq!(
            routed(
                &Method::POST,
                "/s/lab-nas/sample-account/atlas-assets/verify"
            ),
            Some((
                "lab-nas".to_owned(),
                "sample-account/atlas-assets".to_owned(),
                LfsTarget::Verify
            ))
        );
        assert_eq!(
            routed(&Method::POST, "/s/lab-nas/sample-account/objects/verify"),
            Some((
                "lab-nas".to_owned(),
                "sample-account/objects".to_owned(),
                LfsTarget::Verify
            ))
        );
        assert_eq!(
            routed(&Method::POST, "/s/lab-nas/gitlab.com/group/project/verify"),
            None
        );
    }

    #[test]
    fn each_part_is_percent_decoded_and_a_decoded_slash_is_no_prefix() {
        assert_eq!(
            routed(
                &Method::POST,
                "/s/lab-nas/sample%20account/atlas/objects/batch"
            )
            .map(|(_, prefix, _)| prefix),
            Some("sample account/atlas".to_owned())
        );
        let route = lfs_route(
            &Method::POST,
            "/s/lab-nas/gitlab.com%2Fgroup/project/objects/batch",
        )
        .unwrap();
        assert_eq!(
            prefix_of_parts(&route.prefix).unwrap_err().code(),
            RefusalCode::PrefixInvalid
        );
        assert!(prefix_of_parts(&parts("gitlab.com/group/project")).is_ok());
        assert!(prefix_of_parts(&parts("gitea.com/group/project")).is_err());
        assert_eq!(percent_decoded("a%2"), "a%2");
        assert_eq!(percent_decoded("%e6%97%a5"), "日");
        assert_eq!(percent_decoded("%ff"), "%ff");
    }

    #[test]
    fn the_size_is_read_from_the_query() {
        assert_eq!(query_size("size=42"), Some(42));
        assert_eq!(query_size("x=1&size=7"), Some(7));
        assert_eq!(query_size("size=-1"), None);
        assert_eq!(query_size("sizes=1"), None);
    }

    #[test]
    fn a_storage_failure_is_a_bad_gateway_on_every_route() {
        for route in [
            LfsRoute::Batch,
            LfsRoute::Upload,
            LfsRoute::Download,
            LfsRoute::Verify,
        ] {
            assert_eq!(
                status_of(RefusalCode::StorageUnreachable, route),
                StatusCode::BAD_GATEWAY
            );
            assert_eq!(
                status_of(RefusalCode::StorageUnknown, route),
                StatusCode::NOT_FOUND
            );
            assert_eq!(
                status_of(RefusalCode::ObjectMissing, route),
                StatusCode::NOT_FOUND
            );
            assert_eq!(
                status_of(RefusalCode::StorageKeyMissing, route),
                StatusCode::INTERNAL_SERVER_ERROR
            );
        }
    }

    #[test]
    fn a_refused_content_is_422_on_a_batch_and_a_download_and_400_on_an_upload_and_a_verify() {
        for code in [
            RefusalCode::OidInvalid,
            RefusalCode::StorageNameInvalid,
            RefusalCode::PrefixInvalid,
            RefusalCode::BatchInvalid,
            RefusalCode::UploadLengthMismatch,
            RefusalCode::UploadHashMismatch,
            RefusalCode::ObjectSizeMismatch,
        ] {
            for (route, status) in [
                (LfsRoute::Batch, StatusCode::UNPROCESSABLE_ENTITY),
                (LfsRoute::Download, StatusCode::UNPROCESSABLE_ENTITY),
                (LfsRoute::Upload, StatusCode::BAD_REQUEST),
                (LfsRoute::Verify, StatusCode::BAD_REQUEST),
            ] {
                assert_eq!(status_of(code, route), status, "{code:?} {route:?}");
            }
        }
    }
}
