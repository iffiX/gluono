//! The reading of a list whose entries each name their `kind`: the sites,
//! the storages and the storage keys. An entry of a kind this Gluono does
//! not know is left out.

use serde::Deserialize;
use serde::de::{self, DeserializeOwned, Deserializer};
use serde_json::Value;

use crate::constants::CONFIG_KIND_FIELD;

/// An entry of a list that names its kind.
pub(crate) trait KindNamed {
    /// Returns whether an entry, as the file holds it, is of a kind this
    /// Gluono does not know.
    fn is_kind_unknown(entry: &Value) -> bool;
}

/// Reads a list, leaving out each entry of a kind this Gluono does not
/// know.
///
/// # Errors
///
/// Returns the error of a list that is none, or of an entry of a known kind
/// that does not read.
pub(crate) fn known_entries<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + KindNamed,
{
    Vec::<Value>::deserialize(deserializer)?
        .into_iter()
        .filter(|entry| !T::is_kind_unknown(entry))
        .map(|entry| T::deserialize(entry).map_err(de::Error::custom))
        .collect()
}

/// Returns whether an object's `kind` is a text outside the kinds `known`.
/// A `kind` that is missing or no text returns false, and the entry's own
/// reading refuses it.
pub(crate) fn is_kind_outside(object: Option<&Value>, known: &[&str]) -> bool {
    match object.and_then(|object| object.get(CONFIG_KIND_FIELD)) {
        Some(Value::String(kind)) => !known.contains(&kind.as_str()),
        _ => false,
    }
}
