//! What this Gluono does not know in `config.json`, `secrets.json` or an
//! export: the fields of an object it has no name for, and an entry of a
//! kind it has no type for. Both are kept as they were read and written
//! back, and neither is used.

use std::fmt;

use serde::de::{self, DeserializeOwned};
use serde::ser;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::constants::CONFIG_KIND_FIELD;

/// Splits an entry into its `kind` and its other fields.
///
/// # Errors
///
/// Returns the error of an entry with no `kind`, or a `kind` that is no
/// text.
pub(crate) fn split_kind<E: de::Error>(
    mut fields: Map<String, Value>,
) -> Result<(String, Map<String, Value>), E> {
    match fields.shift_remove(CONFIG_KIND_FIELD) {
        Some(Value::String(kind)) => Ok((kind, fields)),
        Some(_) => Err(E::custom("the field kind is no text")),
        None => Err(E::missing_field(CONFIG_KIND_FIELD)),
    }
}

/// Returns whether a field of an entry holds a text outside the set `T`
/// reads, as a provider of a later Gluono. A field that is missing or of
/// another type returns false, and the entry's own reading refuses it.
pub(crate) fn is_value_unknown<T: DeserializeOwned>(
    fields: &Map<String, Value>,
    field: &str,
) -> bool {
    match fields.get(field) {
        Some(value @ Value::String(_)) => T::deserialize(value).is_err(),
        _ => false,
    }
}

/// Returns the entry of a kind read from its other fields.
///
/// # Errors
///
/// Returns the error of fields that do not read as `T`.
pub(crate) fn entry_of<T: DeserializeOwned, E: de::Error>(
    fields: Map<String, Value>,
) -> Result<T, E> {
    T::deserialize(Value::Object(fields)).map_err(E::custom)
}

/// Writes an entry as one object: its `kind`, then the fields of `fields`.
///
/// # Errors
///
/// Returns the serializer's error, or the error of fields that are no
/// object.
pub(crate) fn serialize_with_kind<S: Serializer, T: Serialize>(
    kind: &str,
    fields: &T,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let Value::Object(fields) = serde_json::to_value(fields).map_err(ser::Error::custom)? else {
        return Err(ser::Error::custom("an entry is no object"));
    };
    let mut entry = Map::with_capacity(fields.len() + 1);
    entry.insert(CONFIG_KIND_FIELD.to_owned(), Value::String(kind.to_owned()));
    entry.extend(fields);
    entry.serialize(serializer)
}

/// The fields of an object this Gluono does not know, in the order they
/// were read. Its `Debug` prints their names alone, since a field of
/// `secrets.json` can hold a secret.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UnknownFields(Map<String, Value>);

impl UnknownFields {
    /// Returns whether no field is kept.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Returns the value of a field when it is a text.
    pub fn text(&self, name: &str) -> Option<&str> {
        self.0.get(name).and_then(Value::as_str)
    }

    /// Appends the path of each field to a list, as `<parent>.<name>`.
    ///
    /// # Arguments
    ///
    /// * `parent` - The path of the object, as `storages[1].address`, or
    ///   empty for the top of a file.
    pub fn push_paths(&self, parent: &str, paths: &mut Vec<String>) {
        for name in self.0.keys() {
            paths.push(if parent.is_empty() {
                name.clone()
            } else {
                format!("{parent}.{name}")
            });
        }
    }
}

impl fmt::Debug for UnknownFields {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_list().entries(self.0.keys()).finish()
    }
}

/// An entry of a kind this Gluono does not know: a site, a storage's
/// address or a storage's key of a later Gluono. It is kept whole and
/// never used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownKind {
    /// The entry's `kind`, as the file writes it.
    pub kind: String,
    /// Every other field of the entry.
    pub fields: UnknownFields,
}

impl UnknownKind {
    /// Returns an entry of a kind and its other fields.
    pub(crate) fn new(kind: String, fields: Map<String, Value>) -> Self {
        Self {
            kind,
            fields: UnknownFields(fields),
        }
    }
}

impl Serialize for UnknownKind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serialize_with_kind(&self.kind, &self.fields, serializer)
    }
}

impl<'de> Deserialize<'de> for UnknownKind {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let (kind, fields) = split_kind(Map::deserialize(deserializer)?)?;
        Ok(Self::new(kind, fields))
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

    #[test]
    fn unknown_fields_keep_their_order_and_values() {
        let text = r#"{"zeta":{"b":1,"a":[2.5,"x",null]},"alpha":"text","mid":12345678901234}"#;
        let fields: UnknownFields = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_string(&fields).unwrap(), text);
        let mut paths = Vec::new();
        fields.push_paths("sites[0]", &mut paths);
        assert_eq!(paths, ["sites[0].zeta", "sites[0].alpha", "sites[0].mid"]);
    }

    #[test]
    fn a_debug_names_the_fields_and_shows_no_value() {
        let fields: UnknownFields = serde_json::from_str(
            r#"{"token_2":"planted-unknown-secret","nested":{"k":"planted-nested"}}"#,
        )
        .unwrap();
        let entry = UnknownKind {
            kind: "drive".to_owned(),
            fields: fields.clone(),
        };
        for text in [format!("{fields:?}"), format!("{entry:#?}")] {
            assert!(text.contains("token_2"), "{text}");
            assert!(!text.contains("planted"), "{text}");
        }
    }

    #[test]
    fn an_unknown_kind_is_written_back_with_its_kind_first() {
        let text = r#"{"kind":"drive","name":"cloud","folder_id":"abc","quota":{"gb":15}}"#;
        let entry: UnknownKind = serde_json::from_str(text).unwrap();
        assert_eq!(entry.kind, "drive");
        assert_eq!(entry.fields.text("name"), Some("cloud"));
        assert_eq!(serde_json::to_string(&entry).unwrap(), text);
        assert!(serde_json::from_str::<UnknownKind>(r#"{"name":"x"}"#).is_err());
        assert!(serde_json::from_str::<UnknownKind>(r#"{"kind":3}"#).is_err());
    }
}
