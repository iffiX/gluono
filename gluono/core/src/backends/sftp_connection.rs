//! One SFTP connection: the program that carries it, the requests in flight
//! by id, and the tasks that write the requests and read the replies.

use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use bytes::{Bytes, BytesMut};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Child;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::Sleep;

use crate::backends::sftp_packet::{
    SftpReply, SftpRequest, init_packet, parse_reply, parse_u64_fields, parse_version,
};
use crate::constants::{
    SFTP_CHUNK_BYTES_DEFAULT, SFTP_CHUNK_BYTES_MAX, SFTP_EXTENSION_COPY_DATA, SFTP_EXTENSION_FSYNC,
    SFTP_EXTENSION_LIMITS, SFTP_EXTENSION_POSIX_RENAME, SFTP_OPEN_TIMEOUT, SFTP_PACKET_EXTENDED,
    SFTP_PACKET_LENGTH_MAX, SFTP_REPLY_TIMEOUT, SFTP_SSH_ERROR_BYTES_MAX,
    SFTP_SSH_HOST_KEY_CHANGED_LINES, SFTP_SSH_HOST_KEY_UNKNOWN_LINES, SFTP_SSH_HOST_UNKNOWN_LINES,
    SFTP_SSH_KEY_REFUSED_LINES, SFTP_SSH_SUBSYSTEM_MISSING_LINES, SFTP_VERSION,
};
use crate::errors::{ProgramRunError, SshFailure, StorageRequestError};
use crate::system::{SftpChannel, SftpCommand};

/// Returns the failure `ssh`'s standard error names, and its last line.
pub(super) fn ssh_failure_of(errors: &str) -> (SshFailure, String) {
    let tables: [(&[&str], SshFailure); 5] = [
        (&SFTP_SSH_HOST_KEY_CHANGED_LINES, SshFailure::HostKeyChanged),
        (&SFTP_SSH_HOST_KEY_UNKNOWN_LINES, SshFailure::HostKeyUnknown),
        (&SFTP_SSH_KEY_REFUSED_LINES, SshFailure::KeyRefused),
        (&SFTP_SSH_HOST_UNKNOWN_LINES, SshFailure::HostUnknown),
        (
            &SFTP_SSH_SUBSYSTEM_MISSING_LINES,
            SshFailure::SubsystemMissing,
        ),
    ];
    let failure = tables
        .iter()
        .find(|(lines, _)| lines.iter().any(|line| errors.contains(line)))
        .map_or(SshFailure::Other, |(_, failure)| *failure);
    let last = errors
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .unwrap_or_default()
        .to_owned();
    (failure, last)
}

/// One open connection to an SFTP server.
pub(super) struct SftpConnection {
    outgoing: mpsc::UnboundedSender<Bytes>,
    shared: Arc<SharedState>,
    features: SftpFeatures,
    tasks: [JoinHandle<()>; 3],
    _child: Child,
}

impl SftpConnection {
    /// Starts the program, exchanges the versions and reads the server's
    /// limits.
    ///
    /// # Arguments
    ///
    /// * `host` - The host the program connects to, named in its failure.
    ///
    /// # Errors
    ///
    /// * [`StorageRequestError::SshFailed`] when the program could not start,
    ///   or ended before the server's version.
    /// * [`StorageRequestError::AnswerInvalid`] for a server of another
    ///   protocol.
    pub(super) async fn open(
        command: &SftpCommand,
        host: &str,
    ) -> Result<Self, StorageRequestError> {
        let channel = command.start().map_err(|error| match error {
            ProgramRunError::NotInstalled { program } => StorageRequestError::SshFailed {
                host: host.to_owned(),
                failure: SshFailure::ProgramMissing,
                message: program,
            },
            other => StorageRequestError::Io(io::Error::other(other)),
        })?;
        let SftpChannel {
            mut child,
            mut input,
            mut output,
            errors,
        } = channel;
        let error_text = Arc::new(Mutex::new(Vec::new()));
        let mut stderr_task = Some(tokio::spawn(keep_error_text(
            errors,
            Arc::clone(&error_text),
        )));
        let opened = tokio::time::timeout(SFTP_OPEN_TIMEOUT, async {
            input.write_all(&init_packet(SFTP_VERSION)).await?;
            input.flush().await?;
            read_packet(&mut output).await
        })
        .await;
        let version = match opened {
            Ok(Ok(Some(packet))) => packet,
            Ok(Ok(None) | Err(_)) | Err(_) => {
                // The program ended or stalled before SFTP: its standard error names why.
                let _ = child.start_kill();
                let _ = tokio::time::timeout(SFTP_REPLY_TIMEOUT, child.wait()).await;
                if let Some(task) = stderr_task.take() {
                    let _ = tokio::time::timeout(SFTP_REPLY_TIMEOUT, task).await;
                }
                let text = error_text
                    .lock()
                    .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                    .unwrap_or_default();
                let (failure, message) = ssh_failure_of(&text);
                let failure = match (failure, opened) {
                    (SshFailure::Other, Err(_)) => SshFailure::TimedOut,
                    (failure, _) => failure,
                };
                return Err(StorageRequestError::SshFailed {
                    host: host.to_owned(),
                    failure,
                    message,
                });
            }
        };
        let (_, extensions) = parse_version(&version).ok_or(StorageRequestError::AnswerInvalid)?;
        let has = |name: &str| extensions.iter().any(|(extension, _)| extension == name);
        let mut features = SftpFeatures {
            has_posix_rename: has(SFTP_EXTENSION_POSIX_RENAME),
            has_copy_data: has(SFTP_EXTENSION_COPY_DATA),
            has_fsync: has(SFTP_EXTENSION_FSYNC),
            read_max: SFTP_CHUNK_BYTES_DEFAULT,
            write_max: SFTP_CHUNK_BYTES_DEFAULT,
        };
        let shared = Arc::new(SharedState {
            pending: Mutex::new(Pending {
                waiting: HashMap::new(),
                is_closed: false,
            }),
            next_id: AtomicU32::new(1),
            users: AtomicUsize::new(0),
            error_text,
        });
        let (outgoing, requests) = mpsc::unbounded_channel();
        let writer = tokio::spawn(write_requests(input, requests, Arc::clone(&shared)));
        let reader = tokio::spawn(read_replies(output, Arc::clone(&shared)));
        let stderr_task = stderr_task.unwrap_or_else(|| tokio::spawn(async {}));
        let mut connection = Self {
            outgoing,
            shared,
            features,
            tasks: [writer, reader, stderr_task],
            _child: child,
        };
        if has(SFTP_EXTENSION_LIMITS) {
            let reply = connection
                .request(|id| {
                    SftpRequest::new(SFTP_PACKET_EXTENDED, id)
                        .string(SFTP_EXTENSION_LIMITS.as_bytes())
                        .finish()
                })
                .await?;
            if let SftpReply::Extended(data) = reply
                && let Some(limits) = parse_u64_fields(&data, 3)
                && let [_, read_max, write_max] = limits.as_slice()
            {
                let usable = |limit: u64| match limit {
                    0 => SFTP_CHUNK_BYTES_DEFAULT,
                    limit => limit.min(SFTP_CHUNK_BYTES_MAX),
                };
                features.read_max = usable(*read_max);
                features.write_max = usable(*write_max);
                connection.features = features;
            }
        }
        Ok(connection)
    }

    /// Returns what the server offers.
    pub(super) fn features(&self) -> &SftpFeatures {
        &self.features
    }

    /// Returns whether the connection has ended. A request on it fails.
    pub(super) fn is_closed(&self) -> bool {
        self.shared
            .pending
            .lock()
            .map_or(true, |pending| pending.is_closed)
    }

    /// Returns how many operations use the connection now.
    pub(super) fn users(&self) -> usize {
        self.shared.users.load(Ordering::Relaxed)
    }

    /// Counts one more operation on the connection until the guard is
    /// dropped.
    pub(super) fn use_guard(self: &Arc<Self>) -> ConnectionUse {
        self.shared.users.fetch_add(1, Ordering::Relaxed);
        ConnectionUse {
            connection: Arc::clone(self),
        }
    }

    /// Sends a request whose packet `build` makes from its id, and returns
    /// its reply to come.
    pub(super) fn send(&self, build: impl FnOnce(u32) -> Bytes) -> PendingReply {
        let id = self.shared.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = oneshot::channel();
        let is_sent = match self.shared.pending.lock() {
            Ok(mut pending) if !pending.is_closed => {
                pending.waiting.insert(id, sender);
                let is_sent = self.outgoing.send(build(id)).is_ok();
                if !is_sent {
                    pending.is_closed = true;
                    pending.waiting.clear();
                }
                is_sent
            }
            _ => false,
        };
        PendingReply {
            receiver: is_sent.then_some(receiver),
            shared: Arc::clone(&self.shared),
            deadline: Some(Box::pin(tokio::time::sleep(SFTP_REPLY_TIMEOUT))),
        }
    }

    /// Sends a request and waits for its reply.
    ///
    /// # Errors
    ///
    /// Returns [`StorageRequestError::Io`] when the connection ended or the
    /// reply took longer than its timeout.
    pub(super) async fn request(
        &self,
        build: impl FnOnce(u32) -> Bytes,
    ) -> Result<SftpReply, StorageRequestError> {
        self.send(build).await
    }

    /// Sends a request and waits for its reply with no time limit: a flush
    /// or a copy on the server, whose time grows with the object's size.
    ///
    /// # Errors
    ///
    /// Returns [`StorageRequestError::Io`] when the connection ended.
    pub(super) async fn request_unbounded(
        &self,
        build: impl FnOnce(u32) -> Bytes,
    ) -> Result<SftpReply, StorageRequestError> {
        let mut reply = self.send(build);
        reply.deadline = None;
        reply.await
    }

    /// Ends the connection. Every request in flight fails.
    #[cfg(test)]
    pub(super) fn close(&self) {
        self.shared.close();
    }
}

impl Drop for SftpConnection {
    fn drop(&mut self) {
        self.shared.close();
        for task in &self.tasks {
            task.abort();
        }
    }
}

/// What a server offers beyond version 3, and its largest read and write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SftpFeatures {
    /// `posix-rename@openssh.com`: a rename over an existing file.
    pub(super) has_posix_rename: bool,
    /// `copy-data`: a copy between two open files on the server.
    pub(super) has_copy_data: bool,
    /// `fsync@openssh.com`: a flush of an open file to the disk.
    pub(super) has_fsync: bool,
    /// The most bytes of one read.
    pub(super) read_max: u64,
    /// The most bytes of one write.
    pub(super) write_max: u64,
}

/// One operation's use of a connection, counted while it lives.
pub(super) struct ConnectionUse {
    connection: Arc<SftpConnection>,
}

impl std::ops::Deref for ConnectionUse {
    type Target = SftpConnection;

    fn deref(&self) -> &SftpConnection {
        &self.connection
    }
}

impl Drop for ConnectionUse {
    fn drop(&mut self) {
        self.connection.shared.users.fetch_sub(1, Ordering::Relaxed);
    }
}

/// The reply a request waits for. It fails when the connection ends or,
/// with a deadline, when no reply came within [`SFTP_REPLY_TIMEOUT`] of the
/// request.
pub(super) struct PendingReply {
    receiver: Option<oneshot::Receiver<SftpReply>>,
    shared: Arc<SharedState>,
    deadline: Option<Pin<Box<Sleep>>>,
}

impl Future for PendingReply {
    type Output = Result<SftpReply, StorageRequestError>;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let Some(receiver) = self.receiver.as_mut() else {
            return Poll::Ready(Err(self.shared.lost()));
        };
        match Pin::new(receiver).poll(context) {
            Poll::Ready(Ok(reply)) => return Poll::Ready(Ok(reply)),
            Poll::Ready(Err(_)) => return Poll::Ready(Err(self.shared.lost())),
            Poll::Pending => {}
        }
        let Some(deadline) = self.deadline.as_mut() else {
            return Poll::Pending;
        };
        match deadline.as_mut().poll(context) {
            Poll::Ready(()) => {
                self.shared.close();
                Poll::Ready(Err(StorageRequestError::Io(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "the SFTP server sent no reply in time",
                ))))
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

/// The state the connection shares with its tasks.
struct SharedState {
    pending: Mutex<Pending>,
    next_id: AtomicU32,
    users: AtomicUsize,
    error_text: Arc<Mutex<Vec<u8>>>,
}

impl SharedState {
    /// Marks the connection ended and fails every request in flight.
    fn close(&self) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.is_closed = true;
            pending.waiting.clear();
        }
    }

    /// Returns the error of a request on an ended connection, with the last
    /// line the program wrote to its standard error.
    fn lost(&self) -> StorageRequestError {
        let text = self
            .error_text
            .lock()
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .unwrap_or_default();
        let (_, last) = ssh_failure_of(&text);
        let message = if last.is_empty() {
            "the SFTP connection ended".to_owned()
        } else {
            format!("the SFTP connection ended: {last}")
        };
        StorageRequestError::Io(io::Error::new(io::ErrorKind::ConnectionAborted, message))
    }
}

/// Marks the connection ended when a task of it ends, by its last line or
/// with the runtime that ran it.
struct CloseOnExit(Arc<SharedState>);

impl Drop for CloseOnExit {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// The requests waiting for a reply, by id.
struct Pending {
    waiting: HashMap<u32, oneshot::Sender<SftpReply>>,
    is_closed: bool,
}

/// Reads one packet, its length first, or `None` at the end of the stream.
async fn read_packet(output: &mut (impl AsyncRead + Unpin)) -> io::Result<Option<Bytes>> {
    let mut length = [0_u8; 4];
    match output.read_exact(&mut length).await {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    }
    let length = u32::from_be_bytes(length) as usize;
    if length == 0 || length > SFTP_PACKET_LENGTH_MAX {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "an SFTP packet of an invalid length",
        ));
    }
    let mut packet = BytesMut::zeroed(length);
    output.read_exact(&mut packet).await?;
    Ok(Some(packet.freeze()))
}

/// Writes each request to the program's standard input until the
/// connection is dropped or the pipe fails.
async fn write_requests(
    mut input: tokio::process::ChildStdin,
    mut requests: mpsc::UnboundedReceiver<Bytes>,
    shared: Arc<SharedState>,
) {
    let _closed = CloseOnExit(Arc::clone(&shared));
    while let Some(packet) = requests.recv().await {
        if input.write_all(&packet).await.is_err() {
            break;
        }
        if requests.is_empty() && input.flush().await.is_err() {
            break;
        }
    }
    shared.close();
}

/// Reads each reply and hands it to its request, until the stream ends or
/// a packet does not read.
async fn read_replies(mut output: tokio::process::ChildStdout, shared: Arc<SharedState>) {
    let _closed = CloseOnExit(Arc::clone(&shared));
    while let Ok(Some(packet)) = read_packet(&mut output).await {
        let Some((id, reply)) = parse_reply(packet) else {
            break;
        };
        let sender = match shared.pending.lock() {
            Ok(mut pending) => pending.waiting.remove(&id),
            Err(_) => break,
        };
        if let Some(sender) = sender {
            // A request whose waiter is gone drops its reply.
            let _ = sender.send(reply);
        }
    }
    shared.close();
}

/// Keeps the last bytes of the program's standard error.
async fn keep_error_text(mut errors: tokio::process::ChildStderr, text: Arc<Mutex<Vec<u8>>>) {
    let mut buffer = [0_u8; 4096];
    while let Ok(read) = errors.read(&mut buffer).await {
        let Some(bytes) = buffer.get(..read).filter(|bytes| !bytes.is_empty()) else {
            break;
        };
        if let Ok(mut text) = text.lock() {
            text.extend_from_slice(bytes);
            let excess = text.len().saturating_sub(SFTP_SSH_ERROR_BYTES_MAX);
            text.drain(..excess);
        }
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

    #[test]
    fn ssh_s_error_text_names_its_failure() {
        let cases = [
            (
                "@@@@\nWARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!\nHost key verification failed.\n",
                SshFailure::HostKeyChanged,
            ),
            (
                "No ED25519 host key is known for nas and you have requested strict checking.\nHost key verification failed.\r\n",
                SshFailure::HostKeyUnknown,
            ),
            (
                "user@nas: Permission denied (publickey).\n",
                SshFailure::KeyRefused,
            ),
            (
                "ssh: Could not resolve hostname nas: Name or service not known\n",
                SshFailure::HostUnknown,
            ),
            (
                "subsystem request failed on channel 0\n",
                SshFailure::SubsystemMissing,
            ),
            (
                "ssh: connect to host nas port 22: Connection refused\n",
                SshFailure::Other,
            ),
        ];
        for (text, failure) in cases {
            assert_eq!(ssh_failure_of(text).0, failure, "{text}");
        }
        assert_eq!(
            ssh_failure_of("ssh: connect to host nas port 22: Connection refused\n\n").1,
            "ssh: connect to host nas port 22: Connection refused"
        );
    }
}
