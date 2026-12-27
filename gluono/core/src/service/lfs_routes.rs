//! The LFS routes under `/s/<storage>/<account>/<repository>`: git-lfs's
//! batch request, the objects the service relays, and the check after an
//! upload. Every answer that fails has a JSON `message` git-lfs prints.

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use axum::Router;
use axum::body::{Body, BodyDataStream, Bytes};
use axum::extract::{DefaultBodyLimit, Extension, Path, State};
use axum::http::header::{AUTHORIZATION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{post, put};
use futures_core::Stream;

use crate::backends::{ObjectRange, Oid, RepositoryPrefix};
use crate::config::{Secret, is_storage_name};
use crate::constants::{
    LFS_BATCH_BODY_MAX, LFS_BATCH_ROUTE, LFS_MEDIA_TYPE, LFS_OBJECT_ROUTE, LFS_VERIFY_ROUTE,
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
    Router::new()
        .route(
            LFS_BATCH_ROUTE,
            post(batch).layer(DefaultBodyLimit::max(LFS_BATCH_BODY_MAX)),
        )
        .route(LFS_OBJECT_ROUTE, put(upload).get(download))
        .route(
            LFS_VERIFY_ROUTE,
            post(verify).layer(DefaultBodyLimit::max(LFS_BATCH_BODY_MAX)),
        )
}

/// The storage, the account and the repository of a route.
type PrefixPath = (String, String, String);

/// The storage, the account, the repository and the oid of a route.
type ObjectPath = (String, String, String, String);

/// Answers a batch request.
async fn batch(
    State(context): State<Arc<ServiceContext>>,
    Extension(config): Extension<Arc<ServiceConfig>>,
    Path((storage, account, repository)): Path<PrefixPath>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let authorization = Secret::new(
        headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned(),
    );
    let answered = async {
        let endpoint = endpoint_of(&context, &config, &storage, &account, &repository)?;
        let request = LfsBatchRequest::parse(&body)?;
        let describe = |refusal: &Refusal| config.words.refusal(refusal);
        endpoint
            .answer_batch(&request, &authorization, &describe)
            .await
    };
    match answered.await {
        Ok(answer) => {
            if let Some(prefix) = RepositoryPrefix::new(&account, &repository) {
                for oid in &answer.taken_back {
                    context.log.write(&take_back_line(&storage, &prefix, oid));
                }
            }
            batch_response(&answer)
        }
        Err(error) => failure_response(&context, &config, &error, LfsRoute::Batch),
    }
}

/// Writes an upload into the storage.
async fn upload(
    State(context): State<Arc<ServiceContext>>,
    Extension(config): Extension<Arc<ServiceConfig>>,
    Path((storage, account, repository, oid)): Path<ObjectPath>,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let uploaded = async {
        let endpoint = endpoint_of(&context, &config, &storage, &account, &repository)?;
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
    Path((storage, account, repository, oid)): Path<ObjectPath>,
    headers: HeaderMap,
) -> Response {
    let range = headers
        .get(RANGE)
        .and_then(|value| value.to_str().ok())
        .and_then(parse_range);
    let downloaded = async {
        let endpoint = endpoint_of(&context, &config, &storage, &account, &repository)?;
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
    State(context): State<Arc<ServiceContext>>,
    Extension(config): Extension<Arc<ServiceConfig>>,
    Path((storage, account, repository)): Path<PrefixPath>,
    body: Bytes,
) -> Response {
    let verified = async {
        let endpoint = endpoint_of(&context, &config, &storage, &account, &repository)?;
        let request = LfsVerifyRequest::parse(&body)?;
        verify_object(&endpoint, &request).await
    };
    match verified.await {
        Ok(()) => (StatusCode::OK, [(CONTENT_TYPE, LFS_MEDIA_TYPE)], "{}").into_response(),
        Err(error) => failure_response(&context, &config, &error, LfsRoute::Verify),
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
    account: &str,
    repository: &str,
) -> Result<LfsEndpoint, GitLfsRequestError> {
    if !is_storage_name(storage) {
        return Err(Refusal::storage_name_invalid(storage).into());
    }
    let prefix = RepositoryPrefix::new(account, repository)
        .ok_or_else(|| Refusal::prefix_invalid(&format!("{account}/{repository}")))?;
    let backend = config
        .backend(storage)
        .ok_or_else(|| Refusal::storage_unknown(storage))??;
    Ok(LfsEndpoint::new(storage, prefix, backend, context.port))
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
        RefusalCode::StorageUnknown
        | RefusalCode::StorageKindUnknown
        | RefusalCode::ObjectMissing => StatusCode::NOT_FOUND,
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
