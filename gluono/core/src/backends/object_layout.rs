//! The object layout of a storage: the key of a repository's object, of its
//! place in the trash and of the check object. Every stored object lies at a
//! key of this layout, and a change here loses it.

use crate::backends::{ObjectKey, is_portable_name};
use crate::constants::{STORAGE_CHECK_DIR_NAME, STORAGE_OWN_DIR_NAME, STORAGE_TRASH_DIR_NAME};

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
    let text = key.as_str();
    let rest = text.strip_prefix(&objects_list_prefix(prefix));
    let trash = text.strip_prefix(&trash_list_prefix(prefix));
    let oid = match (rest, trash) {
        (Some(rest), _) => {
            let mut parts = rest.split('/');
            let (first, second, oid) = (parts.next()?, parts.next()?, parts.next()?);
            let is_fanned = parts.next().is_none()
                && oid.get(..2) == Some(first)
                && oid.get(2..4) == Some(second);
            is_fanned.then_some(oid)?
        }
        (None, Some(oid)) => oid,
        (None, None) => return None,
    };
    Oid::parse(oid)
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

/// The path under which a repository's objects lie in a storage:
/// `<account>/<repository>` of the site the repository is configured from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RepositoryPrefix(String);

impl RepositoryPrefix {
    /// Returns the prefix, or `None` when either name is longer than 100
    /// characters, contains a character other than ASCII letters, digits,
    /// `-`, `_` and `.`, or is no portable name, or the account is `_gluono`.
    pub fn new(account: &str, repository: &str) -> Option<Self> {
        let is_name = |name: &str| {
            is_portable_name(name)
                && name.len() <= 100
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        };
        (is_name(account) && is_name(repository) && account != STORAGE_OWN_DIR_NAME)
            .then(|| Self(format!("{account}/{repository}")))
    }

    /// Returns the prefix of a text `<account>/<repository>`, or `None` for
    /// a text of another shape.
    pub fn parse(text: &str) -> Option<Self> {
        let (account, repository) = text.split_once('/')?;
        Self::new(account, repository)
    }

    /// Returns the prefix's text, `<account>/<repository>`.
    pub fn as_str(&self) -> &str {
        &self.0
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
    fn a_prefix_is_two_plain_names() {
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
