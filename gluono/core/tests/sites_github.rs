//! Drives `sites/github.rs` over HTTP against the fake GitHub: the device
//! sign-in, the refresh, the account, the repositories, a file, a rejected
//! token and the rate limits.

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

use std::future::Future;
use std::time::Duration;

use fakes::{DeviceAnswer, FAKE_ACCOUNT, FAKE_USER_CODE, FakeGithub, RateLimit};
use gluono::config::Secret;
use gluono::errors::{RefusalCode, SiteRequestError};
use gluono::sites::{GithubSite, Site, SiteAddresses, SiteTree};

fn github_at(fake: &FakeGithub) -> GithubSite {
    GithubSite::new(&SiteAddresses {
        api: fake.address().to_owned(),
        web: fake.address().to_owned(),
    })
    .unwrap()
}

fn block_on<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

fn refusal_code(error: SiteRequestError) -> RefusalCode {
    match error {
        SiteRequestError::Refused(refusal) => refusal.code(),
        other => panic!("not a refusal: {other:?}"),
    }
}

#[test]
fn a_sign_in_polls_through_pending_and_slow_down_to_its_token() {
    let fake = FakeGithub::start();
    fake.state().device_answers.extend([
        DeviceAnswer::Pending,
        DeviceAnswer::SlowDown,
        DeviceAnswer::Grant,
    ]);
    let github = github_at(&fake);
    let (login, grant, account) = block_on(async {
        let login = github.start_sign_in().await.unwrap();
        let grant = github.finish_sign_in(&login).await.unwrap();
        let account = github.account(&grant.access_token).await.unwrap();
        (login, grant, account)
    });
    assert_eq!(login.user_code, FAKE_USER_CODE);
    assert_eq!(
        login.verification_address,
        format!("{}/login/device", fake.address())
    );
    assert_eq!(login.expires_in, Duration::from_secs(900));
    assert_eq!(account.name, FAKE_ACCOUNT);
    assert_eq!(
        account.scopes,
        Some(vec!["repo".to_owned(), "workflow".to_owned()])
    );
    assert_eq!(grant.expires_in, Some(Duration::from_secs(28_800)));
    assert_eq!(
        grant.scopes,
        Some(vec!["repo".to_owned(), "workflow".to_owned()])
    );
    let state = fake.state();
    assert_eq!(state.asked_scope.as_deref(), Some("repo workflow"));
    assert_eq!(state.poll_count, 3);
    assert_eq!(grant.access_token.expose(), state.issued[1]);
    assert_eq!(
        grant.refresh_token.as_ref().unwrap().expose(),
        state.issued[2]
    );
}

#[test]
fn a_token_that_does_not_expire_comes_without_refresh_token_and_end() {
    let fake = FakeGithub::start();
    {
        let mut state = fake.state();
        state.is_expiring = false;
        state.device_answers.push_back(DeviceAnswer::Grant);
    }
    let github = github_at(&fake);
    let grant = block_on(async {
        let login = github.start_sign_in().await.unwrap();
        github.finish_sign_in(&login).await.unwrap()
    });
    assert!(grant.refresh_token.is_none());
    assert!(grant.expires_in.is_none());
}

#[test]
fn a_sign_in_takes_the_scopes_github_granted_and_names() {
    let fake = FakeGithub::start();
    {
        let mut state = fake.state();
        state.granted_scope = Some("repo".to_owned());
        state.header_scopes = None;
        state.device_answers.push_back(DeviceAnswer::Grant);
    }
    let github = github_at(&fake);
    let (grant, account) = block_on(async {
        let login = github.start_sign_in().await.unwrap();
        let grant = github.finish_sign_in(&login).await.unwrap();
        let account = github.account(&grant.access_token).await.unwrap();
        (grant, account)
    });
    assert_eq!(grant.scopes, Some(vec!["repo".to_owned()]));
    assert_eq!(account.scopes, None);
}

#[test]
fn a_sign_in_the_person_refused_is_refused() {
    let fake = FakeGithub::start();
    fake.state()
        .device_answers
        .extend([DeviceAnswer::Pending, DeviceAnswer::Denied]);
    let github = github_at(&fake);
    let error = block_on(async {
        let login = github.start_sign_in().await.unwrap();
        github.finish_sign_in(&login).await.unwrap_err()
    });
    assert_eq!(refusal_code(error), RefusalCode::SignInDenied);
    assert_eq!(fake.state().access_tokens.len(), 0);
}

#[test]
fn an_expired_code_is_refused() {
    let fake = FakeGithub::start();
    fake.state().device_answers.push_back(DeviceAnswer::Expired);
    let github = github_at(&fake);
    let error = block_on(async {
        let login = github.start_sign_in().await.unwrap();
        github.finish_sign_in(&login).await.unwrap_err()
    });
    assert_eq!(refusal_code(error), RefusalCode::SignInCodeExpired);
}

#[test]
fn a_code_past_its_lifetime_stops_the_polls() {
    let fake = FakeGithub::start();
    fake.state().code_expires_in = 0;
    let github = github_at(&fake);
    let error = block_on(async {
        let login = github.start_sign_in().await.unwrap();
        github.finish_sign_in(&login).await.unwrap_err()
    });
    assert_eq!(refusal_code(error), RefusalCode::SignInCodeExpired);
    assert_eq!(fake.state().poll_count, 1);
}

#[test]
fn the_repositories_of_both_pages_are_listed_in_order() {
    let fake = FakeGithub::start();
    let (access, _) = fake.state().grant();
    let github = github_at(&fake);
    let repositories = block_on(github.repositories(&Secret::new(access))).unwrap();
    let names: Vec<&str> = repositories.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "fake-account/atlas",
            "fake-account/press-kit",
            "fake-account/field-notes",
            "fake-account/lantern",
            "fake-account/tide-gen",
        ]
    );
    let public: Vec<bool> = repositories.iter().map(|r| r.is_public).collect();
    assert_eq!(public, [false, true, false, true, false]);
    assert_eq!(fake.state().count_of("GET /user/repos"), 2);
}

#[test]
fn the_tree_lists_every_folder_s_files_and_a_blob_reads_one() {
    let fake = FakeGithub::start();
    let (access, _) = fake.state().grant();
    fake.add_file("fake-account/atlas", ".gitattributes", "*.psd filter=lfs\n");
    fake.add_file(
        "fake-account/atlas",
        "assets/deep/.gitattributes",
        "*.bin filter=lfs\n",
    );
    fake.state().empty.insert("fake-account/lantern".to_owned());
    fake.state()
        .truncated
        .insert("fake-account/tide-gen".to_owned());
    fake.add_file("fake-account/tide-gen", "a.txt", "a\n");
    let github = github_at(&fake);
    let token = Secret::new(access);
    let (atlas, lantern, tide) = block_on(async {
        (
            github.tree(&token, "fake-account/atlas").await.unwrap(),
            github.tree(&token, "fake-account/lantern").await.unwrap(),
            github.tree(&token, "fake-account/tide-gen").await.unwrap(),
        )
    });
    let paths: Vec<&str> = atlas.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, [".gitattributes", "assets/deep/.gitattributes"]);
    assert!(!atlas.is_truncated);
    let nested = block_on(github.blob(&token, "fake-account/atlas", &atlas.files[1].id)).unwrap();
    assert_eq!(nested, "*.bin filter=lfs\n");
    assert_eq!(lantern, SiteTree::default());
    assert!(tide.is_truncated);
    let repositories = block_on(github.repositories(&token)).unwrap();
    assert_eq!(
        repositories[0].revision.default_branch.as_deref(),
        Some("main")
    );
    assert_ne!(repositories[0].revision, repositories[1].revision);
}

#[test]
fn a_token_the_site_does_not_take_is_rejected() {
    let fake = FakeGithub::start();
    let github = github_at(&fake);
    let error = block_on(github.account(&Secret::new("unknown-token".to_owned()))).unwrap_err();
    assert!(
        matches!(error, SiteRequestError::TokenRejected),
        "{error:?}"
    );
}

#[test]
fn both_rate_limits_are_refused_with_the_minutes_to_wait() {
    let fake = FakeGithub::start();
    let (access, _) = fake.state().grant();
    let github = github_at(&fake);
    let token = Secret::new(access);
    for (rate_limit, minutes) in [(RateLimit::Primary, "2"), (RateLimit::Secondary, "1")] {
        fake.state().rate_limit = Some(rate_limit);
        let error = block_on(github.repositories(&token)).unwrap_err();
        let SiteRequestError::Refused(refusal) = error else {
            panic!("not a refusal: {error:?}");
        };
        assert_eq!(refusal.code(), RefusalCode::SiteRateLimited);
        assert!(
            refusal
                .parameters()
                .contains(&("minutes", minutes.to_owned())),
            "{refusal:?}"
        );
    }
    assert_eq!(block_on(github.repositories(&token)).unwrap().len(), 5);
}

#[test]
fn a_refresh_replaces_both_tokens_and_the_old_token_stops_at_once() {
    let fake = FakeGithub::start();
    let (old_access, old_refresh) = fake.state().grant();
    let github = github_at(&fake);
    let old_access = Secret::new(old_access);
    let old_refresh = Secret::new(old_refresh.unwrap());
    let grant = block_on(github.refresh(&old_refresh)).unwrap();
    assert_ne!(grant.access_token, old_access);
    assert_ne!(grant.refresh_token.as_ref(), Some(&old_refresh));
    let old_answer = block_on(github.account(&old_access)).unwrap_err();
    assert!(matches!(old_answer, SiteRequestError::TokenRejected));
    assert_eq!(
        block_on(github.account(&grant.access_token)).unwrap().name,
        FAKE_ACCOUNT
    );
    let again = block_on(github.refresh(&old_refresh)).unwrap_err();
    assert_eq!(refusal_code(again), RefusalCode::SignInExpired);
}

#[test]
fn a_refused_refresh_is_an_expired_sign_in() {
    let fake = FakeGithub::start();
    let (_, refresh) = fake.state().grant();
    fake.state().is_refresh_refused = true;
    let github = github_at(&fake);
    let error = block_on(github.refresh(&Secret::new(refresh.unwrap()))).unwrap_err();
    assert_eq!(refusal_code(error), RefusalCode::SignInExpired);
}

#[test]
fn no_token_is_in_an_address_a_debug_or_an_error() {
    let fake = FakeGithub::start();
    fake.state().device_answers.push_back(DeviceAnswer::Grant);
    let github = github_at(&fake);
    let mut texts = Vec::new();
    block_on(async {
        let login = github.start_sign_in().await.unwrap();
        texts.push(format!("{login:?}"));
        let grant = github.finish_sign_in(&login).await.unwrap();
        texts.push(format!("{grant:?} {grant:#?}"));
        let refreshed = github
            .refresh(grant.refresh_token.as_ref().unwrap())
            .await
            .unwrap();
        texts.push(format!("{refreshed:?}"));
        let rejected = github.account(&grant.access_token).await.unwrap_err();
        texts.push(format!("{rejected:?} {rejected}"));
        let refused = github
            .refresh(grant.refresh_token.as_ref().unwrap())
            .await
            .unwrap_err();
        texts.push(format!("{refused:?} {refused}"));
    });
    texts.push(format!("{github:?}"));
    let state = fake.state();
    texts.extend(state.requests.iter().cloned());
    assert!(!state.issued.is_empty());
    for value in &state.issued {
        for text in &texts {
            assert!(!text.contains(value.as_str()), "{value} in {text}");
        }
    }
}
