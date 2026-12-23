//! The transfers the service relays: an upload checked against its size and
//! its oid while it streams, a download or a range of it, and the check
//! git-lfs sends after an upload.

use std::fmt::Write;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll};

use bytes::Bytes;
use futures_core::Stream;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::backends::{ObjectBody, ObjectRange, Oid};
use crate::constants::S3_EMPTY_PAYLOAD_SHA256;
use crate::errors::{GitLfsRequestError, Refusal, StorageRequestError};
use crate::lfs::LfsEndpoint;

/// Writes an upload's body into the storage. The body's length is checked
/// against the size and its SHA-256 against the oid while it streams, and a
/// body that fails either fails before its last bytes reach the storage, so
/// the storage keeps nothing of it.
///
/// # Arguments
///
/// * `size` - The size the batch request named.
/// * `body` - The request's body, as chunks.
///
/// # Errors
///
/// * A [`GitLfsRequestError`] with the code `upload_length_mismatch` or
///   `upload_hash_mismatch` for a body that fails its check.
/// * A [`GitLfsRequestError`] with the storage's failure behind it when the
///   storage fails to write the object.
pub async fn relay_upload<S>(
    endpoint: &LfsEndpoint,
    oid: &Oid,
    size: u64,
    body: S,
) -> Result<(), GitLfsRequestError>
where
    S: Stream<Item = io::Result<Bytes>> + Send + 'static,
{
    if size == 0 && oid.as_str() != S3_EMPTY_PAYLOAD_SHA256 {
        return Err(Refusal::upload_hash_mismatch(oid.as_str()).into());
    }
    let verdict = Arc::new(OnceLock::new());
    let checked = CheckedUpload {
        body: Box::pin(body),
        oid: oid.clone(),
        size,
        received: 0,
        hasher: Sha256::new(),
        verdict: Arc::clone(&verdict),
    };
    let written = endpoint
        .backend()
        .put(&endpoint.object_key(oid), ObjectBody::new(checked, size))
        .await;
    if let Some(refusal) = verdict.get() {
        return Err(refusal.clone().into());
    }
    written.map_err(|error| {
        GitLfsRequestError::of_storage(endpoint.storage_name(), oid.as_str(), error)
    })
}

/// Reads an object, or the range of it a `Range` header names, from the
/// storage.
///
/// # Errors
///
/// A [`GitLfsRequestError`] with the code `object_missing` for an object the
/// storage lacks, or with the storage's failure behind it.
pub async fn relay_download(
    endpoint: &LfsEndpoint,
    oid: &Oid,
    range: Option<ObjectRange>,
) -> Result<RelayedDownload, GitLfsRequestError> {
    let failed =
        |error| GitLfsRequestError::of_storage(endpoint.storage_name(), oid.as_str(), error);
    let key = endpoint.object_key(oid);
    let size = endpoint.backend().stat(&key).await.map_err(failed)?.size;
    let Some(range) = range else {
        let body = endpoint.backend().get(&key, None).await.map_err(failed)?;
        return Ok(RelayedDownload::Whole { body, size });
    };
    let end = range.end.map_or(size, |end| end.min(size));
    if range.start >= end {
        return Ok(RelayedDownload::RangeInvalid { size });
    }
    let range = ObjectRange {
        start: range.start,
        end: Some(end),
    };
    match endpoint.backend().get(&key, Some(range)).await {
        Ok(body) => Ok(RelayedDownload::Part {
            body,
            start: range.start,
            end,
            size,
        }),
        Err(StorageRequestError::RangeInvalid { .. }) => Ok(RelayedDownload::RangeInvalid { size }),
        Err(error) => Err(failed(error)),
    }
}

/// Checks that the storage holds an object of the size git-lfs uploaded.
///
/// # Errors
///
/// * A [`GitLfsRequestError`] with the code `object_missing` for an object
///   the storage lacks, or `object_size_mismatch` for one of another size.
/// * A [`GitLfsRequestError`] with the storage's failure behind it.
pub async fn verify_object(
    endpoint: &LfsEndpoint,
    request: &LfsVerifyRequest,
) -> Result<(), GitLfsRequestError> {
    let oid = Oid::parse(&request.oid).ok_or_else(|| Refusal::oid_invalid(&request.oid))?;
    let info = endpoint
        .backend()
        .stat(&endpoint.object_key(&oid))
        .await
        .map_err(|error| {
            GitLfsRequestError::of_storage(endpoint.storage_name(), oid.as_str(), error)
        })?;
    if info.size != request.size {
        return Err(Refusal::object_size_mismatch(oid.as_str(), request.size, info.size).into());
    }
    Ok(())
}

/// The body of git-lfs's request after an upload.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LfsVerifyRequest {
    /// The object's oid.
    pub oid: String,
    /// The object's size in bytes.
    pub size: u64,
}

impl LfsVerifyRequest {
    /// Returns the request of a request body.
    ///
    /// # Errors
    ///
    /// Returns a [`Refusal`] with the code `batch_invalid` for a body that
    /// is no such request.
    pub fn parse(body: &[u8]) -> Result<Self, Refusal> {
        serde_json::from_slice(body).map_err(|_| Refusal::batch_invalid())
    }
}

/// An object read for a download.
pub enum RelayedDownload {
    /// The whole object.
    Whole {
        /// The object's bytes.
        body: ObjectBody,
        /// The object's size.
        size: u64,
    },
    /// A range of the object.
    Part {
        /// The range's bytes.
        body: ObjectBody,
        /// The range's first byte.
        start: u64,
        /// The byte after the range's last.
        end: u64,
        /// The object's size.
        size: u64,
    },
    /// The range starts at or past the object's end.
    RangeInvalid {
        /// The object's size.
        size: u64,
    },
}

/// An upload's body that fails on a length other than the size or a SHA-256
/// other than the oid. The check of the hash runs before the last chunk is
/// returned. The refusal of a failed check is set in `verdict`.
struct CheckedUpload<S> {
    body: Pin<Box<S>>,
    oid: Oid,
    size: u64,
    received: u64,
    hasher: Sha256,
    verdict: Arc<OnceLock<Refusal>>,
}

impl<S> CheckedUpload<S> {
    /// Sets the refusal and fails the stream.
    fn fail(&self, refusal: Refusal) -> Poll<Option<io::Result<Bytes>>> {
        // A second failure keeps the first refusal.
        let _ = self.verdict.set(refusal);
        Poll::Ready(Some(Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "an upload failed its check",
        ))))
    }
}

impl<S> Stream for CheckedUpload<S>
where
    S: Stream<Item = io::Result<Bytes>>,
{
    type Item = io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let chunk = match self.body.as_mut().poll_next(context) {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(chunk) => chunk,
        };
        let bytes = match chunk {
            None if self.received < self.size => {
                return self.fail(Refusal::upload_length_mismatch(
                    self.oid.as_str(),
                    self.size,
                ));
            }
            None => return Poll::Ready(None),
            Some(Err(error)) => return Poll::Ready(Some(Err(error))),
            Some(Ok(bytes)) => bytes,
        };
        self.received += bytes.len() as u64;
        if self.received > self.size {
            return self.fail(Refusal::upload_length_mismatch(
                self.oid.as_str(),
                self.size,
            ));
        }
        self.hasher.update(&bytes);
        if self.received == self.size {
            let digest = std::mem::take(&mut self.hasher).finalize();
            let mut hex = String::with_capacity(64);
            for byte in digest {
                // Writing to a String does not fail.
                let _ = write!(hex, "{byte:02x}");
            }
            if hex != self.oid.as_str() {
                return self.fail(Refusal::upload_hash_mismatch(self.oid.as_str()));
            }
        }
        Poll::Ready(Some(Ok(bytes)))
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
    use std::fs;
    use std::path::Path;

    use super::*;
    use crate::backends::{DirectoryBackend, RepositoryPrefix, sha256_hex};
    use crate::errors::RefusalCode;

    /// A stream of fixed chunks.
    struct Chunks(Vec<Bytes>);

    impl Stream for Chunks {
        type Item = io::Result<Bytes>;

        fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            if self.0.is_empty() {
                Poll::Ready(None)
            } else {
                Poll::Ready(Some(Ok(self.0.remove(0))))
            }
        }
    }

    fn chunks_of(data: &[u8], size: usize) -> Chunks {
        Chunks(data.chunks(size).map(Bytes::copy_from_slice).collect())
    }

    fn endpoint(root: &Path) -> LfsEndpoint {
        LfsEndpoint::new(
            "lab-nas",
            RepositoryPrefix::new("sample-account", "atlas-assets").unwrap(),
            Arc::new(DirectoryBackend::new(root)),
            47321,
        )
    }

    /// Returns every file under a directory.
    fn files_under(root: &Path) -> Vec<String> {
        let mut found = Vec::new();
        let mut pending = vec![root.to_path_buf()];
        while let Some(directory) = pending.pop() {
            for entry in fs::read_dir(directory).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    found.push(path.display().to_string());
                }
            }
        }
        found
    }

    #[tokio::test]
    async fn an_upload_of_its_size_and_hash_is_stored() {
        let scratch = tempfile::tempdir().unwrap();
        let data: Vec<u8> = (0..700_000_u32).map(|n| (n % 251) as u8).collect();
        let oid = Oid::parse(&sha256_hex(&data)).unwrap();
        let endpoint = endpoint(scratch.path());
        relay_upload(&endpoint, &oid, data.len() as u64, chunks_of(&data, 65_536))
            .await
            .unwrap();
        let key = endpoint.object_key(&oid);
        let stored = fs::read(scratch.path().join(key.as_str())).unwrap();
        assert_eq!(stored, data);
    }

    #[tokio::test]
    async fn an_upload_that_fails_its_check_leaves_nothing() {
        let data = b"the bytes of an object".to_vec();
        let oid = Oid::parse(&sha256_hex(&data)).unwrap();
        let other = Oid::parse(&sha256_hex(b"other")).unwrap();
        let size = data.len() as u64;
        for (oid, size, body, code) in [
            (&other, size, data.clone(), RefusalCode::UploadHashMismatch),
            (
                &oid,
                size + 1,
                data.clone(),
                RefusalCode::UploadLengthMismatch,
            ),
            (
                &oid,
                size - 1,
                data.clone(),
                RefusalCode::UploadLengthMismatch,
            ),
            (
                &oid,
                size,
                data[..5].to_vec(),
                RefusalCode::UploadLengthMismatch,
            ),
        ] {
            let scratch = tempfile::tempdir().unwrap();
            let endpoint = endpoint(scratch.path());
            let error = relay_upload(&endpoint, oid, size, chunks_of(&body, 4))
                .await
                .unwrap_err();
            assert_eq!(error.refusal.code(), code);
            assert_eq!(files_under(scratch.path()), Vec::<String>::new());
        }
    }

    #[tokio::test]
    async fn an_empty_upload_needs_the_oid_of_no_bytes() {
        let scratch = tempfile::tempdir().unwrap();
        let endpoint = endpoint(scratch.path());
        let wrong = Oid::parse(&sha256_hex(b"x")).unwrap();
        let error = relay_upload(&endpoint, &wrong, 0, Chunks(Vec::new()))
            .await
            .unwrap_err();
        assert_eq!(error.refusal.code(), RefusalCode::UploadHashMismatch);
        let empty = Oid::parse(S3_EMPTY_PAYLOAD_SHA256).unwrap();
        relay_upload(&endpoint, &empty, 0, Chunks(Vec::new()))
            .await
            .unwrap();
    }

    async fn collect(mut body: ObjectBody) -> Vec<u8> {
        let mut bytes = Vec::new();
        while let Some(chunk) = body.next_chunk().await {
            bytes.extend_from_slice(&chunk.unwrap());
        }
        bytes
    }

    #[tokio::test]
    async fn a_download_reads_the_object_or_its_range() {
        let scratch = tempfile::tempdir().unwrap();
        let data: Vec<u8> = (0..100_u8).collect();
        let oid = Oid::parse(&sha256_hex(&data)).unwrap();
        let endpoint = endpoint(scratch.path());
        relay_upload(&endpoint, &oid, 100, chunks_of(&data, 30))
            .await
            .unwrap();
        match relay_download(&endpoint, &oid, None).await.unwrap() {
            RelayedDownload::Whole { body, size } => {
                assert_eq!(size, 100);
                assert_eq!(collect(body).await, data);
            }
            _ => panic!("not whole"),
        }
        let range = ObjectRange {
            start: 40,
            end: None,
        };
        match relay_download(&endpoint, &oid, Some(range)).await.unwrap() {
            RelayedDownload::Part {
                body,
                start,
                end,
                size,
            } => {
                assert_eq!((start, end, size), (40, 100, 100));
                assert_eq!(collect(body).await, data[40..]);
            }
            _ => panic!("not a part"),
        }
        let past = ObjectRange {
            start: 100,
            end: None,
        };
        assert!(matches!(
            relay_download(&endpoint, &oid, Some(past)).await.unwrap(),
            RelayedDownload::RangeInvalid { size: 100 }
        ));
    }

    #[tokio::test]
    async fn a_missing_object_is_refused_by_its_oid() {
        let scratch = tempfile::tempdir().unwrap();
        let endpoint = endpoint(scratch.path());
        let oid = Oid::parse(&sha256_hex(b"absent")).unwrap();
        let error = match relay_download(&endpoint, &oid, None).await {
            Err(error) => error,
            Ok(_) => panic!("downloaded"),
        };
        assert_eq!(error.refusal.code(), RefusalCode::ObjectMissing);
        let verify = LfsVerifyRequest {
            oid: oid.as_str().to_owned(),
            size: 6,
        };
        let error = verify_object(&endpoint, &verify).await.unwrap_err();
        assert_eq!(error.refusal.code(), RefusalCode::ObjectMissing);
    }

    #[tokio::test]
    async fn a_verify_compares_the_stored_size() {
        let scratch = tempfile::tempdir().unwrap();
        let endpoint = endpoint(scratch.path());
        let data = b"twelve bytes".to_vec();
        let oid = Oid::parse(&sha256_hex(&data)).unwrap();
        relay_upload(&endpoint, &oid, 12, chunks_of(&data, 5))
            .await
            .unwrap();
        let mut request = LfsVerifyRequest {
            oid: oid.as_str().to_owned(),
            size: 12,
        };
        verify_object(&endpoint, &request).await.unwrap();
        request.size = 13;
        let error = verify_object(&endpoint, &request).await.unwrap_err();
        assert_eq!(error.refusal.code(), RefusalCode::ObjectSizeMismatch);
    }
}
