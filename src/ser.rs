//! Turn any `Serialize` value into a [`Row`].

use std::fmt;

use serde::ser::{self, Serialize};

use crate::{Row, Value};

#[derive(Debug)]
pub(crate) struct Error(pub(crate) String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl ser::Error for Error {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self(msg.to_string())
    }
}

impl serde::de::Error for Error {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self(msg.to_string())
    }
}

pub(crate) fn to_row<T: Serialize + ?Sized>(value: &T) -> laravel::Result<Row> {
    Ok(value.serialize(RowSerializer)?)
}

fn not_a_row(kind: &str) -> Error {
    Error(format!(
        "a {kind} can't be a row: a row is built from a struct, a map, a tuple or a list"
    ))
}

struct RowSerializer;

/// Collects the columns of one row.
#[derive(Default)]
struct Columns {
    cells: Vec<(String, Value)>,
    next_key: Option<String>,
    position: usize,
}

impl Columns {
    fn push(&mut self, key: String, value: Option<Value>) {
        if let Some(value) = value {
            match self.cells.iter_mut().find(|(name, _)| *name == key) {
                Some(cell) => cell.1 = value,
                None => self.cells.push((key, value)),
            }
        }
    }

    fn push_positional<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        let key = self.position.to_string();
        self.position += 1;
        let value = value.serialize(ValueSerializer)?;
        self.push(key, value);
        Ok(())
    }

    fn finish(self) -> Row {
        Row::from_cells(self.cells)
    }
}

macro_rules! reject {
    ($($method:ident($($arg:ty),*) => $kind:literal;)*) => {$(
        fn $method(self, $(_: $arg),*) -> Result<Row, Error> {
            Err(not_a_row($kind))
        }
    )*};
}

impl ser::Serializer for RowSerializer {
    type Ok = Row;
    type Error = Error;
    type SerializeSeq = Columns;
    type SerializeTuple = Columns;
    type SerializeTupleStruct = Columns;
    type SerializeTupleVariant = ser::Impossible<Row, Error>;
    type SerializeMap = Columns;
    type SerializeStruct = Columns;
    type SerializeStructVariant = ser::Impossible<Row, Error>;

    reject! {
        serialize_bool(bool) => "boolean";
        serialize_i8(i8) => "number";
        serialize_i16(i16) => "number";
        serialize_i32(i32) => "number";
        serialize_i64(i64) => "number";
        serialize_u8(u8) => "number";
        serialize_u16(u16) => "number";
        serialize_u32(u32) => "number";
        serialize_u64(u64) => "number";
        serialize_f32(f32) => "number";
        serialize_f64(f64) => "number";
        serialize_char(char) => "character";
        serialize_str(&str) => "string";
        serialize_bytes(&[u8]) => "byte string";
        serialize_none() => "None";
        serialize_unit() => "unit";
        serialize_unit_struct(&'static str) => "unit struct";
        serialize_unit_variant(&'static str, u32, &'static str) => "enum variant";
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<Row, Error> {
        value.serialize(self)
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        value: &T,
    ) -> Result<Row, Error> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: &T,
    ) -> Result<Row, Error> {
        Err(not_a_row("enum variant"))
    }

    fn serialize_seq(self, _: Option<usize>) -> Result<Columns, Error> {
        Ok(Columns::default())
    }

    fn serialize_tuple(self, _: usize) -> Result<Columns, Error> {
        Ok(Columns::default())
    }

    fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Columns, Error> {
        Ok(Columns::default())
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleVariant, Error> {
        Err(not_a_row("enum variant"))
    }

    fn serialize_map(self, _: Option<usize>) -> Result<Columns, Error> {
        Ok(Columns::default())
    }

    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Columns, Error> {
        Ok(Columns::default())
    }

    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeStructVariant, Error> {
        Err(not_a_row("enum variant"))
    }
}

impl ser::SerializeSeq for Columns {
    type Ok = Row;
    type Error = Error;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.push_positional(value)
    }

    fn end(self) -> Result<Row, Error> {
        Ok(self.finish())
    }
}

impl ser::SerializeTuple for Columns {
    type Ok = Row;
    type Error = Error;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.push_positional(value)
    }

    fn end(self) -> Result<Row, Error> {
        Ok(self.finish())
    }
}

impl ser::SerializeTupleStruct for Columns {
    type Ok = Row;
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.push_positional(value)
    }

    fn end(self) -> Result<Row, Error> {
        Ok(self.finish())
    }
}

impl ser::SerializeMap for Columns {
    type Ok = Row;
    type Error = Error;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Error> {
        let key = match key.serialize(ValueSerializer)? {
            Some(Value::Empty) | None => {
                return Err(Error("a column name must be text or a number".to_owned()));
            }
            Some(value) => value.to_string(),
        };
        self.next_key = Some(key);
        Ok(())
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        let key = self
            .next_key
            .take()
            .ok_or_else(|| Error("a map value came before its key".to_owned()))?;
        let value = value.serialize(ValueSerializer)?;
        self.push(key, value);
        Ok(())
    }

    fn end(self) -> Result<Row, Error> {
        Ok(self.finish())
    }
}

impl ser::SerializeStruct for Columns {
    type Ok = Row;
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        let value = value.serialize(ValueSerializer)?;
        self.push(key.to_owned(), value);
        Ok(())
    }

    fn skip_field(&mut self, _: &'static str) -> Result<(), Error> {
        Ok(())
    }

    fn end(self) -> Result<Row, Error> {
        Ok(self.finish())
    }
}

/// Serializes one cell. `None` means the value has no cell, such as a nested list, and the
/// column is left out.
struct ValueSerializer;

/// Swallows a nested list, map or struct.
struct Skip;

impl ser::Serializer for ValueSerializer {
    type Ok = Option<Value>;
    type Error = Error;
    type SerializeSeq = Skip;
    type SerializeTuple = Skip;
    type SerializeTupleStruct = Skip;
    type SerializeTupleVariant = Skip;
    type SerializeMap = Skip;
    type SerializeStruct = Skip;
    type SerializeStructVariant = Skip;

    fn serialize_bool(self, v: bool) -> Result<Self::Ok, Error> {
        Ok(Some(Value::Bool(v)))
    }
    fn serialize_i8(self, v: i8) -> Result<Self::Ok, Error> {
        Ok(Some(v.into()))
    }
    fn serialize_i16(self, v: i16) -> Result<Self::Ok, Error> {
        Ok(Some(v.into()))
    }
    fn serialize_i32(self, v: i32) -> Result<Self::Ok, Error> {
        Ok(Some(v.into()))
    }
    fn serialize_i64(self, v: i64) -> Result<Self::Ok, Error> {
        Ok(Some(v.into()))
    }
    #[allow(clippy::cast_precision_loss)]
    fn serialize_i128(self, v: i128) -> Result<Self::Ok, Error> {
        Ok(Some(
            i64::try_from(v).map_or(Value::Float(v as f64), Value::Int),
        ))
    }
    fn serialize_u8(self, v: u8) -> Result<Self::Ok, Error> {
        Ok(Some(v.into()))
    }
    fn serialize_u16(self, v: u16) -> Result<Self::Ok, Error> {
        Ok(Some(v.into()))
    }
    fn serialize_u32(self, v: u32) -> Result<Self::Ok, Error> {
        Ok(Some(v.into()))
    }
    fn serialize_u64(self, v: u64) -> Result<Self::Ok, Error> {
        Ok(Some(v.into()))
    }
    #[allow(clippy::cast_precision_loss)]
    fn serialize_u128(self, v: u128) -> Result<Self::Ok, Error> {
        Ok(Some(
            i64::try_from(v).map_or(Value::Float(v as f64), Value::Int),
        ))
    }
    fn serialize_f32(self, v: f32) -> Result<Self::Ok, Error> {
        Ok(Some(v.into()))
    }
    fn serialize_f64(self, v: f64) -> Result<Self::Ok, Error> {
        Ok(Some(v.into()))
    }
    fn serialize_char(self, v: char) -> Result<Self::Ok, Error> {
        Ok(Some(Value::String(v.to_string())))
    }
    fn serialize_str(self, v: &str) -> Result<Self::Ok, Error> {
        Ok(Some(v.into()))
    }
    fn serialize_bytes(self, _: &[u8]) -> Result<Self::Ok, Error> {
        Ok(None)
    }
    fn serialize_none(self) -> Result<Self::Ok, Error> {
        Ok(Some(Value::Empty))
    }
    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<Self::Ok, Error> {
        value.serialize(self)
    }
    fn serialize_unit(self) -> Result<Self::Ok, Error> {
        Ok(Some(Value::Empty))
    }
    fn serialize_unit_struct(self, _: &'static str) -> Result<Self::Ok, Error> {
        Ok(Some(Value::Empty))
    }
    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
    ) -> Result<Self::Ok, Error> {
        Ok(Some(variant.into()))
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        name: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Error> {
        let value = value.serialize(self)?;
        if name != crate::datetime::TOKEN {
            return Ok(value);
        }
        match value {
            Some(Value::String(text)) => text
                .parse()
                .map(|date| Some(Value::DateTime(date)))
                .map_err(|error| Error(format!("{text:?} isn't a date and time: {error}"))),
            other => Ok(other),
        }
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: &T,
    ) -> Result<Self::Ok, Error> {
        Ok(None)
    }
    fn serialize_seq(self, _: Option<usize>) -> Result<Skip, Error> {
        Ok(Skip)
    }
    fn serialize_tuple(self, _: usize) -> Result<Skip, Error> {
        Ok(Skip)
    }
    fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Skip, Error> {
        Ok(Skip)
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Skip, Error> {
        Ok(Skip)
    }
    fn serialize_map(self, _: Option<usize>) -> Result<Skip, Error> {
        Ok(Skip)
    }
    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Skip, Error> {
        Ok(Skip)
    }
    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Skip, Error> {
        Ok(Skip)
    }
}

macro_rules! skip {
    ($($trait:ident { $($method:ident($($arg:ty),*);)* })*) => {$(
        impl ser::$trait for Skip {
            type Ok = Option<Value>;
            type Error = Error;
            $(fn $method<T: Serialize + ?Sized>(&mut self, $(_: $arg,)* _: &T) -> Result<(), Error> {
                Ok(())
            })*
            fn end(self) -> Result<Option<Value>, Error> {
                Ok(None)
            }
        }
    )*};
}

skip! {
    SerializeSeq { serialize_element(); }
    SerializeTuple { serialize_element(); }
    SerializeTupleStruct { serialize_field(); }
    SerializeTupleVariant { serialize_field(); }
    SerializeStruct { serialize_field(&'static str); }
    SerializeStructVariant { serialize_field(&'static str); }
}

impl ser::SerializeMap for Skip {
    type Ok = Option<Value>;
    type Error = Error;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, _: &T) -> Result<(), Error> {
        Ok(())
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, _: &T) -> Result<(), Error> {
        Ok(())
    }

    fn end(self) -> Result<Option<Value>, Error> {
        Ok(None)
    }
}
