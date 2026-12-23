//! The update check: the latest release of Gluono on GitHub, and whether it
//! is newer than this program. It only reads, and installs nothing.

use reqwest::header::ACCEPT;
use reqwest::{Client, StatusCode};
use serde::Deserialize;

use crate::constants::{
    CONTROL_RELEASES_REPOSITORY, GITHUB_API_VERSION, GLUONO_COMMAND, GLUONO_VERSION,
    SITES_REQUEST_TIMEOUT,
};
use crate::errors::SiteRequestError;

/// Returns the latest release of Gluono, or `None` when there is none.
///
/// # Arguments
///
/// * `api_address` - The base address of GitHub's API, as
///   `https://api.github.com`.
///
/// # Errors
///
/// * [`SiteRequestError::UnexpectedAnswer`] for an answer of another status
///   or shape.
/// * [`SiteRequestError::Request`] when the request failed.
pub async fn latest_release(api_address: &str) -> Result<Option<GluonoRelease>, SiteRequestError> {
    let client = Client::builder()
        .user_agent(format!("{GLUONO_COMMAND}/{GLUONO_VERSION}"))
        .timeout(SITES_REQUEST_TIMEOUT)
        .build()?;
    let address = format!(
        "{}/repos/{CONTROL_RELEASES_REPOSITORY}/releases/latest",
        api_address.trim_end_matches('/')
    );
    let response = client
        .get(address)
        .header(ACCEPT, "application/vnd.github+json")
        .header("X-GitHub-Api-Version", GITHUB_API_VERSION)
        .send()
        .await?;
    let status = response.status();
    if status == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        return Err(SiteRequestError::UnexpectedAnswer {
            status: status.as_u16(),
        });
    }
    let bytes = response.bytes().await?;
    let release: ReleaseAnswer =
        serde_json::from_slice(&bytes).map_err(|_| SiteRequestError::UnexpectedAnswer {
            status: status.as_u16(),
        })?;
    Ok(Some(GluonoRelease {
        version: release
            .tag_name
            .strip_prefix('v')
            .unwrap_or(&release.tag_name)
            .to_owned(),
        address: release.html_url,
    }))
}

/// Returns whether a version is newer than another, compared number by
/// number. A part that is no number counts as 0.
///
/// # Arguments
///
/// * `version` - The version, as `0.2.0`.
/// * `current` - The version it is compared with.
pub fn is_newer_version(version: &str, current: &str) -> bool {
    let numbers = |text: &str| -> Vec<u64> {
        text.split(['.', '-', '+'])
            .map(|part| part.parse().unwrap_or(0))
            .collect()
    };
    let (version, current) = (numbers(version), numbers(current));
    let length = version.len().max(current.len());
    let at = |numbers: &[u64], index: usize| numbers.get(index).copied().unwrap_or(0);
    (0..length)
        .map(|index| at(&version, index).cmp(&at(&current, index)))
        .find(|order| order.is_ne())
        .is_some_and(std::cmp::Ordering::is_gt)
}

/// A release of Gluono.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GluonoRelease {
    /// The version, as `0.2.0`.
    pub version: String,
    /// The release's page.
    pub address: String,
}

/// The fields of GitHub's answer for a release that the check reads.
#[derive(Debug, Deserialize)]
struct ReleaseAnswer {
    /// The release's tag, as `v0.2.0`.
    tag_name: String,
    /// The release's page.
    html_url: String,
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
    fn a_version_is_newer_by_its_first_greater_number() {
        assert!(is_newer_version("0.2.0", "0.1.0"));
        assert!(is_newer_version("0.1.10", "0.1.9"));
        assert!(is_newer_version("1.0", "0.9.9"));
        assert!(!is_newer_version("0.1.0", "0.1.0"));
        assert!(!is_newer_version("0.1", "0.1.0"));
        assert!(!is_newer_version("0.0.9", "0.1.0"));
    }
}
