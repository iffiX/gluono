//! Google's OAuth for a Google Drive storage: the app's client, the device
//! sign-in with its one-time code, and the refresh of an access token.

use std::time::{Duration, Instant};

use reqwest::Client;
use reqwest::header::ACCEPT;
use serde::Deserialize;

use crate::config::Secret;
use crate::constants::{
    GLUONO_COMMAND, GLUONO_VERSION, GOOGLE_CLIENT_ID, GOOGLE_CLIENT_SECRET,
    GOOGLE_DEVICE_GRANT_TYPE, GOOGLE_DRIVE_API_ADDRESS, GOOGLE_DRIVE_SCOPE, GOOGLE_OAUTH_ADDRESS,
    GOOGLE_SIGN_IN_HOST, S3_CONNECT_TIMEOUT, S3_REQUEST_TIMEOUT, SITES_SLOW_DOWN_STEP,
};
use crate::errors::{Refusal, StorageRequestError};

/// The client of the Google app Gluono: its id and its secret. Google takes
/// a refresh only with both.
#[derive(Debug, Clone)]
pub struct GoogleClient {
    id: String,
    secret: Secret,
}

impl GoogleClient {
    /// Returns a client of an id and a secret.
    pub fn new(id: String, secret: Secret) -> Self {
        Self { id, secret }
    }

    /// Returns the client this build was compiled with, or `None` for a
    /// build without one.
    pub fn compiled() -> Option<Self> {
        match (GOOGLE_CLIENT_ID, GOOGLE_CLIENT_SECRET) {
            (Some(id), Some(secret)) if !id.is_empty() && !secret.is_empty() => {
                Some(Self::new(id.to_owned(), Secret::new(secret.to_owned())))
            }
            _ => None,
        }
    }

    /// Returns the compiled client.
    ///
    /// # Errors
    ///
    /// Returns a [`Refusal`] with the code `drive_client_missing` for a
    /// build without one.
    pub fn compiled_or_refused() -> Result<Self, Refusal> {
        Self::compiled().ok_or_else(Refusal::drive_client_missing)
    }
}

/// The base addresses of Google's OAuth endpoints and of the Drive API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoogleEndpoints {
    /// The OAuth endpoints' base address, as `https://oauth2.googleapis.com`.
    pub oauth: String,
    /// The Drive API's base address, as `https://www.googleapis.com`.
    pub api: String,
}

impl GoogleEndpoints {
    /// Returns Google's own addresses.
    pub fn google() -> Self {
        Self {
            oauth: GOOGLE_OAUTH_ADDRESS.to_owned(),
            api: GOOGLE_DRIVE_API_ADDRESS.to_owned(),
        }
    }
}

/// A Google sign-in in progress: the one-time code the person enters on
/// Google's page.
#[derive(Debug, Clone)]
pub struct GoogleDeviceLogin {
    /// The one-time code, as `ABCD-EFGH`.
    pub user_code: String,
    /// The page where the person enters the code.
    pub verification_address: String,
    device_code: Secret,
    interval: Duration,
    expires_in: Duration,
}

/// The tokens a finished sign-in returned.
#[derive(Debug, Clone)]
pub struct GoogleGrant {
    /// The token the Drive API takes, valid for `expires_in`.
    pub access_token: Secret,
    /// The token that renews the access token.
    pub refresh_token: Secret,
    /// How long the access token stays valid from the grant.
    pub expires_in: Duration,
}

/// An access token and the moment it ends.
#[derive(Debug, Clone)]
pub struct GoogleAccessToken {
    /// The token.
    pub token: Secret,
    /// The moment it ends.
    pub ends_at: Instant,
}

/// Google's OAuth endpoints, reached with the app's client.
#[derive(Debug, Clone)]
pub struct GoogleOauth {
    http: Client,
    client: GoogleClient,
    address: String,
}

impl GoogleOauth {
    /// Returns the endpoints at a base address with a client.
    ///
    /// # Errors
    ///
    /// Returns the [`reqwest::Error`] of building the HTTP client.
    pub fn new(client: GoogleClient, endpoints: &GoogleEndpoints) -> Result<Self, reqwest::Error> {
        let http = Client::builder()
            .user_agent(format!("{GLUONO_COMMAND}/{GLUONO_VERSION}"))
            .connect_timeout(S3_CONNECT_TIMEOUT)
            .timeout(S3_REQUEST_TIMEOUT)
            .build()?;
        Ok(Self {
            http,
            client,
            address: endpoints.oauth.trim_end_matches('/').to_owned(),
        })
    }

    /// Asks Google for a one-time code of a sign-in with the scope
    /// `drive.file`.
    ///
    /// # Errors
    ///
    /// * [`StorageRequestError::Transport`] when Google cannot be reached.
    /// * [`StorageRequestError::Provider`] with Google's error for a refused
    ///   request.
    /// * [`StorageRequestError::AnswerInvalid`] for an answer of another
    ///   shape.
    pub async fn start_sign_in(&self) -> Result<GoogleDeviceLogin, StorageRequestError> {
        let (status, answer) = self
            .post(
                "/device/code",
                &[
                    ("client_id", self.client.id.as_str()),
                    ("scope", GOOGLE_DRIVE_SCOPE),
                ],
            )
            .await?;
        if let Some(error) = answer.error {
            return Err(provider_error(status, error, answer.error_description));
        }
        let address = answer.verification_url.or(answer.verification_uri);
        match (
            answer.device_code,
            answer.user_code,
            address,
            answer.expires_in,
        ) {
            (Some(device_code), Some(user_code), Some(verification_address), Some(expires_in)) => {
                Ok(GoogleDeviceLogin {
                    user_code,
                    verification_address,
                    device_code: Secret::new(device_code),
                    interval: Duration::from_secs(answer.interval.unwrap_or(0)),
                    expires_in: Duration::from_secs(expires_in),
                })
            }
            _ => Err(StorageRequestError::AnswerInvalid),
        }
    }

    /// Polls Google at the interval it named until the person entered the
    /// code, and returns the tokens.
    ///
    /// # Errors
    ///
    /// * [`StorageRequestError::Refused`] with the code `sign_in_denied`
    ///   when the person refused on Google's page, or
    ///   `sign_in_code_expired` when the code expired first.
    /// * [`StorageRequestError::Transport`] when Google cannot be reached.
    /// * [`StorageRequestError::Provider`] with Google's error for another
    ///   refusal.
    /// * [`StorageRequestError::AnswerInvalid`] for a token answer with no
    ///   refresh token.
    pub async fn finish_sign_in(
        &self,
        login: &GoogleDeviceLogin,
    ) -> Result<GoogleGrant, StorageRequestError> {
        let started = Instant::now();
        let mut interval = login.interval;
        loop {
            tokio::time::sleep(interval).await;
            let (status, answer) = self
                .post(
                    "/token",
                    &[
                        ("client_id", self.client.id.as_str()),
                        ("client_secret", self.client.secret.expose()),
                        ("device_code", login.device_code.expose()),
                        ("grant_type", GOOGLE_DEVICE_GRANT_TYPE),
                    ],
                )
                .await?;
            match answer.error.as_deref() {
                None => {
                    return match (answer.access_token, answer.refresh_token) {
                        (Some(access_token), Some(refresh_token)) => Ok(GoogleGrant {
                            access_token: Secret::new(access_token),
                            refresh_token: Secret::new(refresh_token),
                            expires_in: Duration::from_secs(answer.expires_in.unwrap_or(0)),
                        }),
                        _ => Err(StorageRequestError::AnswerInvalid),
                    };
                }
                Some("authorization_pending") => {}
                Some("slow_down") => interval = interval.saturating_add(SITES_SLOW_DOWN_STEP),
                Some("access_denied") => {
                    return Err(Refusal::sign_in_denied(GOOGLE_SIGN_IN_HOST).into());
                }
                Some("expired_token") => {
                    return Err(Refusal::sign_in_code_expired(GOOGLE_SIGN_IN_HOST).into());
                }
                Some(error) => {
                    return Err(provider_error(
                        status,
                        error.to_owned(),
                        answer.error_description,
                    ));
                }
            }
            if started.elapsed() >= login.expires_in {
                return Err(Refusal::sign_in_code_expired(GOOGLE_SIGN_IN_HOST).into());
            }
        }
    }

    /// Returns a new access token for a refresh token. Google returns no new
    /// refresh token, so nothing is written.
    ///
    /// # Errors
    ///
    /// * [`StorageRequestError::Provider`] with Google's error, as
    ///   `invalid_grant` for a refresh token Google refuses.
    /// * [`StorageRequestError::Transport`] when Google cannot be reached.
    /// * [`StorageRequestError::AnswerInvalid`] for an answer with no
    ///   token.
    pub async fn refresh(
        &self,
        refresh_token: &Secret,
    ) -> Result<GoogleAccessToken, StorageRequestError> {
        let asked_at = Instant::now();
        let (status, answer) = self
            .post(
                "/token",
                &[
                    ("client_id", self.client.id.as_str()),
                    ("client_secret", self.client.secret.expose()),
                    ("refresh_token", refresh_token.expose()),
                    ("grant_type", "refresh_token"),
                ],
            )
            .await?;
        if let Some(error) = answer.error {
            return Err(provider_error(status, error, answer.error_description));
        }
        let token = answer
            .access_token
            .ok_or(StorageRequestError::AnswerInvalid)?;
        Ok(GoogleAccessToken {
            token: Secret::new(token),
            ends_at: asked_at + Duration::from_secs(answer.expires_in.unwrap_or(0)),
        })
    }

    /// Posts a form to an endpoint and returns the status and the answer.
    async fn post(
        &self,
        path: &str,
        form: &[(&str, &str)],
    ) -> Result<(u16, OauthAnswer), StorageRequestError> {
        let response = self
            .http
            .post(format!("{}{path}", self.address))
            .header(ACCEPT, "application/json")
            .form(form)
            .send()
            .await?;
        let status = response.status().as_u16();
        let bytes = response.bytes().await?;
        let answer =
            serde_json::from_slice(&bytes).map_err(|_| StorageRequestError::AnswerInvalid)?;
        Ok((status, answer))
    }
}

/// Returns the error of an OAuth answer that names one.
fn provider_error(status: u16, error: String, description: Option<String>) -> StorageRequestError {
    StorageRequestError::Provider {
        status,
        code: error,
        message: description.unwrap_or_default(),
    }
}

/// An answer of Google's OAuth endpoints: a one-time code, a token or an
/// error.
#[derive(Deserialize)]
struct OauthAnswer {
    device_code: Option<String>,
    user_code: Option<String>,
    verification_url: Option<String>,
    verification_uri: Option<String>,
    interval: Option<u64>,
    expires_in: Option<u64>,
    access_token: Option<String>,
    refresh_token: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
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
    fn no_secret_appears_in_a_debug() {
        let client = GoogleClient::new(
            "sample-client-id".to_owned(),
            Secret::new("client-secret-sample-value".to_owned()),
        );
        let grant = GoogleGrant {
            access_token: Secret::new("access-token-sample-value".to_owned()),
            refresh_token: Secret::new("refresh-token-sample-value".to_owned()),
            expires_in: Duration::from_secs(3599),
        };
        let text = format!("{client:?} {grant:?}");
        for value in [
            "client-secret-sample-value",
            "access-token-sample-value",
            "refresh-token-sample-value",
        ] {
            assert!(!text.contains(value), "{value} in {text}");
        }
        assert!(text.contains("sample-client-id"));
    }

    #[test]
    fn a_build_without_its_client_refuses_with_a_code() {
        match GoogleClient::compiled() {
            Some(_) => assert!(GoogleClient::compiled_or_refused().is_ok()),
            None => assert_eq!(
                GoogleClient::compiled_or_refused().unwrap_err().code(),
                crate::errors::RefusalCode::DriveClientMissing
            ),
        }
    }
}
