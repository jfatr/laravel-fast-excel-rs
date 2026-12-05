//! Write a date field as a date cell rather than as text.
//!
//! serde writes a date as text, so a [`DateTime`] field of an exported struct would become a text
//! cell. Mark the field with this module and it becomes a date cell, as a Carbon date does in the
//! PHP package. Other serializers, such as `serde_json`, still see the same text as before.
//!
//! ```
//! use laravel::time::civil::DateTime;
//! use laravel_fast_excel::{Row, Value};
//!
//! #[derive(serde::Serialize)]
//! struct Order {
//!     id: u32,
//!     #[serde(with = "laravel_fast_excel::datetime")]
//!     placed_at: DateTime,
//!     #[serde(with = "laravel_fast_excel::datetime::option")]
//!     shipped_at: Option<DateTime>,
//! }
//!
//! let placed_at: DateTime = "2024-05-01T09:30:00".parse().unwrap();
//! let row = Row::from_serialize(&Order { id: 1, placed_at, shipped_at: None }).unwrap();
//!
//! assert_eq!(row["placed_at"], Value::DateTime(placed_at));
//! assert_eq!(row["shipped_at"], Value::Empty);
//! ```

use laravel::time::civil::DateTime;
use serde::{Deserialize, Deserializer, Serializer};

/// The newtype name that marks a date for this crate's serializer.
pub(crate) const TOKEN: &str = "$laravel_fast_excel::DateTime";

/// Write the date as a date cell.
///
/// # Errors
///
/// Returns the serializer's error.
pub fn serialize<S: Serializer>(value: &DateTime, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_newtype_struct(TOKEN, &value.to_string())
}

/// Read the date as [`DateTime`] reads it.
///
/// # Errors
///
/// Returns the deserializer's error.
pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<DateTime, D::Error> {
    DateTime::deserialize(deserializer)
}

/// The same, for an `Option<DateTime>` field: `None` is an empty cell.
pub mod option {
    use laravel::time::civil::DateTime;
    use serde::{Deserialize, Deserializer, Serializer};

    /// Write the date as a date cell, and `None` as an empty cell.
    ///
    /// # Errors
    ///
    /// Returns the serializer's error.
    pub fn serialize<S: Serializer>(
        value: &Option<DateTime>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(value) => super::serialize(value, serializer),
            None => serializer.serialize_none(),
        }
    }

    /// Read the date as `Option<DateTime>` reads it.
    ///
    /// # Errors
    ///
    /// Returns the deserializer's error.
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<DateTime>, D::Error> {
        Option::<DateTime>::deserialize(deserializer)
    }
}
