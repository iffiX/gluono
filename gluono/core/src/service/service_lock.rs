//! The lock a running service holds, `service.lock` of the state root, and
//! the record of its process id, `service.pid`. One service runs for each
//! account. The system releases the lock when its process ends, however it
//! ends.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::constants::{SERVICE_LOCK_FILE_NAME, SERVICE_PROCESS_FILE_NAME};

/// Returns whether a service of this account holds its lock. A lock that
/// cannot be checked counts as free.
///
/// # Arguments
///
/// * `state_root` - The state root of the account, the `--dev` root's under
///   `--dev`.
pub fn is_service_running(state_root: &Path) -> bool {
    let Ok(file) = File::open(state_root.join(SERVICE_LOCK_FILE_NAME)) else {
        return false;
    };
    match file.try_lock_shared() {
        Ok(()) => {
            // Closing the file releases the lock as well.
            let _ = file.unlock();
            false
        }
        Err(TryLockError::WouldBlock) => true,
        Err(TryLockError::Error(_)) => false,
    }
}

/// Returns the process id the holder of the lock recorded, or `None` when
/// no record can be read.
///
/// # Arguments
///
/// * `state_root` - The state root of the account.
pub fn read_service_process(state_root: &Path) -> Option<u32> {
    fs::read_to_string(state_root.join(SERVICE_PROCESS_FILE_NAME))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// The lock of a running service. Dropping it deletes the record of the
/// process id and releases the lock.
#[derive(Debug)]
pub struct ServiceLock {
    file: File,
    record: PathBuf,
}

impl ServiceLock {
    /// Takes the lock of a state root, and tries again every step until the
    /// wait ends, then records this process's id beside it. The root and
    /// the lock file are created when they do not exist. It blocks its
    /// thread.
    ///
    /// # Arguments
    ///
    /// * `wait` - How long another holder is waited for. A check of the lock
    ///   holds it for an instant.
    /// * `step` - The pause between two attempts.
    ///
    /// # Errors
    ///
    /// Returns the [`io::Error`] of creating or locking the lock file, of the
    /// kind [`io::ErrorKind::WouldBlock`] when another process holds the
    /// lock past the wait.
    pub fn acquire(state_root: &Path, wait: Duration, step: Duration) -> io::Result<Self> {
        fs::create_dir_all(state_root)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(state_root.join(SERVICE_LOCK_FILE_NAME))?;
        let deadline = Instant::now() + wait;
        loop {
            match file.try_lock() {
                Ok(()) => {
                    let record = state_root.join(SERVICE_PROCESS_FILE_NAME);
                    // A record that cannot be written leaves `gluono deinit`
                    // its stop without a request.
                    let _ = fs::write(&record, std::process::id().to_string());
                    return Ok(Self { file, record });
                }
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(step);
                }
                Err(TryLockError::WouldBlock) => return Err(io::ErrorKind::WouldBlock.into()),
                Err(TryLockError::Error(error)) => return Err(error),
            }
        }
    }
}

impl Drop for ServiceLock {
    fn drop(&mut self) {
        // A record left behind names a process that holds no lock, and no
        // reader reads it then.
        let _ = fs::remove_file(&self.record);
        // Closing the file releases the lock as well.
        let _ = self.file.unlock();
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

    const STEP: Duration = Duration::from_millis(10);

    #[test]
    fn a_held_lock_refuses_a_second_holder_and_shows_the_service_running() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("state");
        assert!(!is_service_running(&root));
        let first = ServiceLock::acquire(&root, Duration::ZERO, STEP).unwrap();
        assert!(is_service_running(&root));
        let error = ServiceLock::acquire(&root, Duration::from_millis(50), STEP).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(read_service_process(&root), Some(std::process::id()));
        drop(first);
        assert!(!is_service_running(&root));
        assert_eq!(read_service_process(&root), None);
        let second = ServiceLock::acquire(&root, Duration::ZERO, STEP).unwrap();
        assert!(is_service_running(&root));
        drop(second);
    }

    #[test]
    fn a_check_does_not_keep_a_starting_service_from_its_lock() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("state");
        fs::create_dir_all(&root).unwrap();
        let checker = File::create(root.join(SERVICE_LOCK_FILE_NAME)).unwrap();
        checker.try_lock_shared().unwrap();
        let starting = std::thread::spawn({
            let root = root.clone();
            move || ServiceLock::acquire(&root, Duration::from_secs(30), STEP)
        });
        std::thread::sleep(Duration::from_millis(50));
        checker.unlock().unwrap();
        let lock = starting.join().unwrap().unwrap();
        assert!(is_service_running(&root));
        drop(lock);
    }
}
