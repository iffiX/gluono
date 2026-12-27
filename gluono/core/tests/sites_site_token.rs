//! Drives `sites/site_token.rs` against the fake GitHub: the token git uses
//! for a host, the refresh ahead of the token's end, a refused refresh, a
//! token the site rejected, and processes that refresh at once.

// A test fails by panicking.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]

mod fakes;

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use fakes::{FakeGithub, stored_token, unix_now, write_signed_in};
use gluono::config::{ConfigReader, Secret, SiteKind};
use gluono::errors::{RefusalCode, SiteTokenError};
use gluono::platforms::{self, Platform, PlatformEnvironment};
use gluono::sites::{
    SiteAddressBook, SiteAddresses, site_of, site_token_after_rejection, site_token_for_host,
    usable_site_token,
};

/// The variable that makes the child test run, set to its configuration
/// root.
const CHILD_ROOT: &str = "GLUONO_TEST_CHILD_CONFIG_ROOT";
/// The fake's address, for the child test.
const CHILD_FAKE: &str = "GLUONO_TEST_CHILD_FAKE_ADDRESS";
/// The token the child test expects.
const CHILD_EXPECTED: &str = "GLUONO_TEST_CHILD_EXPECTED_TOKEN";

fn platform() -> Box<dyn Platform> {
    platforms::current(PlatformEnvironment {
        user_name: std::env::var("USERNAME").ok(),
        user_domain: std::env::var("USERDOMAIN").ok(),
        ..PlatformEnvironment::default()
    })
}

fn addresses_of(fake_address: &str) -> SiteAddressBook {
    SiteAddressBook::new().with(
        SiteKind::Github,
        SiteAddresses {
            api: fake_address.to_owned(),
            web: fake_address.to_owned(),
        },
    )
}

fn token_for(root: &Path, fake_address: &str) -> Result<Option<Secret>, SiteTokenError> {
    site_token_for_host(
        root,
        platform().as_ref(),
        "github.com",
        Some(&addresses_of(fake_address)),
    )
}

fn refusal_code(error: SiteTokenError) -> RefusalCode {
    match error {
        SiteTokenError::Refused(refusal) => refusal.code(),
        other => panic!("not a refusal: {other:?}"),
    }
}

/// Reads the token as git's credential helper does, in a process the race
/// test starts. It does nothing in a normal run.
#[test]
fn child_reads_the_token_for_its_parent() {
    let Some(root) = std::env::var_os(CHILD_ROOT) else {
        return;
    };
    let fake_address = std::env::var(CHILD_FAKE).unwrap();
    let expected = std::env::var(CHILD_EXPECTED).unwrap();
    let token = token_for(Path::new(&root), &fake_address).unwrap().unwrap();
    assert!(token.expose() == expected, "not the refreshed token");
}

fn start_child(root: &Path, fake_address: &str, expected: &str) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_reads_the_token_for_its_parent", "--quiet"])
        .env(CHILD_ROOT, root)
        .env(CHILD_FAKE, fake_address)
        .env(CHILD_EXPECTED, expected)
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
}

#[test]
fn a_host_that_is_no_site_has_no_token() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    assert!(token_for(scratch.path(), fake.address()).unwrap().is_none());
    write_signed_in(scratch.path(), "some-token", None, None);
    let other = site_token_for_host(scratch.path(), platform().as_ref(), "gitlab.com", None);
    assert!(other.unwrap().is_none());
    assert!(fake.state().requests.is_empty());
}

#[test]
fn a_token_far_from_its_end_is_read_with_no_request() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    let (access, refresh) = fake.state().grant();
    write_signed_in(scratch.path(), &access, refresh.as_deref(), Some(8 * 3600));
    let runs = 200;
    let started = Instant::now();
    for _ in 0..runs {
        let token = token_for(scratch.path(), fake.address()).unwrap().unwrap();
        assert_eq!(token.expose(), access);
    }
    let mean = started.elapsed() / runs;
    eprintln!("fast path: {mean:?} per call over {runs} calls");
    assert!(fake.state().requests.is_empty());
    assert!(!scratch.path().join("config.lock").exists());
}

#[test]
fn a_token_that_does_not_expire_is_never_refreshed() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    write_signed_in(scratch.path(), "lasting-token", None, None);
    let token = token_for(scratch.path(), fake.address()).unwrap().unwrap();
    assert_eq!(token.expose(), "lasting-token");
    assert!(fake.state().requests.is_empty());
}

#[test]
fn a_token_within_the_margin_is_refreshed_and_stored() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    let (access, refresh) = fake.state().grant();
    write_signed_in(scratch.path(), &access, refresh.as_deref(), Some(60));
    let token = token_for(scratch.path(), fake.address()).unwrap().unwrap();
    assert_ne!(token.expose(), access);
    assert_eq!(
        stored_token(scratch.path()).as_deref(),
        Some(token.expose())
    );
    assert_eq!(fake.state().refresh_count, 1);
    let secrets = ConfigReader::new(scratch.path())
        .read_secrets()
        .unwrap()
        .unwrap();
    let end = secrets.sites[0].expires_at.unwrap();
    assert!(end >= unix_now() + 28_000, "{end}");
    let again = token_for(scratch.path(), fake.address()).unwrap().unwrap();
    assert_eq!(again, token);
    assert_eq!(fake.state().refresh_count, 1);
}

#[test]
fn a_refused_refresh_drops_the_token_and_nothing_retries() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    let (access, refresh) = fake.state().grant();
    write_signed_in(scratch.path(), &access, refresh.as_deref(), Some(60));
    fake.state().is_refresh_refused = true;
    let error = token_for(scratch.path(), fake.address()).unwrap_err();
    assert_eq!(refusal_code(error), RefusalCode::SignInExpired);
    assert_eq!(stored_token(scratch.path()), None);
    let document = ConfigReader::new(scratch.path())
        .read_document()
        .unwrap()
        .unwrap();
    assert_eq!(document.sites.len(), 1);
    let again = token_for(scratch.path(), fake.address()).unwrap_err();
    assert_eq!(refusal_code(again), RefusalCode::SignInExpired);
    assert_eq!(fake.state().refresh_count, 1);
}

#[test]
fn a_failed_refresh_keeps_a_token_that_has_not_ended() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    fake.state().is_offline = true;
    let gone = fake.address().to_owned();
    write_signed_in(
        scratch.path(),
        "ending-token",
        Some("some-refresh"),
        Some(60),
    );
    let token = token_for(scratch.path(), &gone).unwrap().unwrap();
    assert_eq!(token.expose(), "ending-token");
    write_signed_in(
        scratch.path(),
        "ended-token",
        Some("some-refresh"),
        Some(-60),
    );
    let error = token_for(scratch.path(), &gone).unwrap_err();
    assert!(matches!(error, SiteTokenError::Request(_)), "{error:?}");
    assert_eq!(stored_token(scratch.path()).as_deref(), Some("ended-token"));
}

#[test]
fn processes_that_refresh_at_once_send_one_refresh_and_share_its_token() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    let (access, refresh) = fake.state().grant();
    write_signed_in(scratch.path(), &access, refresh.as_deref(), Some(60));
    fake.state().refresh_delay = Duration::from_millis(300);
    let expected = "fake-access-token-2";
    let children: Vec<Child> = (0..4)
        .map(|_| start_child(scratch.path(), fake.address(), expected))
        .collect();
    for mut child in children {
        assert!(child.wait().unwrap().success());
    }
    let state = fake.state();
    assert_eq!(state.refresh_count, 1);
    assert_eq!(
        state.issued.last().map(String::as_str),
        Some("fake-refresh-token-2")
    );
    drop(state);
    assert_eq!(stored_token(scratch.path()).as_deref(), Some(expected));
}

#[test]
fn a_rejected_token_takes_a_newer_stored_one_or_a_refresh() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    let (access, refresh) = fake.state().grant();
    write_signed_in(scratch.path(), &access, refresh.as_deref(), Some(8 * 3600));
    let platform = platform();
    let document = ConfigReader::new(scratch.path())
        .read_document()
        .unwrap()
        .unwrap();
    let site = &document.sites[0];
    assert_eq!(site.kind, SiteKind::Github);
    let github = site_of(site.kind, Some(&addresses_of(fake.address()))).unwrap();
    assert_eq!(github.host(), "github.com");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let usable = runtime
        .block_on(usable_site_token(
            scratch.path(),
            platform.as_ref(),
            site,
            github.as_ref(),
        ))
        .unwrap();
    assert_eq!(usable.expose(), access);
    let older = Secret::new("older-token".to_owned());
    let newer = runtime
        .block_on(site_token_after_rejection(
            scratch.path(),
            platform.as_ref(),
            site,
            github.as_ref(),
            &older,
        ))
        .unwrap();
    assert_eq!(newer.expose(), access);
    assert_eq!(fake.state().refresh_count, 0);
    let refreshed = runtime
        .block_on(site_token_after_rejection(
            scratch.path(),
            platform.as_ref(),
            site,
            github.as_ref(),
            &usable,
        ))
        .unwrap();
    assert_ne!(refreshed, usable);
    assert_eq!(fake.state().refresh_count, 1);
    assert_eq!(
        stored_token(scratch.path()).as_deref(),
        Some(refreshed.expose())
    );
}

#[test]
fn a_rejected_token_that_cannot_be_refreshed_is_dropped() {
    let scratch = tempfile::tempdir().unwrap();
    let fake = FakeGithub::start();
    write_signed_in(scratch.path(), "revoked-token", None, None);
    let platform = platform();
    let document = ConfigReader::new(scratch.path())
        .read_document()
        .unwrap()
        .unwrap();
    let github = site_of(SiteKind::Github, Some(&addresses_of(fake.address()))).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let error = runtime
        .block_on(site_token_after_rejection(
            scratch.path(),
            platform.as_ref(),
            &document.sites[0],
            github.as_ref(),
            &Secret::new("revoked-token".to_owned()),
        ))
        .unwrap_err();
    assert_eq!(refusal_code(error), RefusalCode::SignInExpired);
    assert_eq!(stored_token(scratch.path()), None);
    assert!(fake.state().requests.is_empty());
}
