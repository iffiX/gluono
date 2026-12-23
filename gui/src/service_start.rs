//! Reaching the service when the window opens: a probe, and when no
//! program listens on the port, a start of the service and a wait for its
//! answer. A registered service is started through the system's service
//! manager, any other as a process that outlives the window.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::Child;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gluono::constants::{ENV_DEV_ROOT, ENV_DEV_SERVICE_PORT, SERVICE_SUBCOMMAND};
use gluono::control::{ServiceProbe, probe_service};
use gluono::errors::ProgramRunError;
use gluono::platforms::{self, PlatformEnvironment};
use tokio::time::Instant;

use crate::constants::{SERVICE_PROBE_STEP, SERVICE_PROBE_TIMEOUT, WINDOW_DEV_ARGUMENT};

/// Whether the window program reached Gluono's service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceReach {
    /// Gluono's service answers on the port.
    Reached,
    /// Nothing that answers as Gluono's service is on the port.
    Unreachable,
}

/// The starter of the service the window program needs.
#[derive(Debug)]
pub struct ServiceStarter {
    port: u16,
    program: PathBuf,
    platform_environment: PlatformEnvironment,
    dev_root: Option<PathBuf>,
    start_wait: Duration,
    detached: Mutex<Option<Child>>,
}

impl ServiceStarter {
    /// Returns the starter of the service on a port.
    ///
    /// # Arguments
    ///
    /// * `program` - The program `gluono` the service runs.
    /// * `dev_root` - The `--dev` root, or `None` for an installed Gluono.
    ///   Under `--dev` the service is never started through the service
    ///   manager.
    /// * `start_wait` - How long a started service has to answer.
    pub fn new(
        port: u16,
        program: PathBuf,
        platform_environment: PlatformEnvironment,
        dev_root: Option<PathBuf>,
        start_wait: Duration,
    ) -> Self {
        Self {
            port,
            program,
            platform_environment,
            dev_root,
            start_wait,
            detached: Mutex::new(None),
        }
    }

    /// Probes the port, starts the service when no program listens there,
    /// and waits for its answer. The start runs off the async threads.
    pub async fn reach(self: Arc<Self>) -> ServiceReach {
        match probe_service(self.port, SERVICE_PROBE_TIMEOUT).await {
            ServiceProbe::Gluono { .. } => return ServiceReach::Reached,
            ServiceProbe::Other => return ServiceReach::Unreachable,
            ServiceProbe::Nothing => {}
        }
        let starter = Arc::clone(&self);
        if !matches!(
            tokio::task::spawn_blocking(move || starter.start()).await,
            Ok(Ok(()))
        ) {
            return ServiceReach::Unreachable;
        }
        let deadline = Instant::now() + self.start_wait;
        while Instant::now() < deadline {
            tokio::time::sleep(SERVICE_PROBE_STEP).await;
            if let ServiceProbe::Gluono { .. } =
                probe_service(self.port, SERVICE_PROBE_TIMEOUT).await
            {
                return ServiceReach::Reached;
            }
        }
        ServiceReach::Unreachable
    }

    /// Starts the service: through the service manager where it is
    /// registered and can start it, else as a process of its own.
    fn start(&self) -> Result<(), ProgramRunError> {
        let platform = platforms::current(self.platform_environment.clone());
        if self.dev_root.is_none() && matches!(platform.start_service(), Ok(true)) {
            return Ok(());
        }
        let port = self.port.to_string();
        let (arguments, environment): (Vec<&OsStr>, Vec<(&str, &OsStr)>) = match &self.dev_root {
            Some(dev_root) => (
                vec![
                    OsStr::new(WINDOW_DEV_ARGUMENT),
                    OsStr::new(SERVICE_SUBCOMMAND),
                ],
                vec![
                    (ENV_DEV_ROOT, dev_root.as_os_str()),
                    (ENV_DEV_SERVICE_PORT, OsStr::new(&port)),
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
