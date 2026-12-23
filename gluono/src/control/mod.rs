//! The local service on `127.0.0.1`.

mod service_probe;

pub use service_probe::is_service_listening;
