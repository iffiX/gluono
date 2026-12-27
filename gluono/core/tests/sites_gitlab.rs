//! Drives `sites/gitlab.rs` over HTTP against the fake GitLab: the device
//! sign-in, the refresh, the account, the projects with their head commits,
//! a tree read in pages, a blob, the project's own LFS and its push check,
//! a rejected token and the rate limit.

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

use fakes::DeviceAnswer;
use fakes::gitlab::{FAKE_GITLAB_ACCOUNT, FAKE_GITLAB_USER_CODE, FakeGitlab};
use gluono::config::Secret;
use gluono::errors::{RefusalCode, SiteRequestError};
use gluono::lfs::LfsPointer;
use gluono::sites::{GitlabSite, Site, SiteAddresses};

const GROUP: &str = "gluono-test-group/press-kit";
const SUBGROUP: &str = "gluono-test-group/gluono-test-sub/field-notes";

fn gitlab_at(fake: &FakeGitlab) -> GitlabSite {
    GitlabSite::new(&SiteAddresses {
        api: fake.api_address(),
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

/// Returns a fake with a signed-in token, and the token.
fn signed_in() -> (FakeGitlab, Secret) {
    let fake = FakeGitlab::start();
    let (access, _) = fake.state().grant();
    (fake, Secret::new(access))
}

#[test]
fn a_sign_in_polls_through_pending_and_slow_down_to_a_pair_of_two_hours() {
    let fake = FakeGitlab::start();
    fake.state().polls.extend([
        DeviceAnswer::Pending,
        DeviceAnswer::SlowDown,
        DeviceAnswer::Grant,
    ]);
    let gitlab = gitlab_at(&fake);
    let (login, grant, account) = block_on(async {
        let login = gitlab.start_sign_in().await.unwrap();
        let grant = gitlab.finish_sign_in(&login).await.unwrap();
        let account = gitlab.account(&grant.access_token).await.unwrap();
        (login, grant, account)
    });
    assert_eq!(login.user_code, FAKE_GITLAB_USER_CODE);
    assert_eq!(
        login.verification_address,
        format!("{}/oauth/device", fake.address())
    );
    assert_eq!(account.name, FAKE_GITLAB_ACCOUNT);
    assert_eq!(account.scopes, None);
    assert_eq!(grant.expires_in, Some(Duration::from_secs(7200)));
    assert!(grant.refresh_token.is_some());
    assert_eq!(
        grant.scopes.unwrap(),
        ["api", "read_user", "read_repository", "write_repository"]
    );
    assert_eq!(gitlab.host(), "gitlab.com");
    assert_eq!(
        gitlab.revoke_address(),
        format!("{}/-/user_settings/applications", fake.address())
    );
}

#[test]
fn a_refused_or_expired_sign_in_is_refused() {
    for (answer, code) in [
        (DeviceAnswer::Denied, RefusalCode::SignInDenied),
        (DeviceAnswer::Expired, RefusalCode::SignInCodeExpired),
    ] {
        let fake = FakeGitlab::start();
        fake.state().polls.push_back(answer);
        let gitlab = gitlab_at(&fake);
        let error = block_on(async {
            let login = gitlab.start_sign_in().await.unwrap();
            gitlab.finish_sign_in(&login).await.unwrap_err()
        });
        assert_eq!(refusal_code(error), code);
    }
}

#[test]
fn a_refresh_replaces_both_tokens_and_a_used_one_is_an_ended_sign_in() {
    let fake = FakeGitlab::start();
    let (old_access, old_refresh) = fake.state().grant();
    let gitlab = gitlab_at(&fake);
    let grant = block_on(gitlab.refresh(&Secret::new(old_refresh.clone()))).unwrap();
    assert_ne!(grant.access_token.expose(), old_access);
    let rejected = block_on(gitlab.account(&Secret::new(old_access))).unwrap_err();
    assert!(matches!(rejected, SiteRequestError::TokenRejected));
    let again = block_on(gitlab.refresh(&Secret::new(old_refresh))).unwrap_err();
    assert_eq!(refusal_code(again), RefusalCode::SignInExpired);
    assert_eq!(fake.state().refreshes, 2);
}

#[test]
fn the_projects_of_every_page_come_with_their_head_commit_in_two_requests_a_page() {
    let (fake, token) = signed_in();
    fake.state().projects[2].is_lfs_enabled = false;
    let gitlab = gitlab_at(&fake);
    let repositories = block_on(gitlab.repositories(&token)).unwrap();
    let names: Vec<&str> = repositories
        .iter()
        .map(|found| found.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            &format!("{FAKE_GITLAB_ACCOUNT}/atlas"),
            GROUP,
            SUBGROUP,
            "gluono-test-group/a/b/c/deep-lantern",
        ]
    );
    assert_eq!(
        repositories
            .iter()
            .map(|found| found.is_public)
            .collect::<Vec<_>>(),
        [false, true, false, false]
    );
    assert_eq!(
        repositories
            .iter()
            .map(|found| found.is_lfs_check_on)
            .collect::<Vec<_>>(),
        [true, true, false, true]
    );
    let first = &repositories[0].revision;
    assert_eq!(first.default_branch.as_deref(), Some("main"));
    assert_eq!(first.head.as_deref(), Some(format!("{:040x}", 1).as_str()));
    assert_eq!(first.pushed_at, None);
    let state = fake.state();
    assert_eq!(state.count_of("GET /api/v4/projects?"), 2);
    assert_eq!(state.count_of("GRAPHQL heads"), 2);
}

#[test]
fn a_push_moves_the_head_and_so_the_revision() {
    let (fake, token) = signed_in();
    let gitlab = gitlab_at(&fake);
    let before = block_on(gitlab.repositories(&token)).unwrap();
    fake.add_file(GROUP, "notes.txt", "notes\n");
    let after = block_on(gitlab.repositories(&token)).unwrap();
    assert_eq!(before[0].revision, after[0].revision);
    assert_ne!(before[1].revision, after[1].revision);
}

#[test]
fn the_tree_is_read_in_pages_with_its_pointers_and_cut_past_its_last_page() {
    let (fake, token) = signed_in();
    fake.state().tree_page_size = 2;
    fake.add_file(
        SUBGROUP,
        ".gitattributes",
        "*.bin filter=lfs diff=lfs merge=lfs -text\n",
    );
    fake.add_file(SUBGROUP, "assets/.gitattributes", "*.psd filter=lfs\n");
    let oid = fake.add_pointer(SUBGROUP, "assets/model.bin", "model contents\n", true);
    fake.add_file(SUBGROUP, "readme.txt", "hello\n");
    let gitlab = gitlab_at(&fake);
    let tree = block_on(gitlab.tree(&token, SUBGROUP)).unwrap();
    let mut paths: Vec<(&str, bool)> = tree
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.is_lfs_pointer))
        .collect();
    paths.sort();
    assert_eq!(
        paths,
        [
            (".gitattributes", false),
            ("assets/.gitattributes", false),
            ("assets/model.bin", true),
            ("readme.txt", false),
        ]
    );
    assert!(!tree.is_truncated);
    assert!(tree.files.iter().all(|file| file.size.is_none()));
    assert_eq!(fake.state().count_of("GRAPHQL tree"), 2);
    let pointer = tree.files.iter().find(|file| file.is_lfs_pointer).unwrap();
    let text = block_on(gitlab.blob(&token, SUBGROUP, &pointer.id)).unwrap();
    let pointer = LfsPointer::parse(text.as_bytes()).unwrap();
    assert_eq!(pointer.oid.as_str(), oid);

    fake.state().tree_page_size = 1;
    for index in 0..25 {
        fake.add_file(GROUP, &format!("file-{index:02}.txt"), "x\n");
    }
    let cut = block_on(gitlab.tree(&token, GROUP)).unwrap();
    assert!(cut.is_truncated);
    assert_eq!(cut.files.len(), 20);
    let empty = block_on(gitlab.tree(&token, "nobody/missing")).unwrap();
    assert!(empty.files.is_empty() && !empty.is_truncated);
}

#[test]
fn the_project_s_lfs_is_asked_with_the_user_oauth2_and_a_project_with_lfs_off_holds_none() {
    let (fake, token) = signed_in();
    let held = fake.add_pointer(SUBGROUP, "a.bin", "held contents\n", true);
    fake.add_pointer(SUBGROUP, "b.bin", "missing contents\n", false);
    let pointers: Vec<LfsPointer> = ["held contents\n", "missing contents\n"]
        .iter()
        .map(|contents| LfsPointer::parse(fakes::lfs_pointer(contents).as_bytes()).unwrap())
        .collect();
    let gitlab = gitlab_at(&fake);
    let found = block_on(gitlab.lfs_held_object(&token, SUBGROUP, &pointers)).unwrap();
    assert_eq!(found.unwrap().as_str(), held);
    let none = block_on(gitlab.lfs_held_object(&token, SUBGROUP, &pointers[1..])).unwrap();
    assert_eq!(none, None);
    fake.state().projects[2].is_lfs_enabled = false;
    let off = block_on(gitlab.lfs_held_object(&token, SUBGROUP, &pointers)).unwrap();
    assert_eq!(off, None);
    assert!(fake.state().lfs_users.iter().all(|user| user == "oauth2"));
}

#[test]
fn the_push_check_is_read_and_turned_off_and_a_refusal_names_the_project() {
    let (fake, token) = signed_in();
    let gitlab = gitlab_at(&fake);
    assert!(block_on(gitlab.is_lfs_check_on(&token, SUBGROUP)).unwrap());
    block_on(gitlab.turn_off_lfs(&token, SUBGROUP)).unwrap();
    assert!(!block_on(gitlab.is_lfs_check_on(&token, SUBGROUP)).unwrap());
    assert_eq!(
        fake.state().count_of(&format!(
            "PUT /api/v4/projects/{}",
            SUBGROUP.replace('/', "%2F")
        )),
        1
    );
    fake.state().projects[1].may_change = false;
    let error = block_on(gitlab.turn_off_lfs(&token, GROUP)).unwrap_err();
    match error {
        SiteRequestError::Refused(refusal) => {
            assert_eq!(refusal.code(), RefusalCode::SiteLfsOffRefused);
            assert_eq!(
                refusal.parameters(),
                [
                    ("host", "gitlab.com".to_owned()),
                    ("repository", GROUP.to_owned()),
                ]
            );
        }
        other => panic!("not a refusal: {other:?}"),
    }
    assert!(fake.state().project(GROUP).unwrap().is_lfs_enabled);
}

#[test]
fn a_token_the_site_does_not_take_is_rejected_and_a_429_is_a_rate_limit() {
    let (fake, token) = signed_in();
    let gitlab = gitlab_at(&fake);
    let rejected = block_on(gitlab.account(&Secret::new("made-up".to_owned()))).unwrap_err();
    assert!(matches!(rejected, SiteRequestError::TokenRejected));
    fake.state().is_rate_limited = true;
    let limited = block_on(gitlab.repositories(&token)).unwrap_err();
    assert_eq!(refusal_code(limited), RefusalCode::SiteRateLimited);
}

#[test]
fn few_requests_left_wait_for_the_minute_s_reset() {
    let (fake, token) = signed_in();
    fake.state().rate_remaining = Some(3);
    let gitlab = gitlab_at(&fake);
    block_on(gitlab.account(&token)).unwrap();
    let started = std::time::Instant::now();
    block_on(gitlab.account(&token)).unwrap();
    assert!(
        started.elapsed() >= Duration::from_millis(900),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn no_token_is_in_a_debug_or_an_error() {
    let (fake, token) = signed_in();
    let gitlab = gitlab_at(&fake);
    let error = block_on(gitlab.account(&Secret::new("made-up".to_owned()))).unwrap_err();
    let text = format!("{gitlab:?} {error:?} {error}");
    assert!(!text.contains(token.expose()));
    assert!(!text.contains("made-up"));
}
