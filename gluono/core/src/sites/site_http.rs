//! What every site kind's requests share: reading an answer's JSON and its
//! headers, the next page of a listing, the wait of a device sign-in's
//! polls, the minutes until a rate limit resets, and the question to a
//! repository's LFS Batch API.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderMap, RETRY_AFTER};
use reqwest::{Client, Response, StatusCode};
use serde::Deserialize;
use serde::de::{DeserializeOwned, IgnoredAny};

use crate::backends::Oid;
use crate::config::Secret;
use crate::constants::{
    LFS_MEDIA_TYPE, LFS_TRANSFER_BASIC, SITES_LFS_OBJECTS_PER_REQUEST, SITES_SLOW_DOWN_STEP,
};
use crate::errors::{Refusal, SiteRequestError};
use crate::lfs::LfsPointer;

/// Returns the wait between two polls after a `slow_down` answer: the
/// interval the answer names, else the last one and five seconds more.
pub(super) fn next_poll_interval(current: Duration, named_seconds: Option<u64>) -> Duration {
    match named_seconds {
        Some(seconds) => Duration::from_secs(seconds).max(current),
        None => current.saturating_add(SITES_SLOW_DOWN_STEP),
    }
}

/// Returns the address of the `rel="next"` entry of a `Link` header.
pub(super) fn next_page_address(link: &str) -> Option<String> {
    link.split(',').find_map(|entry| {
        let (address, parameters) = entry.split_once(';')?;
        let is_next = parameters
            .split(';')
            .any(|parameter| parameter.trim() == "rel=\"next\"");
        let address = address.trim().strip_prefix('<')?.strip_suffix('>')?;
        is_next.then(|| address.to_owned())
    })
}

/// Returns the scopes of a token answer's `scope` or of `X-OAuth-Scopes`.
/// GitHub separates them with commas, and its header adds a space after
/// each. GitLab separates them with spaces.
pub(super) fn granted_scopes(text: &str) -> Vec<String> {
    text.split([',', ' '])
        .filter(|scope| !scope.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Returns a header's text, or `None` when it is absent or not text.
pub(super) fn header_text<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

/// Returns the seconds since the Unix epoch.
pub(super) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Returns an answer's body as JSON of a type.
///
/// # Errors
///
/// * [`SiteRequestError::UnexpectedAnswer`] when the body is no JSON of the
///   type.
/// * [`SiteRequestError::Request`] when the body did not arrive.
pub(super) async fn read_json<T: DeserializeOwned>(
    response: Response,
) -> Result<T, SiteRequestError> {
    let status = response.status().as_u16();
    let bytes = response.bytes().await?;
    serde_json::from_slice(&bytes).map_err(|_| SiteRequestError::UnexpectedAnswer { status })
}

/// Returns the minutes until a rate limit resets, at least 1, or `None` when
/// the answer is no rate limit.
///
/// # Arguments
///
/// * `remaining` - `x-ratelimit-remaining`.
/// * `reset` - `x-ratelimit-reset`, in seconds since the Unix epoch.
/// * `retry_after` - `retry-after`, in seconds.
/// * `now` - The current time, in seconds since the Unix epoch.
pub(super) fn rate_limit_minutes(
    remaining: Option<&str>,
    reset: Option<&str>,
    retry_after: Option<&str>,
    now: u64,
) -> Option<u64> {
    let seconds = if remaining == Some("0") {
        reset?.trim().parse::<u64>().ok()?.saturating_sub(now)
    } else {
        retry_after?.trim().parse::<u64>().ok()?
    };
    Some(seconds.div_ceil(60).max(1))
}

/// Asks a repository's LFS Batch API for a download of objects, and
/// returns the first of them it holds. A request names at most
/// `SITES_LFS_OBJECTS_PER_REQUEST` objects, and the requests stop at the
/// first object held. An action's address is never read into a value.
///
/// # Errors
///
/// * [`SiteRequestError::Refused`] with the code `site_rate_limited` when
///   the site's rate limit is reached.
/// * [`SiteRequestError::UnexpectedAnswer`] for any other status but a
///   success, a 401 among them: only the API tells that the site rejected
///   a token.
/// * [`SiteRequestError::Request`] when a request failed.
pub(super) async fn ask_site_lfs(
    question: SiteLfsQuestion<'_>,
) -> Result<Option<Oid>, SiteRequestError> {
    let (remaining_header, reset_header) = question.rate_limit_headers;
    for chunk in question.objects.chunks(SITES_LFS_OBJECTS_PER_REQUEST) {
        let body = serde_json::json!({
            "operation": "download",
            "transfers": [LFS_TRANSFER_BASIC],
            "objects": chunk
                .iter()
                .map(|pointer| serde_json::json!({
                    "oid": pointer.oid.as_str(),
                    "size": pointer.size,
                }))
                .collect::<Vec<_>>(),
        });
        let response = question
            .client
            .post(&question.address)
            .basic_auth(question.user, Some(question.token.expose()))
            .header(ACCEPT, LFS_MEDIA_TYPE)
            .header(CONTENT_TYPE, LFS_MEDIA_TYPE)
            .body(body.to_string())
            .send()
            .await?;
        let status = response.status();
        if question.is_missing_none && status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !status.is_success() {
            let headers = response.headers();
            let minutes = rate_limit_minutes(
                header_text(headers, remaining_header),
                header_text(headers, reset_header),
                header_text(headers, RETRY_AFTER.as_str()),
                unix_now(),
            );
            return Err(match minutes {
                Some(minutes)
                    if status == StatusCode::FORBIDDEN
                        || status == StatusCode::TOO_MANY_REQUESTS =>
                {
                    Refusal::site_rate_limited(question.host, minutes).into()
                }
                _ => SiteRequestError::UnexpectedAnswer {
                    status: status.as_u16(),
                },
            });
        }
        let answer: LfsBatchAnswer = read_json(response).await?;
        let held = answer
            .objects
            .iter()
            .filter(|object| object.actions.is_some() && object.error.is_none())
            .find_map(|object| {
                chunk
                    .iter()
                    .find(|pointer| object.oid.as_deref() == Some(pointer.oid.as_str()))
            });
        if let Some(pointer) = held {
            return Ok(Some(pointer.oid.clone()));
        }
    }
    Ok(None)
}

/// A question to a repository's LFS Batch API about objects.
pub(super) struct SiteLfsQuestion<'a> {
    /// The client of the site's kind.
    pub client: &'a Client,
    /// The Batch API's address, as
    /// `https://github.com/owner/name.git/info/lfs/objects/batch`.
    pub address: String,
    /// The user name of the request, the token being the password.
    pub user: &'a str,
    /// The site's token.
    pub token: &'a Secret,
    /// The pointers of the objects asked about.
    pub objects: &'a [LfsPointer],
    /// The site's host, named in a rate limit's refusal.
    pub host: &'a str,
    /// The headers of the requests left and of the limit's reset, in
    /// seconds since the Unix epoch.
    pub rate_limit_headers: (&'a str, &'a str),
    /// Whether a 404 answers that the site holds none of the objects: a
    /// GitLab project whose LFS is off answers it.
    pub is_missing_none: bool,
}

/// The fields of an LFS Batch API answer Gluono reads.
#[derive(Deserialize)]
struct LfsBatchAnswer {
    #[serde(default)]
    objects: Vec<LfsBatchObjectAnswer>,
}

/// The fields of an object of an LFS Batch API answer Gluono reads. The
/// actions and the error are skipped unread.
#[derive(Deserialize)]
struct LfsBatchObjectAnswer {
    #[serde(default)]
    oid: Option<String>,
    #[serde(default)]
    actions: Option<IgnoredAny>,
    #[serde(default)]
    error: Option<IgnoredAny>,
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
    fn slow_down_takes_the_named_interval_else_five_seconds_more() {
        let five = Duration::from_secs(5);
        assert_eq!(next_poll_interval(five, Some(10)), Duration::from_secs(10));
        assert_eq!(next_poll_interval(five, None), Duration::from_secs(10));
        assert_eq!(next_poll_interval(five, Some(1)), five);
    }

    #[test]
    fn a_rate_limit_counts_minutes_to_its_reset() {
        assert_eq!(
            rate_limit_minutes(Some("0"), Some("1000"), None, 1000 - 61),
            Some(2)
        );
        assert_eq!(rate_limit_minutes(Some("0"), Some("10"), None, 20), Some(1));
        assert_eq!(rate_limit_minutes(Some("12"), None, Some("90"), 0), Some(2));
        assert_eq!(rate_limit_minutes(None, None, Some("5"), 0), Some(1));
        assert_eq!(rate_limit_minutes(Some("12"), Some("1000"), None, 0), None);
        assert_eq!(rate_limit_minutes(None, None, None, 0), None);
    }

    #[test]
    fn the_granted_scopes_are_read_from_the_scopes_header() {
        assert_eq!(granted_scopes("repo, workflow"), ["repo", "workflow"]);
        assert_eq!(granted_scopes("repo"), ["repo"]);
        assert!(granted_scopes("").is_empty());
    }

    #[test]
    fn the_next_page_is_read_from_the_link_header() {
        let link = "<https://api.github.com/user/repos?page=2>; rel=\"next\", <https://api.github.com/user/repos?page=5>; rel=\"last\"";
        assert_eq!(
            next_page_address(link).as_deref(),
            Some("https://api.github.com/user/repos?page=2")
        );
        let last = "<https://api.github.com/user/repos?page=1>; rel=\"prev\", <https://api.github.com/user/repos?page=1>; rel=\"first\"";
        assert_eq!(next_page_address(last), None);
        assert_eq!(next_page_address(""), None);
    }
}
