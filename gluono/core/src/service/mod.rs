//! The local service on `127.0.0.1`: the server, its LFS routes, its
//! configuration read again when it changes, its log, the purge of each
//! storage's trash, the lock one running service holds, and the probe that
//! finds it from another process. The
//! window's page, its API, the state document it draws, the actions and
//! the jobs with a configure's progress, and the update check.

mod actions;
mod basic_auth;
mod configure_progress;
mod failure_codes;
mod jobs;
mod lfs_routes;
mod page;
mod routes;
mod server;
mod service_config;
mod service_lock;
mod service_log;
mod service_probe;
mod service_quit;
mod start_at_login;
mod state;
mod state_model;
mod state_store;
mod trash_purge;
mod update_check;

pub use server::{ControlServer, ControlServerOptions};
pub use service_lock::{ServiceLock, is_service_running, read_service_process};
pub use service_probe::{ServiceProbe, probe_service};
pub use service_quit::{ServiceQuit, ask_service_to_quit};
pub use start_at_login::{apply_start_at_login, read_start_at_login};
pub use state::ControlState;
pub use update_check::{GluonoRelease, is_newer_version, latest_release};
