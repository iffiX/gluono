//! git-lfs's Batch API: the request, the answer, and the actions the service
//! gives each object of a storage's prefix. git-lfs sends a transfer to a
//! storage that signs addresses, and the service relays every other one. A
//! download of an object missing at its key and present in the trash moves
//! it back first.

use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;

use crate::backends::{
    Backend, ObjectInfo, ObjectKey, Oid, RepositoryPrefix, SignedMethod, object_key,
};
use crate::config::Secret;
use crate::constants::{
    LFS_ACTION_LIFETIME, LFS_BATCH_STAT_CONCURRENCY, LFS_HASH_ALGO, LFS_OBJECTS_NAME,
    LFS_STORAGE_PATH_PREFIX, LFS_TRANSFER_BASIC, LFS_VERIFY_NAME, S3_PUT_SIZE_MAX, SERVICE_HOST,
};
use crate::errors::{GitLfsRequestError, ObjectMoveError, Refusal, StorageRequestError};
use crate::lfs::{LfsObjectMove, LfsTrash};

/// Runs the task of each index, at most `LFS_BATCH_STAT_CONCURRENCY` at
/// once, and returns each task's output in the place of its index. An index
/// without a task, or whose task stopped, has none.
///
/// # Arguments
///
/// * `count` - The number of places.
/// * `tasks` - Each task with its index, below `count`.
async fn run_at_once<T, F>(count: usize, tasks: impl Iterator<Item = (usize, F)>) -> Vec<Option<T>>
where
    T: Send + 'static,
    F: Future<Output = T> + Send + 'static,
{
    let mut results: Vec<Option<T>> = (0..count).map(|_| None).collect();
    let mut pending = tasks;
    let mut running = JoinSet::new();
    loop {
        while running.len() < LFS_BATCH_STAT_CONCURRENCY {
            let Some((index, task)) = pending.next() else {
                break;
            };
            running.spawn(async move { (index, task.await) });
        }
        let Some(joined) = running.join_next().await else {
            break;
        };
        if let Ok((index, output)) = joined
            && let Some(slot) = results.get_mut(index)
        {
            *slot = Some(output);
        }
    }
    results
}

/// A storage's prefix as git-lfs reaches it through the service.
pub struct LfsEndpoint {
    storage_name: String,
    prefix: RepositoryPrefix,
    backend: Arc<dyn Backend>,
    service_address: String,
}

impl LfsEndpoint {
    /// Returns the endpoint of a storage's prefix.
    ///
    /// # Arguments
    ///
    /// * `service_port` - The port the service listens on. The addresses of
    ///   the transfers the service relays name it.
    pub fn new(
        storage_name: &str,
        prefix: RepositoryPrefix,
        backend: Arc<dyn Backend>,
        service_port: u16,
    ) -> Self {
        let service_address = format!(
            "http://{SERVICE_HOST}:{service_port}{LFS_STORAGE_PATH_PREFIX}{storage_name}/{}",
            prefix.as_str()
        );
        Self {
            storage_name: storage_name.to_owned(),
            prefix,
            backend,
            service_address,
        }
    }

    /// Returns the storage's name.
    pub fn storage_name(&self) -> &str {
        &self.storage_name
    }

    /// Returns the storage's backend.
    pub fn backend(&self) -> &dyn Backend {
        self.backend.as_ref()
    }

    /// Returns the key of an object of the prefix.
    pub fn object_key(&self, oid: &Oid) -> ObjectKey {
        object_key(&self.prefix, oid)
    }

    /// Returns the answer to a batch request: for each object, its actions
    /// or its error. An upload of an object the storage holds with the same
    /// size has no action.
    ///
    /// # Arguments
    ///
    /// * `authorization` - The request's `Authorization`. Each action whose
    ///   address is the service's sends it.
    /// * `describe` - Words a refusal of one object for git-lfs to print.
    ///
    /// # Errors
    ///
    /// * A [`GitLfsRequestError`] with the code `transfer_unsupported` or
    ///   `hash_algo_unsupported` for a request this service cannot serve.
    /// * A [`GitLfsRequestError`] with the storage's failure behind it when
    ///   the storage fails to stat an object for another reason than its
    ///   absence, or fails to sign an address.
    pub async fn answer_batch(
        &self,
        request: &LfsBatchRequest,
        authorization: &Secret,
        describe: &(dyn Fn(&Refusal) -> String + Sync),
    ) -> Result<LfsBatchResponse, GitLfsRequestError> {
        if let Some(transfers) = &request.transfers
            && !transfers.iter().any(|name| name == LFS_TRANSFER_BASIC)
        {
            return Err(Refusal::transfer_unsupported(&transfers.join(", ")).into());
        }
        if let Some(hash_algo) = &request.hash_algo
            && hash_algo != LFS_HASH_ALGO
        {
            return Err(Refusal::hash_algo_unsupported(hash_algo).into());
        }
        let oids: Vec<Option<Oid>> = request
            .objects
            .iter()
            .map(|object| Oid::parse(&object.oid))
            .collect();
        let mut stats = self.stat_all(&oids).await;
        let taken_back = match request.operation {
            LfsOperation::Download => self.take_back_missing(&oids, &mut stats).await,
            LfsOperation::Upload => Vec::new(),
        };
        let mut objects = Vec::with_capacity(request.objects.len());
        for ((object, oid), stat) in request.objects.iter().zip(&oids).zip(stats) {
            let answer = match (oid, stat) {
                (Some(oid), Some(stat)) => {
                    self.answer_object(request.operation, object, oid, stat, authorization)?
                }
                _ => LfsObjectAnswer::Error(Refusal::oid_invalid(&object.oid), 422),
            };
            objects.push(LfsObjectResponse::new(object, answer, describe));
        }
        Ok(LfsBatchResponse {
            transfer: LFS_TRANSFER_BASIC,
            objects,
            hash_algo: LFS_HASH_ALGO,
            taken_back,
        })
    }

    /// Moves each object a download asks for that is missing at its key
    /// back out of the trash, when the trash holds it, and stats it again,
    /// at most `LFS_BATCH_STAT_CONCURRENCY` objects at once. Returns the
    /// oids this batch moved back, in the request's order.
    async fn take_back_missing(
        &self,
        oids: &[Option<Oid>],
        stats: &mut [Option<Result<ObjectInfo, StorageRequestError>>],
    ) -> Vec<Oid> {
        let tasks = oids
            .iter()
            .zip(stats.iter())
            .enumerate()
            .filter_map(|(index, (oid, stat))| {
                let (Some(oid), Some(Err(StorageRequestError::ObjectMissing { .. }))) =
                    (oid, stat.as_ref())
                else {
                    return None;
                };
                let backend = Arc::clone(&self.backend);
                let (prefix, oid) = (self.prefix.clone(), oid.clone());
                Some((index, async move {
                    let moved = LfsTrash::new(backend.as_ref()).restore(&prefix, &oid).await;
                    let stat = match moved {
                        Ok(_) => Some(backend.stat(&object_key(&prefix, &oid)).await),
                        Err(_) => None,
                    };
                    (moved, stat)
                }))
            });
        let outcomes = run_at_once(oids.len(), tasks).await;
        let mut taken_back = Vec::new();
        for ((oid, stat), outcome) in oids.iter().zip(stats.iter_mut()).zip(outcomes) {
            let Some(oid) = oid else {
                continue;
            };
            let Some(outcome) = outcome else {
                // A missing object without an outcome had its take-back task fail.
                if let Some(Err(StorageRequestError::ObjectMissing { .. })) = stat {
                    *stat = Some(Err(StorageRequestError::Io(std::io::Error::other(
                        "a take-back of the storage stopped",
                    ))));
                }
                continue;
            };
            match outcome {
                (Ok(moved), Some(after)) => {
                    if matches!(moved, LfsObjectMove::Moved { .. }) {
                        taken_back.push(oid.clone());
                    }
                    *stat = Some(after);
                }
                (Err(ObjectMoveError::Request { source, .. }), _) => *stat = Some(Err(source)),
                (Err(ObjectMoveError::CopyMismatch { .. }), _) => {
                    *stat = Some(Err(StorageRequestError::AnswerInvalid));
                }
                (Ok(_) | Err(ObjectMoveError::Refused(_)), _) => {}
            }
        }
        taken_back
    }

    /// Returns the address of an object the service relays.
    ///
    /// # Arguments
    ///
    /// * `size` - The size of an upload, which its address names, or `None`
    ///   for a download.
    fn service_object_address(&self, oid: &Oid, size: Option<u64>) -> String {
        match size {
            Some(size) => format!(
                "{}/objects/{}?size={size}",
                self.service_address,
                oid.as_str()
            ),
            None => format!("{}/objects/{}", self.service_address, oid.as_str()),
        }
    }

    /// Stats every object with a valid oid, at most
    /// `LFS_BATCH_STAT_CONCURRENCY` at once. Each result is in the place of
    /// its oid, and an invalid oid has none.
    async fn stat_all(
        &self,
        oids: &[Option<Oid>],
    ) -> Vec<Option<Result<ObjectInfo, StorageRequestError>>> {
        let tasks = oids.iter().enumerate().filter_map(|(index, oid)| {
            let key = self.object_key(oid.as_ref()?);
            let backend = Arc::clone(&self.backend);
            Some((index, async move { backend.stat(&key).await }))
        });
        let mut results = run_at_once(oids.len(), tasks).await;
        // A valid oid without a result had its stat task fail.
        for (slot, oid) in results.iter_mut().zip(oids) {
            if slot.is_none() && oid.is_some() {
                *slot = Some(Err(StorageRequestError::Io(std::io::Error::other(
                    "a stat of the storage stopped",
                ))));
            }
        }
        results
    }

    /// Returns the actions or the error of one object.
    fn answer_object(
        &self,
        operation: LfsOperation,
        object: &LfsObjectRequest,
        oid: &Oid,
        stat: Result<ObjectInfo, StorageRequestError>,
        authorization: &Secret,
    ) -> Result<LfsObjectAnswer, GitLfsRequestError> {
        let is_stored = match stat {
            Ok(info) => info.size == object.size || operation == LfsOperation::Download,
            Err(StorageRequestError::ObjectMissing { .. }) => false,
            Err(error) => {
                return Err(GitLfsRequestError::of_storage(
                    &self.storage_name,
                    oid.as_str(),
                    error,
                ));
            }
        };
        let service_action = |href: String| LfsAction {
            href,
            header: BTreeMap::from([(
                "Authorization".to_owned(),
                authorization.expose().to_owned(),
            )]),
            expires_in: LFS_ACTION_LIFETIME.as_secs(),
        };
        let actions = match (operation, is_stored) {
            (LfsOperation::Download, false) => {
                return Ok(LfsObjectAnswer::Error(
                    Refusal::object_missing(&self.storage_name, oid.as_str()),
                    404,
                ));
            }
            (LfsOperation::Download, true) => LfsActions {
                download: Some(match self.signed_action(SignedMethod::Get, oid)? {
                    Some(action) => action,
                    None => service_action(self.service_object_address(oid, None)),
                }),
                upload: None,
                verify: None,
            },
            (LfsOperation::Upload, true) => return Ok(LfsObjectAnswer::Stored),
            (LfsOperation::Upload, false) => {
                let signed = if object.size <= S3_PUT_SIZE_MAX {
                    self.signed_action(SignedMethod::Put, oid)?
                } else {
                    None
                };
                LfsActions {
                    download: None,
                    upload: Some(match signed {
                        Some(action) => action,
                        None => service_action(self.service_object_address(oid, Some(object.size))),
                    }),
                    verify: Some(service_action(format!(
                        "{}/{LFS_OBJECTS_NAME}/{LFS_VERIFY_NAME}",
                        self.service_address
                    ))),
                }
            }
        };
        Ok(LfsObjectAnswer::Actions(actions))
    }

    /// Returns the action of a signed address, or `None` for a storage that
    /// signs no address.
    fn signed_action(
        &self,
        method: SignedMethod,
        oid: &Oid,
    ) -> Result<Option<LfsAction>, GitLfsRequestError> {
        match self
            .backend
            .signed_address(method, &self.object_key(oid), LFS_ACTION_LIFETIME)
        {
            Ok(href) => Ok(Some(LfsAction {
                href,
                header: BTreeMap::new(),
                expires_in: LFS_ACTION_LIFETIME.as_secs(),
            })),
            Err(StorageRequestError::SigningUnsupported) => Ok(None),
            Err(error) => Err(GitLfsRequestError::of_storage(
                &self.storage_name,
                oid.as_str(),
                error,
            )),
        }
    }
}

/// A batch request of git-lfs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LfsBatchRequest {
    /// Whether the objects are downloaded or uploaded.
    pub operation: LfsOperation,
    /// The transfer adapters git-lfs offers, `basic` when absent.
    #[serde(default)]
    pub transfers: Option<Vec<String>>,
    /// The objects.
    pub objects: Vec<LfsObjectRequest>,
    /// The hash algorithm that names the objects, `sha256` when absent.
    #[serde(default)]
    pub hash_algo: Option<String>,
}

impl LfsBatchRequest {
    /// Returns the batch request of a request body.
    ///
    /// # Errors
    ///
    /// Returns a [`Refusal`] with the code `batch_invalid` for a body that
    /// is no batch request.
    pub fn parse(body: &[u8]) -> Result<Self, Refusal> {
        serde_json::from_slice(body).map_err(|_| Refusal::batch_invalid())
    }
}

/// The operation of a batch request on its objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LfsOperation {
    /// The objects are fetched.
    Download,
    /// The objects are pushed.
    Upload,
}

/// An object of a batch request.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LfsObjectRequest {
    /// The object's oid as git-lfs sent it, checked by the answer.
    pub oid: String,
    /// The object's size in bytes.
    pub size: u64,
}

/// The answer to a batch request.
#[derive(Debug, Serialize)]
pub struct LfsBatchResponse {
    /// The transfer adapter, `basic`.
    pub transfer: &'static str,
    /// Each object's answer, in the request's order.
    pub objects: Vec<LfsObjectResponse>,
    /// The hash algorithm, `sha256`.
    pub hash_algo: &'static str,
    /// The objects of a download this batch moved back out of the trash.
    /// It is not part of the answer git-lfs reads.
    #[serde(skip)]
    pub taken_back: Vec<Oid>,
}

/// The answer for one object of a batch.
#[derive(Debug, Serialize)]
pub struct LfsObjectResponse {
    /// The object's oid as the request named it.
    pub oid: String,
    /// The object's size as the request named it.
    pub size: u64,
    /// Whether the actions need no credential of git's: their addresses
    /// are signed, or their `header` has the `Authorization`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authenticated: Option<bool>,
    /// The object's actions. An upload of an object the storage holds has
    /// none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actions: Option<LfsActions>,
    /// The object's error, for an object with no action.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<LfsObjectError>,
}

impl LfsObjectResponse {
    /// Returns the answer for one object.
    fn new(
        object: &LfsObjectRequest,
        answer: LfsObjectAnswer,
        describe: &(dyn Fn(&Refusal) -> String + Sync),
    ) -> Self {
        let (authenticated, actions, error) = match answer {
            LfsObjectAnswer::Actions(actions) => (Some(true), Some(actions), None),
            LfsObjectAnswer::Stored => (None, None, None),
            LfsObjectAnswer::Error(refusal, code) => (
                None,
                None,
                Some(LfsObjectError {
                    code,
                    message: describe(&refusal),
                }),
            ),
        };
        Self {
            oid: object.oid.clone(),
            size: object.size,
            authenticated,
            actions,
            error,
        }
    }
}

/// The actions of one object.
#[derive(Debug, Serialize)]
pub struct LfsActions {
    /// How to fetch the object.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download: Option<LfsAction>,
    /// How to push the object.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upload: Option<LfsAction>,
    /// The check git-lfs sends after a push.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verify: Option<LfsAction>,
}

/// One request git-lfs sends: its address, its headers and its lifetime.
/// A signed address and the `Authorization` are credentials, and its
/// `Debug` masks both.
#[derive(Serialize)]
pub struct LfsAction {
    /// The address.
    pub href: String,
    /// The headers git-lfs sends with the request, by name.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub header: BTreeMap<String, String>,
    /// The seconds the action stays valid.
    pub expires_in: u64,
}

impl fmt::Debug for LfsAction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let address = self.href.split('?').next().unwrap_or_default();
        formatter
            .debug_struct("LfsAction")
            .field("href", &format_args!("{address}?***"))
            .field("header", &self.header.keys().collect::<Vec<_>>())
            .field("expires_in", &self.expires_in)
            .finish()
    }
}

/// The error of one object of a batch.
#[derive(Debug, Serialize)]
pub struct LfsObjectError {
    /// The HTTP status of the error: 404 for a missing object, 422 for an
    /// invalid oid.
    pub code: u16,
    /// The words git-lfs prints.
    pub message: String,
}

/// The outcome of one object before it is worded.
enum LfsObjectAnswer {
    Actions(LfsActions),
    Stored,
    Error(Refusal, u16),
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
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, SystemTime};

    use super::*;
    use crate::backends::{
        BackendFuture, DirectoryBackend, ListPosition, ObjectBody, ObjectListPage, ObjectRange,
    };
    use crate::errors::RefusalCode;

    const KEY: &str = "Basic Z2x1b25vOmtleQ==";
    const OID_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const OID_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    /// What the fake storage does.
    #[derive(Clone, Copy, PartialEq)]
    enum FakeMode {
        Answer,
        Unreachable,
        Refuse,
    }

    /// A storage in memory: object sizes by key, signed addresses when it
    /// signs, and the keys of the stats it served.
    struct FakeBackend {
        sizes: HashMap<String, u64>,
        is_signing: bool,
        mode: FakeMode,
        stats: Mutex<Vec<String>>,
    }

    impl Backend for FakeBackend {
        fn put<'a>(&'a self, _: &'a ObjectKey, _: ObjectBody) -> BackendFuture<'a, ()> {
            Box::pin(async { Ok(()) })
        }

        fn get<'a>(
            &'a self,
            _: &'a ObjectKey,
            _: Option<ObjectRange>,
        ) -> BackendFuture<'a, ObjectBody> {
            Box::pin(async { Err(StorageRequestError::AnswerInvalid) })
        }

        fn stat<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ObjectInfo> {
            self.stats.lock().unwrap().push(key.as_str().to_owned());
            Box::pin(async move {
                match self.mode {
                    FakeMode::Unreachable => Err(StorageRequestError::Io(std::io::Error::other(
                        "connection refused",
                    ))),
                    FakeMode::Refuse => Err(StorageRequestError::Provider {
                        status: 403,
                        code: "AccessDenied".to_owned(),
                        message: String::new(),
                    }),
                    FakeMode::Answer => match self.sizes.get(key.as_str()) {
                        Some(size) => Ok(ObjectInfo {
                            key: key.clone(),
                            size: *size,
                            stored_at: SystemTime::now(),
                        }),
                        None => Err(StorageRequestError::ObjectMissing {
                            key: key.as_str().to_owned(),
                        }),
                    },
                }
            })
        }

        fn list<'a>(
            &'a self,
            _: &'a str,
            _: Option<&'a ListPosition>,
        ) -> BackendFuture<'a, ObjectListPage> {
            Box::pin(async { Err(StorageRequestError::AnswerInvalid) })
        }

        fn delete<'a>(&'a self, _: &'a ObjectKey) -> BackendFuture<'a, ()> {
            Box::pin(async { Ok(()) })
        }

        fn copy<'a>(&'a self, _: &'a ObjectKey, _: &'a ObjectKey) -> BackendFuture<'a, ()> {
            Box::pin(async { Ok(()) })
        }

        fn probe(&self) -> BackendFuture<'_, ()> {
            Box::pin(async { Ok(()) })
        }

        fn signed_address(
            &self,
            method: SignedMethod,
            key: &ObjectKey,
            lifetime: Duration,
        ) -> Result<String, StorageRequestError> {
            if !self.is_signing {
                return Err(StorageRequestError::SigningUnsupported);
            }
            Ok(format!(
                "https://bucket.example/{}?method={method:?}&expires={}&signature=sig",
                key.as_str(),
                lifetime.as_secs()
            ))
        }
    }

    fn endpoint(stored: &[(&str, u64)], is_signing: bool, mode: FakeMode) -> LfsEndpoint {
        endpoint_and_backend(stored, is_signing, mode).0
    }

    fn endpoint_and_backend(
        stored: &[(&str, u64)],
        is_signing: bool,
        mode: FakeMode,
    ) -> (LfsEndpoint, Arc<FakeBackend>) {
        let prefix = RepositoryPrefix::new("sample-account", "atlas-assets").unwrap();
        let sizes = stored
            .iter()
            .map(|(oid, size)| {
                (
                    object_key(&prefix, &Oid::parse(oid).unwrap())
                        .as_str()
                        .to_owned(),
                    *size,
                )
            })
            .collect();
        let backend = Arc::new(FakeBackend {
            sizes,
            is_signing,
            mode,
            stats: Mutex::new(Vec::new()),
        });
        let endpoint = LfsEndpoint::new("lab-nas", prefix, Arc::clone(&backend) as _, 23245);
        (endpoint, backend)
    }

    fn request(operation: &str, objects: &[(&str, u64)]) -> LfsBatchRequest {
        let objects: Vec<serde_json::Value> = objects
            .iter()
            .map(|(oid, size)| serde_json::json!({ "oid": oid, "size": size }))
            .collect();
        LfsBatchRequest::parse(
            serde_json::json!({
                "operation": operation,
                "transfers": ["basic"],
                "ref": { "name": "refs/heads/main" },
                "objects": objects,
                "hash_algo": "sha256",
            })
            .to_string()
            .as_bytes(),
        )
        .unwrap()
    }

    fn describe(refusal: &Refusal) -> String {
        format!("words for {}", refusal.code().as_str())
    }

    async fn answer(endpoint: &LfsEndpoint, request: &LfsBatchRequest) -> serde_json::Value {
        let answer = endpoint
            .answer_batch(request, &Secret::new(KEY.to_owned()), &describe)
            .await
            .unwrap();
        serde_json::to_value(&answer).unwrap()
    }

    #[tokio::test]
    async fn a_relayed_upload_has_the_authorization_its_size_and_a_verify() {
        let endpoint = endpoint(&[], false, FakeMode::Answer);
        let answer = answer(&endpoint, &request("upload", &[(OID_A, 5)])).await;
        let base = "http://127.0.0.1:23245/s/lab-nas/sample-account/atlas-assets";
        assert_eq!(
            answer,
            serde_json::json!({
                "transfer": "basic",
                "hash_algo": "sha256",
                "objects": [{
                    "oid": OID_A, "size": 5, "authenticated": true,
                    "actions": {
                        "upload": {
                            "href": format!("{base}/objects/{OID_A}?size=5"),
                            "header": { "Authorization": KEY },
                            "expires_in": 3600,
                        },
                        "verify": {
                            "href": format!("{base}/objects/verify"),
                            "header": { "Authorization": KEY },
                            "expires_in": 3600,
                        },
                    },
                }],
            })
        );
    }

    #[tokio::test]
    async fn a_relayed_download_has_the_authorization() {
        let endpoint = endpoint(&[(OID_A, 5)], false, FakeMode::Answer);
        let answer = answer(&endpoint, &request("download", &[(OID_A, 5)])).await;
        let download = &answer["objects"][0]["actions"]["download"];
        assert_eq!(
            download["href"],
            format!("http://127.0.0.1:23245/s/lab-nas/sample-account/atlas-assets/objects/{OID_A}")
        );
        assert_eq!(download["header"]["Authorization"], KEY);
        assert_eq!(download["expires_in"], 3600);
    }

    #[tokio::test]
    async fn a_signing_storage_gets_signed_addresses_and_the_service_verifies() {
        let endpoint = endpoint(&[(OID_B, 9)], true, FakeMode::Answer);
        let up = answer(&endpoint, &request("upload", &[(OID_A, 5)])).await;
        let upload = &up["objects"][0]["actions"]["upload"];
        assert!(
            upload["href"]
                .as_str()
                .unwrap()
                .starts_with("https://bucket.example/sample-account/atlas-assets/aa/aa/"),
            "{upload}"
        );
        assert!(upload["href"].as_str().unwrap().contains("method=Put"));
        assert!(upload["href"].as_str().unwrap().contains("expires=3600"));
        assert!(upload.get("header").is_none(), "{upload}");
        assert_eq!(upload["expires_in"], 3600);
        let verify = &up["objects"][0]["actions"]["verify"];
        assert_eq!(verify["header"]["Authorization"], KEY);
        let down = answer(&endpoint, &request("download", &[(OID_B, 9)])).await;
        let download = &down["objects"][0]["actions"]["download"];
        assert!(download["href"].as_str().unwrap().contains("method=Get"));
        assert!(download.get("header").is_none());
    }

    #[tokio::test]
    async fn an_object_over_one_signed_put_goes_through_the_service() {
        let endpoint = endpoint(&[], true, FakeMode::Answer);
        let size = S3_PUT_SIZE_MAX + 1;
        let answer = answer(&endpoint, &request("upload", &[(OID_A, size)])).await;
        let upload = &answer["objects"][0]["actions"]["upload"];
        assert!(
            upload["href"]
                .as_str()
                .unwrap()
                .starts_with("http://127.0.0.1:23245/s/lab-nas/"),
            "{upload}"
        );
        assert!(
            upload["href"]
                .as_str()
                .unwrap()
                .ends_with(&format!("?size={size}"))
        );
        assert_eq!(upload["header"]["Authorization"], KEY);
    }

    #[tokio::test]
    async fn a_stored_object_has_no_upload_and_a_missing_one_its_own_404() {
        let endpoint = endpoint(&[(OID_A, 5)], false, FakeMode::Answer);
        let up = answer(&endpoint, &request("upload", &[(OID_A, 5)])).await;
        assert_eq!(
            up["objects"][0],
            serde_json::json!({ "oid": OID_A, "size": 5 })
        );
        let down = answer(&endpoint, &request("download", &[(OID_A, 5), (OID_B, 7)])).await;
        assert!(down["objects"][0]["actions"]["download"].is_object());
        assert_eq!(
            down["objects"][1],
            serde_json::json!({
                "oid": OID_B, "size": 7,
                "error": { "code": 404, "message": "words for object_missing" },
            })
        );
    }

    #[tokio::test]
    async fn a_download_of_stored_objects_asks_the_trash_nothing() {
        let (endpoint, backend) =
            endpoint_and_backend(&[(OID_A, 5), (OID_B, 9)], false, FakeMode::Answer);
        let down = answer(&endpoint, &request("download", &[(OID_A, 5), (OID_B, 9)])).await;
        assert!(
            down["objects"][1]["actions"]["download"].is_object(),
            "{down}"
        );
        let stats = backend.stats.lock().unwrap().clone();
        assert_eq!(stats.len(), 2, "{stats:?}");
        assert!(
            !stats.iter().any(|key| key.starts_with("_gluono/")),
            "{stats:?}"
        );
    }

    #[tokio::test]
    async fn a_download_of_an_object_in_neither_place_looks_in_the_trash_once() {
        let (endpoint, backend) = endpoint_and_backend(&[], false, FakeMode::Answer);
        let down = answer(&endpoint, &request("download", &[(OID_A, 5)])).await;
        assert_eq!(down["objects"][0]["error"]["code"], 404, "{down}");
        let trash = format!("_gluono/trash/sample-account/atlas-assets/{OID_A}");
        let stats = backend.stats.lock().unwrap().clone();
        assert_eq!(
            stats.iter().filter(|key| **key == trash).count(),
            1,
            "{stats:?}"
        );
        let (endpoint, backend) = endpoint_and_backend(&[], false, FakeMode::Answer);
        let up = answer(&endpoint, &request("upload", &[(OID_A, 5)])).await;
        assert!(up["objects"][0]["actions"]["upload"].is_object(), "{up}");
        assert_eq!(backend.stats.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_stored_object_of_another_size_is_uploaded_again() {
        let endpoint = endpoint(&[(OID_A, 4)], false, FakeMode::Answer);
        let up = answer(&endpoint, &request("upload", &[(OID_A, 5)])).await;
        assert!(up["objects"][0]["actions"]["upload"].is_object(), "{up}");
    }

    #[tokio::test]
    async fn an_invalid_oid_is_its_own_422_and_is_not_statted() {
        let endpoint = endpoint(&[], false, FakeMode::Answer);
        for oid in ["../../etc/passwd", &OID_A.to_uppercase(), &OID_A[..63]] {
            let answer = answer(&endpoint, &request("upload", &[(oid, 5), (OID_B, 1)])).await;
            assert_eq!(answer["objects"][0]["error"]["code"], 422, "{answer}");
            assert_eq!(
                answer["objects"][0]["error"]["message"],
                "words for oid_invalid"
            );
            assert!(answer["objects"][1]["actions"].is_object());
        }
    }

    #[tokio::test]
    async fn a_storage_failure_fails_the_whole_batch_by_its_kind() {
        for (mode, code) in [
            (FakeMode::Unreachable, RefusalCode::StorageUnreachable),
            (FakeMode::Refuse, RefusalCode::StorageRefused),
        ] {
            let endpoint = endpoint(&[], false, mode);
            let error = endpoint
                .answer_batch(
                    &request("download", &[(OID_A, 5)]),
                    &Secret::new(KEY.to_owned()),
                    &describe,
                )
                .await
                .unwrap_err();
            assert_eq!(error.refusal.code(), code);
            assert!(error.cause.is_some());
        }
    }

    #[tokio::test]
    async fn another_transfer_or_hash_is_refused() {
        let endpoint = endpoint(&[], false, FakeMode::Answer);
        let mut ssh = request("upload", &[(OID_A, 5)]);
        ssh.transfers = Some(vec!["ssh".to_owned(), "tus".to_owned()]);
        let mut sha512 = request("upload", &[(OID_A, 5)]);
        sha512.hash_algo = Some("sha512".to_owned());
        for (request, code) in [
            (ssh, RefusalCode::TransferUnsupported),
            (sha512, RefusalCode::HashAlgoUnsupported),
        ] {
            let error = endpoint
                .answer_batch(&request, &Secret::new(KEY.to_owned()), &describe)
                .await
                .unwrap_err();
            assert_eq!(error.refusal.code(), code);
        }
    }

    #[test]
    fn a_body_that_is_no_batch_is_refused() {
        for body in [
            &b"{}"[..],
            b"not json",
            br#"{"operation": "delete", "objects": []}"#,
            br#"{"operation": "upload", "objects": [{"oid": "a", "size": -1}]}"#,
        ] {
            assert_eq!(
                LfsBatchRequest::parse(body).unwrap_err().code(),
                RefusalCode::BatchInvalid
            );
        }
        let minimal = LfsBatchRequest::parse(br#"{"operation": "download", "objects": []}"#);
        assert_eq!(minimal.unwrap().transfers, None);
    }

    #[tokio::test]
    async fn a_large_batch_is_statted_whole_with_answers_in_order() {
        let oids: Vec<String> = (0..300).map(|n| format!("{n:064x}")).collect();
        let stored: Vec<(&str, u64)> = oids
            .iter()
            .step_by(2)
            .map(|oid| (oid.as_str(), 1))
            .collect();
        let endpoint = endpoint(&stored, false, FakeMode::Answer);
        let objects: Vec<(&str, u64)> = oids.iter().map(|oid| (oid.as_str(), 1)).collect();
        let answer = answer(&endpoint, &request("upload", &objects)).await;
        for (index, object) in answer["objects"].as_array().unwrap().iter().enumerate() {
            assert_eq!(object["oid"], oids[index]);
            assert_eq!(object["actions"].is_object(), index % 2 == 1, "{object}");
        }
    }

    /// A directory storage that counts the requests running at once, each
    /// held a moment.
    struct Counted {
        inner: DirectoryBackend,
        running: AtomicUsize,
        most: AtomicUsize,
    }

    impl Counted {
        async fn counted<T>(
            &self,
            request: BackendFuture<'_, T>,
        ) -> Result<T, StorageRequestError> {
            let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
            self.most.fetch_max(now, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(2)).await;
            let result = request.await;
            self.running.fetch_sub(1, Ordering::SeqCst);
            result
        }
    }

    impl Backend for Counted {
        fn put<'a>(&'a self, key: &'a ObjectKey, body: ObjectBody) -> BackendFuture<'a, ()> {
            Box::pin(self.counted(self.inner.put(key, body)))
        }

        fn get<'a>(
            &'a self,
            key: &'a ObjectKey,
            range: Option<ObjectRange>,
        ) -> BackendFuture<'a, ObjectBody> {
            Box::pin(self.counted(self.inner.get(key, range)))
        }

        fn stat<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ObjectInfo> {
            Box::pin(self.counted(self.inner.stat(key)))
        }

        fn list<'a>(
            &'a self,
            prefix: &'a str,
            position: Option<&'a ListPosition>,
        ) -> BackendFuture<'a, ObjectListPage> {
            Box::pin(self.counted(self.inner.list(prefix, position)))
        }

        fn delete<'a>(&'a self, key: &'a ObjectKey) -> BackendFuture<'a, ()> {
            Box::pin(self.counted(self.inner.delete(key)))
        }

        fn copy<'a>(
            &'a self,
            source: &'a ObjectKey,
            target: &'a ObjectKey,
        ) -> BackendFuture<'a, ()> {
            Box::pin(self.counted(self.inner.copy(source, target)))
        }

        fn probe(&self) -> BackendFuture<'_, ()> {
            Box::pin(self.counted(self.inner.probe()))
        }

        fn signed_address(
            &self,
            method: SignedMethod,
            key: &ObjectKey,
            lifetime: Duration,
        ) -> Result<String, StorageRequestError> {
            self.inner.signed_address(method, key, lifetime)
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_download_takes_200_objects_back_at_most_16_at_once_in_order() {
        let scratch = tempfile::tempdir().unwrap();
        let prefix = RepositoryPrefix::new("sample-account", "atlas-assets").unwrap();
        let oids: Vec<String> = (0..201).map(|n| format!("{n:064x}")).collect();
        let backend = Arc::new(Counted {
            inner: DirectoryBackend::new(scratch.path()),
            running: AtomicUsize::new(0),
            most: AtomicUsize::new(0),
        });
        // The first 200 lie in the trash, and the last is in neither place.
        let trash = scratch
            .path()
            .join("_gluono/trash/sample-account/atlas-assets");
        std::fs::create_dir_all(&trash).unwrap();
        for (n, oid) in oids.iter().take(200).enumerate() {
            std::fs::write(trash.join(oid), vec![b'x'; n + 1]).unwrap();
        }
        let endpoint =
            LfsEndpoint::new("lab-nas", prefix.clone(), Arc::clone(&backend) as _, 23245);
        let objects: Vec<(&str, u64)> = oids
            .iter()
            .enumerate()
            .map(|(n, oid)| (oid.as_str(), n as u64 + 1))
            .collect();
        let request = request("download", &objects);
        let response = endpoint
            .answer_batch(&request, &Secret::new(KEY.to_owned()), &describe)
            .await
            .unwrap();
        let most = backend.most.load(Ordering::SeqCst);
        assert!((2..=LFS_BATCH_STAT_CONCURRENCY).contains(&most), "{most}");
        let taken_back: Vec<&str> = response.taken_back.iter().map(Oid::as_str).collect();
        let expected: Vec<&str> = oids.iter().take(200).map(String::as_str).collect();
        assert_eq!(taken_back, expected);
        let answer = serde_json::to_value(&response).unwrap();
        for (n, object) in answer["objects"].as_array().unwrap().iter().enumerate() {
            assert_eq!(object["oid"], oids[n]);
            assert_eq!(
                object["actions"]["download"].is_object(),
                n < 200,
                "{object}"
            );
        }
        assert_eq!(answer["objects"][200]["error"]["code"], 404);
        for (n, oid) in oids.iter().take(200).enumerate() {
            let oid = Oid::parse(oid).unwrap();
            let info = backend
                .inner
                .stat(&object_key(&prefix, &oid))
                .await
                .unwrap();
            assert_eq!(info.size, n as u64 + 1);
        }
        let trash = backend.inner.list("_gluono/", None).await.unwrap();
        assert!(trash.objects.is_empty(), "{trash:?}");
        println!("take back of 200 objects: at most {most} requests at once");
    }

    #[test]
    fn an_action_debug_masks_its_credentials() {
        let action = LfsAction {
            href: "https://bucket.example/key?X-Amz-Signature=abc123".to_owned(),
            header: BTreeMap::from([("Authorization".to_owned(), KEY.to_owned())]),
            expires_in: 3600,
        };
        let text = format!("{action:?}");
        assert!(!text.contains("abc123"), "{text}");
        assert!(!text.contains(KEY), "{text}");
        assert!(text.contains("Authorization"), "{text}");
    }
}
