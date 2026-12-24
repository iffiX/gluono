//! Every error kind of the crate `gluono_gui`.

use gluono::errors::Refusal;
use serde_json::{Value, json};

/// A call of the page that the host refuses: a code and its named
/// parameters, which the page words from its catalog.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HostRefusal {
    /// A request of another method than `GET` and `POST`, or of a path
    /// outside `/api/`, or a `GET` with a body.
    #[error("refused: host_request_refused")]
    RequestRefused {
        /// The method the page named.
        method: String,
        /// The path the page named.
        path: String,
    },
    /// An address to open that is no `http` or `https` address.
    #[error("refused: host_url_refused")]
    UrlRefused {
        /// The address the page named.
        url: String,
    },
}

impl HostRefusal {
    /// Returns the refusal as the page reads it: `{code, parameters}`.
    pub fn to_body(&self) -> Value {
        match self {
            Self::RequestRefused { method, path } => json!({
                "code": "host_request_refused",
                "parameters": { "method": method, "path": path },
            }),
            Self::UrlRefused { url } => json!({
                "code": "host_url_refused",
                "parameters": { "url": url },
            }),
        }
    }
}

/// A failure that stops the window program before its window opens.
#[derive(Debug, thiserror::Error)]
pub enum WindowStartError {
    /// The environment places no root.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// Tauri could not build or run the window.
    #[error("the window could not open")]
    Window(#[from] tauri::Error),
    /// The HTTP client of the service could not be built.
    #[error("the client of the service could not be built")]
    ServiceClient(#[from] reqwest::Error),
    /// The service's address does not parse.
    #[error("the service's address does not parse")]
    ServiceAddress,
}
