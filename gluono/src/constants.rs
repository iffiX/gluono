//! Every constant of the crate `gluono`.

use std::net::Ipv4Addr;

// --- product ---

/// Gluono's version.
pub const GLUONO_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The command's name.
pub const GLUONO_COMMAND: &str = "gluono";

// --- service ---

/// The address the service listens on.
pub const SERVICE_HOST: Ipv4Addr = Ipv4Addr::LOCALHOST;

/// The service's port. Every committed `.lfsconfig` names it.
pub const SERVICE_PORT: u16 = 47321;

/// The service's port under `--dev`. An installed service listens on
/// `SERVICE_PORT`.
pub const SERVICE_DEV_PORT: u16 = 47322;

// --- sites ---

/// The client id of the OAuth application Gluono signs in to GitHub with.
/// It is no secret.
pub const GITHUB_CLIENT_ID: &str = "Ov23liKdwbP389jYqFb4"; // gitleaks:allow
