//! Whether a program accepts connections on the service's port.

use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use crate::constants::SERVICE_HOST;

/// Returns whether a program accepts a connection on `127.0.0.1` at the port
/// within the timeout.
pub fn is_service_listening(port: u16, timeout: Duration) -> bool {
    TcpStream::connect_timeout(&SocketAddr::from((SERVICE_HOST, port)), timeout).is_ok()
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
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn a_listening_port_is_found_and_a_closed_one_is_not() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(is_service_listening(port, Duration::from_secs(5)));
        drop(listener);
        assert!(!is_service_listening(port, Duration::from_secs(5)));
    }
}
