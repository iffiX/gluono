# Minimum support

Minimum support is what Gluono's build requires: the Rust toolchain, the
window's framework, and the crates the two programs are built from. Each
crate is one row of a table here, with the one job it does.

## The toolchain

| Rule | Reason |
| --- | --- |
| The Rust version is pinned in `rust-toolchain.toml`, the one place it is written, and both crates are edition 2024. | `cargo` installs and uses that version in a checkout, a container and CI alike, and a version written twice drifts. |

## The window

`gluono_gui` is built on Tauri 2. Tauri draws the page through the system's
own web view: WebKitGTK on Linux, WebView2 on Windows and WKWebView on
macOS. It also provides the tray, the installers and the update.

## Dependencies

Rust's standard library has no HTTP, no JSON and no async runtime, so
Gluono depends on crates. A crate is added only for a job the standard
library cannot do in reasonable code, and one crate does each job. Each crate
a `Cargo.toml` names directly is a row of this table, with its job.

| Crate | Job |
| --- | --- |
| `tokio` | The async runtime, and the pipes of the programs the async code starts. |
| `axum` | The local HTTP server. |
| `reqwest` with `rustls` | The HTTP client to sites, S3 storages, Google's sign-in and the Drive API. No OpenSSL. |
| `serde`, `serde_json` with `raw_value` | The configuration document, the state document, API bodies. `raw_value` finds each entry of a list in the file's text, so an entry of an unknown kind is left out and a fault keeps its line. |
| `clap` | The command line. |
| `thiserror` | Error kinds. |
| `sha2`, `hmac` | Object ids and SigV4 signing. |
| `getrandom` | The system's random bytes, for the machine key. |
| `quick-xml` | S3's list answers. |
| `bytes`, `futures-core` | An object's body as a stream of chunks, the type `reqwest` sends and returns and `axum` serves. |
| `rpassword` | The prompt with no echo for a storage's secret key, an SFTP password and a key's passphrase. |
| `russh` 0.67, with its default features off and `aws-lc-rs`, `cipher-aes-ctr`, `cipher-aes-gcm`, `hash-sha1`, `key-ecdsa`, `key-encryption` and `key-rsa` on | The SSH connection of an SFTP storage: the key exchange and ciphers, the host key's check, the sign-in with a password or an Ed25519, ECDSA or RSA key, a key file with a passphrase, and the hashed lines of `known_hosts` ([storage.md](../storage/storage.md), "The SFTP kind"). Its cryptography is `aws-lc-rs`, which `rustls` already links. |
| `tauri` with `tray-icon`, and `tauri-build`, in `gluono_gui` alone | The window, its web view and the tray; the build's command list and the Windows icon. |
| `tauri-plugin-single-instance`, in `gluono_gui` alone | One running copy of the window program per account. |
| `tauri-plugin-dialog`, in `gluono_gui` alone | The system's folder and file dialogs. |
| `tauri-plugin-opener`, in `gluono_gui` alone | An address opened in the system's browser. |
| `sys-locale`, in `gluono_gui` alone | The system's language for the window's words on systems with no `LANG`. The command line prints English and reads no locale. |
| `age`, with its default features off and `armor` on | An export's passphrase encryption and its ASCII armor, in the age format the `age` program reads ([export.md](export.md)). |
| `tempfile`, tests alone | Scratch directories. |

| Rule | Reason |
| --- | --- |
| A new row is a decision, reported to the user by the round that needs it. The report names the job, and why neither the standard library nor an existing row does it. | Every crate is code nobody here reviewed, and each one grows the program git starts on every operation. |
| Two crates for one job do not appear. | A second crate for a job is a second way to do it, and the code splits between them. |
| No crate links OpenSSL. `reqwest` is built with its default features off and `rustls` on. | The program then links its own TLS, and one file runs on every Linux distribution. |
| `Cargo.lock` is committed. | Every build resolves the same versions. |
| `russh` makes the SSH connection, and `backends/sftp_packet.rs` writes and reads the SFTP packets the kind sends over its channel. | The kind needs 22 packet types and 4 extensions, in two files of the crate. A person names a password or a key file, and no program of the system is needed. |
