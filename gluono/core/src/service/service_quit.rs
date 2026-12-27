//! The request to quit that `gluono deinit` sends this account's service,
//! and the wait for its end.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::platforms::QuitDelivery;
use crate::service::service_lock::{is_service_running, read_service_process};

/// What a request to quit did to this account's service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceQuit {
    /// No service of this account held its lock.
    NotRunning,
    /// The service released its lock within the wait.
    Ended,
    /// The service still holds its lock: the request was not delivered, or
    /// the service did not end within the wait.
    Running(QuitDelivery),
}

/// Asks this account's service to quit and waits for it to release its
/// lock. The service is the process its lock's holder recorded in the state
/// root, so a request reaches no other account's service. It blocks its
/// thread.
///
/// # Arguments
///
/// * `state_root` - The state root of the account.
/// * `request` - Sends a process the request to quit
///   ([`crate::platforms::Platform::request_quit`]).
/// * `wait` - How long the service has to end.
/// * `step` - The pause between two checks of its lock.
pub fn ask_service_to_quit(
    state_root: &Path,
    request: impl Fn(u32) -> QuitDelivery,
    wait: Duration,
    step: Duration,
) -> ServiceQuit {
    if !is_service_running(state_root) {
        return ServiceQuit::NotRunning;
    }
    let Some(process) = read_service_process(state_root) else {
        return ServiceQuit::Running(QuitDelivery::Unreachable);
    };
    let delivery = request(process);
    if delivery != QuitDelivery::Asked {
        return ServiceQuit::Running(delivery);
    }
    let deadline = Instant::now() + wait;
    loop {
        if !is_service_running(state_root) {
            return ServiceQuit::Ended;
        }
        if Instant::now() >= deadline {
            return ServiceQuit::Running(QuitDelivery::Asked);
        }
        std::thread::sleep(step);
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
    use std::sync::Mutex;

    use super::*;
    use crate::service::ServiceLock;

    const STEP: Duration = Duration::from_millis(10);

    #[test]
    fn no_running_service_is_not_asked() {
        let scratch = tempfile::tempdir().unwrap();
        let quit = ask_service_to_quit(
            scratch.path(),
            |_| panic!("no service to ask"),
            Duration::from_secs(1),
            STEP,
        );
        assert_eq!(quit, ServiceQuit::NotRunning);
    }

    #[test]
    fn the_recorded_process_is_asked_and_its_end_is_waited_for() {
        let scratch = tempfile::tempdir().unwrap();
        let lock = Mutex::new(Some(
            ServiceLock::acquire(scratch.path(), Duration::ZERO, STEP).unwrap(),
        ));
        let asked = Mutex::new(Vec::new());
        let quit = ask_service_to_quit(
            scratch.path(),
            |process| {
                asked.lock().unwrap().push(process);
                lock.lock().unwrap().take();
                QuitDelivery::Asked
            },
            Duration::from_secs(10),
            STEP,
        );
        assert_eq!(quit, ServiceQuit::Ended);
        assert_eq!(*asked.lock().unwrap(), vec![std::process::id()]);
    }

    #[test]
    fn a_service_that_does_not_end_is_still_running_after_the_wait() {
        let scratch = tempfile::tempdir().unwrap();
        let _lock = ServiceLock::acquire(scratch.path(), Duration::ZERO, STEP).unwrap();
        let started = Instant::now();
        let quit = ask_service_to_quit(
            scratch.path(),
            |_| QuitDelivery::Asked,
            Duration::from_millis(200),
            STEP,
        );
        assert_eq!(quit, ServiceQuit::Running(QuitDelivery::Asked));
        assert!(started.elapsed() >= Duration::from_millis(200));
    }

    #[test]
    fn a_refused_request_is_not_mine_and_waits_for_nothing() {
        let scratch = tempfile::tempdir().unwrap();
        let _lock = ServiceLock::acquire(scratch.path(), Duration::ZERO, STEP).unwrap();
        let started = Instant::now();
        let quit = ask_service_to_quit(
            scratch.path(),
            |_| QuitDelivery::NotMine,
            Duration::from_secs(10),
            STEP,
        );
        assert_eq!(quit, ServiceQuit::Running(QuitDelivery::NotMine));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_lock_with_no_record_is_not_asked() {
        let scratch = tempfile::tempdir().unwrap();
        let _lock = ServiceLock::acquire(scratch.path(), Duration::ZERO, STEP).unwrap();
        std::fs::remove_file(
            scratch
                .path()
                .join(crate::constants::SERVICE_PROCESS_FILE_NAME),
        )
        .unwrap();
        let quit = ask_service_to_quit(
            scratch.path(),
            |_| panic!("no record to ask"),
            Duration::from_secs(1),
            STEP,
        );
        assert_eq!(quit, ServiceQuit::Running(QuitDelivery::Unreachable));
    }
}
