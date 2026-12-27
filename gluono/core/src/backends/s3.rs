//! The S3 kind: a bucket of a service of the S3 API, each object at its
//! key, every request signed with SigV4.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::{Duration, SystemTime};

use bytes::Bytes;
use futures_core::Stream;
use reqwest::header::{CONTENT_LENGTH, ETAG, LAST_MODIFIED};
use reqwest::{Body, Client, Method, Response, StatusCode, Url, redirect};

use crate::backends::s3_date::parse_http_date;
use crate::backends::s3_signature::{S3SignedParts, S3Signer, sha256_hex, uri_encode};
use crate::backends::s3_xml::{
    complete_upload_body, parse_copy_part_etag, parse_error, parse_list_page, parse_upload_id,
};
use crate::backends::{
    Backend, BackendFuture, ListPosition, ObjectBody, ObjectInfo, ObjectKey, ObjectListPage,
    ObjectRange, SignedMethod,
};
use crate::config::{S3Address, S3Key};
use crate::constants::{
    S3_CONNECT_TIMEOUT, S3_EMPTY_PAYLOAD_SHA256, S3_PART_COUNT_MAX, S3_PART_SIZE_MIN,
    S3_PUT_SIZE_MAX, S3_READ_TIMEOUT, S3_REQUEST_ATTEMPTS, S3_REQUEST_TIMEOUT, S3_RETRY_PAUSE,
    S3_SIGNED_ADDRESS_LIFETIME_MAX, S3_UNSIGNED_PAYLOAD, STORAGE_LIST_PAGE_SIZE,
};
use crate::errors::{Refusal, StorageRequestError};

/// Returns the size of each part but the last of a multipart transfer: at
/// least `part_size_min`, large enough for 10,000 parts to contain the object,
/// in whole MiB.
pub fn part_size_for(length: u64, part_size_min: u64) -> u64 {
    let mebibyte = 1024 * 1024;
    let needed = length.div_ceil(S3_PART_COUNT_MAX).max(part_size_min);
    needed.div_ceil(mebibyte) * mebibyte
}

/// An S3 storage.
#[derive(Debug)]
pub struct S3Backend {
    client: Client,
    signer: S3Signer,
    scheme: String,
    host: String,
    bucket: String,
    is_path_style: bool,
    put_size_max: u64,
    part_size_min: u64,
}

impl S3Backend {
    /// Returns the storage of a bucket and its key.
    ///
    /// # Errors
    ///
    /// * [`StorageRequestError::Refused`] with the code
    ///   `storage_field_invalid` when the endpoint is no address.
    /// * [`StorageRequestError::Transport`] when the HTTP client cannot
    ///   start.
    pub fn new(address: &S3Address, key: &S3Key) -> Result<Self, StorageRequestError> {
        let endpoint = Url::parse(&address.endpoint)
            .map_err(|_| Refusal::storage_field_invalid("endpoint"))?;
        let endpoint_host = endpoint
            .host_str()
            .ok_or_else(|| Refusal::storage_field_invalid("endpoint"))?;
        let endpoint_host = match endpoint.port() {
            Some(port) => format!("{endpoint_host}:{port}"),
            None => endpoint_host.to_owned(),
        };
        let host = if address.is_path_style {
            endpoint_host
        } else {
            format!("{}.{endpoint_host}", address.bucket)
        };
        let client = Client::builder()
            .connect_timeout(S3_CONNECT_TIMEOUT)
            .read_timeout(S3_READ_TIMEOUT)
            .redirect(redirect::Policy::none())
            .build()?;
        Ok(Self {
            client,
            signer: S3Signer::new(&key.access_key_id, &key.secret_access_key, &address.region),
            scheme: endpoint.scheme().to_owned(),
            host,
            bucket: address.bucket.clone(),
            is_path_style: address.is_path_style,
            put_size_max: S3_PUT_SIZE_MAX,
            part_size_min: S3_PART_SIZE_MIN,
        })
    }

    /// Returns the storage with other multipart sizes, for a test that
    /// sends small objects in parts.
    ///
    /// # Arguments
    ///
    /// * `put_size_max` - The largest object one PutObject or CopyObject
    ///   writes.
    /// * `part_size_min` - The smallest part but the last. S3 takes 5 MiB
    ///   and more.
    pub fn with_part_sizes(mut self, put_size_max: u64, part_size_min: u64) -> Self {
        self.put_size_max = put_size_max;
        self.part_size_min = part_size_min;
        self
    }

    /// Returns the encoded path of an object, or of the bucket for `None`.
    fn path_of(&self, key: Option<&ObjectKey>) -> String {
        let bucket = if self.is_path_style {
            format!("/{}", self.bucket)
        } else {
            String::new()
        };
        match key {
            Some(key) => format!("{bucket}/{}", uri_encode(key.as_str(), true)),
            None if bucket.is_empty() => "/".to_owned(),
            None => bucket,
        }
    }

    /// Returns the address of a path and an encoded query.
    fn url_of(&self, path: &str, query: &str) -> String {
        if query.is_empty() {
            format!("{}://{}{path}", self.scheme, self.host)
        } else {
            format!("{}://{}{path}?{query}", self.scheme, self.host)
        }
    }

    /// Sends a request, and repeats a request without an object body after
    /// a failed connection, a timeout, a status 5xx or a 429.
    ///
    /// # Errors
    ///
    /// Returns the error of the last attempt, an error status read into its
    /// S3 code.
    async fn send(&self, request: S3Request<'_>) -> Result<Response, StorageRequestError> {
        let path = self.path_of(request.key);
        let query = encode_query(&request.query);
        let url = self.url_of(&path, &query);
        let (payload_hash, mut object, bytes) = match request.body {
            S3RequestBody::Empty => (S3_EMPTY_PAYLOAD_SHA256.to_owned(), None, None),
            S3RequestBody::Bytes(bytes) => (sha256_hex(&bytes), None, Some(bytes)),
            S3RequestBody::Object(body) => (S3_UNSIGNED_PAYLOAD.to_owned(), Some(body), None),
        };
        let mut signed_headers = request.headers.clone();
        signed_headers.push(("x-amz-content-sha256", payload_hash.clone()));
        let attempts = if object.is_some() {
            1
        } else {
            S3_REQUEST_ATTEMPTS
        };
        let mut pause = S3_RETRY_PAUSE;
        for attempt in 1..=attempts {
            let signature = self.signer.sign_headers(
                &S3SignedParts {
                    method: request.method.as_str(),
                    host: &self.host,
                    path: &path,
                    query: &request.query,
                    headers: &signed_headers,
                    payload_hash: &payload_hash,
                },
                SystemTime::now(),
            );
            let mut builder = self
                .client
                .request(request.method.clone(), &url)
                .header("authorization", signature.authorization)
                .header("x-amz-date", signature.amz_date);
            for (name, value) in &signed_headers {
                builder = builder.header(*name, value);
            }
            builder = match (object.take(), &bytes) {
                (Some(body), _) => builder
                    .header(CONTENT_LENGTH, body.length())
                    .body(Body::wrap_stream(body)),
                (None, Some(bytes)) => builder
                    .header(CONTENT_LENGTH, bytes.len())
                    .body(bytes.clone())
                    .timeout(S3_REQUEST_TIMEOUT),
                (None, None) if request.is_streamed_answer => builder,
                (None, None) => builder.timeout(S3_REQUEST_TIMEOUT),
            };
            let is_last = attempt == attempts;
            match builder.send().await {
                Ok(response) if response.status().is_success() => return Ok(response),
                Ok(response) if !is_last && is_retried_status(response.status()) => {}
                Ok(response) => return Err(error_of(response, request.key).await),
                Err(error) if !is_last && (error.is_connect() || error.is_timeout()) => {}
                Err(error) => return Err(error.into()),
            }
            tokio::time::sleep(pause).await;
            pause *= 2;
        }
        Err(StorageRequestError::AnswerInvalid)
    }

    /// Sends a request whose success can still carry an `<Error>` body, and
    /// returns the body.
    async fn send_checked(&self, request: S3Request<'_>) -> Result<String, StorageRequestError> {
        let response = self.send(request).await?;
        let status = response.status().as_u16();
        let text = response.text().await?;
        match parse_error(&text) {
            Some((code, message)) => Err(StorageRequestError::Provider {
                status,
                code,
                message,
            }),
            None => Ok(text),
        }
    }

    /// Writes an object of more than `put_size_max` bytes in parts.
    async fn put_in_parts(
        &self,
        key: &ObjectKey,
        body: ObjectBody,
    ) -> Result<(), StorageRequestError> {
        let length = body.length();
        let part_size = part_size_for(length, self.part_size_min);
        let parts = body.into_parts();
        self.in_multipart_upload(key, length, part_size, |upload_id, number, part_length| {
            let part = parts.next_part(part_length);
            let query = part_query(upload_id, number);
            async move {
                let response = self
                    .send(S3Request {
                        query,
                        body: S3RequestBody::Object(part),
                        ..S3Request::new(Method::PUT, Some(key))
                    })
                    .await?;
                response
                    .headers()
                    .get(ETAG)
                    .and_then(|etag| etag.to_str().ok())
                    .map(str::to_owned)
                    .ok_or(StorageRequestError::AnswerInvalid)
            }
        })
        .await
    }

    /// Copies an object of more than `put_size_max` bytes in parts.
    async fn copy_in_parts(
        &self,
        source: &ObjectKey,
        target: &ObjectKey,
        length: u64,
    ) -> Result<(), StorageRequestError> {
        let part_size = part_size_for(length, self.part_size_min);
        let copy_source = self.copy_source(source);
        self.in_multipart_upload(
            target,
            length,
            part_size,
            |upload_id, number, part_length| {
                let first = (u64::from(number) - 1) * part_size;
                let range = format!("bytes={first}-{}", first + part_length - 1);
                let headers = vec![
                    ("x-amz-copy-source", copy_source.clone()),
                    ("x-amz-copy-source-range", range),
                ];
                let query = part_query(upload_id, number);
                async move {
                    let text = self
                        .send_checked(S3Request {
                            query,
                            headers,
                            ..S3Request::new(Method::PUT, Some(target))
                        })
                        .await?;
                    parse_copy_part_etag(&text)
                }
            },
        )
        .await
    }

    /// Creates a multipart upload, sends each part, and completes it. Any
    /// failure aborts the upload, and the failure is returned.
    ///
    /// # Arguments
    ///
    /// * `send_part` - Sends a part, from the upload id, the part number
    ///   from 1 and its length, and returns its ETag.
    async fn in_multipart_upload<'a, F, P>(
        &'a self,
        key: &'a ObjectKey,
        length: u64,
        part_size: u64,
        send_part: F,
    ) -> Result<(), StorageRequestError>
    where
        F: Fn(&str, u32, u64) -> P,
        P: Future<Output = Result<String, StorageRequestError>>,
    {
        let created = self
            .send_checked(S3Request {
                query: vec![("uploads".to_owned(), String::new())],
                ..S3Request::new(Method::POST, Some(key))
            })
            .await?;
        let upload_id = parse_upload_id(&created)?;
        let uploaded = async {
            let mut etags = Vec::new();
            let mut sent = 0;
            let mut number = 1_u32;
            while sent < length {
                let part_length = part_size.min(length - sent);
                etags.push(send_part(&upload_id, number, part_length).await?);
                sent += part_length;
                number += 1;
            }
            let body = Bytes::from(complete_upload_body(&etags));
            self.send_checked(S3Request {
                query: vec![("uploadId".to_owned(), upload_id.clone())],
                body: S3RequestBody::Bytes(body),
                ..S3Request::new(Method::POST, Some(key))
            })
            .await
            .map(|_| ())
        }
        .await;
        if uploaded.is_err() {
            // The parts already sent are dropped. The first error is the one returned.
            let _ = self
                .send(S3Request {
                    query: vec![("uploadId".to_owned(), upload_id.clone())],
                    ..S3Request::new(Method::DELETE, Some(key))
                })
                .await;
        }
        uploaded
    }

    /// Returns the `x-amz-copy-source` of an object, `/<bucket>/<key>`.
    fn copy_source(&self, key: &ObjectKey) -> String {
        format!("/{}/{}", self.bucket, uri_encode(key.as_str(), true))
    }
}

impl Backend for S3Backend {
    fn put<'a>(&'a self, key: &'a ObjectKey, body: ObjectBody) -> BackendFuture<'a, ()> {
        Box::pin(async move {
            if body.length() > self.put_size_max {
                return self.put_in_parts(key, body).await;
            }
            self.send(S3Request {
                body: S3RequestBody::Object(body),
                ..S3Request::new(Method::PUT, Some(key))
            })
            .await
            .map(|_| ())
        })
    }

    fn get<'a>(
        &'a self,
        key: &'a ObjectKey,
        range: Option<ObjectRange>,
    ) -> BackendFuture<'a, ObjectBody> {
        Box::pin(async move {
            let range = range.filter(|range| range.start > 0 || range.end.is_some());
            let mut headers = Vec::new();
            if let Some(range) = range {
                let last = match range.end {
                    Some(end) if end <= range.start => {
                        return Err(StorageRequestError::RangeInvalid {
                            key: key.as_str().to_owned(),
                        });
                    }
                    Some(end) => (end - 1).to_string(),
                    None => String::new(),
                };
                headers.push(("range", format!("bytes={}-{last}", range.start)));
            }
            let response = self
                .send(S3Request {
                    headers,
                    is_streamed_answer: true,
                    ..S3Request::new(Method::GET, Some(key))
                })
                .await?;
            if range.is_some() && response.status() != StatusCode::PARTIAL_CONTENT {
                return Err(StorageRequestError::AnswerInvalid);
            }
            let length = response
                .content_length()
                .ok_or(StorageRequestError::AnswerInvalid)?;
            Ok(ObjectBody::new(
                ResponseChunks(Box::pin(response.bytes_stream())),
                length,
            ))
        })
    }

    fn stat<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ObjectInfo> {
        Box::pin(async move {
            let response = self.send(S3Request::new(Method::HEAD, Some(key))).await?;
            let headers = response.headers();
            let size = headers
                .get(CONTENT_LENGTH)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse().ok());
            let stored_at = headers
                .get(LAST_MODIFIED)
                .and_then(|value| value.to_str().ok())
                .and_then(parse_http_date);
            match (size, stored_at) {
                (Some(size), Some(stored_at)) => Ok(ObjectInfo {
                    key: key.clone(),
                    size,
                    stored_at,
                }),
                _ => Err(StorageRequestError::AnswerInvalid),
            }
        })
    }

    fn list<'a>(
        &'a self,
        prefix: &'a str,
        position: Option<&'a ListPosition>,
    ) -> BackendFuture<'a, ObjectListPage> {
        Box::pin(async move {
            let mut query = vec![
                ("list-type".to_owned(), "2".to_owned()),
                ("max-keys".to_owned(), STORAGE_LIST_PAGE_SIZE.to_string()),
                ("prefix".to_owned(), prefix.to_owned()),
            ];
            if let Some(position) = position {
                query.push((
                    "continuation-token".to_owned(),
                    position.as_str().to_owned(),
                ));
            }
            let response = self
                .send(S3Request {
                    query,
                    ..S3Request::new(Method::GET, None)
                })
                .await?;
            parse_list_page(&response.text().await?)
        })
    }

    fn delete<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ()> {
        Box::pin(async move {
            match self.send(S3Request::new(Method::DELETE, Some(key))).await {
                Ok(_) | Err(StorageRequestError::ObjectMissing { .. }) => Ok(()),
                Err(error) => Err(error),
            }
        })
    }

    fn copy<'a>(&'a self, source: &'a ObjectKey, target: &'a ObjectKey) -> BackendFuture<'a, ()> {
        Box::pin(async move {
            let length = self.stat(source).await?.size;
            if length > self.put_size_max {
                return self.copy_in_parts(source, target, length).await;
            }
            self.send_checked(S3Request {
                headers: vec![("x-amz-copy-source", self.copy_source(source))],
                ..S3Request::new(Method::PUT, Some(target))
            })
            .await
            .map(|_| ())
        })
    }

    fn probe(&self) -> BackendFuture<'_, ()> {
        Box::pin(async move {
            self.send(S3Request::new(Method::HEAD, None))
                .await
                .map(|_| ())
        })
    }

    fn signed_address(
        &self,
        method: SignedMethod,
        key: &ObjectKey,
        lifetime: Duration,
    ) -> Result<String, StorageRequestError> {
        if lifetime < Duration::from_secs(1) || lifetime > S3_SIGNED_ADDRESS_LIFETIME_MAX {
            return Err(StorageRequestError::LifetimeInvalid);
        }
        let method = match method {
            SignedMethod::Get => "GET",
            SignedMethod::Put => "PUT",
        };
        let path = self.path_of(Some(key));
        let query = self.signer.sign_query(
            &S3SignedParts {
                method,
                host: &self.host,
                path: &path,
                query: &[],
                headers: &[],
                payload_hash: S3_UNSIGNED_PAYLOAD,
            },
            SystemTime::now(),
            lifetime,
        );
        Ok(self.url_of(&path, &query))
    }
}

/// A request to the storage.
struct S3Request<'a> {
    method: Method,
    key: Option<&'a ObjectKey>,
    /// The query's names and values, not encoded.
    query: Vec<(String, String)>,
    /// The headers besides the signature's, all of them signed.
    headers: Vec<(&'static str, String)>,
    body: S3RequestBody,
    /// Whether the answer's body is an object's, read with no total
    /// timeout.
    is_streamed_answer: bool,
}

impl<'a> S3Request<'a> {
    /// Returns a request of an object, or of the bucket for `None`, with no
    /// query, header or body.
    fn new(method: Method, key: Option<&'a ObjectKey>) -> Self {
        Self {
            method,
            key,
            query: Vec::new(),
            headers: Vec::new(),
            body: S3RequestBody::Empty,
            is_streamed_answer: false,
        }
    }
}

/// The body of a request.
enum S3RequestBody {
    Empty,
    /// A small body in memory. Its SHA-256 is signed.
    Bytes(Bytes),
    /// An object's bytes. The request is sent once, unsigned.
    Object(ObjectBody),
}

/// Returns the query of a part of a multipart upload.
fn part_query(upload_id: &str, number: u32) -> Vec<(String, String)> {
    vec![
        ("partNumber".to_owned(), number.to_string()),
        ("uploadId".to_owned(), upload_id.to_owned()),
    ]
}

/// Returns the query encoded for an address. A name without a value is
/// written alone, as `uploads`.
fn encode_query(query: &[(String, String)]) -> String {
    query
        .iter()
        .map(|(name, value)| {
            if value.is_empty() {
                uri_encode(name, false)
            } else {
                format!("{}={}", uri_encode(name, false), uri_encode(value, false))
            }
        })
        .collect::<Vec<_>>()
        .join("&")
}

/// Returns whether a status is repeated: a 5xx or a 429.
fn is_retried_status(status: StatusCode) -> bool {
    status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS
}

/// Returns the error of a failed answer. A 404 of an object with no body or
/// the code `NoSuchKey` is `ObjectMissing`, a 416 is `RangeInvalid`, and any
/// other keeps its S3 code.
async fn error_of(response: Response, key: Option<&ObjectKey>) -> StorageRequestError {
    let status = response.status();
    let reason = status.canonical_reason().unwrap_or_default().to_owned();
    let text = response.text().await.unwrap_or_default();
    let parsed = parse_error(&text);
    let key_text = || key.map(|key| key.as_str().to_owned()).unwrap_or_default();
    match (status, &parsed, key) {
        (StatusCode::NOT_FOUND, None, Some(_)) => {
            StorageRequestError::ObjectMissing { key: key_text() }
        }
        (StatusCode::NOT_FOUND, Some((code, _)), Some(_)) if code == "NoSuchKey" => {
            StorageRequestError::ObjectMissing { key: key_text() }
        }
        (StatusCode::RANGE_NOT_SATISFIABLE, _, _) => {
            StorageRequestError::RangeInvalid { key: key_text() }
        }
        _ => {
            let (code, message) = parsed.unwrap_or((reason, String::new()));
            StorageRequestError::Provider {
                status: status.as_u16(),
                code,
                message,
            }
        }
    }
}

/// The chunks of an answer's body, with the transport's error as an
/// [`io::Error`].
struct ResponseChunks(Pin<Box<dyn Stream<Item = reqwest::Result<Bytes>> + Send>>);

impl Stream for ResponseChunks {
    type Item = io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0
            .as_mut()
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
    use crate::backends::S3Provider;
    use crate::config::Secret;
    use crate::config::UnknownFields;

    const MIB: u64 = 1024 * 1024;

    fn backend(endpoint: &str, is_path_style: bool) -> S3Backend {
        S3Backend::new(
            &S3Address {
                provider: S3Provider::Generic,
                endpoint: endpoint.to_owned(),
                bucket: "gluono".to_owned(),
                region: "us-east-1".to_owned(),
                is_path_style,
                unknown_fields: UnknownFields::default(),
            },
            &S3Key {
                name: "lab".to_owned(),
                access_key_id: "gluono".to_owned(),
                secret_access_key: Secret::new("storage-key-sample-value".to_owned()),
                unknown_fields: UnknownFields::default(),
            },
        )
        .unwrap()
    }

    #[test]
    fn parts_are_large_enough_for_ten_thousand() {
        assert_eq!(part_size_for(6 * 1024 * MIB, S3_PART_SIZE_MIN), 64 * MIB);
        assert_eq!(part_size_for(12 * MIB, 5 * MIB), 5 * MIB);
        let huge = 10 * 1024 * 1024 * MIB;
        let size = part_size_for(huge, S3_PART_SIZE_MIN);
        assert!(huge.div_ceil(size) <= 10_000);
        assert_eq!(size % MIB, 0);
    }

    #[test]
    fn the_addressing_style_places_the_bucket() {
        let key = ObjectKey::parse("a b/c").unwrap();
        let path_style = backend("http://minio:9000", true);
        assert_eq!(path_style.host, "minio:9000");
        assert_eq!(path_style.path_of(Some(&key)), "/gluono/a%20b/c");
        assert_eq!(path_style.path_of(None), "/gluono");
        let virtual_hosted = backend("https://s3.eu-west-1.amazonaws.com", false);
        assert_eq!(virtual_hosted.host, "gluono.s3.eu-west-1.amazonaws.com");
        assert_eq!(virtual_hosted.path_of(Some(&key)), "/a%20b/c");
        assert_eq!(virtual_hosted.path_of(None), "/");
        assert_eq!(
            virtual_hosted.url_of("/", "uploads"),
            "https://gluono.s3.eu-west-1.amazonaws.com/?uploads"
        );
    }

    #[test]
    fn a_signed_address_names_its_lifetime_and_no_secret() {
        let storage = backend("http://minio:9000", true);
        let key = ObjectKey::parse("lab/a").unwrap();
        let address = storage
            .signed_address(SignedMethod::Put, &key, Duration::from_secs(3600))
            .unwrap();
        assert!(
            address.starts_with("http://minio:9000/gluono/lab/a?X-Amz-Algorithm="),
            "{address}"
        );
        assert!(address.contains("X-Amz-Expires=3600"), "{address}");
        assert!(!address.contains("storage-key-sample-value"));
        for lifetime in [Duration::ZERO, Duration::from_secs(7 * 86_400 + 1)] {
            let error = storage
                .signed_address(SignedMethod::Get, &key, lifetime)
                .unwrap_err();
            assert!(matches!(error, StorageRequestError::LifetimeInvalid));
        }
    }

    #[test]
    fn a_query_name_without_a_value_stands_alone() {
        let query = vec![
            ("uploads".to_owned(), String::new()),
            ("prefix".to_owned(), "a/b c".to_owned()),
        ];
        assert_eq!(encode_query(&query), "uploads&prefix=a%2Fb%20c");
    }

    #[test]
    fn no_secret_appears_in_a_debug() {
        let text = format!("{:?}", backend("http://minio:9000", true));
        assert!(!text.contains("storage-key-sample-value"), "{text}");
    }
}
