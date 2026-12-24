//! The service's log: one line per request, start, stop and failure, in
//! `service.log` of the state root and on the standard error. The file is
//! rotated at 5 MB, with one old file kept.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tokio::fs::{self, File, OpenOptions};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinHandle;

use crate::backends::amz_stamps;
use crate::constants::{
    SERVICE_LOG_FILE_NAME, SERVICE_LOG_OID_LENGTH, SERVICE_LOG_OLD_FILE_NAME, SERVICE_LOG_SIZE_MAX,
};

/// Returns a request's path for a log line, each oid in it shortened to its
/// first characters.
pub(super) fn log_path(path: &str) -> String {
    path.split('/')
        .map(|segment| {
            let is_oid =
                segment.len() == 64 && segment.bytes().all(|byte| byte.is_ascii_hexdigit());
            match segment.get(..SERVICE_LOG_OID_LENGTH) {
                Some(start) if is_oid => format!("{start}…"),
                _ => segment.to_owned(),
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Returns an error and each of its sources, joined by `: `, for a log
/// line.
pub(super) fn error_chain(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

/// The service's log. Each clone sends its lines to one writer task.
#[derive(Debug, Clone)]
pub(super) struct ServiceLog {
    sender: UnboundedSender<LogEntry>,
}

impl ServiceLog {
    /// Starts the writer task of a state root's log.
    ///
    /// # Arguments
    ///
    /// * `is_on_stderr` - Whether each line is also written to the standard
    ///   error.
    pub(super) fn start(state_root: &Path, is_on_stderr: bool) -> (Self, JoinHandle<()>) {
        let (sender, receiver) = mpsc::unbounded_channel();
        let writer = tokio::spawn(write_entries(
            receiver,
            state_root.to_path_buf(),
            is_on_stderr,
        ));
        (Self { sender }, writer)
    }

    /// Writes a line after the moment's stamp. A line names no key, no
    /// `Authorization` and no signed address.
    pub(super) fn write(&self, text: &str) {
        let (_, stamp) = amz_stamps(SystemTime::now());
        // A log whose writer ended drops the line.
        let _ = self
            .sender
            .send(LogEntry::Line(format!("{stamp} {text}\n")));
    }

    /// Ends the writer task after the lines sent before.
    pub(super) fn close(&self) {
        // A writer that ended already is closed.
        let _ = self.sender.send(LogEntry::Close);
    }

    /// Returns a log with no writer task, and the receiver of its lines.
    #[cfg(test)]
    pub(super) fn to_channel() -> (Self, LogLines) {
        let (sender, receiver) = mpsc::unbounded_channel();
        (Self { sender }, LogLines { receiver })
    }
}

/// The lines of a log with no writer task, for a test.
#[cfg(test)]
pub(super) struct LogLines {
    receiver: UnboundedReceiver<LogEntry>,
}

#[cfg(test)]
impl LogLines {
    /// Returns the next line without its stamp, or `None` once the log is
    /// closed or dropped.
    pub(super) async fn next(&mut self) -> Option<String> {
        match self.receiver.recv().await? {
            LogEntry::Line(line) => line
                .trim_end()
                .split_once(' ')
                .map(|(_, text)| text.to_owned()),
            LogEntry::Close => None,
        }
    }
}

/// What the writer task receives.
#[derive(Debug)]
enum LogEntry {
    Line(String),
    Close,
}

/// Writes each line to the file and the standard error, and rotates the
/// file at its size limit. A file that cannot be written drops its lines,
/// and the standard error still has them.
async fn write_entries(
    mut receiver: UnboundedReceiver<LogEntry>,
    state_root: PathBuf,
    is_on_stderr: bool,
) {
    let path = state_root.join(SERVICE_LOG_FILE_NAME);
    let old_path = state_root.join(SERVICE_LOG_OLD_FILE_NAME);
    let _ = fs::create_dir_all(&state_root).await;
    let mut file = open_log(&path).await;
    let mut size = fs::metadata(&path)
        .await
        .map_or(0, |metadata| metadata.len());
    let mut stderr = tokio::io::stderr();
    while let Some(LogEntry::Line(line)) = receiver.recv().await {
        if is_on_stderr {
            let _ = stderr.write_all(line.as_bytes()).await;
        }
        if let Some(open) = file.as_mut()
            && open.write_all(line.as_bytes()).await.is_ok()
        {
            size += line.len() as u64;
        }
        if size >= SERVICE_LOG_SIZE_MAX {
            // A file dropped with a write in flight ends it after the drop.
            if let Some(mut full) = file.take() {
                let _ = full.flush().await;
            }
            let _ = fs::rename(&path, &old_path).await;
            file = open_log(&path).await;
            size = 0;
        }
    }
    if let Some(mut open) = file {
        let _ = open.flush().await;
    }
}

/// Opens the log for appending, creating it when missing.
async fn open_log(path: &Path) -> Option<File> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .await
        .ok()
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

    const OID: &str = "01ecf47a5b5b4b0b6d3a4f0f0c1e8a5c2d7e9f1a3b4c5d6e7f8091a2b3c4d5e6";

    #[test]
    fn an_oid_in_a_path_is_shortened() {
        assert_eq!(
            log_path(&format!("/s/lab-nas/acct/repo/objects/{OID}")),
            "/s/lab-nas/acct/repo/objects/01ecf47a…"
        );
        assert_eq!(
            log_path("/s/lab-nas/acct/repo/objects/batch"),
            "/s/lab-nas/acct/repo/objects/batch"
        );
    }

    #[tokio::test]
    async fn lines_reach_the_file_in_order_and_the_file_rotates() {
        let scratch = tempfile::tempdir().unwrap();
        let state_root = scratch.path().join("state");
        let (log, writer) = ServiceLog::start(&state_root, false);
        log.write("first");
        log.write("second");
        log.close();
        writer.await.unwrap();
        let text = std::fs::read_to_string(state_root.join("service.log")).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(lines[0].ends_with("Z first"), "{text}");
        assert!(lines[1].ends_with("Z second"), "{text}");

        let filler = "x".repeat(1024 * 1024);
        let (log, writer) = ServiceLog::start(&state_root, false);
        for _ in 0..6 {
            log.write(&filler);
        }
        log.write("after the rotation");
        log.close();
        writer.await.unwrap();
        let old = std::fs::metadata(state_root.join("service.log.1")).unwrap();
        assert!(old.len() >= SERVICE_LOG_SIZE_MAX, "{}", old.len());
        let current = std::fs::read_to_string(state_root.join("service.log")).unwrap();
        assert!(current.len() < 3 * 1024 * 1024, "{}", current.len());
        assert!(current.contains("after the rotation"));
    }
}
