//! The local service on `127.0.0.1`: the server, its LFS routes, its
//! configuration read again when it changes, its log, the purge of each
//! storage's trash, and the probe that finds it from another process.

mod basic_auth;
mod lfs_routes;
mod server;
mod service_config;
mod service_log;
mod service_probe;
mod trash_purge;

pub use server::{ControlServer, ControlServerOptions};
pub use service_probe::{ServiceProbe, probe_service};
