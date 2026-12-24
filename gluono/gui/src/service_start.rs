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
    /// * `program` - The program `gluono` the service runs.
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
    /// unreachable at once. The start and each read of the files run off
    /// the async threads.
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
                    ServiceProbe::Nothing => {}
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
    /// registered and can start it, else as a process of its own.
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
        let child = platform.start_detached(&self.program, &arguments, &environment)?;
        if let Ok(mut detached) = self.detached.lock() {
            // A service this window started before and that ended is reaped.
            if let Some(mut earlier) = detached.replace(child) {
                let _ = earlier.try_wait();
            }
        }
        Ok(())
    }
}
