//! The repositories of a site, each with its LFS state and its local folder.
//! The state is read from the local folder when the repository has one on
//! this machine, and from the site otherwise. A site that cannot be reached
//! is listed from the cache.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::task::JoinSet;

use crate::config::{Repository, Secret, Site as SiteEntry};
use crate::constants::{
    LFS_ATTRIBUTES_FILE_NAME, LFS_CONFIG_FILE_NAME, SITES_CACHE_FORMAT_VERSION,
    SITES_REQUEST_CONCURRENCY,
};
use crate::errors::{RefusalCode, SiteRequestError, SiteTokenError};
use crate::lfs::{LfsState, TrackedPattern, parse_tracked_patterns};
use crate::platforms::Platform;
use crate::sites::site_token::unix_now;
use crate::sites::{
    CachedRepository, CachedSite, Site, SiteCache, SiteState, site_token_after_rejection,
    usable_site_token,
};
use crate::system::GitOperator;

/// Returns the local folder recorded for a repository of a host.
pub fn local_folder_of<'a>(
    folders: &'a [Repository],
    host: &str,
    repository: &str,
) -> Option<&'a Path> {
    folders
        .iter()
        .find(|record| record.host == host && record.name.eq_ignore_ascii_case(repository))
        .map(|record| record.folder.as_path())
}

/// Fetches a site's repositories, and the LFS state of each one without a
/// local folder. A token the site rejects is renewed once, at the list or
/// at a file read, and a rejected read is sent again.
///
/// # Arguments
///
/// * `platform` - Creates the secrets file owner-only.
/// * `site` - The site, as `config.json` records it.
/// * `implementation` - The site's kind.
/// * `local_repositories` - The repositories whose state is read from their
///   local folder, as `owner/name`.
/// * `service_port` - The service's port, 23246 under `--dev`.
///
/// # Errors
///
/// * [`SiteTokenError::Refused`] with the code `sign_in_expired` when the
///   site has no usable token, or `site_rate_limited`.
/// * [`SiteTokenError::Request`] when a request failed.
/// * The other errors of [`usable_site_token`].
pub async fn fetch_site(
    config_root: &Path,
    platform: &dyn Platform,
    site: &SiteEntry,
    implementation: Arc<dyn Site>,
    local_repositories: &[String],
    service_port: u16,
) -> Result<CachedSite, SiteTokenError> {
    let mut token = usable_site_token(config_root, platform, site, implementation.as_ref()).await?;
    let mut is_renewed = false;
    let repositories = match implementation.repositories(&token).await {
        Err(SiteRequestError::TokenRejected) => {
            is_renewed = true;
            token = site_token_after_rejection(
                config_root,
                platform,
                site,
                implementation.as_ref(),
                &token,
            )
            .await?;
            implementation.repositories(&token).await?
        }
        answer => answer?,
    };
    let mut cached: Vec<CachedRepository> = repositories
        .into_iter()
        .map(|repository| CachedRepository {
            name: repository.name,
            is_public: repository.is_public,
            lfs_state: None,
        })
        .collect();
    let mut waiting: VecDeque<(usize, String)> = cached
        .iter()
        .enumerate()
        .filter(|(_, repository)| {
            !local_repositories
                .iter()
                .any(|local| local.eq_ignore_ascii_case(&repository.name))
        })
        .map(|(index, repository)| (index, repository.name.clone()))
        .collect();
    let mut reads = JoinSet::new();
    loop {
        while reads.len() < SITES_REQUEST_CONCURRENCY {
            let Some((index, name)) = waiting.pop_front() else {
                break;
            };
            let implementation = Arc::clone(&implementation);
            let token = token.clone();
            reads.spawn(async move {
                let state =
                    read_site_lfs_state(implementation.as_ref(), &token, &name, service_port).await;
                (index, name, token, state)
            });
        }
        let Some(joined) = reads.join_next().await else {
            break;
        };
        let (index, name, used, state) =
            joined.map_err(|error| SiteTokenError::Runtime(std::io::Error::other(error)))?;
        let state = match state {
            Err(SiteRequestError::TokenRejected) if used != token => {
                waiting.push_back((index, name));
                continue;
            }
            Err(SiteRequestError::TokenRejected) if !is_renewed => {
                token = site_token_after_rejection(
                    config_root,
                    platform,
                    site,
                    implementation.as_ref(),
                    &token,
                )
                .await?;
                is_renewed = true;
                waiting.push_back((index, name));
                continue;
            }
            state => state?,
        };
        if let Some(repository) = cached.get_mut(index) {
            repository.lfs_state = Some(state);
        }
    }
    Ok(CachedSite {
        version: SITES_CACHE_FORMAT_VERSION,
        host: site.host.clone(),
        account: site.account.clone(),
        fetched_at: unix_now(),
        repositories: cached,
    })
}

/// Returns a site's listing from a fetch, or from the cache when the fetch
/// failed. A fetched answer replaces the cache.
///
/// # Arguments
///
/// * `git` - Reads the state of each local folder.
/// * `cache_root` - The cache root.
/// * `site` - The site, as `config.json` records it.
/// * `fetched` - What [`fetch_site`] returned.
/// * `folders` - The local folders of `config.json`.
/// * `service_port` - The service's port, 23246 under `--dev`.
pub fn list_repositories(
    git: &GitOperator,
    cache_root: &Path,
    site: &SiteEntry,
    fetched: Result<CachedSite, SiteTokenError>,
    folders: &[Repository],
    service_port: u16,
) -> RepositoryListing {
    let cache = SiteCache::new(cache_root);
    let (cached, failure) = match fetched {
        Ok(cached) => {
            // A cache that cannot be written is fetched again on the next start.
            let _ = cache.write(&cached);
            (Some(cached), None)
        }
        Err(error) => (
            cache
                .read(&site.host)
                .filter(|cached| cached.account == site.account),
            Some(error),
        ),
    };
    let state = match &failure {
        Some(SiteTokenError::Refused(refusal)) if refusal.code() == RefusalCode::SignInExpired => {
            SiteState::SignInExpired
        }
        _ => SiteState::Ok,
    };
    let fetched_at = cached.as_ref().map(|cached| cached.fetched_at);
    let repositories = cached
        .map(|cached| cached.repositories)
        .unwrap_or_default()
        .into_iter()
        .map(|repository| {
            let folder =
                local_folder_of(folders, &site.host, &repository.name).map(Path::to_path_buf);
            let local_state = folder
                .as_deref()
                .filter(|folder| folder.is_dir())
                .and_then(|folder| LfsState::read_folder(git, folder, service_port).ok());
            ListedRepository {
                lfs_state: local_state.or(repository.lfs_state),
                name: repository.name,
                is_public: repository.is_public,
                folder,
            }
        })
        .collect();
    RepositoryListing {
        site: site.clone(),
        state,
        fetched_at,
        repositories,
        failure,
    }
}

/// Returns the LFS state of a repository from the site's copy of its two
/// files at the default branch.
async fn read_site_lfs_state(
    implementation: &dyn Site,
    token: &Secret,
    repository: &str,
    service_port: u16,
) -> Result<LfsState, SiteRequestError> {
    let lfs_config = implementation
        .file(token, repository, LFS_CONFIG_FILE_NAME)
        .await?;
    let git_attributes = implementation
        .file(token, repository, LFS_ATTRIBUTES_FILE_NAME)
        .await?;
    let tracked_patterns = git_attributes
        .as_deref()
        .map(parse_tracked_patterns)
        .unwrap_or_default()
        .iter()
        .map(|pattern| TrackedPattern::top(pattern))
        .collect();
    Ok(LfsState::new(
        lfs_config.as_deref(),
        tracked_patterns,
        service_port,
    ))
}

/// A site's repositories, each with its LFS state and its local folder.
#[derive(Debug)]
pub struct RepositoryListing {
    /// The site.
    pub site: SiteEntry,
    /// The state of the site's sign-in.
    pub state: SiteState,
    /// When the site's answer was fetched, in seconds since the Unix epoch,
    /// or `None` when the site cannot be reached and nothing is cached.
    pub fetched_at: Option<u64>,
    /// The repositories, in the site's order.
    pub repositories: Vec<ListedRepository>,
    /// Why the listing comes from the cache, or `None` for a listing the
    /// site answered now.
    pub failure: Option<SiteTokenError>,
}

/// A repository of a listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedRepository {
    /// The repository, as `owner/name`.
    pub name: String,
    /// Whether anyone can read the repository.
    pub is_public: bool,
    /// The LFS state, or `None` when neither the local folder nor the cache
    /// gives it.
    pub lfs_state: Option<LfsState>,
    /// The local folder recorded in `config.json`.
    pub folder: Option<PathBuf>,
}
