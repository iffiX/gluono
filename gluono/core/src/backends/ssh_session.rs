//! The SSH connection of an SFTP storage: the TCP connection, the host's
//! key against the one the storage holds, the sign-in by password or by
//! private key, and the channel of the `sftp` subsystem.

use std::any::Any;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use russh::ChannelMsg;
use russh::client::{self, Config, Handle};
use russh::keys::{HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;

use crate::config::UnknownFields;
use crate::config::{Secret, SftpPrivateKey, StorageKey};
use crate::constants::{
    SFTP_KEEPALIVE_INTERVAL, SFTP_KEEPALIVE_MAX, SFTP_OPEN_TIMEOUT, SFTP_SUBSYSTEM,
};
use crate::errors::{ShownHostKey, SshFailure, StorageRequestError};

/// Where an SFTP storage's connection goes and how it signs in.
#[derive(Clone)]
pub(super) struct SshTarget {
    /// The server's host name or address.
    pub(super) host: String,
    /// The server's port.
    pub(super) port: u16,
    /// The account on the server.
    pub(super) user: String,
    /// What signs in.
    pub(super) sign_in: SshSignIn,
    /// The server's key the connection accepts.
    pub(super) host_key: PublicKey,
    /// The time an open of the connection waits, through the sign-in and
    /// the subsystem.
    pub(super) open_timeout: Duration,
}

/// What signs in to an SFTP storage: a password, or a private key's text,
/// decoded at the first connection.
#[derive(Clone)]
pub(super) enum SshSignIn {
    /// A password.
    Password(Secret),
    /// A private key.
    Key {
        /// The key file's text.
        text: Secret,
        /// The key's passphrase.
        passphrase: Option<Secret>,
        /// The key once decoded, or why it does not decode.
        decoded: Arc<OnceLock<Result<Arc<PrivateKey>, SshFailure>>>,
    },
}

impl SshSignIn {
    /// Returns what signs in with an SFTP storage's key from `secrets.json`,
    /// or `None` for a key of another kind or none.
    pub(super) fn of_key(key: Option<&StorageKey>) -> Option<Self> {
        match key {
            Some(StorageKey::SftpPassword(password)) => {
                Some(Self::Password(password.password.clone()))
            }
            Some(StorageKey::SftpPrivateKey(key)) => Some(Self::Key {
                text: key.private_key.clone(),
                passphrase: key.passphrase.clone(),
                decoded: Arc::new(OnceLock::new()),
            }),
            Some(StorageKey::S3(_) | StorageKey::Unknown(_)) | None => None,
        }
    }
}

/// Returns a private key decoded on tokio's blocking threads, once.
async fn decoded_key(
    text: &Secret,
    passphrase: Option<&Secret>,
    decoded: &Arc<OnceLock<Result<Arc<PrivateKey>, SshFailure>>>,
) -> Result<Arc<PrivateKey>, SshFailure> {
    if let Some(result) = decoded.get() {
        return result.clone();
    }
    let (text, passphrase) = (text.clone(), passphrase.cloned());
    let result = tokio::task::spawn_blocking(move || {
        decode_private_key(text.expose(), passphrase.as_ref().map(Secret::expose)).map(Arc::new)
    })
    .await
    .unwrap_or(Err(SshFailure::KeyUnreadable));
    decoded.get_or_init(|| result).clone()
}

/// Decodes a private key from its file's text, with its passphrase when it
/// has one.
///
/// # Errors
///
/// * [`SshFailure::PassphraseMissing`] for a key with a passphrase and none
///   given.
/// * [`SshFailure::PassphraseWrong`] for a key the passphrase does not open.
/// * [`SshFailure::KeyUnreadable`] for text that holds no private key.
pub(super) fn decode_private_key(
    text: &str,
    passphrase: Option<&str>,
) -> Result<PrivateKey, SshFailure> {
    let passphrase = passphrase.filter(|passphrase| !passphrase.is_empty());
    match russh::keys::decode_secret_key(text, None) {
        Ok(key) => Ok(key),
        Err(russh::keys::Error::KeyIsEncrypted) => match passphrase {
            None => Err(SshFailure::PassphraseMissing),
            Some(passphrase) => russh::keys::decode_secret_key(text, Some(passphrase))
                .map_err(|_| SshFailure::PassphraseWrong),
        },
        Err(_) => match passphrase {
            // A PEM key with a passphrase reads only with it.
            Some(passphrase) if text.contains("ENCRYPTED") => {
                russh::keys::decode_secret_key(text, Some(passphrase))
                    .map_err(|_| SshFailure::PassphraseWrong)
            }
            None if text.contains("ENCRYPTED") => Err(SshFailure::PassphraseMissing),
            _ => Err(SshFailure::KeyUnreadable),
        },
    }
}

/// Returns the private key of a key file's text and passphrase as
/// `secrets.json` keeps it, once its text decodes.
///
/// # Errors
///
/// Returns the [`SshFailure`] of [`decode_private_key`].
pub(super) fn checked_private_key(
    name: &str,
    text: String,
    passphrase: Option<Secret>,
) -> Result<SftpPrivateKey, SshFailure> {
    let passphrase = passphrase.filter(|passphrase| !passphrase.expose().is_empty());
    decode_private_key(&text, passphrase.as_ref().map(Secret::expose))?;
    Ok(SftpPrivateKey {
        name: name.to_owned(),
        private_key: Secret::new(text),
        passphrase,
        unknown_fields: UnknownFields::default(),
    })
}

/// Returns a public key's type, as `ssh-ed25519`, and its SHA-256
/// fingerprint, as `SHA256:<Base64>`.
pub(super) fn key_facts(key: &PublicKey) -> (String, String) {
    (
        key.algorithm().as_str().to_owned(),
        key.fingerprint(HashAlg::Sha256).to_string(),
    )
}

/// Returns a public key as `config.json` keeps it: its type and its key in
/// Base64, with no comment.
pub(super) fn host_key_text(key: &PublicKey) -> String {
    let mut key = key.clone();
    key.set_comment("");
    key.to_openssh().unwrap_or_default().trim().to_owned()
}

/// Returns the public key `config.json` keeps, or `None` for text that is
/// no key.
pub(super) fn parse_host_key(text: &str) -> Option<PublicKey> {
    PublicKey::from_openssh(text).ok()
}

/// Returns the keys of a host that a `known_hosts` file names, hashed names
/// too. A missing file, or a line of it that does not read, names none.
pub(super) fn known_host_keys(known_hosts: &Path, host: &str, port: u16) -> Vec<PublicKey> {
    russh::keys::known_hosts::known_host_keys_path(host, port, known_hosts)
        .map(|keys| keys.into_iter().map(|(_, key)| key).collect())
        .unwrap_or_default()
}

/// The two halves of an open SFTP channel, and what keeps it open.
pub(super) struct SftpTransport {
    /// The channel's bytes from the server.
    pub(super) reader: Box<dyn AsyncRead + Send + Unpin>,
    /// The channel's bytes to the server.
    pub(super) writer: Box<dyn AsyncWrite + Send + Unpin>,
    /// The session the channel belongs to, closed when dropped.
    pub(super) session: Mutex<Box<dyn Any + Send>>,
}

/// Opens an SSH connection, signs in and opens the `sftp` subsystem, within
/// [`SFTP_OPEN_TIMEOUT`].
///
/// # Errors
///
/// Returns [`StorageRequestError::SshFailed`] with what failed.
pub(super) async fn open_sftp_channel(
    target: &SshTarget,
) -> Result<SftpTransport, StorageRequestError> {
    let failed = |failure: SshFailure, message: String| StorageRequestError::SshFailed {
        host: target.host.clone(),
        port: target.port,
        failure,
        message,
    };
    let seen = Arc::new(Mutex::new(None));
    let check = HostKeyCheck {
        expected: Some(target.host_key.clone()),
        seen: Arc::clone(&seen),
    };
    let opened = tokio::time::timeout(target.open_timeout, async {
        let mut session = connect(target, check).await?;
        sign_in(target, &mut session).await?;
        let mut channel = session
            .channel_open_session()
            .await
            .map_err(|error| failed(SshFailure::Other, error.to_string()))?;
        channel
            .request_subsystem(true, SFTP_SUBSYSTEM)
            .await
            .map_err(|error| failed(SshFailure::Other, error.to_string()))?;
        loop {
            match channel.wait().await {
                Some(ChannelMsg::Success) => break,
                Some(ChannelMsg::Failure | ChannelMsg::Close | ChannelMsg::Eof) | None => {
                    return Err(failed(SshFailure::SubsystemMissing, String::new()));
                }
                Some(_) => {}
            }
        }
        let (reader, writer) = tokio::io::split(channel.into_stream());
        Ok(SftpTransport {
            reader: Box::new(reader),
            writer: Box::new(writer),
            session: Mutex::new(Box::new(session)),
        })
    })
    .await;
    match opened {
        Ok(Ok(transport)) => Ok(transport),
        Ok(Err(StorageRequestError::SshFailed {
            failure: SshFailure::Other,
            ..
        })) if is_changed(&seen, &target.host_key) => {
            let (key_type, fingerprint) = seen_facts(&seen);
            Err(failed(
                SshFailure::HostKeyChanged(Box::new(ShownHostKey {
                    key_type,
                    fingerprint,
                })),
                String::new(),
            ))
        }
        Ok(Err(error)) => Err(error),
        Err(_) => Err(failed(SshFailure::TimedOut, String::new())),
    }
}

/// Returns the key a host shows, with no sign-in.
///
/// # Errors
///
/// Returns [`StorageRequestError::SshFailed`] when no connection opens or
/// no key comes within [`SFTP_OPEN_TIMEOUT`].
pub(super) async fn read_host_key(host: &str, port: u16) -> Result<PublicKey, StorageRequestError> {
    let seen = Arc::new(Mutex::new(None));
    let target_failure = |failure: SshFailure, message: String| StorageRequestError::SshFailed {
        host: host.to_owned(),
        port,
        failure,
        message,
    };
    let check = HostKeyCheck {
        expected: None,
        seen: Arc::clone(&seen),
    };
    let stream = tokio::time::timeout(SFTP_OPEN_TIMEOUT, async {
        let stream = tcp_connect(host, port).await?;
        // The check refuses every key, so the connection ends once the key is seen.
        let _ = client::connect_stream(Arc::new(session_config()), stream, check).await;
        Ok::<(), StorageRequestError>(())
    })
    .await;
    match stream {
        Ok(Ok(())) => {}
        Ok(Err(error)) => return Err(error),
        Err(_) => return Err(target_failure(SshFailure::TimedOut, String::new())),
    }
    seen.lock()
        .ok()
        .and_then(|seen| seen.clone())
        .ok_or_else(|| target_failure(SshFailure::Other, "the server showed no key".to_owned()))
}

/// The session's configuration: keepalives, and no Nagle delay.
fn session_config() -> Config {
    let mut config = Config::default();
    config.keepalive_interval = Some(SFTP_KEEPALIVE_INTERVAL);
    config.keepalive_max = SFTP_KEEPALIVE_MAX;
    config.nodelay = true;
    config
}

/// Opens a TCP connection to the first address of the host that answers.
///
/// # Errors
///
/// * [`SshFailure::HostUnknown`] when the name has no address.
/// * [`SshFailure::HostUnreachable`] when no address answers.
async fn tcp_connect(host: &str, port: u16) -> Result<TcpStream, StorageRequestError> {
    let failed = |failure: SshFailure, message: String| StorageRequestError::SshFailed {
        host: host.to_owned(),
        port,
        failure,
        message,
    };
    let addresses: Vec<_> = tokio::net::lookup_host((host, port))
        .await
        .map_err(|error| failed(SshFailure::HostUnknown, error.to_string()))?
        .collect();
    let mut last = io::Error::from(io::ErrorKind::NotFound);
    for address in addresses.iter() {
        match TcpStream::connect(address).await {
            Ok(stream) => return Ok(stream),
            Err(error) => last = error,
        }
    }
    if addresses.is_empty() {
        return Err(failed(SshFailure::HostUnknown, String::new()));
    }
    Err(failed(SshFailure::HostUnreachable, last.to_string()))
}

/// Opens the TCP connection and the SSH session, checking the host's key.
async fn connect(
    target: &SshTarget,
    check: HostKeyCheck,
) -> Result<Handle<HostKeyCheck>, StorageRequestError> {
    let stream = tcp_connect(&target.host, target.port).await?;
    client::connect_stream(Arc::new(session_config()), stream, check)
        .await
        .map_err(|error| StorageRequestError::SshFailed {
            host: target.host.clone(),
            port: target.port,
            failure: SshFailure::Other,
            message: error.to_string(),
        })
}

/// Signs in with the target's password or private key.
async fn sign_in(
    target: &SshTarget,
    session: &mut Handle<HostKeyCheck>,
) -> Result<(), StorageRequestError> {
    let failed = |failure: SshFailure, message: String| StorageRequestError::SshFailed {
        host: target.host.clone(),
        port: target.port,
        failure,
        message,
    };
    let (result, refused) = match &target.sign_in {
        SshSignIn::Password(password) => (
            session
                .authenticate_password(target.user.as_str(), password.expose())
                .await,
            SshFailure::PasswordRefused,
        ),
        SshSignIn::Key {
            text,
            passphrase,
            decoded,
        } => {
            let key = decoded_key(text, passphrase.as_ref(), decoded)
                .await
                .map_err(|failure| failed(failure, String::new()))?;
            let hash = session
                .best_supported_rsa_hash()
                .await
                .ok()
                .flatten()
                .flatten();
            (
                session
                    .authenticate_publickey(
                        target.user.as_str(),
                        PrivateKeyWithHashAlg::new(key, hash),
                    )
                    .await,
                SshFailure::KeyRefused,
            )
        }
    };
    match result {
        Ok(result) if result.success() => Ok(()),
        Ok(_) => Err(failed(refused, String::new())),
        Err(error) => Err(failed(SshFailure::Other, error.to_string())),
    }
}

/// Checks the key a host shows against the one expected, and keeps the key
/// it saw.
struct HostKeyCheck {
    /// The key the connection accepts, or `None` to accept none.
    expected: Option<PublicKey>,
    /// The key the host showed.
    seen: Arc<Mutex<Option<PublicKey>>>,
}

impl client::Handler for HostKeyCheck {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let shown = match server_public_key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
            PublicKeyOrCertificate::Certificate(certificate) => {
                PublicKey::from(certificate.public_key().clone())
            }
        };
        let is_expected = self
            .expected
            .as_ref()
            .is_some_and(|expected| expected.key_data() == shown.key_data());
        if let Ok(mut seen) = self.seen.lock() {
            *seen = Some(shown);
        }
        Ok(is_expected)
    }
}

/// Returns whether the host showed a key other than the expected one.
fn is_changed(seen: &Mutex<Option<PublicKey>>, expected: &PublicKey) -> bool {
    seen.lock().ok().is_some_and(|seen| {
        seen.as_ref()
            .is_some_and(|seen| seen.key_data() != expected.key_data())
    })
}

/// Returns the type and the fingerprint of the key the host showed.
fn seen_facts(seen: &Mutex<Option<PublicKey>>) -> (String, String) {
    seen.lock()
        .ok()
        .and_then(|seen| seen.as_ref().map(key_facts))
        .unwrap_or_default()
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
    use std::time::Duration;

    use russh::keys::ssh_key::LineEnding;
    use russh::keys::ssh_key::private::Ed25519Keypair;
    use russh::server::{self, Auth, ChannelOpenHandle, Msg, Session, VerifiedPublicKey};
    use russh::{Channel, ChannelId};
    use tokio::net::TcpListener;

    use super::*;

    const PASSWORD: &str = "gluono-sftp-test-password";

    /// Returns a new Ed25519 key.
    fn new_key() -> PrivateKey {
        let mut seed = [0_u8; 32];
        getrandom::fill(&mut seed).unwrap();
        PrivateKey::from(Ed25519Keypair::from_seed(&seed))
    }

    /// An SSH server that takes one password and one key, and has SFTP or
    /// not.
    #[derive(Clone)]
    struct TestServer {
        key: PublicKey,
        has_sftp: bool,
    }

    impl server::Handler for TestServer {
        type Error = russh::Error;

        async fn auth_password(&mut self, _: &str, password: &str) -> Result<Auth, Self::Error> {
            Ok(if password == PASSWORD {
                Auth::Accept
            } else {
                Auth::reject()
            })
        }

        async fn auth_publickey(
            &mut self,
            _: &str,
            key: VerifiedPublicKey<'_>,
        ) -> Result<Auth, Self::Error> {
            Ok(if key.public_key.key_data() == self.key.key_data() {
                Auth::Accept
            } else {
                Auth::reject()
            })
        }

        async fn channel_open_session(
            &mut self,
            _: Channel<Msg>,
            reply: ChannelOpenHandle,
            _: &mut Session,
        ) -> Result<(), Self::Error> {
            reply.accept().await;
            Ok(())
        }

        async fn subsystem_request(
            &mut self,
            channel: ChannelId,
            name: &str,
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            if self.has_sftp && name == SFTP_SUBSYSTEM {
                session.channel_success(channel)
            } else {
                session.channel_failure(channel)
            }
        }
    }

    /// Starts a server on a port the system picks. Returns its port, its
    /// host key, and the task that serves it.
    async fn serve(server: TestServer) -> (u16, PublicKey, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let host_key = new_key();
        let public = host_key.public_key().clone();
        let mut config = server::Config::default();
        config.keys = vec![host_key];
        config.auth_rejection_time = Duration::from_millis(1);
        let config = Arc::new(config);
        let task = tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let (config, server) = (Arc::clone(&config), server.clone());
                tokio::spawn(async move {
                    if let Ok(session) = server::run_stream(config, socket, server).await {
                        let _ = session.await;
                    }
                });
            }
        });
        (port, public, task)
    }

    fn target(port: u16, host_key: &PublicKey, sign_in: SshSignIn) -> SshTarget {
        SshTarget {
            host: "127.0.0.1".to_owned(),
            port,
            user: "gluono-sftp".to_owned(),
            sign_in,
            host_key: host_key.clone(),
            open_timeout: SFTP_OPEN_TIMEOUT,
        }
    }

    fn key_sign_in(key: &PrivateKey) -> SshSignIn {
        SshSignIn::Key {
            text: Secret::new(key.to_openssh(LineEnding::LF).unwrap().to_string()),
            passphrase: None,
            decoded: Arc::new(OnceLock::new()),
        }
    }

    fn failure_of(result: Result<SftpTransport, StorageRequestError>) -> SshFailure {
        match result {
            Err(StorageRequestError::SshFailed { failure, .. }) => failure,
            Err(other) => panic!("{other:?}"),
            Ok(_) => panic!("the channel opened"),
        }
    }

    #[tokio::test]
    async fn a_password_and_a_key_sign_in_and_others_are_refused() {
        let user_key = new_key();
        let (port, host_key, task) = serve(TestServer {
            key: user_key.public_key().clone(),
            has_sftp: true,
        })
        .await;
        let password = SshSignIn::Password(Secret::new(PASSWORD.to_owned()));
        assert!(
            open_sftp_channel(&target(port, &host_key, password))
                .await
                .is_ok()
        );
        assert!(
            open_sftp_channel(&target(port, &host_key, key_sign_in(&user_key)))
                .await
                .is_ok()
        );
        let wrong = SshSignIn::Password(Secret::new("gluono-sftp-wrong".to_owned()));
        assert_eq!(
            failure_of(open_sftp_channel(&target(port, &host_key, wrong)).await),
            SshFailure::PasswordRefused
        );
        assert_eq!(
            failure_of(open_sftp_channel(&target(port, &host_key, key_sign_in(&new_key()))).await),
            SshFailure::KeyRefused
        );
        task.abort();
    }

    #[tokio::test]
    async fn a_host_key_other_than_the_held_one_is_named_with_its_fingerprint() {
        let (port, host_key, task) = serve(TestServer {
            key: new_key().public_key().clone(),
            has_sftp: true,
        })
        .await;
        let other = new_key().public_key().clone();
        let password = SshSignIn::Password(Secret::new(PASSWORD.to_owned()));
        let failure = failure_of(open_sftp_channel(&target(port, &other, password)).await);
        let (key_type, fingerprint) = key_facts(&host_key);
        assert_eq!(
            failure,
            SshFailure::HostKeyChanged(Box::new(ShownHostKey {
                key_type,
                fingerprint
            }))
        );
        let read = read_host_key("127.0.0.1", port).await.unwrap();
        assert_eq!(read.key_data(), host_key.key_data());
        assert_eq!(
            parse_host_key(&host_key_text(&read)).unwrap().key_data(),
            host_key.key_data()
        );
        task.abort();
    }

    #[tokio::test]
    async fn a_server_without_sftp_and_a_closed_port_are_named() {
        let (port, host_key, task) = serve(TestServer {
            key: new_key().public_key().clone(),
            has_sftp: false,
        })
        .await;
        let password = SshSignIn::Password(Secret::new(PASSWORD.to_owned()));
        assert_eq!(
            failure_of(open_sftp_channel(&target(port, &host_key, password.clone())).await),
            SshFailure::SubsystemMissing
        );
        task.abort();
        // No server listens on port 0, and a connection to it fails at once.
        assert_eq!(
            failure_of(open_sftp_channel(&target(0, &host_key, password)).await),
            SshFailure::HostUnreachable
        );
    }

    #[test]
    fn a_private_key_decodes_and_text_that_is_none_is_named() {
        let key = new_key();
        let text = key.to_openssh(LineEnding::LF).unwrap().to_string();
        assert_eq!(
            decode_private_key(&text, None).unwrap().public_key(),
            key.public_key()
        );
        assert_eq!(
            decode_private_key(&text, Some("ignored"))
                .unwrap()
                .public_key(),
            key.public_key()
        );
        assert_eq!(
            decode_private_key("not a key", None).unwrap_err(),
            SshFailure::KeyUnreadable
        );
    }

    #[test]
    fn known_hosts_names_a_host_by_plain_hashed_and_port_entries() {
        let scratch = tempfile::tempdir().unwrap();
        let file = scratch.path().join("known_hosts");
        let key = host_key_text(new_key().public_key());
        let other = host_key_text(new_key().public_key());
        std::fs::write(
            &file,
            format!(
                "# a comment\n\
                 other.example {other}\n\
                 nas.local,10.0.0.2 {key}\n\
                 |1|AAECAwQFBgcICQoLDA0ODxAREhM=|GaFDqKO9ODPTAO/m/TaSIPUrjL0= {other}\n"
            ),
        )
        .unwrap();
        let names = |host: &str, port: u16| {
            known_host_keys(&file, host, port)
                .iter()
                .map(host_key_text)
                .collect::<Vec<_>>()
        };
        assert_eq!(names("nas.local", 22), std::slice::from_ref(&key));
        assert_eq!(names("10.0.0.2", 22), std::slice::from_ref(&key));
        assert_eq!(names("nas.local", 2222), std::slice::from_ref(&other));
        assert!(names("unknown.example", 22).is_empty());
        let hashed = scratch.path().join("hashed");
        std::fs::write(
            &hashed,
            format!("|1|AAECAwQFBgcICQoLDA0ODxAREhM=|RUDCyuj55gYaOFJIH/1brC7ysxo= {key}\n"),
        )
        .unwrap();
        assert_eq!(known_host_keys(&hashed, "nas.local", 22).len(), 1);
        assert!(known_host_keys(&scratch.path().join("missing"), "nas.local", 22).is_empty());
    }
}
