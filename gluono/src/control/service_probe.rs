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
    use std::net::{TcpListener, TcpStream};

    use super::*;

    #[test]
    fn a_listening_port_is_found_and_a_closed_one_is_not() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        assert!(is_service_listening(address.port(), Duration::from_secs(5)));
        // The client's own port has no listener. The system gives it to no
        // other socket while the client is open.
        let client = TcpStream::connect(address).unwrap();
        let closed = client.local_addr().unwrap().port();
        assert!(!is_service_listening(closed, Duration::from_secs(5)));
        drop(client);
    }
}
