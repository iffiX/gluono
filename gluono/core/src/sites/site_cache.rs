//! The cache of what each site answered: its repositories, and the LFS state
//! read from it. A start with no network lists them, and each fetch replaces
//! them. One file per host, in `sites/` of the cache root.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::replace_file;
use crate::constants::{GLUONO_VERSION, SITES_CACHE_DIR_NAME};
use crate::lfs::LfsState;
use crate::sites::SiteRevision;

/// The cache of the sites' answers in a cache root.
#[derive(Debug, Clone)]
pub struct SiteCache {
    directory: PathBuf,
}

impl SiteCache {
    /// Returns the cache in a cache root.
    pub fn new(cache_root: &Path) -> Self {
        Self {
            directory: cache_root.join(SITES_CACHE_DIR_NAME),
        }
    }

    /// Returns the cached answer of a host, or `None` when none is cached or
    /// the file is unreadable or another Gluono version wrote it.
    pub fn read(&self, host: &str) -> Option<CachedSite> {
        let text = fs::read_to_string(self.path_of(host)).ok()?;
        let cached: CachedSite = serde_json::from_str(&text).ok()?;
        (cached.gluono == GLUONO_VERSION && cached.host == host).then_some(cached)
    }

    /// Replaces the cached answer of the site's host.
    ///
    /// # Errors
    ///
    /// Returns the [`io::Error`] of writing the file.
    pub fn write(&self, cached: &CachedSite) -> io::Result<()> {
        replace_file(&self.path_of(&cached.host), cached, |temporary| {
            File::create_new(temporary)
        })
    }

    /// Removes the cached answer of a host.
    ///
    /// # Errors
    ///
    /// Returns the [`io::Error`] of removing a file that exists.
    pub fn remove(&self, host: &str) -> io::Result<()> {
        match fs::remove_file(self.path_of(host)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// Returns the file of a host. A character no file name on every system
    /// takes is `_`.
    fn path_of(&self, host: &str) -> PathBuf {
        let name: String = host
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.directory.join(format!("{name}.json"))
    }
}

/// A site's answer, as the cache keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CachedSite {
    /// The version of the Gluono that wrote the file.
    pub gluono: String,
    /// The site's host.
    pub host: String,
    /// The account the answer is of.
    pub account: String,
    /// When the site answered, in seconds since the Unix epoch.
    pub fetched_at: u64,
    /// The account's repositories, in the site's order.
    pub repositories: Vec<CachedRepository>,
}

/// A repository of a site's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CachedRepository {
    /// The repository, as its path on the site.
    pub name: String,
    /// Whether anyone can read the repository.
    pub is_public: bool,
    /// Whether the site refuses a push that adds a pointer whose object its
    /// own LFS lacks.
    #[serde(default)]
    pub is_lfs_check_on: bool,
    /// The LFS state read from the site, or `None` for a repository whose
    /// state was read from its local folder or could not be read whole.
    pub lfs_state: Option<LfsState>,
    /// The revision the site's listing gave when `lfs_state` was read from
    /// the site, or `None` when it was not read from the site.
    pub revision: Option<SiteRevision>,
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
    use crate::lfs::TrackedPattern;

    fn cached(host: &str) -> CachedSite {
        CachedSite {
            gluono: GLUONO_VERSION.to_owned(),
            host: host.to_owned(),
            account: "sample-account".to_owned(),
            fetched_at: 1_800_000_000,
            repositories: vec![CachedRepository {
                is_lfs_check_on: false,
                name: "sample-account/atlas".to_owned(),
                is_public: false,
                lfs_state: Some(LfsState::SiteLfs {
                    tracked_patterns: vec![TrackedPattern::top("*.psd")],
                }),
                revision: Some(SiteRevision {
                    pushed_at: Some("2026-12-24T08:00:00Z".to_owned()),
                    default_branch: Some("main".to_owned()),
                    head: None,
                }),
            }],
        }
    }

    #[test]
    fn a_written_answer_is_read_back_and_replaced() {
        let scratch = tempfile::tempdir().unwrap();
        let cache = SiteCache::new(scratch.path());
        assert_eq!(cache.read("github.com"), None);
        cache.write(&cached("github.com")).unwrap();
        assert_eq!(cache.read("github.com"), Some(cached("github.com")));
        let mut newer = cached("github.com");
        newer.repositories.clear();
        cache.write(&newer).unwrap();
        assert_eq!(cache.read("github.com"), Some(newer));
        assert!(scratch.path().join("sites/github.com.json").is_file());
    }

    #[test]
    fn a_removed_or_foreign_file_reads_as_nothing() {
        let scratch = tempfile::tempdir().unwrap();
        let cache = SiteCache::new(scratch.path());
        cache.write(&cached("github.com")).unwrap();
        cache.remove("github.com").unwrap();
        cache.remove("github.com").unwrap();
        assert_eq!(cache.read("github.com"), None);
        let mut other = cached("github.com");
        other.gluono = "0.0.1".to_owned();
        cache.write(&other).unwrap();
        assert_eq!(cache.read("github.com"), None);
        cache.write(&cached("git.example:8443")).unwrap();
        assert!(scratch.path().join("sites/git.example_8443.json").is_file());
        assert!(cache.read("git.example:8443").is_some());
    }
}
