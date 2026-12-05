//! Cell values and rows.

use std::fmt;

use laravel::time::civil::{Date, DateTime};

/// The value of one cell.
///
/// Reading a file gives each cell the type the file stores: numbers, text, booleans and dates.
/// A CSV file has only text, so every cell read from one is a [`Value::String`].
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub enum Value {
    /// An empty cell.
    #[default]
    Empty,
    /// `TRUE` or `FALSE`.
    Bool(bool),
    /// A whole number.
    Int(i64),
    /// A number with a fraction, or one too large for an `i64`.
    Float(f64),
    /// Text.
    String(String),
    /// A date and time, without a time zone, as spreadsheets store them.
    DateTime(DateTime),
    /// A cell the PHP package reads as `null`: an error, a formula without a result, or text
    /// that starts with `=`; also the padding of a row shorter than its headers.
    Null,
    /// A duration, from a cell formatted as one such as `[h]:mm:ss`.
    Interval(Interval),
}

/// A duration in hours, minutes and seconds, as PHP's `DateInterval` holds a cell's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Interval {
    /// Whole hours, which may exceed a day.
    pub hours: i64,
    /// Minutes past the hours.
    pub minutes: i64,
    /// Seconds past the minutes.
    pub seconds: i64,
    /// Whether the duration is negative.
    pub invert: bool,
}

impl fmt::Display for Interval {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.invert { "-" } else { "" };
        write!(
            f,
            "{sign}{}:{:02}:{:02}",
            self.hours, self.minutes, self.seconds
        )
    }
}

impl Value {
    /// Whether the cell is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }

    /// The text of a [`Value::String`].
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    /// The number of a [`Value::Int`], or of a [`Value::Float`] with no fraction.
    #[must_use]
    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Self::Int(value) => Some(value),
            Self::Float(value) => {
                crate::de::whole_number(value).and_then(|whole| i64::try_from(whole).ok())
            }
            _ => None,
        }
    }

    /// The number of a [`Value::Int`] or a [`Value::Float`].
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn as_f64(&self) -> Option<f64> {
        match *self {
            Self::Int(value) => Some(value as f64),
            Self::Float(value) => Some(value),
            _ => None,
        }
    }

    /// The boolean of a [`Value::Bool`].
    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match *self {
            Self::Bool(value) => Some(value),
            _ => None,
        }
    }

    /// The date and time of a [`Value::DateTime`].
    #[must_use]
    pub fn as_datetime(&self) -> Option<DateTime> {
        match *self {
            Self::DateTime(value) => Some(value),
            _ => None,
        }
    }
}

/// Writes the value as text: empty for [`Value::Empty`], `1` or `0` for booleans, a whole number
/// without a fraction (`3`, not `3.0`), and dates as `Y-m-d H:i:s`.
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty | Self::Null => Ok(()),
            Self::Interval(interval) => write!(f, "{interval}"),
            Self::Bool(value) => f.write_str(if *value { "1" } else { "0" }),
            Self::Int(value) => write!(f, "{value}"),
            Self::Float(value) => write_float(f, *value),
            Self::String(value) => f.write_str(value),
            Self::DateTime(value) => write!(f, "{}", value.strftime("%Y-%m-%d %H:%M:%S")),
        }
    }
}

fn write_float(f: &mut fmt::Formatter<'_>, value: f64) -> fmt::Result {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        write!(f, "{value:.0}")
    } else {
        write!(f, "{value}")
    }
}

macro_rules! from_int {
    ($($t:ty),*) => {$(
        impl From<$t> for Value {
            fn from(value: $t) -> Self {
                Self::Int(i64::from(value))
            }
        }
    )*};
}
from_int!(i8, i16, i32, i64, u8, u16, u32);

impl From<u64> for Value {
    #[allow(clippy::cast_precision_loss)]
    fn from(value: u64) -> Self {
        i64::try_from(value).map_or(Self::Float(value as f64), Self::Int)
    }
}

impl From<usize> for Value {
    fn from(value: usize) -> Self {
        Self::from(value as u64)
    }
}

impl From<isize> for Value {
    fn from(value: isize) -> Self {
        Self::Int(value as i64)
    }
}

impl From<f32> for Value {
    fn from(value: f32) -> Self {
        Self::Float(f64::from(value))
    }
}

impl From<f64> for Value {
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self::String(value.to_owned())
    }
}

impl From<DateTime> for Value {
    fn from(value: DateTime) -> Self {
        Self::DateTime(value)
    }
}

impl From<Date> for Value {
    fn from(value: Date) -> Self {
        Self::DateTime(value.to_datetime(laravel::time::civil::Time::midnight()))
    }
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Empty, Into::into)
    }
}

/// One row: its values in column order, each under the name of its column.
///
/// A row read with headers has the header of each column as its name. A row read without them,
/// or one built from a tuple or a list, names its columns by position: `"0"`, `"1"`, and so on.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Row {
    cells: Vec<(String, Value)>,
}

impl Row {
    /// An empty row.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a column at the end of the row and return the row. A column of the same name is
    /// replaced in place, as it would be in a PHP array.
    #[must_use]
    pub fn with(mut self, name: impl Into<String>, value: impl Into<Value>) -> Self {
        self.insert(name, value);
        self
    }

    /// Add a column at the end of the row. A column of the same name is replaced in place, as it
    /// would be in a PHP array.
    pub fn insert(&mut self, name: impl Into<String>, value: impl Into<Value>) {
        let name = name.into();
        let value = value.into();
        match self.cells.iter_mut().find(|(key, _)| *key == name) {
            Some(cell) => cell.1 = value,
            None => self.cells.push((name, value)),
        }
    }

    /// The value of the column with this name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.cells
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    }

    /// The value of the column at this position, counted from 0.
    #[must_use]
    pub fn get_index(&self, index: usize) -> Option<&Value> {
        self.cells.get(index).map(|(_, value)| value)
    }

    /// The number of columns.
    #[must_use]
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    /// Whether the row has no columns.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// The names of the columns, in order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.cells.iter().map(|(key, _)| key.as_str())
    }

    /// The values, in order.
    pub fn values(&self) -> impl Iterator<Item = &Value> {
        self.cells.iter().map(|(_, value)| value)
    }

    /// The columns, in order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.cells.iter().map(|(key, value)| (key.as_str(), value))
    }

    /// The row as a JSON object. Dates become strings such as `2024-01-31T10:00:00`.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::Value::Object(
            self.iter()
                .map(|(key, value)| (key.to_owned(), crate::de::to_json(value)))
                .collect(),
        )
    }

    /// Read the row into a type, by column name, as serde reads a JSON object.
    ///
    /// Text from a CSV file is read into numbers and booleans when the type asks for one, so
    /// `"42"` fills an `i64` field.
    ///
    /// # Errors
    ///
    /// Returns an error when the row doesn't fit the type, such as a missing column or text
    /// that isn't a number.
    pub fn deserialize<T: serde::de::DeserializeOwned>(&self) -> laravel::Result<T> {
        crate::de::from_row(self)
    }

    /// Build a row from any value serde can write, such as a struct or a map. Its fields become
    /// columns, in order. Nested lists, maps and structs are left out, as the PHP package leaves
    /// out arrays and objects. Use [`datetime`](crate::datetime) on a date field to write it as a
    /// date rather than text.
    ///
    /// # Errors
    ///
    /// Returns an error when the value isn't a struct, a map, a tuple or a list.
    pub fn from_serialize<T: serde::Serialize + ?Sized>(value: &T) -> laravel::Result<Self> {
        crate::ser::to_row(value)
    }

    pub(crate) fn from_cells(cells: Vec<(String, Value)>) -> Self {
        Self { cells }
    }
}

impl<K: Into<String>, V: Into<Value>> FromIterator<(K, V)> for Row {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        let mut row = Self::new();
        for (key, value) in iter {
            row.insert(key, value);
        }
        row
    }
}

impl IntoIterator for Row {
    type Item = (String, Value);
    type IntoIter = std::vec::IntoIter<(String, Value)>;

    fn into_iter(self) -> Self::IntoIter {
        self.cells.into_iter()
    }
}

impl<'a> IntoIterator for &'a Row {
    type Item = (&'a str, &'a Value);
    type IntoIter = std::iter::Map<
        std::slice::Iter<'a, (String, Value)>,
        fn(&'a (String, Value)) -> (&'a str, &'a Value),
    >;

    fn into_iter(self) -> Self::IntoIter {
        self.cells.iter().map(|(key, value)| (key.as_str(), value))
    }
}

impl std::ops::Index<&str> for Row {
    type Output = Value;

    /// The value of the column with this name.
    ///
    /// # Panics
    ///
    /// Panics when the row has no such column.
    fn index(&self, name: &str) -> &Value {
        self.get(name)
            .unwrap_or_else(|| panic!("the row has no column named {name:?}"))
    }
}

impl serde::Serialize for Value {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Empty | Self::Null => serializer.serialize_none(),
            Self::Interval(value) => serializer.collect_str(value),
            Self::Bool(value) => serializer.serialize_bool(*value),
            Self::Int(value) => serializer.serialize_i64(*value),
            Self::Float(value) => serializer.serialize_f64(*value),
            Self::String(value) => serializer.serialize_str(value),
            Self::DateTime(value) => crate::datetime::serialize(value, serializer),
        }
    }
}

impl serde::Serialize for Row {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for (key, value) in self {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

/// Each column becomes a row whose values are named by the row they came from, counted from 0.
pub(crate) fn transpose(
    rows: impl Iterator<Item = laravel::Result<Row>>,
) -> laravel::Result<Vec<Row>> {
    let mut positions: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut columns: Vec<Vec<(String, Value)>> = Vec::new();
    for (index, row) in rows.enumerate() {
        for (name, value) in row? {
            let position = *positions.entry(name).or_insert_with(|| {
                columns.push(Vec::new());
                columns.len() - 1
            });
            // Each source row adds at most one cell per column, so its index is unique there.
            columns[position].push((index.to_string(), value));
        }
    }
    Ok(columns.into_iter().map(Row::from_cells).collect())
}
