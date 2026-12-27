//! The object layout of a storage: the key of a repository's object, of its
//! place in the trash and of the check object. Every stored object lies at a
//! key of this layout, and a change here loses it.

use crate::backends::{ObjectKey, is_portable_name};
use crate::constants::{
    PREFIX_PART_LENGTH_MAX, STORAGE_CHECK_DIR_NAME, STORAGE_OWN_DIR_NAME, STORAGE_TRASH_DIR_NAME,
};
use crate::sites::{site_kind_of_prefix_host, site_kind_takes_path};

/// Returns the key of an object: `<prefix>/<oid 1-2>/<oid 3-4>/<oid>`.
pub fn object_key(prefix: &RepositoryPrefix, oid: &Oid) -> ObjectKey {
    let oid = oid.as_str();
    let first = oid.get(0..2).unwrap_or_default();
    let second = oid.get(2..4).unwrap_or_default();
    ObjectKey::from_layout(format!("{}/{first}/{second}/{oid}", prefix.as_str()))
}

/// Returns the key of an object's place in the trash:
/// `_gluono/trash/<prefix>/<oid>`.
pub fn trash_key(prefix: &RepositoryPrefix, oid: &Oid) -> ObjectKey {
    ObjectKey::from_layout(format!(
        "{}{}/{}",
        trash_root_list_prefix(),
        prefix.as_str(),
        oid.as_str()
    ))
}

/// Returns the key of the object `storage add` checks a storage with:
/// `_gluono/check/<number in hex>`.
pub fn check_key(number: u64) -> ObjectKey {
    ObjectKey::from_layout(format!(
        "{STORAGE_OWN_DIR_NAME}/{STORAGE_CHECK_DIR_NAME}/{number:016x}"
    ))
}

/// Returns the list prefix of the check objects: `_gluono/check/`.
pub fn check_list_prefix() -> String {
    format!("{STORAGE_OWN_DIR_NAME}/{STORAGE_CHECK_DIR_NAME}/")
}

/// Returns whether a key is a check object's key of the layout.
pub fn is_check_key(key: &ObjectKey) -> bool {
    key.as_str()
        .strip_prefix(&check_list_prefix())
        .filter(|number| number.len() == 16)
        .and_then(|number| u64::from_str_radix(number, 16).ok())
        .is_some_and(|number| check_key(number) == *key)
}

/// Returns the list prefix of a repository's objects: `<prefix>/`.
pub fn objects_list_prefix(prefix: &RepositoryPrefix) -> String {
    format!("{}/", prefix.as_str())
}

/// Returns the list prefix of a repository's trash:
/// `_gluono/trash/<prefix>/`.
pub fn trash_list_prefix(prefix: &RepositoryPrefix) -> String {
    format!("{}{}/", trash_root_list_prefix(), prefix.as_str())
}

/// Returns the list prefix of the whole trash of a storage:
/// `_gluono/trash/`.
pub fn trash_root_list_prefix() -> String {
    format!("{STORAGE_OWN_DIR_NAME}/{STORAGE_TRASH_DIR_NAME}/")
}

/// Returns the oid of a key the layout builds for the prefix, as an object
/// or in the trash, or `None` for any other key.
pub fn oid_of_key(prefix: &RepositoryPrefix, key: &ObjectKey) -> Option<Oid> {
    let (found, oid, _) = place_of_key(key)?;
    (found == *prefix).then_some(oid)
}

/// Returns the prefix and the oid of a key of the layout, and whether the
/// key is in the trash, or `None` for any other key. An object's key ends in
/// its two fan-out folders and its oid, and a trash key in its oid. The
/// parts before them are the prefix.
pub fn place_of_key(key: &ObjectKey) -> Option<(RepositoryPrefix, Oid, bool)> {
    let parts: Vec<&str> = key.components().collect();
    let (is_trash, rest) = match parts.split_first() {
        Some((&STORAGE_OWN_DIR_NAME, rest)) => match rest.split_first() {
            Some((&STORAGE_TRASH_DIR_NAME, rest)) => (true, rest),
            _ => return None,
        },
        _ => (false, parts.as_slice()),
    };
    let (oid, rest) = rest.split_last()?;
    let oid = Oid::parse(oid)?;
    let prefix_parts = if is_trash {
        rest
    } else {
        let (second, rest) = rest.split_last()?;
        let (first, rest) = rest.split_last()?;
        let is_fanned =
            oid.as_str().get(..2) == Some(*first) && oid.as_str().get(2..4) == Some(*second);
        if !is_fanned {
            return None;
        }
        rest
    };
    let prefix = RepositoryPrefix::parse(&prefix_parts.join("/"))?;
    Some((prefix, oid, is_trash))
}

/// An LFS object id: the SHA-256 of the object, 64 lowercase hex digits.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Oid(String);

impl Oid {
    /// Returns the oid, or `None` when the text is not 64 lowercase hex
    /// digits.
    pub fn parse(text: &str) -> Option<Self> {
        let is_oid = text.len() == 64
            && text
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        is_oid.then(|| Self(text.to_owned()))
    }

    /// Returns the oid's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The path under which a repository's objects lie in a storage. A
/// GitHub repository's is `<account>/<repository>`. A repository of another
/// site's is its host and its path there, as `gitlab.com/group/project`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RepositoryPrefix(String);

impl RepositoryPrefix {
    /// Returns the prefix `<account>/<repository>`, or `None` when it is no
    /// prefix as [`RepositoryPrefix::parse`] reads it.
    pub fn new(account: &str, repository: &str) -> Option<Self> {
        Self::parse(&format!("{account}/{repository}"))
    }

    /// Returns the prefix of a text, or `None` for a text of another shape.
    /// A prefix of two parts is GitHub's, and its first part is no
    /// `_gluono`. A prefix of three parts or more starts with the host of a
    /// site kind whose prefix holds its host, and the rest is a path of as
    /// many parts as that kind takes. Each part is at most 100 characters of
    /// ASCII letters, digits, `-`, `_` and `.`, and a portable name.
    pub fn parse(text: &str) -> Option<Self> {
        let parts: Vec<&str> = text.split('/').collect();
        let is_name = |name: &&str| {
            is_portable_name(name)
                && name.len() <= PREFIX_PART_LENGTH_MAX
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        };
        if !parts.iter().all(is_name) {
            return None;
        }
        let is_prefix = match parts.as_slice() {
            [account, _] => *account != STORAGE_OWN_DIR_NAME,
            [host, path @ ..] => site_kind_of_prefix_host(host)
                .is_some_and(|kind| site_kind_takes_path(kind, path.len())),
            [] => false,
        };
        is_prefix.then(|| Self(text.to_owned()))
    }

    /// Returns the prefix's text, as `<account>/<repository>` or
    /// `gitlab.com/group/project`.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the repository's path on its site: the prefix without the
    /// host it starts with, as `group/project` of `gitlab.com/group/project`.
    pub fn path(&self) -> &str {
        match self.0.split_once('/') {
            Some((host, path))
                if site_kind_of_prefix_host(host).is_some() && path.contains('/') =>
            {
                path
            }
            _ => &self.0,
        }
    }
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

    const OID: &str = "01ecf47a5b5b4b0b6d3a4f0f0c1e8a5c2d7e9f1a3b4c5d6e7f8091a2b3c4d5e6";

    fn prefix() -> RepositoryPrefix {
        RepositoryPrefix::new("sample-account", "atlas-assets").unwrap()
    }

    #[test]
    fn an_object_lies_under_two_levels_of_its_oid() {
        let key = object_key(&prefix(), &Oid::parse(OID).unwrap());
        assert_eq!(
            key.as_str(),
            format!("sample-account/atlas-assets/01/ec/{OID}")
        );
        assert_eq!(ObjectKey::parse(key.as_str()), Some(key));
    }

    #[test]
    fn a_trashed_object_lies_under_the_trash_and_its_prefix() {
        let key = trash_key(&prefix(), &Oid::parse(OID).unwrap());
        assert_eq!(
            key.as_str(),
            format!("_gluono/trash/sample-account/atlas-assets/{OID}")
        );
        assert_eq!(ObjectKey::parse(key.as_str()), Some(key));
    }

    #[test]
    fn the_check_object_lies_in_its_own_folder_of_gluono_s() {
        let key = check_key(0x0123_4567_89ab_cdef);
        assert_eq!(key.as_str(), "_gluono/check/0123456789abcdef");
        assert_eq!(check_key(1).as_str(), "_gluono/check/0000000000000001");
        assert_eq!(ObjectKey::parse(key.as_str()), Some(key));
    }

    #[test]
    fn an_account_named_trash_is_an_ordinary_prefix() {
        let prefix = RepositoryPrefix::new("_trash", "atlas").unwrap();
        let key = object_key(&prefix, &Oid::parse(OID).unwrap());
        assert_eq!(key.as_str(), format!("_trash/atlas/01/ec/{OID}"));
    }

    #[test]
    fn the_list_prefixes_end_with_a_slash() {
        assert_eq!(
            objects_list_prefix(&prefix()),
            "sample-account/atlas-assets/"
        );
        assert_eq!(
            trash_list_prefix(&prefix()),
            "_gluono/trash/sample-account/atlas-assets/"
        );
    }

    #[test]
    fn an_oid_is_64_lowercase_hex_digits() {
        assert!(Oid::parse(OID).is_some());
        for text in [
            "",
            &OID[..63],
            &format!("{OID}0"),
            &OID.to_uppercase(),
            &OID.replacen('0', "g", 1),
            &OID.replacen('0', "/", 1),
            "../../../../etc/passwd",
        ] {
            assert!(Oid::parse(text).is_none(), "{text}");
        }
    }

    #[test]
    fn a_prefix_of_two_parts_is_two_plain_names() {
        assert_eq!(
            RepositoryPrefix::new("org", ".github").unwrap().as_str(),
            "org/.github"
        );
        for (account, repository) in [
            ("", "a"),
            ("a", ""),
            ("..", "a"),
            ("a", "."),
            ("a/b", "c"),
            ("a", "b/c"),
            ("_gluono", "a"),
            ("a", "b c"),
            ("a", "日本"),
            ("a", "b."),
            ("con", "b"),
            ("a", "NUL"),
        ] {
            assert!(
                RepositoryPrefix::new(account, repository).is_none(),
                "{account}/{repository}"
            );
        }
    }

    #[test]
    fn a_prefix_of_three_parts_or_more_starts_with_a_host_of_a_kind() {
        for text in [
            "gitlab.com/group/project",
            "gitlab.com/group/sub/project",
            "gitlab.com/objects/info",
            "gitlab.com/s/lfs/locks/objects",
        ] {
            let prefix = RepositoryPrefix::parse(text).unwrap();
            assert_eq!(prefix.as_str(), text);
            assert_eq!(prefix.path(), text.strip_prefix("gitlab.com/").unwrap());
        }
        let deepest = format!("gitlab.com/{}", ["part"; 21].join("/"));
        assert!(RepositoryPrefix::parse(&deepest).is_some());
        let too_deep = format!("gitlab.com/{}", ["part"; 22].join("/"));
        for text in [
            "group/sub/project",
            "github.com/acme/atlas",
            "gitea.com/acme/atlas",
            "GitLab.com/acme/atlas",
            "gitlab.com/acme//atlas",
            "gitlab.com",
            "_gluono/trash/acme",
            too_deep.as_str(),
        ] {
            assert!(RepositoryPrefix::parse(text).is_none(), "{text}");
        }
        let github = RepositoryPrefix::parse("gitlab.com/atlas").unwrap();
        assert_eq!(github.path(), "gitlab.com/atlas");
        assert_eq!(prefix().path(), "sample-account/atlas-assets");
    }

    #[test]
    fn a_key_of_any_prefix_s_depth_names_its_prefix_and_its_oid() {
        let oid = Oid::parse(OID).unwrap();
        for text in [
            "sample-account/atlas-assets",
            "gitlab.com/group/project",
            "gitlab.com/group/sub/deeper/project",
            "gitlab.com/objects/trash",
        ] {
            let prefix = RepositoryPrefix::parse(text).unwrap();
            assert_eq!(
                place_of_key(&object_key(&prefix, &oid)),
                Some((prefix.clone(), oid.clone(), false))
            );
            assert_eq!(
                place_of_key(&trash_key(&prefix, &oid)),
                Some((prefix.clone(), oid.clone(), true))
            );
        }
        for text in [
            format!("group/sub/project/01/ec/{OID}"),
            format!("_gluono/trash/group/sub/project/{OID}"),
            format!("_gluono/check/{OID}"),
            format!("gitlab.com/group/project/02/ec/{OID}"),
            format!("_gluono/{OID}"),
            OID.to_owned(),
        ] {
            let key = ObjectKey::parse(&text).unwrap();
            assert_eq!(place_of_key(&key), None, "{text}");
        }
    }

    #[test]
    fn a_github_repository_and_a_gitlab_project_of_one_path_keep_two_places() {
        let oid = Oid::parse(OID).unwrap();
        let github = RepositoryPrefix::parse("acme/atlas").unwrap();
        let gitlab = RepositoryPrefix::parse("gitlab.com/acme/atlas").unwrap();
        assert_ne!(object_key(&github, &oid), object_key(&gitlab, &oid));
        assert_ne!(trash_key(&github, &oid), trash_key(&gitlab, &oid));
        assert_eq!(oid_of_key(&github, &object_key(&gitlab, &oid)), None);
        assert_eq!(oid_of_key(&gitlab, &object_key(&github, &oid)), None);
        assert!(
            !object_key(&gitlab, &oid)
                .as_str()
                .starts_with(&objects_list_prefix(&github))
        );
    }

    #[test]
    fn the_oid_comes_back_from_both_keys_of_the_layout() {
        let oid = Oid::parse(OID).unwrap();
        let prefix = prefix();
        assert_eq!(
            oid_of_key(&prefix, &object_key(&prefix, &oid)),
            Some(oid.clone())
        );
        assert_eq!(oid_of_key(&prefix, &trash_key(&prefix, &oid)), Some(oid));
        for text in [
            format!("sample-account/atlas-assets/02/ec/{OID}"),
            format!("sample-account/atlas-assets/01/ec/x/{OID}"),
            format!("sample-account/atlas-assets/{OID}"),
            format!("sample-account/other/01/ec/{OID}"),
            format!("_trash/sample-account/atlas-assets/{OID}"),
            format!("_gluono/check/{OID}"),
            "sample-account/atlas-assets/01/ec/short".to_owned(),
        ] {
            let key = ObjectKey::parse(&text).unwrap();
            assert_eq!(oid_of_key(&prefix, &key), None, "{text}");
        }
    }
}
