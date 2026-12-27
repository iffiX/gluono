//! The local HTTP server on `127.0.0.1`: the account's lock, the bind of its
//! port or of the first free spare port, the checks every request passes,
//! the drain of a body no route read, a log line per request, and a stop
//! that lets running requests end within a bound.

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

use crate::config::{ConfigReader, ConfigWriter, MachineConfig, ServicePorts};
use crate::constants::{
    CONFIG_FILE_NAME, GLUONO_COMMAND, GLUONO_VERSION, LFS_MEDIA_TYPE, SERVICE_HOST,
    SERVICE_LOCK_FILE_NAME, SERVICE_LOCK_STEP, SERVICE_LOCK_WAIT, SERVICE_REALM,
    SERVICE_UNREAD_BODY_MAX, SERVICE_UNREAD_BODY_TIMEOUT, SERVICE_VERSION_PATH,
};
use crate::errors::{ConfigFileError, Refusal, ServiceStartError};
use crate::git_setup::AccountSetup;
use crate::platforms::Platform;
use crate::service::basic_auth::{basic_password, is_machine_key};
use crate::service::jobs::rewrite_git_setup;
use crate::service::service_config::ServiceConfigSource;
use crate::service::service_lock::ServiceLock;
use crate::service::service_log::{ServiceLog, error_chain, log_path};
use crate::service::state_store::{ControlEnvironment, ControlStore};
use crate::service::trash_purge::run_trash_purges;
use crate::service::{lfs_routes, page, routes};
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
    /// The port repositories name, or 0 for one the system picks. The
    /// service listens on it unless `config.json` records another.
    pub named_port: u16,
    /// The ports the service takes in order when its own port is held.
    pub spare_ports: Vec<u16>,
    /// The configuration root: `config.json` and `secrets.json`.
    pub config_root: PathBuf,
    /// The state root, where the lock is held and the log is written.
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
    /// How long running requests are let end after the stop.
    pub stop_grace: Duration,
    /// The time between two purges of each storage's trash. The first runs
    /// at the start.
    pub purge_interval: Duration,
    /// Whether each log line is also written to the standard error.
    pub is_log_on_stderr: bool,
    /// What an init sets up for this account: what writes Gluono's git
    /// configuration file again after a site is added or the service moves,
    /// and what the page's init applies. `None` when the service writes
    /// neither.
    pub account_setup: Option<AccountSetup>,
    /// The person's `known_hosts`, read when an SFTP storage is added.
    pub known_hosts: Option<PathBuf>,
}

/// The service's HTTP server, bound to its port.
pub struct ControlServer {
    lock: ServiceLock,
    listener: TcpListener,
    context: Arc<ServiceContext>,
    store: Arc<ControlStore>,
    log_writer: JoinHandle<()>,
    stop_grace: Duration,
    purge_interval: Duration,
}

impl ControlServer {
    /// Takes the account's lock, starts the log and binds the service's port
    /// on `127.0.0.1`. A port another program holds moves the service to
    /// the first free spare port, which `config.json` records and Gluono's
    /// git configuration file names.
    ///
    /// # Errors
    ///
    /// * [`ServiceStartError::Refused`] with the code `service_running` when
    ///   this account's service holds the lock, or `service_port_taken` when
    ///   other programs hold the port and every spare port.
    /// * [`ServiceStartError::Lock`] when the lock cannot be taken for
    ///   another reason.
    /// * [`ServiceStartError::Bind`] when a port cannot be bound for another
    ///   reason.
    /// * [`ServiceStartError::Record`] when the port moved to cannot be
    ///   recorded.
    pub async fn bind(options: ControlServerOptions) -> Result<Self, ServiceStartError> {
        let state_root = options.state_root.clone();
        let locked = tokio::task::spawn_blocking(move || {
            ServiceLock::acquire(&state_root, SERVICE_LOCK_WAIT, SERVICE_LOCK_STEP)
        })
        .await
        .unwrap_or_else(|error| Err(io::Error::other(error)));
        let lock = match locked {
            Ok(lock) => lock,
            Err(source) if source.kind() == io::ErrorKind::WouldBlock => {
                let ports = ConfigReader::new(&options.config_root)
                    .read_service_ports(options.named_port)
                    .unwrap_or(ServicePorts::unmoved(options.named_port));
                let address = SocketAddrV4::new(SERVICE_HOST, ports.own);
                let error = Refusal::service_running(&address.to_string()).into();
                log_failure(&options, &error).await;
                return Err(error);
            }
            Err(source) => {
                let error = ServiceStartError::Lock {
                    path: options.state_root.join(SERVICE_LOCK_FILE_NAME),
                    source,
                };
                log_failure(&options, &error).await;
                return Err(error);
            }
        };
        let (log, log_writer) = ServiceLog::start(&options.state_root, options.is_log_on_stderr);
        let (listener, ports) = match bind_own_port(&options, &log).await {
            Ok(bound) => bound,
            Err(error) => {
                log.write(&format!("failure {}", error_chain(&error)));
                log.close();
                // A failed writer leaves nothing more to report.
                let _ = log_writer.await;
                return Err(error);
            }
        };
        let port = ports.own;
        let environment = ControlEnvironment {
            config_root: options.config_root.clone(),
            cache_root: options.cache_root,
            port,
            named_port: ports.named,
            platform: options.platform,
            git: GitOperator::new(options.git_global_config.clone()),
            git_lfs: GitLfsOperator::new(options.git_global_config.clone()),
            site_addresses: options.site_addresses,
            is_dev: options.is_dev,
            account_setup: options.account_setup,
            known_hosts: options.known_hosts,
        };
        let store = ControlStore::start(environment, log.clone()).await;
        let rewriting = Arc::clone(&store);
        // A rewrite that cannot run leaves the file to the next start.
        let _ = tokio::task::spawn_blocking(move || rewrite_git_setup(&rewriting)).await;
        let context = Arc::new(ServiceContext {
            port,
            named_port: ports.named,
            git: GitOperator::new(options.git_global_config.clone()),
            config: ServiceConfigSource::new(&options.config_root),
            log,
        });
        Ok(Self {
            lock,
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
            lock,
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
        for path in &context.config.current().await.unknown_paths {
            context.log.write(&format!("unknown {path}"));
        }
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
        drop(lock);
        result
    }
}

/// What every request of the server shares.
pub(super) struct ServiceContext {
    /// The port the server listens on.
    pub(super) port: u16,
    /// The port repositories name, 23246 under `--dev`.
    pub(super) named_port: u16,
    /// The driver of git, for the local clones the purge reads.
    pub(super) git: GitOperator,
    /// The configuration, read again when its files change.
    pub(super) config: ServiceConfigSource,
    /// The log.
    pub(super) log: ServiceLog,
}

/// Writes a failure to take the lock to the log, which the service that
/// holds the lock also writes. A program with no terminal, such as
/// `gluonow.exe`, has its refusal there alone.
async fn log_failure(options: &ControlServerOptions, error: &ServiceStartError) {
    let (log, log_writer) = ServiceLog::start(&options.state_root, options.is_log_on_stderr);
    log.write(&format!("failure {}", error_chain(error)));
    log.close();
    // A failed writer leaves nothing more to report.
    let _ = log_writer.await;
}

/// Binds the port `config.json` records, else the port repositories name.
/// When another program holds it, binds the first free spare port and
/// records it. Returns the listener and the service's ports.
///
/// # Errors
///
/// The errors of [`ControlServer::bind`], the lock's left out.
async fn bind_own_port(
    options: &ControlServerOptions,
    log: &ServiceLog,
) -> Result<(TcpListener, ServicePorts), ServiceStartError> {
    let reader = ConfigReader::new(&options.config_root);
    let recorded = reader
        .read_service_ports(options.named_port)
        .unwrap_or(ServicePorts::unmoved(options.named_port));
    let first = SocketAddrV4::new(SERVICE_HOST, recorded.own);
    if let Some(listener) = bind_free(first).await? {
        let port = bound_port(&listener, first)?;
        let ports = if options.named_port == 0 {
            ServicePorts::unmoved(port)
        } else {
            recorded
        };
        return Ok((listener, ports));
    }
    let mut tried = vec![recorded.own.to_string()];
    for &spare in &options.spare_ports {
        if spare == recorded.own || spare == recorded.named {
            continue;
        }
        let address = SocketAddrV4::new(SERVICE_HOST, spare);
        let Some(listener) = bind_free(address).await? else {
            tried.push(spare.to_string());
            continue;
        };
        let ports = ServicePorts {
            named: recorded.named,
            own: bound_port(&listener, address)?,
        };
        log.write(&format!("port {first} is taken, moved to {address}"));
        record_port(options, ports).await?;
        return Ok((listener, ports));
    }
    let tried = format!("{SERVICE_HOST}:{}", tried.join(", "));
    Err(Refusal::service_port_taken(&tried).into())
}

/// Binds an address, or returns `None` when another program holds it.
///
/// # Errors
///
/// Returns [`ServiceStartError::Bind`] when the address cannot be bound for
/// another reason.
async fn bind_free(address: SocketAddrV4) -> Result<Option<TcpListener>, ServiceStartError> {
    match TcpListener::bind(address).await {
        Ok(listener) => Ok(Some(listener)),
        // Windows refuses a port of a range the system reserved with an
        // access error.
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied
            ) =>
        {
            Ok(None)
        }
        Err(source) => Err(ServiceStartError::Bind {
            address: address.to_string(),
            source,
        }),
    }
}

/// Returns the port a listener is bound to.
///
/// # Errors
///
/// Returns [`ServiceStartError::Bind`] when the system names no address.
fn bound_port(listener: &TcpListener, address: SocketAddrV4) -> Result<u16, ServiceStartError> {
    listener
        .local_addr()
        .map(|bound| bound.port())
        .map_err(|source| ServiceStartError::Bind {
            address: address.to_string(),
            source,
        })
}

/// Records the port the service moved to in `config.json`. The service
/// writes Gluono's git configuration file again with the moved port once
/// it is bound.
///
/// # Errors
///
/// Returns [`ServiceStartError::Record`] when `config.json` cannot be read
/// or written.
async fn record_port(
    options: &ControlServerOptions,
    ports: ServicePorts,
) -> Result<(), ServiceStartError> {
    let config_root = options.config_root.clone();
    let platform = Arc::clone(&options.platform);
    let config_file = config_root.join(CONFIG_FILE_NAME);
    tokio::task::spawn_blocking(move || {
        let reader = ConfigReader::new(&config_root);
        let writer = ConfigWriter::new(&config_root, platform.as_ref());
        let mut machine = MachineConfig::open(&reader, &writer)?;
        machine.change_service_port(ports.own, &reader, &writer)
    })
    .await
    .unwrap_or_else(|error| {
        Err(ConfigFileError::Write {
            path: config_file,
            source: io::Error::other(error),
        })
    })
    .map_err(ServiceStartError::Record)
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

    /// Returns the options of a server on a scratch root, with both
    /// configuration files written.
    fn options_of(
        root: &std::path::Path,
        named_port: u16,
        spare_ports: Vec<u16>,
    ) -> ControlServerOptions {
        let config_root = root.join("config");
        std::fs::create_dir_all(&config_root).unwrap();
        std::fs::write(
            config_root.join(CONFIG_FILE_NAME),
            serde_json::to_string(&crate::config::ConfigDocument::default()).unwrap(),
        )
        .unwrap();
        std::fs::write(
            config_root.join(crate::constants::SECRETS_FILE_NAME),
            "{\"version\": 1, \"machine_key\": \"00\", \"sites\": [], \"storages\": []}",
        )
        .unwrap();
        ControlServerOptions {
            named_port,
            spare_ports,
            config_root,
            state_root: root.join("state"),
            cache_root: root.join("cache"),
            platform: crate::platforms::current(crate::platforms::PlatformEnvironment::default())
                .into(),
            git_global_config: None,
            site_addresses: None,
            is_dev: true,
            stop_grace: Duration::from_secs(1),
            purge_interval: Duration::from_secs(3600),
            is_log_on_stderr: false,
            account_setup: None,
            known_hosts: None,
        }
    }

    /// Returns a port no other call of this process returned, below the range
    /// the system hands out for port 0 on Linux, macOS and Windows. A test that
    /// binds `127.0.0.1:0` then never gets it. The first port depends on the
    /// process id, so two test processes start apart. A port that takes a
    /// connection is passed by. The port is never bound here: a child process
    /// another test starts holds a copy of a socket until it runs its program,
    /// and the port would stay taken.
    fn unused_port() -> u16 {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        // Below 32768, where Linux starts the ports of port 0, and above the
        // ports Gluono's services take.
        const FIRST: u32 = 24_000;
        const COUNT: u32 = 8_000;
        let start = std::process::id().wrapping_mul(97) % COUNT;
        for _ in 0..COUNT {
            let offset = (start + NEXT.fetch_add(1, Ordering::Relaxed)) % COUNT;
            let port = u16::try_from(FIRST + offset).unwrap();
            let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
            let timeout = std::time::Duration::from_secs(1);
            if std::net::TcpStream::connect_timeout(&address, timeout).is_err() {
                return port;
            }
        }
        panic!("no unused port from {FIRST}");
    }

    /// Returns a listener of the system's choice and its port.
    fn held_port() -> (StdTcpListener, u16) {
        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        (listener, port)
    }

    fn recorded_port(options: &ControlServerOptions) -> Option<u16> {
        ConfigReader::new(&options.config_root)
            .read_document()
            .unwrap()
            .unwrap()
            .service_port
    }

    #[tokio::test]
    async fn a_free_named_port_is_bound_and_nothing_is_recorded() {
        let scratch = tempfile::tempdir().unwrap();
        let named = unused_port();
        let options = options_of(scratch.path(), named, vec![unused_port()]);
        let (log, _lines) = ServiceLog::to_channel();
        let (listener, ports) = bind_own_port(&options, &log).await.unwrap();
        assert_eq!(ports, ServicePorts::unmoved(named));
        assert_eq!(listener.local_addr().unwrap().port(), named);
        assert_eq!(recorded_port(&options), None);
    }

    #[tokio::test]
    async fn a_held_port_moves_the_service_to_the_first_free_spare_port_and_records_it() {
        let scratch = tempfile::tempdir().unwrap();
        let (_named_holder, named) = held_port();
        let (_spare_holder, held_spare) = held_port();
        let free_spare = unused_port();
        let options = options_of(scratch.path(), named, vec![held_spare, free_spare]);
        let (log, mut lines) = ServiceLog::to_channel();
        let (listener, ports) = bind_own_port(&options, &log).await.unwrap();
        assert_eq!(
            ports,
            ServicePorts {
                named,
                own: free_spare
            }
        );
        assert_eq!(listener.local_addr().unwrap().port(), free_spare);
        assert_eq!(recorded_port(&options), Some(free_spare));
        assert_eq!(
            lines.next().await.unwrap(),
            format!("port 127.0.0.1:{named} is taken, moved to 127.0.0.1:{free_spare}")
        );
        drop(listener);
    }

    #[tokio::test]
    async fn a_recorded_port_is_kept_with_the_named_port_free() {
        let scratch = tempfile::tempdir().unwrap();
        let named = unused_port();
        let recorded = unused_port();
        let options = options_of(scratch.path(), named, vec![unused_port()]);
        let document = crate::config::ConfigDocument {
            service_port: Some(recorded),
            ..crate::config::ConfigDocument::default()
        };
        std::fs::write(
            options.config_root.join(CONFIG_FILE_NAME),
            serde_json::to_string(&document).unwrap(),
        )
        .unwrap();
        let (log, _lines) = ServiceLog::to_channel();
        let (listener, ports) = bind_own_port(&options, &log).await.unwrap();
        assert_eq!(
            ports,
            ServicePorts {
                named,
                own: recorded
            }
        );
        assert_eq!(listener.local_addr().unwrap().port(), recorded);
        assert_eq!(recorded_port(&options), Some(recorded));
    }

    #[tokio::test]
    async fn every_port_held_is_refused_with_the_ports_tried() {
        let scratch = tempfile::tempdir().unwrap();
        let (_named_holder, named) = held_port();
        let (_spare_holder, spare) = held_port();
        let options = options_of(scratch.path(), named, vec![spare, named]);
        let (log, _lines) = ServiceLog::to_channel();
        let error = bind_own_port(&options, &log).await.unwrap_err();
        match error {
            ServiceStartError::Refused(refusal) => {
                assert_eq!(refusal.code(), RefusalCode::ServicePortTaken);
                assert_eq!(
                    refusal.parameters(),
                    &[("address", format!("127.0.0.1:{named}, {spare}"))]
                );
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(recorded_port(&options), None);
    }

    #[tokio::test]
    async fn a_second_server_of_one_account_is_refused_by_the_lock() {
        let scratch = tempfile::tempdir().unwrap();
        let options = options_of(scratch.path(), 0, Vec::new());
        let first = ControlServer::bind(options.clone()).await.unwrap();
        let error = ControlServer::bind(options.clone()).await.err().unwrap();
        match error {
            ServiceStartError::Refused(refusal) => {
                assert_eq!(refusal.code(), RefusalCode::ServiceRunning);
            }
            other => panic!("{other:?}"),
        }
        first.run(async {}).await.unwrap();
        let log =
            std::fs::read_to_string(scratch.path().join("state").join("service.log")).unwrap();
        assert!(log.contains(" failure refused: service_running\n"), "{log}");
        let again = ControlServer::bind(options).await.unwrap();
        again.run(async {}).await.unwrap();
    }
}
