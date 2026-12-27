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
    GLUONO_VERSION, LFS_CONFIG_FILE_NAME, SITES_ATTRIBUTE_FILES_MAX, SITES_POINTER_SIZE_MAX,
    SITES_POINTER_SIZE_MIN, SITES_REQUEST_CONCURRENCY,
};
use crate::errors::{RefusalCode, SiteRequestError, SiteTokenError};
use crate::lfs::{LfsAttributeFiles, LfsPointer, LfsState, is_attributes_path};
use crate::platforms::Platform;
use crate::sites::site_token::unix_now;
use crate::sites::{
    CachedRepository, CachedSite, Site, SiteCache, SiteRevision, SiteState, SiteTreeFile,
    read_folder_lfs_state, refresh_site_objects, site_token_after_rejection, usable_site_token,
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
/// local folder. A repository whose revision equals the one the cache read
/// its state at keeps the cached state and costs no request. A token the
/// site rejects is renewed once, at the list or at a file read, and a
/// rejected read is sent again. The site's LFS is then asked about each
/// local folder whose state depends on it and has no stored answer of its
/// current branches, and a failed question leaves the state unknown.
///
/// # Arguments
///
/// * `git` - Reads each local folder.
/// * `cache_root` - The cache root, whose answer of the site's account is
///   read.
/// * `platform` - Creates the secrets file owner-only.
/// * `site` - The site, as `config.json` records it.
/// * `implementation` - The site's kind.
/// * `local_folders` - The repositories whose state is read from their
///   local folder, each as its path on the site with its folder.
/// * `named_port` - The port repositories name, 23246 under `--dev`.
///
/// # Errors
///
/// * [`SiteTokenError::Refused`] with the code `sign_in_expired` when the
///   site has no usable token, or `site_rate_limited`.
/// * [`SiteTokenError::Request`] when a request failed.
/// * The other errors of [`usable_site_token`].
#[allow(clippy::too_many_arguments)]
pub async fn fetch_site(
    git: &GitOperator,
    config_root: &Path,
    cache_root: &Path,
    platform: &dyn Platform,
    site: &SiteEntry,
    implementation: Arc<dyn Site>,
    local_folders: &[(String, PathBuf)],
    named_port: u16,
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
    let previous: Vec<CachedRepository> = SiteCache::new(cache_root)
        .read(&site.host)
        .filter(|cached| cached.account == site.account)
        .map(|cached| cached.repositories)
        .unwrap_or_default();
    let mut cached: Vec<CachedRepository> = Vec::with_capacity(repositories.len());
    let mut listed_revisions: Vec<SiteRevision> = Vec::with_capacity(repositories.len());
    let mut waiting: VecDeque<(usize, String)> = VecDeque::new();
    for repository in repositories {
        listed_revisions.push(repository.revision.clone());
        let is_local = local_folders
            .iter()
            .any(|(local, _)| local.eq_ignore_ascii_case(&repository.name));
        let unchanged = previous.iter().find(|known| {
            known.name == repository.name && known.revision.as_ref() == Some(&repository.revision)
        });
        let (lfs_state, revision) = match unchanged {
            Some(known) if !is_local => (known.lfs_state.clone(), known.revision.clone()),
            _ => {
                if !is_local {
                    waiting.push_back((cached.len(), repository.name.clone()));
                }
                (None, None)
            }
        };
        cached.push(CachedRepository {
            name: repository.name,
            is_public: repository.is_public,
            is_lfs_check_on: repository.is_lfs_check_on,
            lfs_state,
            revision,
        });
    }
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
                    read_site_lfs_state(implementation.as_ref(), &token, &name, named_port).await;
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
            repository.lfs_state = state;
            repository.revision = listed_revisions.get(index).cloned();
        }
    }
    for (name, folder) in local_folders {
        // A failed question leaves the stored answers, and the state unknown
        // without one.
        let _ = refresh_site_objects(
            git,
            cache_root,
            folder,
            (&site.host, name),
            named_port,
            implementation.as_ref(),
            &token,
        )
        .await;
    }
    Ok(CachedSite {
        gluono: GLUONO_VERSION.to_owned(),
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
/// * `named_port` - The port repositories name, 23246 under `--dev`.
pub fn list_repositories(
    git: &GitOperator,
    cache_root: &Path,
    site: &SiteEntry,
    fetched: Result<CachedSite, SiteTokenError>,
    folders: &[Repository],
    named_port: u16,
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
                .map(|folder| {
                    read_folder_lfs_state(
                        git,
                        cache_root,
                        folder,
                        Some((&site.host, &repository.name)),
                        named_port,
                    )
                    .ok()
                    .flatten()
                });
            ListedRepository {
                lfs_state: match local_state {
                    Some(state) => state,
                    None => repository.lfs_state,
                },
                name: repository.name,
                is_public: repository.is_public,
                is_lfs_check_on: repository.is_lfs_check_on,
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

/// Returns the LFS state of a repository from its default branch on the
/// site: `.lfsconfig` of the top folder and every `.gitattributes` of the
/// tree. It is `None` when the site cut the tree's listing short, or when
/// the tree holds more than `SITES_ATTRIBUTE_FILES_MAX` attributes files.
/// Tracked patterns with no address of the service then read the first
/// file of the tree of a pointer file's size, or that the site names a
/// pointer, and ask the site's LFS about it: site LFS when it holds the
/// object, no LFS when the tree has no such file or the site holds none,
/// and site LFS when the file is no pointer or the site's LFS cannot be
/// asked.
async fn read_site_lfs_state(
    implementation: &dyn Site,
    token: &Secret,
    repository: &str,
    named_port: u16,
) -> Result<Option<LfsState>, SiteRequestError> {
    let tree = implementation.tree(token, repository).await?;
    let attributes: Vec<&SiteTreeFile> = tree
        .files
        .iter()
        .filter(|file| is_attributes_path(&file.path))
        .collect();
    if tree.is_truncated || attributes.len() > SITES_ATTRIBUTE_FILES_MAX {
        return Ok(None);
    }
    let mut texts = Vec::with_capacity(attributes.len());
    for file in attributes {
        let text = implementation.blob(token, repository, &file.id).await?;
        texts.push((file.path.clone(), text));
    }
    let lfs_config = match tree
        .files
        .iter()
        .find(|file| file.path == LFS_CONFIG_FILE_NAME)
    {
        Some(file) => Some(implementation.blob(token, repository, &file.id).await?),
        None => None,
    };
    let tracked_patterns = LfsAttributeFiles::new(texts, None).tracked_patterns();
    let state = LfsState::new(lfs_config.as_deref(), tracked_patterns, named_port);
    if !state.is_site_lfs_read() {
        return Ok(Some(state));
    }
    let candidate = tree.files.iter().find(|file| {
        (file.is_lfs_pointer
            || file.size.is_some_and(|size| {
                (SITES_POINTER_SIZE_MIN..=SITES_POINTER_SIZE_MAX).contains(&size)
            }))
            && !is_attributes_path(&file.path)
            && file.path != LFS_CONFIG_FILE_NAME
    });
    let Some(candidate) = candidate else {
        return Ok(state.with_site_objects(Some(false)));
    };
    let text = implementation
        .blob(token, repository, &candidate.id)
        .await?;
    let Some(pointer) = LfsPointer::parse(text.as_bytes()) else {
        return Ok(Some(state));
    };
    match implementation
        .lfs_held_object(token, repository, std::slice::from_ref(&pointer))
        .await
    {
        Ok(held) => Ok(state.with_site_objects(Some(held.is_some()))),
        Err(_) => Ok(Some(state)),
    }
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
    /// The repository, as its path on the site.
    pub name: String,
    /// Whether anyone can read the repository.
    pub is_public: bool,
    /// Whether the site refuses a push that adds a pointer whose object its
    /// own LFS lacks.
    pub is_lfs_check_on: bool,
    /// The LFS state, or `None` when neither the local folder nor the cache
    /// gives it.
    pub lfs_state: Option<LfsState>,
    /// The local folder recorded in `config.json`.
    pub folder: Option<PathBuf>,
}
