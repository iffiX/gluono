//! The lock a process takes to change `config.json` or `secrets.json`. It
//! works between processes on Linux, macOS and Windows.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;

use crate::constants::CONFIG_LOCK_FILE_NAME;

/// The lock of a configuration root. Dropping it releases the lock.
#[derive(Debug)]
pub struct ConfigLock {
    file: File,
}

impl ConfigLock {
    /// Waits for the lock of a configuration root and takes it. The root and
    /// its lock file are created when they do not exist.
    ///
    /// # Errors
    ///
    /// Returns the [`io::Error`] of creating or locking the lock file.
    pub fn acquire(config_root: &Path) -> io::Result<Self> {
        fs::create_dir_all(config_root)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(config_root.join(CONFIG_LOCK_FILE_NAME))?;
        file.lock()?;
        Ok(Self { file })
    }
}

impl Drop for ConfigLock {
    fn drop(&mut self) {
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
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_second_lock_waits_for_the_first() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("root");
        let first = ConfigLock::acquire(&root).unwrap();
        let (sender, receiver) = mpsc::channel();
        let waiter = {
            let root = root.clone();
            thread::spawn(move || {
                let second = ConfigLock::acquire(&root).unwrap();
                sender.send(()).unwrap();
                drop(second);
            })
        };
        assert_eq!(
            receiver.recv_timeout(Duration::from_millis(200)),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
        drop(first);
        receiver.recv_timeout(Duration::from_secs(30)).unwrap();
        waiter.join().unwrap();
    }
}
