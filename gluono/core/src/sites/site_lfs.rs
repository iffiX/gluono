//! Whether a site's own LFS holds the objects of a repository with a local
//! folder: read from the clone's remote-tracking branches of the site and
//! the answers the site's LFS gave, which the cache root stores by folder
//! and repository with the branch tips they were asked for and the object
//! held. A refresh asks about the objects of the tips, and a configure about
//! every object of the branches after a fetch.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::backends::Oid;
use crate::config::{Secret, Site as SiteEntry, replace_file};
use crate::constants::{
    GLUONO_VERSION, SITES_LFS_CACHE_FILE_NAME, SITES_LFS_OBJECTS_PER_REQUEST, SYSTEM_GIT_PROGRAM,
};
use crate::errors::{
    GitCommandError, ProgramRunError, Refusal, RepositoryLfsError, SiteRequestError, SiteTokenError,
};
use crate::lfs::{
    LfsCommittedFiles, LfsConfigureChoice, LfsConfigurePlan, LfsPointer, LfsState,
    read_listed_pointers,
};
use crate::platforms::Platform;
use crate::sites::{
    Site, SiteAddressBook, canonical_folder, is_remote_of, site_of, usable_site_token,
};
use crate::system::GitOperator;

/// Returns the remotes of a clone whose address names the site's
/// repository, in the order of the clone's configuration.
fn site_remotes(
    git: &GitOperator,
    folder: &Path,
    host: &str,
    repository: &str,
) -> Result<Vec<String>, ProgramRunError> {
    Ok(git
        .remotes(folder)?
        .into_iter()
        .filter(|remote| is_remote_of(&remote.address, host, repository))
        .map(|remote| remote.name)
        .collect())
}

/// Returns the remote-tracking branches of the site's remotes, each as
/// `<object> <ref>`, and the revisions that name them for `git rev-list`.
fn site_branches(
    git: &GitOperator,
    folder: &Path,
    host: &str,
    repository: &str,
) -> Result<SiteBranches, ProgramRunError> {
    let remotes = site_remotes(git, folder, host, repository)?;
    let mut tips = Vec::new();
    for remote in &remotes {
        tips.extend(git.ref_tips(folder, &format!("refs/remotes/{remote}/"))?);
    }
    tips.sort();
    Ok(SiteBranches { remotes, tips })
}

/// Returns the state of a local clone: the state of its files, then the
/// site's LFS as the clone's branches and the stored answers tell it. It
/// sends no request. A clone with tracked patterns and no address of the
/// service has no LFS when no remote-tracking branch of the site exists or
/// the stored answer of its tips says the site holds none, site LFS when a
/// stored answer says the site holds one, and the state unknown with no
/// stored answer.
///
/// # Arguments
///
/// * `cache_root` - The cache root, whose stored answers are read.
/// * `repository` - The site's host and the repository, as `github.com`
///   and `owner/name`, or `None` for a folder of no site's repository.
/// * `named_port` - The port repositories name, 23246 under `--dev`.
///
/// # Errors
///
/// * [`RepositoryLfsError::Git`] when git failed.
/// * [`RepositoryLfsError::File`] when a file that exists cannot be read.
pub fn read_folder_lfs_state(
    git: &GitOperator,
    cache_root: &Path,
    folder: &Path,
    repository: Option<(&str, &str)>,
    named_port: u16,
) -> Result<Option<LfsState>, RepositoryLfsError> {
    let state = LfsState::read_folder(git, folder, named_port)?;
    if !state.is_site_lfs_read() {
        return Ok(Some(state));
    }
    let Some((host, name)) = repository else {
        return Ok(None);
    };
    let branches = site_branches(git, folder, host, name).map_err(GitCommandError::from)?;
    let is_held = if branches.tips.is_empty() {
        Some(false)
    } else {
        SiteLfsCache::new(cache_root).answer(folder, (host, name), &branches.tips)
    };
    Ok(state.with_site_objects(is_held))
}

/// Asks the site's LFS about the objects of a local clone's site branch
/// tips, and stores the answer, when the clone's state depends on it and no
/// stored answer is of the current tips. A stored object held that a tip's
/// tree still points at is stored again with the tips, with no request. It
/// asks at most `SITES_LFS_OBJECTS_PER_REQUEST` objects in one request. A
/// failure leaves the stored answers as they are.
///
/// # Arguments
///
/// * `cache_root` - The cache root, whose stored answers are read and
///   written.
/// * `repository` - The site's host and the repository, as `github.com`
///   and `owner/name`.
/// * `named_port` - The port repositories name, 23246 under `--dev`.
///
/// # Errors
///
/// Returns the [`SiteRequestError`] of a request that failed. A failure of
/// git or of the cache file asks nothing and returns no error.
pub async fn refresh_site_objects(
    git: &GitOperator,
    cache_root: &Path,
    folder: &Path,
    repository: (&str, &str),
    named_port: u16,
    implementation: &dyn Site,
    token: &Secret,
) -> Result<(), SiteRequestError> {
    let question = {
        let (git, cache_root, folder) =
            (git.clone(), cache_root.to_path_buf(), folder.to_path_buf());
        let (host, name) = (repository.0.to_owned(), repository.1.to_owned());
        tokio::task::spawn_blocking(move || {
            tip_question(&git, &cache_root, &folder, &host, &name, named_port)
        })
        .await
        .ok()
        .flatten()
    };
    let Some((tips, pointers)) = question else {
        return Ok(());
    };
    let held = implementation
        .lfs_held_object(token, repository.1, &pointers)
        .await?;
    // A cache that cannot be written asks again at the next refresh.
    let _ = SiteLfsCache::new(cache_root).store(folder, repository, tips, held.as_ref());
    Ok(())
}

/// Returns the tips and the pointers a refresh asks about, or `None` when
/// nothing is asked. A clone whose tips hold no pointer stores that the site
/// holds none, and one whose tips still point at the stored object held
/// stores it again with the tips.
fn tip_question(
    git: &GitOperator,
    cache_root: &Path,
    folder: &Path,
    host: &str,
    name: &str,
    named_port: u16,
) -> Option<(Vec<String>, Vec<LfsPointer>)> {
    let state = LfsState::read_folder(git, folder, named_port).ok()?;
    if !state.is_site_lfs_read() {
        return None;
    }
    let branches = site_branches(git, folder, host, name).ok()?;
    if branches.tips.is_empty() {
        return None;
    }
    let cache = SiteLfsCache::new(cache_root);
    let stored = cache.stored(folder, (host, name));
    if stored
        .as_ref()
        .is_some_and(|answer| answer.tips == branches.tips)
    {
        return None;
    }
    let mut revisions = vec!["--no-walk".to_owned()];
    revisions.extend(branches.revisions());
    let revisions: Vec<&str> = revisions.iter().map(String::as_str).collect();
    let mut pointers = read_listed_pointers(git, folder, &revisions).ok()?;
    let still_held = stored
        .and_then(|answer| answer.held_object)
        .and_then(|held| pointers.iter().find(|pointer| pointer.oid.as_str() == held))
        .map(|pointer| pointer.oid.clone());
    if still_held.is_some() || pointers.is_empty() {
        // A cache that cannot be written lists the tips again at the next refresh.
        let _ = cache.store(folder, (host, name), branches.tips, still_held.as_ref());
        return None;
    }
    pointers.truncate(SITES_LFS_OBJECTS_PER_REQUEST);
    Some((branches.tips, pointers))
}

/// Returns whether the site's LFS holds an object of a local clone, asked
/// exactly, when a plan of the choice needs to know it, or `None` when it
/// does not. The site's remotes are fetched first, every object their
/// branches reach is asked about, the asking stops at the first object
/// held, and the answer is stored.
///
/// # Errors
///
/// Returns a [`Refusal`] with the code `repository_unknown` for a folder of
/// no site's repository, `site_unknown` for a host of no site of this
/// machine, `site_unreachable` when a fetch or a request failed or no
/// remote names the repository, `sign_in_expired` when the site has no
/// usable token, `site_rate_limited`, or `program_unavailable` when git
/// failed to run.
pub async fn site_objects_of_plan(
    request: &SiteObjectsRequest<'_>,
    committed: &LfsCommittedFiles,
    choice: &LfsConfigureChoice,
) -> Result<Option<bool>, Refusal> {
    if !LfsConfigurePlan::needs_site_objects(committed, choice, request.named_port) {
        return Ok(None);
    }
    let (host, repository) = request.repository.ok_or_else(Refusal::repository_unknown)?;
    let site = request
        .sites
        .iter()
        .find(|site| site.host.eq_ignore_ascii_case(host))
        .ok_or_else(|| Refusal::site_unknown(host))?;
    let implementation =
        site_of(site.kind, request.site_addresses).map_err(|_| Refusal::site_unreachable(host))?;
    let listed = {
        let (git, folder) = (request.git.clone(), request.folder.to_path_buf());
        let (listed_host, name) = (host.to_owned(), repository.to_owned());
        tokio::task::spawn_blocking(move || every_branch_object(&git, &folder, &listed_host, &name))
            .await
            .map_err(|_| Refusal::site_unreachable(host))??
    };
    let (tips, pointers) = listed;
    let cache = SiteLfsCache::new(request.cache_root);
    if pointers.is_empty() {
        // A cache that cannot be written leaves the refresh to ask.
        let _ = cache.store(request.folder, (host, repository), tips, None);
        return Ok(Some(false));
    }
    let token_refusal = |error: SiteTokenError| match error {
        SiteTokenError::Refused(refusal) => refusal,
        _ => Refusal::site_unreachable(host),
    };
    let request_refusal = |error: SiteRequestError| match error {
        SiteRequestError::Refused(refusal) => refusal,
        _ => Refusal::site_unreachable(host),
    };
    let token = usable_site_token(
        request.config_root,
        request.platform,
        site,
        implementation.as_ref(),
    )
    .await
    .map_err(token_refusal)?;
    let held = implementation
        .lfs_held_object(&token, repository, &pointers)
        .await
        .map_err(request_refusal)?;
    // A cache that cannot be written leaves the refresh to ask.
    let _ = cache.store(request.folder, (host, repository), tips, held.as_ref());
    Ok(Some(held.is_some()))
}

/// Returns whether a configure's plan turns the repository's own LFS off on
/// its site: the repository has a storage after the plan, and its site
/// refuses a push that adds a pointer whose object its own LFS lacks. The
/// site is asked, and a kind with no such check sends no request.
///
/// # Errors
///
/// Returns a [`Refusal`] with the code `site_unknown` for a host of no site
/// of this machine, `site_unreachable` when the request failed,
/// `sign_in_expired` when the site has no usable token, or
/// `site_rate_limited`.
pub async fn site_lfs_check_of_plan(
    request: &SiteObjectsRequest<'_>,
    committed: &LfsCommittedFiles,
    choice: &LfsConfigureChoice,
) -> Result<bool, Refusal> {
    if !LfsConfigurePlan::has_storage_after(committed, choice, request.named_port) {
        return Ok(false);
    }
    let Some((host, repository)) = request.repository else {
        return Ok(false);
    };
    let (implementation, token) = site_request_token(request, host).await?;
    implementation
        .is_lfs_check_on(&token, repository)
        .await
        .map_err(|error| site_request_refusal(host, error))
}

/// Turns the repository's own LFS off on its site, as a plan whose
/// `is_site_lfs_off` is true names it, before the plan's commits.
///
/// # Errors
///
/// Returns a [`Refusal`] with the code `repository_unknown` for a folder of
/// no site's repository, `site_lfs_off_refused` when the account may not
/// change the repository's settings, `site_unknown`, `site_unreachable`,
/// `sign_in_expired` or `site_rate_limited`.
pub async fn turn_off_site_lfs(request: &SiteObjectsRequest<'_>) -> Result<(), Refusal> {
    let (host, repository) = request.repository.ok_or_else(Refusal::repository_unknown)?;
    let (implementation, token) = site_request_token(request, host).await?;
    implementation
        .turn_off_lfs(&token, repository)
        .await
        .map_err(|error| site_request_refusal(host, error))
}

/// Returns the implementation of the site of a host and its usable token.
async fn site_request_token(
    request: &SiteObjectsRequest<'_>,
    host: &str,
) -> Result<(Arc<dyn Site>, Secret), Refusal> {
    let site = request
        .sites
        .iter()
        .find(|site| site.host.eq_ignore_ascii_case(host))
        .ok_or_else(|| Refusal::site_unknown(host))?;
    let implementation =
        site_of(site.kind, request.site_addresses).map_err(|_| Refusal::site_unreachable(host))?;
    let token = usable_site_token(
        request.config_root,
        request.platform,
        site,
        implementation.as_ref(),
    )
    .await
    .map_err(|error| match error {
        SiteTokenError::Refused(refusal) => refusal,
        _ => Refusal::site_unreachable(host),
    })?;
    Ok((implementation, token))
}

/// Returns the refusal of a failed request to a site: the site's own, else
/// `site_unreachable`.
fn site_request_refusal(host: &str, error: SiteRequestError) -> Refusal {
    match error {
        SiteRequestError::Refused(refusal) => refusal,
        _ => Refusal::site_unreachable(host),
    }
}

/// What [`site_objects_of_plan`] reads: the machine's roots and sites, and
/// the local clone.
pub struct SiteObjectsRequest<'a> {
    /// Runs git in the clone.
    pub git: &'a GitOperator,
    /// The configuration root, whose token of the site is used.
    pub config_root: &'a Path,
    /// The cache root, whose stored answers are written.
    pub cache_root: &'a Path,
    /// Creates the secrets file owner-only.
    pub platform: &'a dyn Platform,
    /// This machine's sites, as `config.json` records them.
    pub sites: &'a [SiteEntry],
    /// The base addresses of a test's fake site, or `None` for the kind's
    /// own.
    pub site_addresses: Option<&'a SiteAddressBook>,
    /// The clone's top folder.
    pub folder: &'a Path,
    /// The site's host and the repository's path there, as `github.com`
    /// and `owner/name`, or `None` for a folder of no site's repository.
    pub repository: Option<(&'a str, &'a str)>,
    /// The port repositories name, 23246 under `--dev`.
    pub named_port: u16,
}

/// Fetches the site's remotes and returns their branch tips and the
/// pointer of every object their branches reach.
fn every_branch_object(
    git: &GitOperator,
    folder: &Path,
    host: &str,
    name: &str,
) -> Result<(Vec<String>, Vec<LfsPointer>), Refusal> {
    let unavailable = |_| Refusal::program_unavailable(SYSTEM_GIT_PROGRAM);
    let remotes = site_remotes(git, folder, host, name).map_err(unavailable)?;
    if remotes.is_empty() {
        return Err(Refusal::site_unreachable(host));
    }
    for remote in &remotes {
        match git.fetch_remote(folder, remote) {
            Ok(()) => {}
            Err(ProgramRunError::Failed { .. } | ProgramRunError::TimedOut { .. }) => {
                return Err(Refusal::site_unreachable(host));
            }
            Err(error) => return Err(unavailable(error)),
        }
    }
    let branches = site_branches(git, folder, host, name).map_err(unavailable)?;
    if branches.tips.is_empty() {
        return Ok((branches.tips, Vec::new()));
    }
    let revisions = branches.revisions();
    let revisions: Vec<&str> = revisions.iter().map(String::as_str).collect();
    let pointers = read_listed_pointers(git, folder, &revisions).map_err(unavailable)?;
    Ok((branches.tips, pointers))
}

/// The remote-tracking branches of a clone's remotes of the site.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct SiteBranches {
    /// The remotes whose address names the repository.
    remotes: Vec<String>,
    /// Each branch as `<object> <ref>`, in byte order.
    tips: Vec<String>,
}

impl SiteBranches {
    /// Returns the revisions of every branch of the remotes, as
    /// `--remotes=origin`.
    fn revisions(&self) -> Vec<String> {
        self.remotes
            .iter()
            .map(|remote| format!("--remotes={remote}"))
            .collect()
    }
}

/// The answers of the sites' LFS about local clones, in a file of the cache
/// root.
#[derive(Debug, Clone)]
pub struct SiteLfsCache {
    path: PathBuf,
}

impl SiteLfsCache {
    /// Returns the answers in a cache root.
    pub fn new(cache_root: &Path) -> Self {
        Self {
            path: cache_root.join(SITES_LFS_CACHE_FILE_NAME),
        }
    }

    /// Returns whether the site holds an object of a clone, or `None`
    /// without a stored answer that applies. An answer that the site holds
    /// one applies at any tips until a refresh asks again, and one that it
    /// holds none at its own tips alone.
    ///
    /// # Arguments
    ///
    /// * `repository` - The site's host and the repository, as `github.com`
    ///   and `owner/name`.
    /// * `tips` - The clone's site branches, as `<object> <ref>` in byte
    ///   order.
    pub fn answer(&self, folder: &Path, repository: (&str, &str), tips: &[String]) -> Option<bool> {
        self.stored(folder, repository)
            .filter(|answer| answer.held_object.is_some() || answer.tips == tips)
            .map(|answer| answer.held_object.is_some())
    }

    /// Stores an answer of a clone, in place of the one before under any
    /// spelling of its folder. The folder is stored in its canonical form.
    ///
    /// # Arguments
    ///
    /// * `repository` - The site's host and the repository, as `github.com`
    ///   and `owner/name`.
    /// * `held_object` - The object the site's LFS holds, or `None` when it
    ///   holds none of the objects asked.
    ///
    /// # Errors
    ///
    /// Returns the [`io::Error`] of writing the file.
    pub fn store(
        &self,
        folder: &Path,
        repository: (&str, &str),
        tips: Vec<String>,
        held_object: Option<&Oid>,
    ) -> io::Result<()> {
        let canonical = canonical_folder(folder);
        let mut file = self.read();
        file.answers.retain(|answer| {
            answer.folder != folder && canonical_folder(&answer.folder) != canonical
        });
        file.answers.push(SiteLfsAnswer {
            folder: canonical,
            host: repository.0.to_owned(),
            name: repository.1.to_owned(),
            tips,
            held_object: held_object.map(|oid| oid.as_str().to_owned()),
        });
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        replace_file(&self.path, &file, |temporary| File::create_new(temporary))
    }

    /// Returns the stored answer of a clone, whatever its tips. The folder
    /// matches in its canonical form, or as written.
    fn stored(&self, folder: &Path, repository: (&str, &str)) -> Option<SiteLfsAnswer> {
        let (host, name) = repository;
        let canonical = canonical_folder(folder);
        self.read().answers.into_iter().find(|answer| {
            (answer.folder == canonical || answer.folder == folder)
                && answer.host == host
                && answer.name == name
        })
    }

    /// Returns the stored answers, none when the file is missing, unreadable
    /// or written by another Gluono version.
    fn read(&self) -> SiteLfsFile {
        fs::read_to_string(&self.path)
            .ok()
            .and_then(|text| serde_json::from_str::<SiteLfsFile>(&text).ok())
            .filter(|file| file.gluono == GLUONO_VERSION)
            .unwrap_or(SiteLfsFile {
                gluono: GLUONO_VERSION.to_owned(),
                answers: Vec::new(),
            })
    }
}

/// The file of the sites' LFS answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SiteLfsFile {
    /// The version of the Gluono that wrote the file.
    gluono: String,
    /// One answer per local clone.
    answers: Vec<SiteLfsAnswer>,
}

/// An answer of a site's LFS about a local clone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SiteLfsAnswer {
    /// The clone's top folder.
    folder: PathBuf,
    /// The site's host, as `github.com`.
    host: String,
    /// The repository, as `owner/name`.
    name: String,
    /// The clone's site branches it was asked for, as `<object> <ref>` in
    /// byte order.
    tips: Vec<String>,
    /// The oid of the object the site's LFS holds, or `None` when it holds
    /// none of the objects asked.
    held_object: Option<String>,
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

    fn tips(ids: &[&str]) -> Vec<String> {
        ids.iter()
            .map(|id| format!("{id} refs/remotes/origin/main"))
            .collect()
    }

    const ATLAS: (&str, &str) = ("github.com", "acme/atlas");

    /// Returns the oid of 64 repeats of a hex digit.
    fn oid(digit: char) -> Oid {
        Oid::parse(&digit.to_string().repeat(64)).unwrap()
    }

    #[test]
    fn a_held_answer_holds_at_any_tips_and_a_none_held_one_at_its_own() {
        let scratch = tempfile::tempdir().unwrap();
        let cache = SiteLfsCache::new(scratch.path());
        let folder = Path::new("/work/atlas");
        assert_eq!(cache.answer(folder, ATLAS, &tips(&["a1"])), None);
        cache.store(folder, ATLAS, tips(&["a1"]), None).unwrap();
        assert_eq!(cache.answer(folder, ATLAS, &tips(&["a1"])), Some(false));
        assert_eq!(cache.answer(folder, ATLAS, &tips(&["b2"])), None);
        assert_eq!(
            cache.answer(Path::new("/work/other"), ATLAS, &tips(&["a1"])),
            None
        );
        cache
            .store(folder, ATLAS, tips(&["b2"]), Some(&oid('b')))
            .unwrap();
        assert_eq!(cache.answer(folder, ATLAS, &tips(&["b2"])), Some(true));
        assert_eq!(cache.answer(folder, ATLAS, &tips(&["c3"])), Some(true));
        let other = ("github.com", "acme/lantern");
        assert_eq!(cache.answer(folder, other, &tips(&["b2"])), None);
    }

    #[test]
    fn an_answer_is_found_under_every_spelling_of_its_folder() {
        let scratch = tempfile::tempdir().unwrap();
        let cache = SiteLfsCache::new(&scratch.path().join("cache"));
        let folder = scratch.path().join("atlas");
        fs::create_dir_all(&folder).unwrap();
        let spelled = folder.join("..").join("atlas");
        cache
            .store(&spelled, ATLAS, tips(&["a1"]), Some(&oid('a')))
            .unwrap();
        assert_eq!(cache.answer(&folder, ATLAS, &tips(&["a1"])), Some(true));
        let canonical = fs::canonicalize(&folder).unwrap();
        assert_eq!(cache.answer(&canonical, ATLAS, &tips(&["a1"])), Some(true));
        #[cfg(unix)]
        {
            let link = scratch.path().join("link");
            std::os::unix::fs::symlink(scratch.path(), &link).unwrap();
            let linked = link.join("atlas");
            assert_eq!(cache.answer(&linked, ATLAS, &tips(&["a1"])), Some(true));
            cache.store(&linked, ATLAS, tips(&["b2"]), None).unwrap();
            assert_eq!(cache.read().answers.len(), 1);
            assert_eq!(cache.answer(&folder, ATLAS, &tips(&["b2"])), Some(false));
        }
        let gone = scratch.path().join("gone");
        cache.store(&gone, ATLAS, tips(&["c3"]), None).unwrap();
        assert_eq!(cache.answer(&gone, ATLAS, &tips(&["c3"])), Some(false));
    }

    #[test]
    fn an_answer_written_with_the_folder_as_spelled_is_still_found() {
        let scratch = tempfile::tempdir().unwrap();
        let folder = scratch.path().join("atlas");
        fs::create_dir_all(&folder).unwrap();
        let spelled = folder.join("..").join("atlas");
        let file = SiteLfsFile {
            gluono: GLUONO_VERSION.to_owned(),
            answers: vec![SiteLfsAnswer {
                folder: spelled.clone(),
                host: ATLAS.0.to_owned(),
                name: ATLAS.1.to_owned(),
                tips: tips(&["a1"]),
                held_object: None,
            }],
        };
        fs::write(
            scratch.path().join(SITES_LFS_CACHE_FILE_NAME),
            serde_json::to_string(&file).unwrap(),
        )
        .unwrap();
        let cache = SiteLfsCache::new(scratch.path());
        assert_eq!(cache.answer(&spelled, ATLAS, &tips(&["a1"])), Some(false));
        cache.store(&folder, ATLAS, tips(&["b2"]), None).unwrap();
        assert_eq!(cache.read().answers.len(), 1);
    }

    #[test]
    fn a_held_answer_stores_the_object_and_its_tips() {
        let scratch = tempfile::tempdir().unwrap();
        let cache = SiteLfsCache::new(scratch.path());
        let folder = Path::new("/work/atlas");
        cache
            .store(folder, ATLAS, tips(&["b2"]), Some(&oid('b')))
            .unwrap();
        let stored = cache.stored(folder, ATLAS).unwrap();
        assert_eq!(stored.tips, tips(&["b2"]));
        assert_eq!(stored.held_object, Some("b".repeat(64)));
        let text = fs::read_to_string(scratch.path().join(SITES_LFS_CACHE_FILE_NAME)).unwrap();
        let file: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(file["gluono"], GLUONO_VERSION);
        assert_eq!(file["answers"][0]["held_object"], "b".repeat(64));
        cache.store(folder, ATLAS, tips(&["c3"]), None).unwrap();
        assert_eq!(cache.stored(folder, ATLAS).unwrap().held_object, None);
    }

    #[test]
    fn a_file_another_version_wrote_holds_no_answer() {
        let scratch = tempfile::tempdir().unwrap();
        let first_shape = r#"{"version": 1, "answers": [{"folder": "/work", "host": "github.com",
            "name": "acme/atlas", "tips": ["a1 refs/remotes/origin/main"], "is_held": true}]}"#;
        let second_shape = r#"{"version": 2, "answers": [{"folder": "/work", "host": "github.com",
            "name": "acme/atlas", "tips": ["a1 refs/remotes/origin/main"],
            "held_object": null}]}"#;
        let other_version = r#"{"gluono": "0.0.1", "answers": [{"folder": "/work",
            "host": "github.com", "name": "acme/atlas", "tips": ["a1 refs/remotes/origin/main"],
            "held_object": null}]}"#;
        for text in [first_shape, second_shape, other_version] {
            fs::write(scratch.path().join(SITES_LFS_CACHE_FILE_NAME), text).unwrap();
            let cache = SiteLfsCache::new(scratch.path());
            assert_eq!(
                cache.answer(Path::new("/work"), ATLAS, &tips(&["a1"])),
                None
            );
            cache
                .store(Path::new("/work"), ATLAS, tips(&["a1"]), None)
                .unwrap();
            assert_eq!(
                cache.answer(Path::new("/work"), ATLAS, &tips(&["a1"])),
                Some(false)
            );
        }
    }
}
