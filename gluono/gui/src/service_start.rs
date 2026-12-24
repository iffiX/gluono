//! Reaching the service when the window opens: when this account's service
//! holds no lock, a start of the service, then a wait for its answer on the
//! port `config.json` names. A registered service is started through the
//! system's service manager, any other as a process that outlives the
//! window.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::Child;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gluono::cli::spare_ports_text;
use gluono::config::{ConfigReader, ServicePorts};
use gluono::constants::{
    ENV_DEV_ROOT, ENV_DEV_SERVICE_PORT, ENV_DEV_SERVICE_SPARE_PORTS, SERVICE_SUBCOMMAND,
};
use gluono::errors::ProgramRunError;
use gluono::platforms::{self, PlatformEnvironment, Roots};
use gluono::service::{ServiceProbe, is_service_running, probe_service};
use tokio::time::Instant;

use crate::constants::{SERVICE_PROBE_STEP, SERVICE_PROBE_TIMEOUT, WINDOW_DEV_ARGUMENT};

/// Whether the window program reached this account's service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceReach {
    /// This account's service answers on the port.
    Reached(u16),
    /// This account's service does not answer.
    Unreachable,
}

/// The starter of the service the window program needs.
#[derive(Debug)]
pub struct ServiceStarter {
    named_port: u16,
    spare_ports: Vec<u16>,
    roots: Roots,
    program: PathBuf,
    platform_environment: PlatformEnvironment,
    dev_root: Option<PathBuf>,
    start_wait: Duration,
    detached: Mutex<Option<Child>>,
}

impl ServiceStarter {
    /// Returns the starter of this account's service.
    ///
    /// # Arguments
    ///
    /// * `named_port` - The port repositories name. The service listens on
    ///   it unless `config.json` records another.
    /// * `spare_ports` - The ports a service started under `--dev` takes
    ///   when its own port is held.
    /// * `roots` - The roots: `config.json` of the configuration root
    ///   records the service's port, and the running service holds its lock
    ///   in the state root.
    /// * `program` - The program `gluono`. The service runs the platform's
    ///   service program of it.
    /// * `dev_root` - The `--dev` root, or `None` for an installed Gluono.
    ///   Under `--dev` the service is never started through the service
    ///   manager.
    /// * `start_wait` - How long a started service has to answer.
    pub fn new(
        named_port: u16,
        spare_ports: Vec<u16>,
        roots: Roots,
        program: PathBuf,
        platform_environment: PlatformEnvironment,
        dev_root: Option<PathBuf>,
        start_wait: Duration,
    ) -> Self {
        Self {
            named_port,
            spare_ports,
            roots,
            program,
            platform_environment,
            dev_root,
            start_wait,
            detached: Mutex::new(None),
        }
    }

    /// Returns the port this account's service listens on, as `config.json`
    /// records it, else the port repositories name.
    pub fn service_port(&self) -> u16 {
        ConfigReader::new(&self.roots.config_root)
            .read_service_ports(self.named_port)
            .unwrap_or(ServicePorts::unmoved(self.named_port))
            .own
    }

    /// Starts the service when this account's service holds no lock, and
    /// waits for its answer on the port `config.json` names. The port is
    /// read once the lock was held at two checks in a row, after a service
    /// that moved recorded its port. Another program on the port is
    /// unreachable at once, and a port with no answer yet is probed again.
    /// The start and each read of the files run off the async threads.
    pub async fn reach(self: Arc<Self>) -> ServiceReach {
        let mut was_running = self.check_running().await;
        if !was_running {
            let starter = Arc::clone(&self);
            if !matches!(
                tokio::task::spawn_blocking(move || starter.start()).await,
                Ok(Ok(()))
            ) {
                return ServiceReach::Unreachable;
            }
        }
        let deadline = Instant::now() + self.start_wait;
        loop {
            let is_running = self.check_running().await;
            if is_running && was_running {
                let starter = Arc::clone(&self);
                let port = tokio::task::spawn_blocking(move || starter.service_port())
                    .await
                    .unwrap_or(self.named_port);
                match probe_service(port, SERVICE_PROBE_TIMEOUT).await {
                    ServiceProbe::Gluono { .. } => return ServiceReach::Reached(port),
                    ServiceProbe::Other => return ServiceReach::Unreachable,
                    ServiceProbe::Silent | ServiceProbe::Nothing => {}
                }
            }
            was_running = is_running;
            if Instant::now() >= deadline {
                return ServiceReach::Unreachable;
            }
            tokio::time::sleep(SERVICE_PROBE_STEP).await;
        }
    }

    /// Returns whether this account's service holds its lock.
    async fn check_running(self: &Arc<Self>) -> bool {
        let starter = Arc::clone(self);
        tokio::task::spawn_blocking(move || is_service_running(&starter.roots.state_root))
            .await
            .unwrap_or(false)
    }

    /// Starts the service: through the service manager where it is
    /// registered and can start it, else as a process of its own of the
    /// platform's service program.
    fn start(&self) -> Result<(), ProgramRunError> {
        let platform = platforms::current(self.platform_environment.clone());
        if self.dev_root.is_none() && matches!(platform.start_service(), Ok(true)) {
            return Ok(());
        }
        let port = self.named_port.to_string();
        let spare_ports = spare_ports_text(&self.spare_ports);
        let (arguments, environment): (Vec<&OsStr>, Vec<(&str, &OsStr)>) = match &self.dev_root {
            Some(dev_root) => (
                vec![
                    OsStr::new(WINDOW_DEV_ARGUMENT),
                    OsStr::new(SERVICE_SUBCOMMAND),
                ],
                vec![
                    (ENV_DEV_ROOT, dev_root.as_os_str()),
                    (ENV_DEV_SERVICE_PORT, OsStr::new(&port)),
                    (ENV_DEV_SERVICE_SPARE_PORTS, OsStr::new(&spare_ports)),
                ],
            ),
            None => (vec![OsStr::new(SERVICE_SUBCOMMAND)], Vec::new()),
        };
        let program = platform.service_program(&self.program);
        let child = platform.start_detached(&program, &arguments, &environment)?;
        if let Ok(mut detached) = self.detached.lock() {
            // A service this window started before and that ended is reaped.
            if let Some(mut earlier) = detached.replace(child) {
                let _ = earlier.try_wait();
            }
        }
        Ok(())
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
    use std::fs::{self, File};
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::path::Path;
    use std::thread;

    use gluono::constants::SERVICE_LOCK_FILE_NAME;

    use super::*;

    /// How long the tests give a service to answer.
    const START_WAIT: Duration = Duration::from_secs(10);

    /// A pause longer than one probe's timeout.
    const LATE: Duration = Duration::from_millis(1500);

    /// The answer of Gluono's service to `/api/version`.
    const VERSION: &str = r#"{"name":"gluono","version":"0.1.0"}"#;

    /// What the program on the port does.
    #[derive(Debug, Clone, Copy)]
    enum Listener {
        /// Gluono's service that bound its port and accepts its first
        /// connection late.
        AcceptsLate,
        /// Gluono's service that answers its first connection late.
        AnswersLate,
        /// Gluono's service that closes the first connection with a request
        /// in it, with no answer.
        DropsFirstRequest,
        /// Another program: `/api/version` returns 404.
        Other,
    }

    /// Holds this account's service lock in the scratch root, and starts the
    /// listener on a port of its own. Returns the lock and the port.
    fn hold_lock_and_listen(scratch: &Path, listener: Listener) -> (File, u16) {
        let roots = Roots::dev(scratch);
        fs::create_dir_all(&roots.state_root).unwrap();
        let lock = File::create(roots.state_root.join(SERVICE_LOCK_FILE_NAME)).unwrap();
        lock.try_lock().unwrap();
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        thread::spawn(move || {
            if matches!(listener, Listener::AcceptsLate) {
                thread::sleep(LATE);
            }
            let mut requests = 0;
            for stream in socket.incoming() {
                let Ok(mut stream) = stream else { continue };
                // The probe's first connection sends no request.
                if !read_request(&mut stream) {
                    continue;
                }
                requests += 1;
                match listener {
                    Listener::DropsFirstRequest if requests == 1 => drop(stream),
                    Listener::AnswersLate if requests == 1 => {
                        thread::sleep(LATE);
                        answer(stream, "200 OK", VERSION);
                    }
                    Listener::Other => answer(stream, "404 Not Found", ""),
                    _ => answer(stream, "200 OK", VERSION),
                }
            }
        });
        (lock, port)
    }

    /// Reads a request's head, and returns whether one came.
    fn read_request(stream: &mut TcpStream) -> bool {
        let mut request = Vec::new();
        let mut buffer = [0_u8; 1024];
        while !request.windows(4).any(|window| window == b"\r\n\r\n") {
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => return false,
                Ok(count) => request.extend_from_slice(&buffer[..count]),
            }
        }
        true
    }

    /// Writes the answer to a request.
    fn answer(mut stream: TcpStream, status: &str, body: &str) {
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
    }

    /// Returns the starter of the service in the scratch root, whose
    /// repositories name the port.
    fn starter(scratch: &Path, port: u16) -> Arc<ServiceStarter> {
        Arc::new(ServiceStarter::new(
            port,
            Vec::new(),
            Roots::dev(scratch),
            PathBuf::from("gluono"),
            PlatformEnvironment::default(),
            Some(scratch.to_path_buf()),
            START_WAIT,
        ))
    }

    /// Reaches the service while the listener is on its port, and returns
    /// the reach, the port and the time the reach took.
    async fn reach_with(listener: Listener) -> (ServiceReach, u16, Duration) {
        let scratch = tempfile::tempdir().unwrap();
        let (lock, port) = hold_lock_and_listen(scratch.path(), listener);
        let started = Instant::now();
        let reach = starter(scratch.path(), port).reach().await;
        let elapsed = started.elapsed();
        drop(lock);
        (reach, port, elapsed)
    }

    #[tokio::test]
    async fn a_service_that_accepts_its_first_connection_late_is_reached() {
        let (reach, port, _) = reach_with(Listener::AcceptsLate).await;
        assert_eq!(reach, ServiceReach::Reached(port));
    }

    #[tokio::test]
    async fn a_service_that_answers_its_first_connection_late_is_reached() {
        let (reach, port, _) = reach_with(Listener::AnswersLate).await;
        assert_eq!(reach, ServiceReach::Reached(port));
    }

    #[tokio::test]
    async fn a_service_that_drops_its_first_request_is_reached() {
        let (reach, port, _) = reach_with(Listener::DropsFirstRequest).await;
        assert_eq!(reach, ServiceReach::Reached(port));
    }

    #[tokio::test]
    async fn another_program_on_the_port_is_unreachable_at_once() {
        let (reach, _, elapsed) = reach_with(Listener::Other).await;
        assert_eq!(reach, ServiceReach::Unreachable);
        assert!(elapsed < START_WAIT / 2, "{elapsed:?}");
    }
}
