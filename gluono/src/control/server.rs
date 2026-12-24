//! The local HTTP server on `127.0.0.1`: the bind of its port with retries,
//! the checks every request passes, the drain of a body no route read, a log
//! line per request, and a stop that lets running requests end within a
//! bound.

use std::future::{Future, IntoFuture, poll_fn};
use std::io;
use std::net::SocketAddrV4;
use std::path::PathBuf;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};
use std::time::{Duration, Instant, SystemTime};

use axum::Router;
use axum::body::{Body, BodyDataStream, Bytes, HttpBody};
use axum::extract::{Request, State};
use axum::http::header::{
    AUTHORIZATION, CONTENT_LENGTH, CONTENT_TYPE, EXPECT, HOST, WWW_AUTHENTICATE,
};
use axum::http::{HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures_core::Stream;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::constants::{
    GLUONO_COMMAND, GLUONO_VERSION, LFS_MEDIA_TYPE, SERVICE_BIND_RETRY_STEP, SERVICE_HOST,
    SERVICE_PROBE_TIMEOUT, SERVICE_REALM, SERVICE_UNREAD_BODY_MAX, SERVICE_UNREAD_BODY_TIMEOUT,
    SERVICE_VERSION_PATH,
};
use crate::control::basic_auth::{basic_password, is_machine_key};
use crate::control::service_config::ServiceConfigSource;
use crate::control::service_log::{ServiceLog, error_chain, log_path};
use crate::control::service_probe::{ServiceProbe, probe_service};
use crate::control::state_store::{ControlEnvironment, ControlStore};
use crate::control::trash_purge::run_trash_purges;
use crate::control::{lfs_routes, page, routes};
use crate::errors::{Refusal, ServiceStartError};
use crate::git_setup::GitConfigRewriter;
use crate::platforms::Platform;
use crate::sites::SiteAddresses;
use crate::system::{GitLfsOperator, GitOperator};

/// Returns a JSON answer of one message, of the media type git-lfs reads.
pub(super) fn message_response(status: StatusCode, message: &str) -> Response {
    let body = serde_json::json!({ "message": message }).to_string();
    (status, [(CONTENT_TYPE, LFS_MEDIA_TYPE)], body).into_response()
}

/// The values the server starts with.
#[derive(Clone)]
pub struct ControlServerOptions {
    /// The port, or 0 for one the system picks.
    pub port: u16,
    /// The configuration root: `config.json` and `secrets.json`.
    pub config_root: PathBuf,
    /// The state root, where the log is written.
    pub state_root: PathBuf,
    /// The cache root, where the sites' answers are kept.
    pub cache_root: PathBuf,
    /// The platform, which creates the secrets file owner-only.
    pub platform: Arc<dyn Platform>,
    /// The file git reads as its global configuration, set under `--dev`.
    pub git_global_config: Option<PathBuf>,
    /// The base addresses of a test's fake site, under `--dev` alone.
    pub site_addresses: Option<SiteAddresses>,
    /// Whether the service runs under `--dev`, which registers no service
    /// with the service manager.
    pub is_dev: bool,
    /// How long a port another program holds is retried.
    pub bind_retry_window: Duration,
    /// How long running requests are let end after the stop.
    pub stop_grace: Duration,
    /// The time between two purges of each storage's trash. The first runs
    /// at the start.
    pub purge_interval: Duration,
    /// Whether each log line is also written to the standard error.
    pub is_log_on_stderr: bool,
    /// What writes Gluono's git configuration file again after a site is
    /// added, or `None` when the service writes it never.
    pub git_config_rewriter: Option<GitConfigRewriter>,
}

/// The service's HTTP server, bound to its port.
pub struct ControlServer {
    listener: TcpListener,
    context: Arc<ServiceContext>,
    store: Arc<ControlStore>,
    log_writer: JoinHandle<()>,
    stop_grace: Duration,
    purge_interval: Duration,
}

impl ControlServer {
    /// Starts the log and binds the port on `127.0.0.1`. A port another
    /// program holds is retried each second for the retry window.
    ///
    /// # Errors
    ///
    /// * [`ServiceStartError::Refused`] with the code `service_running` when
    ///   Gluono's service listens on the port, or `service_port_taken` when
    ///   another program holds it past the window.
    /// * [`ServiceStartError::Bind`] when the port cannot be bound for
    ///   another reason.
    pub async fn bind(options: ControlServerOptions) -> Result<Self, ServiceStartError> {
        let (log, log_writer) = ServiceLog::start(&options.state_root, options.is_log_on_stderr);
        let address = SocketAddrV4::new(SERVICE_HOST, options.port);
        let window = options.bind_retry_window;
        let bound = bind_with_retry(address, window, SERVICE_BIND_RETRY_STEP, |attempt| {
            if attempt == 1 {
                log.write(&format!(
                    "port {address} is taken, retried for {} s",
                    window.as_secs()
                ));
            }
        })
        .await
        .and_then(|listener| {
            let port = listener
                .local_addr()
                .map_err(|source| ServiceStartError::Bind {
                    address: address.to_string(),
                    source,
                })?
                .port();
            Ok((listener, port))
        });
        let (listener, port) = match bound {
            Ok(bound) => bound,
            Err(error) => {
                log.write(&format!("failure {}", error_chain(&error)));
                log.close();
                // A failed writer leaves nothing more to report.
                let _ = log_writer.await;
                return Err(error);
            }
        };
        let environment = ControlEnvironment {
            config_root: options.config_root.clone(),
            cache_root: options.cache_root,
            port,
            platform: options.platform,
            git: GitOperator::new(options.git_global_config.clone()),
            git_lfs: GitLfsOperator::new(options.git_global_config),
            site_addresses: options.site_addresses,
            is_dev: options.is_dev,
            git_config_rewriter: options.git_config_rewriter,
        };
        let store = ControlStore::start(environment, log.clone()).await;
        let context = Arc::new(ServiceContext {
            port,
            config: ServiceConfigSource::new(&options.config_root),
            log,
        });
        Ok(Self {
            listener,
            context,
            store,
            log_writer,
            stop_grace: options.stop_grace,
            purge_interval: options.purge_interval,
        })
    }

    /// Returns the port the server listens on.
    pub fn port(&self) -> u16 {
        self.context.port
    }

    /// Serves requests and purges each storage's trash until the stop future
    /// ends, then cuts a running purge, takes no new connection, lets running
    /// requests end within the grace and returns. A request still running
    /// after the grace is cut.
    ///
    /// # Errors
    ///
    /// Returns the [`io::Error`] of a server that ended before the stop.
    pub async fn run<F>(self, stop: F) -> io::Result<()>
    where
        F: Future<Output = ()> + Send,
    {
        let Self {
            listener,
            context,
            store,
            log_writer,
            stop_grace,
            purge_interval,
        } = self;
        let address = SocketAddrV4::new(SERVICE_HOST, context.port);
        context.log.write(&format!(
            "start {address} {GLUONO_COMMAND} {GLUONO_VERSION}"
        ));
        let (stop_sender, stop_receiver) = oneshot::channel::<()>();
        let serve = axum::serve(listener, router(Arc::clone(&context), Arc::clone(&store)))
            .with_graceful_shutdown(async move {
                // A dropped sender also stops the server.
                let _ = stop_receiver.await;
            });
        let mut serving = tokio::spawn(serve.into_future());
        let (purge_stop_sender, purge_stop) = oneshot::channel::<()>();
        let mut purge_stop_sender = Some(purge_stop_sender);
        let purge_context = Arc::clone(&context);
        let purging = tokio::spawn(async move {
            run_trash_purges(&purge_context, purge_interval, SystemTime::now, async {
                // A dropped sender also stops the purges.
                let _ = purge_stop.await;
            })
            .await;
        });
        let stop = pin!(stop);
        let served = tokio::select! {
            joined = &mut serving => joined,
            () = stop => {
                context.log.write("stopping");
                store.end_streams();
                if let Some(sender) = purge_stop_sender.take() {
                    // Purges that ended already have no receiver.
                    let _ = sender.send(());
                }
                // A server that ended already has no receiver.
                let _ = stop_sender.send(());
                match tokio::time::timeout(stop_grace, &mut serving).await {
                    Ok(joined) => joined,
                    Err(_) => {
                        context.log.write(&format!(
                            "requests still running after {} s are cut",
                            stop_grace.as_secs()
                        ));
                        serving.abort();
                        serving.await
                    }
                }
            }
        };
        let result = match served {
            Ok(result) => result,
            Err(error) if error.is_cancelled() => Ok(()),
            Err(error) => Err(io::Error::other(error)),
        };
        drop(purge_stop_sender);
        store.end_streams();
        store.stop_jobs().await;
        if let Err(error) = purging.await {
            context
                .log
                .write(&format!("failure {}", error_chain(&error)));
        }
        if let Err(error) = &result {
            context
                .log
                .write(&format!("failure {}", error_chain(error)));
        }
        context.log.write("stop");
        context.log.close();
        // A failed writer leaves nothing more to report.
        let _ = log_writer.await;
        result
    }
}

/// What every request of the server shares.
pub(super) struct ServiceContext {
    /// The port the server listens on.
    pub(super) port: u16,
    /// The configuration, read again when its files change.
    pub(super) config: ServiceConfigSource,
    /// The log.
    pub(super) log: ServiceLog,
}

/// Binds the address, and retries a port another program holds every step
/// until the window ends.
///
/// # Arguments
///
/// * `on_retry` - Runs after each failed attempt, with the attempt's number
///   from 1.
async fn bind_with_retry(
    address: SocketAddrV4,
    window: Duration,
    step: Duration,
    mut on_retry: impl FnMut(u32),
) -> Result<TcpListener, ServiceStartError> {
    let deadline = Instant::now() + window;
    let mut attempt = 0;
    loop {
        match TcpListener::bind(address).await {
            Ok(listener) => return Ok(listener),
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
                let probe = probe_service(address.port(), SERVICE_PROBE_TIMEOUT).await;
                if matches!(probe, ServiceProbe::Gluono { .. }) {
                    return Err(Refusal::service_running(&address.to_string()).into());
                }
                if Instant::now() >= deadline {
                    return Err(Refusal::service_port_taken(&address.to_string()).into());
                }
                attempt += 1;
                on_retry(attempt);
                tokio::time::sleep(step).await;
            }
            Err(source) => {
                return Err(ServiceStartError::Bind {
                    address: address.to_string(),
                    source,
                });
            }
        }
    }
}

/// Returns the server's routes: the version, the LFS routes, the page and
/// its API.
fn router(context: Arc<ServiceContext>, store: Arc<ControlStore>) -> Router {
    Router::new()
        .route(SERVICE_VERSION_PATH, get(version))
        .merge(lfs_routes::routes())
        .merge(page::routes())
        .merge(routes::routes(store))
        .layer(middleware::from_fn_with_state(Arc::clone(&context), guard))
        .with_state(context)
}

/// Returns the program's name and version, so a probe tells Gluono's
/// service from another program.
async fn version() -> Response {
    let body = serde_json::json!({ "name": GLUONO_COMMAND, "version": GLUONO_VERSION });
    ([(CONTENT_TYPE, "application/json")], body.to_string()).into_response()
}

/// Checks a request's host and its machine key, runs it, drains what is
/// left of its body, and logs it when its answer's body ends.
async fn guard(
    State(context): State<Arc<ServiceContext>>,
    request: Request,
    next: Next,
) -> Response {
    let line = LogLine {
        log: context.log.clone(),
        method: request.method().to_string(),
        path: log_path(request.uri().path()),
        started: Instant::now(),
        received: Arc::new(AtomicU64::new(0)),
        status: 0,
        sent: 0,
    };
    let (parts, body) = request.into_parts();
    let is_continue_awaited = parts
        .headers
        .get(EXPECT)
        .is_some_and(|value| value.as_bytes().eq_ignore_ascii_case(b"100-continue"));
    let (unread_sender, mut unread) = oneshot::channel();
    let counted = CountedChunks {
        body: Some(body.into_data_stream()),
        received: Arc::clone(&line.received),
        is_started: false,
        is_ended: false,
        unread: Some(unread_sender),
    };
    let mut request = Request::from_parts(parts, Body::from_stream(counted));
    let response = match admit(&context, &mut request).await {
        Ok(()) => next.run(request).await,
        Err(response) => {
            drop(request);
            response
        }
    };
    if let Ok(rest) = unread.try_recv()
        && (rest.is_started || !is_continue_awaited)
    {
        drain(
            rest.chunks,
            &line.received,
            SERVICE_UNREAD_BODY_MAX,
            SERVICE_UNREAD_BODY_TIMEOUT,
        )
        .await;
    }
    logged(response, line)
}

/// Reads and drops a body no route read, up to a number of bytes and for a
/// time at most, and adds the bytes read to `received`. A body cut at
/// either bound closes its connection after the answer.
async fn drain(
    mut chunks: BodyDataStream,
    received: &AtomicU64,
    bytes_max: u64,
    timeout: Duration,
) {
    let reading = async {
        let mut drained: u64 = 0;
        while drained < bytes_max {
            match poll_fn(|context| Pin::new(&mut chunks).poll_next(context)).await {
                Some(Ok(chunk)) => {
                    let length = chunk.len() as u64;
                    drained += length;
                    received.fetch_add(length, Ordering::Relaxed);
                }
                Some(Err(_)) | None => break,
            }
        }
    };
    // A body still arriving at the timeout is cut.
    let _ = tokio::time::timeout(timeout, reading).await;
}

/// Checks the request's `Host` and, on every route but the version and the
/// page's files, its machine key. An admitted request has the
/// configuration as an extension.
async fn admit(context: &ServiceContext, request: &mut Request) -> Result<(), Response> {
    let is_own_host = request
        .headers()
        .get(HOST)
        .and_then(|host| host.to_str().ok())
        .is_some_and(|host| is_own_host(host, context.port));
    let path = request.uri().path();
    if is_own_host && (path == SERVICE_VERSION_PATH || page::is_page_path(path)) {
        return Ok(());
    }
    let config = context.config.current().await;
    let words = &config.words;
    if !is_own_host {
        let refusal = Refusal::host_refused();
        return Err(message_response(
            StatusCode::FORBIDDEN,
            &words.refusal(&refusal),
        ));
    }
    let machine_key = match config.machine_key() {
        Ok(machine_key) => machine_key,
        Err(failure) => {
            context.log.write(&format!("failure {failure}"));
            let refusal = Refusal::service_config_unreadable();
            return Err(message_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                &words.refusal(&refusal),
            ));
        }
    };
    let Some(authorization) = request.headers().get(AUTHORIZATION) else {
        let mut response = message_response(
            StatusCode::UNAUTHORIZED,
            &words.refusal(&Refusal::machine_key_missing()),
        );
        let challenge = HeaderValue::from_str(&format!("Basic realm=\"{SERVICE_REALM}\""))
            .unwrap_or_else(|_| HeaderValue::from_static("Basic"));
        response
            .headers_mut()
            .insert(WWW_AUTHENTICATE, challenge.clone());
        response.headers_mut().insert("LFS-Authenticate", challenge);
        return Err(response);
    };
    let is_admitted = authorization
        .to_str()
        .ok()
        .and_then(basic_password)
        .is_some_and(|password| is_machine_key(&password, machine_key));
    if !is_admitted {
        return Err(message_response(
            StatusCode::FORBIDDEN,
            &words.refusal(&Refusal::machine_key_wrong()),
        ));
    }
    request.extensions_mut().insert(Arc::clone(&config));
    Ok(())
}

/// Returns whether a `Host` names this service: `127.0.0.1` or `localhost`
/// with its port.
fn is_own_host(host: &str, port: u16) -> bool {
    match host.rsplit_once(':') {
        Some((name, host_port)) => {
            host_port == port.to_string()
                && (name == SERVICE_HOST.to_string() || name.eq_ignore_ascii_case("localhost"))
        }
        None => false,
    }
}

/// Returns the answer with a body that counts its bytes and writes the
/// request's log line when it ends. An answer of a known length keeps its
/// `Content-Length`.
fn logged(response: Response, mut line: LogLine) -> Response {
    let (mut parts, body) = response.into_parts();
    if !parts.headers.contains_key(CONTENT_LENGTH)
        && let Some(length) = body.size_hint().exact()
    {
        parts
            .headers
            .insert(CONTENT_LENGTH, HeaderValue::from(length));
    }
    line.status = parts.status.as_u16();
    let body = LoggedChunks {
        body: body.into_data_stream(),
        line,
    };
    Response::from_parts(parts, Body::from_stream(body))
}

/// The log line of a request, written when its answer's body is dropped.
struct LogLine {
    log: ServiceLog,
    method: String,
    path: String,
    started: Instant,
    received: Arc<AtomicU64>,
    status: u16,
    sent: u64,
}

impl Drop for LogLine {
    fn drop(&mut self) {
        self.log.write(&format!(
            "{} {} {} in {} out {} {} ms",
            self.method,
            self.path,
            self.status,
            self.received.load(Ordering::Relaxed),
            self.sent,
            self.started.elapsed().as_millis()
        ));
    }
}

/// A request's body that counts the bytes it yields. Dropped before its
/// end, it sends the rest of the body to the guard.
struct CountedChunks {
    body: Option<BodyDataStream>,
    received: Arc<AtomicU64>,
    is_started: bool,
    is_ended: bool,
    unread: Option<oneshot::Sender<UnreadBody>>,
}

impl Stream for CountedChunks {
    type Item = Result<Bytes, axum::Error>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.is_started = true;
        let Some(body) = self.body.as_mut() else {
            return Poll::Ready(None);
        };
        let chunk = Pin::new(body).poll_next(context);
        match &chunk {
            Poll::Ready(Some(Ok(bytes))) => {
                self.received
                    .fetch_add(bytes.len() as u64, Ordering::Relaxed);
            }
            Poll::Ready(Some(Err(_)) | None) => self.is_ended = true,
            Poll::Pending => {}
        }
        chunk
    }
}

impl Drop for CountedChunks {
    fn drop(&mut self) {
        let Some(chunks) = self.body.take() else {
            return;
        };
        if self.is_ended || chunks.is_end_stream() {
            return;
        }
        if let Some(unread) = self.unread.take() {
            // A guard that ended already has no receiver.
            let _ = unread.send(UnreadBody {
                chunks,
                is_started: self.is_started,
            });
        }
    }
}

/// The rest of a request's body no route read.
struct UnreadBody {
    chunks: BodyDataStream,
    /// Whether a route read part of it. Before the first read the server
    /// has sent no `100 Continue` to a client that awaits one.
    is_started: bool,
}

/// An answer's body that counts the bytes it yields, with the log line it
/// writes when dropped.
struct LoggedChunks {
    body: BodyDataStream,
    line: LogLine,
}

impl Stream for LoggedChunks {
    type Item = Result<Bytes, axum::Error>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let chunk = Pin::new(&mut self.body).poll_next(context);
        if let Poll::Ready(Some(Ok(bytes))) = &chunk {
            self.line.sent += bytes.len() as u64;
        }
        chunk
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
    use std::net::TcpListener as StdTcpListener;

    use super::*;
    use crate::errors::RefusalCode;

    #[test]
    fn only_the_service_s_own_address_is_its_host() {
        assert!(is_own_host("127.0.0.1:23245", 23245));
        assert!(is_own_host("localhost:23245", 23245));
        assert!(is_own_host("LocalHost:23245", 23245));
        for host in [
            "127.0.0.1",
            "127.0.0.1:23246",
            "evil.example:23245",
            "127.0.0.1.evil.example:23245",
            "[::1]:23245",
            "",
        ] {
            assert!(!is_own_host(host, 23245), "{host}");
        }
    }

    /// A body of chunks of 1 KiB that ends after a count, or never.
    struct KibChunks {
        left: Option<usize>,
        yielded: Arc<AtomicU64>,
    }

    impl Stream for KibChunks {
        type Item = Result<Bytes, io::Error>;

        fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            match self.left {
                Some(0) => Poll::Ready(None),
                Some(left) => {
                    self.left = Some(left - 1);
                    self.yielded.fetch_add(1, Ordering::Relaxed);
                    Poll::Ready(Some(Ok(Bytes::from(vec![7; 1024]))))
                }
                None if self.yielded.load(Ordering::Relaxed) == 0 => {
                    self.yielded.fetch_add(1, Ordering::Relaxed);
                    Poll::Ready(Some(Ok(Bytes::from(vec![7; 1024]))))
                }
                None => Poll::Pending,
            }
        }
    }

    fn kib_body(left: Option<usize>) -> (BodyDataStream, Arc<AtomicU64>) {
        let yielded = Arc::new(AtomicU64::new(0));
        let chunks = KibChunks {
            left,
            yielded: Arc::clone(&yielded),
        };
        (Body::from_stream(chunks).into_data_stream(), yielded)
    }

    #[tokio::test]
    async fn a_drain_reads_a_body_to_its_end_under_the_bound() {
        let (body, yielded) = kib_body(Some(5));
        let received = AtomicU64::new(0);
        drain(body, &received, 64 * 1024, Duration::from_secs(10)).await;
        assert_eq!(received.load(Ordering::Relaxed), 5 * 1024);
        assert_eq!(yielded.load(Ordering::Relaxed), 5);
    }

    #[tokio::test]
    async fn a_drain_stops_at_the_bound() {
        let (body, yielded) = kib_body(Some(100));
        let received = AtomicU64::new(0);
        drain(body, &received, 3 * 1024, Duration::from_secs(10)).await;
        assert_eq!(received.load(Ordering::Relaxed), 3 * 1024);
        assert_eq!(yielded.load(Ordering::Relaxed), 3);
    }

    #[tokio::test]
    async fn a_drain_of_a_body_that_never_ends_stops_at_the_timeout() {
        let (body, _) = kib_body(None);
        let received = AtomicU64::new(0);
        let drained = tokio::time::timeout(
            Duration::from_secs(10),
            drain(body, &received, 64 * 1024, Duration::from_millis(50)),
        )
        .await;
        assert!(drained.is_ok());
        assert_eq!(received.load(Ordering::Relaxed), 1024);
    }

    #[tokio::test]
    async fn a_held_port_is_retried_until_it_is_free() {
        let held = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let address = match held.local_addr().unwrap() {
            std::net::SocketAddr::V4(address) => address,
            other => panic!("{other}"),
        };
        let (retried, mut retries) = tokio::sync::mpsc::unbounded_channel();
        let binding = tokio::spawn(bind_with_retry(
            address,
            Duration::from_secs(60),
            Duration::from_millis(20),
            move |attempt| {
                let _ = retried.send(attempt);
            },
        ));
        assert_eq!(retries.recv().await, Some(1));
        drop(held);
        let listener = binding.await.unwrap().unwrap();
        assert_eq!(listener.local_addr().unwrap().port(), address.port());
    }

    #[tokio::test]
    async fn a_port_held_past_the_window_is_refused_with_its_address() {
        let held = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let address = match held.local_addr().unwrap() {
            std::net::SocketAddr::V4(address) => address,
            other => panic!("{other}"),
        };
        let error = bind_with_retry(
            address,
            Duration::from_millis(100),
            Duration::from_millis(20),
            |_| {},
        )
        .await
        .unwrap_err();
        match error {
            ServiceStartError::Refused(refusal) => {
                assert_eq!(refusal.code(), RefusalCode::ServicePortTaken);
                assert_eq!(refusal.parameters(), &[("address", address.to_string())]);
            }
            other => panic!("{other:?}"),
        }
        drop(held);
    }
}
