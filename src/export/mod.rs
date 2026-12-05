//! Writing sheets to XLSX, ODS and CSV.

mod csv;
mod ods;
mod xlsx;

use std::io::{BufWriter, Cursor, Seek, Write};
use std::path::{Path, PathBuf};

use laravel::http::Download;

use crate::{ColumnFormat, Data, ExportOptions, FastExcel, Format, Row, Rows, Value};

/// A writer for one file format. The rows of each sheet arrive in order, between
/// `begin_sheet` and `end_sheet`.
trait Sink {
    fn begin_sheet(&mut self, name: Option<&str>) -> laravel::Result<()>;
    fn header(&mut self, names: &[String]) -> laravel::Result<()>;
    fn row(&mut self, values: &[Value]) -> laravel::Result<()>;
    /// A filler row for a sheet with no rows, so the sheet isn't lost.
    fn placeholder(&mut self) -> laravel::Result<()>;
    fn end_sheet(&mut self) -> laravel::Result<()>;
}

impl FastExcel<'_> {
    /// Write the data to this file, in the format its name ends with: `csv`, `ods`, or XLSX for
    /// any other name. Returns the file's absolute path.
    ///
    /// Several sheets to CSV are refused before the file is touched. Otherwise the file is
    /// created, or emptied, as `File::create` does, and then written, as in the PHP package: an
    /// error found while writing, such as a row that fails or a sheet name the format refuses,
    /// leaves the file empty or partly written. An XLSX file is written in one go at the end, so a
    /// failed XLSX export leaves it empty.
    ///
    /// # Errors
    ///
    /// Returns an error when a row fails, when a CSV file would hold several sheets, when the
    /// data doesn't fit the format, such as a sheet name Excel refuses, or when the file can't be
    /// written.
    pub fn export(self, path: impl AsRef<Path>) -> laravel::Result<PathBuf> {
        let path = path.as_ref();
        let format = Format::for_export(path);
        self.validate(format)?;
        let couldnt = |error: std::io::Error| {
            laravel::Error::from(error).context(format!("couldn't write {}", path.display()))
        };
        let mut file = BufWriter::new(std::fs::File::create(path).map_err(couldnt)?);
        self.write_to(format, &mut file)?;
        let file = file
            .into_inner()
            .map_err(|error| couldnt(error.into_error()))?;
        file.sync_all().map_err(couldnt)?;
        Ok(std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()))
    }

    /// Write the data in this format and return the file's bytes.
    ///
    /// # Errors
    ///
    /// Returns an error when a row fails, when a CSV file would hold several sheets, or when the
    /// data doesn't fit the format, such as a sheet name Excel refuses.
    pub fn to_bytes(self, format: Format) -> laravel::Result<Vec<u8>> {
        let mut bytes = Cursor::new(Vec::new());
        self.write_to(format, &mut bytes)?;
        Ok(bytes.into_inner())
    }

    /// A download of the data, as a file of this name in the format the name ends with, as for
    /// [`export`](Self::export). Return it from a route.
    ///
    /// The file is built in memory before the response starts, so a failing row returns an error
    /// rather than a broken download.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`to_bytes`](Self::to_bytes).
    pub fn download(self, name: impl Into<String>) -> laravel::Result<Download> {
        let name = name.into();
        let format = Format::for_export(&name);
        let bytes = self.to_bytes(format)?;
        Ok(Download::new(name, bytes).content_type(format.content_type()))
    }

    /// Refuse what the format can't hold before anything is written.
    fn validate(&self, format: Format) -> laravel::Result<()> {
        if format == Format::Csv && matches!(&self.data, Data::Sheets(sheets) if sheets.len() > 1) {
            return Err(laravel::Error::msg(
                "a CSV file holds one sheet: export several sheets to XLSX or ODS",
            ));
        }
        Ok(())
    }

    fn write_to<W: Write + Seek + Send>(self, format: Format, out: &mut W) -> laravel::Result<()> {
        self.validate(format)?;
        let sheets: Vec<(Option<String>, Rows<'_>, bool)> = match self.data {
            Data::None => Vec::new(),
            Data::Sheet(rows) => vec![(None, rows, false)],
            Data::Sheets(collection) => collection
                .sheets
                .into_iter()
                .map(|(name, rows)| (name, rows, true))
                .collect(),
        };
        let writer = Writer {
            options: &self.export,
            with_header: self.with_header,
            limit_rows: self.limit_rows,
            transpose: self.transpose,
        };
        match format {
            Format::Xlsx => {
                let mut sink = xlsx::XlsxSink::new(&self.export);
                writer.write(sheets, &mut sink)?;
                sink.finish(out)
            }
            Format::Ods => {
                let mut sink = ods::OdsSink::new(out)?;
                writer.write(sheets, &mut sink)?;
                sink.finish()
            }
            Format::Csv => {
                let mut sink = csv::CsvSink::new(out, &self.csv)?;
                writer.write(sheets, &mut sink)?;
                sink.finish()
            }
        }
    }
}

struct Writer<'o> {
    options: &'o ExportOptions,
    with_header: bool,
    limit_rows: Option<usize>,
    transpose: bool,
}

impl Writer<'_> {
    fn write(
        &self,
        sheets: Vec<(Option<String>, Rows<'_>, bool)>,
        sink: &mut impl Sink,
    ) -> laravel::Result<()> {
        for (name, rows, in_collection) in sheets {
            sink.begin_sheet(name.as_deref())?;
            let rows: Rows<'_> = if self.transpose {
                Box::new(crate::value::transpose(rows)?.into_iter().map(Ok))
            } else {
                rows
            };
            let mut written = 0;
            for row in rows {
                if self.limit_rows.is_some_and(|limit| written >= limit) {
                    break;
                }
                let (names, values) = self.prepare(row?);
                if written == 0 && self.with_header {
                    sink.header(&names)?;
                }
                sink.row(&values)?;
                written += 1;
            }
            if written == 0 && in_collection {
                sink.placeholder()?;
            }
            sink.end_sheet()?;
        }
        Ok(())
    }

    /// Leave out hidden columns and apply the column formats.
    fn prepare(&self, row: Row) -> (Vec<String>, Vec<Value>) {
        let mut names = Vec::with_capacity(row.len());
        let mut values = Vec::with_capacity(row.len());
        for (name, value) in row {
            if self.is_hidden(&name) {
                continue;
            }
            let value = self.format(&name, value);
            names.push(name);
            values.push(value);
        }
        (names, values)
    }

    fn is_hidden(&self, name: &str) -> bool {
        self.options
            .hidden_prefix
            .as_deref()
            .is_some_and(|prefix| name.starts_with(prefix) && name.parse::<usize>().is_err())
    }

    fn format(&self, name: &str, value: Value) -> Value {
        let format = self
            .options
            .column_formats
            .get(name)
            .copied()
            .or(self.options.string_values.then_some(ColumnFormat::String));
        match (format, value) {
            (Some(ColumnFormat::String), value @ (Value::Int(_) | Value::Float(_))) => {
                Value::String(value.to_string())
            }
            (Some(ColumnFormat::Number), Value::String(text)) => {
                parse_number(&text).unwrap_or(Value::String(text))
            }
            (_, value) => value,
        }
    }
}

/// Reads a number as PHP's `is_numeric` does: optional surrounding whitespace, a sign, digits,
/// a fraction and an exponent.
fn parse_number(text: &str) -> Option<Value> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.ends_with('.') && trimmed.len() == 1 {
        return None;
    }
    let looks_numeric = trimmed
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | 'e' | 'E'));
    if !looks_numeric {
        return None;
    }
    if let Ok(int) = trimmed.parse::<i64>() {
        return Some(Value::Int(int));
    }
    trimmed
        .parse::<f64>()
        .ok()
        .filter(|number| number.is_finite())
        .map(Value::Float)
}

/// The width, in characters, needed to show a value, as the PHP package estimates it.
#[allow(clippy::cast_precision_loss)]
fn display_width(value: &Value) -> f64 {
    match value {
        Value::Empty | Value::Null => 0.0,
        Value::Interval(interval) => interval.to_string().len() as f64,
        Value::Bool(true) => 4.0,
        Value::Bool(false) => 5.0,
        Value::Int(_) | Value::Float(_) => value.to_string().len() as f64,
        Value::DateTime(date) => {
            if date.time() == laravel::time::civil::Time::midnight() {
                10.0
            } else {
                19.0
            }
        }
        Value::String(text) => text
            .split('\n')
            .map(|line| line.trim_end_matches('\r').chars().count())
            .max()
            .unwrap_or(0) as f64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_read_like_php_is_numeric() {
        assert_eq!(parse_number("42"), Some(Value::Int(42)));
        assert_eq!(parse_number(" 3.5 "), Some(Value::Float(3.5)));
        assert_eq!(parse_number("1e3"), Some(Value::Float(1000.0)));
        assert_eq!(parse_number("-7"), Some(Value::Int(-7)));
        assert_eq!(parse_number("abc"), None);
        assert_eq!(parse_number(""), None);
        assert_eq!(parse_number("inf"), None);
        assert_eq!(parse_number("."), None);
    }
}
