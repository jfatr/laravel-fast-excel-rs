//! Reading XLSX, XLS, ODS and CSV files.

mod csv;
mod php;
mod read;
mod xlsx;
mod xml;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use laravel::http::UploadedFile;
use serde::de::DeserializeOwned;

use crate::{FastExcel, ImportOptions, Row, Sheet, Value};
use read::{Kind, Workbook};

/// A file to import: a path, or a file uploaded with the request.
///
/// An uploaded file is stored under a name without an extension, so its type comes from the name
/// it had on the user's computer, then from its content.
#[derive(Clone)]
pub struct Source {
    path: PathBuf,
    hint: Option<String>,
    /// Keeps an uploaded file on disk until the import is done with it.
    _upload: Option<UploadedFile>,
}

impl fmt::Debug for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Source")
            .field("path", &self.path)
            .field("hint", &self.hint)
            .finish_non_exhaustive()
    }
}

impl Source {
    fn kind(&self) -> laravel::Result<Kind> {
        read::detect(&self.path, self.hint.as_deref())
    }
}

impl From<&Path> for Source {
    fn from(path: &Path) -> Self {
        PathBuf::from(path).into()
    }
}

impl From<PathBuf> for Source {
    fn from(path: PathBuf) -> Self {
        Self {
            hint: path
                .extension()
                .map(|extension| extension.to_string_lossy().into_owned()),
            path,
            _upload: None,
        }
    }
}

impl From<&PathBuf> for Source {
    fn from(path: &PathBuf) -> Self {
        path.clone().into()
    }
}

impl From<&str> for Source {
    fn from(path: &str) -> Self {
        PathBuf::from(path).into()
    }
}

impl From<String> for Source {
    fn from(path: String) -> Self {
        PathBuf::from(path).into()
    }
}

impl From<&String> for Source {
    fn from(path: &String) -> Self {
        PathBuf::from(path).into()
    }
}

impl From<&UploadedFile> for Source {
    fn from(file: &UploadedFile) -> Self {
        Self {
            path: file.path().to_path_buf(),
            hint: file.client_extension().map(str::to_owned),
            _upload: Some(file.clone()),
        }
    }
}

impl From<UploadedFile> for Source {
    fn from(file: UploadedFile) -> Self {
        (&file).into()
    }
}

/// Turns raw rows into imported ones: skips the rows before the data, reads the headers and
/// names each value by its column.
struct Normalizer<'o> {
    options: &'o ImportOptions,
    with_header: bool,
    headers: Option<Vec<String>>,
}

impl<'o> Normalizer<'o> {
    fn new(options: &'o ImportOptions, with_header: bool) -> Self {
        Self {
            options,
            with_header,
            headers: None,
        }
    }

    fn header_row(&self) -> usize {
        self.options.header_row.unwrap_or(self.options.start_row)
    }

    fn first_data_row(&self) -> usize {
        if self.with_header {
            self.options
                .start_row
                .max(self.header_row().saturating_add(1))
        } else {
            self.options.start_row
        }
    }

    /// The cells to read from a raw row, keyed by column as the PHP array holds them.
    fn select(&self, cells: Vec<(usize, Value)>) -> Vec<(usize, Value)> {
        if let Some(columns) = &self.options.only_columns {
            let mut cells = cells;
            return columns
                .iter()
                .enumerate()
                .map(|(position, column)| {
                    // Dense rows are indexed directly. A sparse XLSX row may have
                    // cells beyond the declared width in a different order.
                    let index = column - 1;
                    let value = if cells.get(index).is_some_and(|(key, _)| *key == index) {
                        std::mem::take(&mut cells[index].1)
                    } else {
                        cells
                            .iter_mut()
                            .find(|(key, _)| *key == index)
                            .map_or(Value::Null, |(_, value)| std::mem::take(value))
                    };
                    (position, value)
                })
                .collect();
        }
        if let Some(limit) = self.options.limit_columns {
            return cells
                .into_iter()
                .take(limit)
                .map(|(_, value)| value)
                .enumerate()
                .collect();
        }
        cells
    }

    /// The imported row for the raw row at this 1-based position, or `None` for a row that
    /// isn't data.
    fn push(&mut self, number: usize, cells: Vec<(usize, Value)>) -> laravel::Result<Option<Row>> {
        let cells = self.select(cells);
        if self.with_header && number == self.header_row() {
            self.headers = Some(self.unique_headers(&cells)?);
            return Ok(None);
        }
        if number < self.first_data_row() {
            return Ok(None);
        }
        Ok(match &self.headers {
            Some(headers) if self.with_header => {
                let mut values: Vec<Value> = cells.into_iter().map(|(_, value)| value).collect();
                values.resize(headers.len(), Value::Null);
                Some(Row::from_cells(
                    headers.iter().cloned().zip(values).collect(),
                ))
            }
            _ => Some(Row::from_cells(
                cells
                    .into_iter()
                    .map(|(column, value)| (column.to_string(), value))
                    .collect(),
            )),
        })
    }

    /// Header names that are unique keys: an empty header is named `column_N` after its
    /// sheet column, and a repeated one gets a suffix: `Name`, `Name_2`.
    fn unique_headers(&self, cells: &[(usize, Value)]) -> laravel::Result<Vec<String>> {
        let mut headers: Vec<String> = Vec::with_capacity(cells.len());
        let mut used: HashSet<String> = HashSet::with_capacity(cells.len());
        let mut next_suffix: HashMap<String, usize> = HashMap::new();
        for (key, cell) in cells {
            let mut header = header_text(cell)?;
            if header.is_empty() {
                let column = self
                    .options
                    .only_columns
                    .as_ref()
                    .and_then(|columns| columns.get(*key).copied())
                    .unwrap_or(key + 1);
                header = format!("column_{column}");
            }
            if used.contains(&header) {
                let suffix = next_suffix.entry(header.clone()).or_insert(1);
                let base = header;
                header = loop {
                    *suffix += 1;
                    let candidate = format!("{base}_{suffix}");
                    if !used.contains(&candidate) {
                        break candidate;
                    }
                };
            }
            used.insert(header.clone());
            headers.push(header);
        }
        Ok(headers)
    }
}

/// The header the PHP package makes of a cell: `toStrings()`, then `(string)`.
fn header_text(cell: &Value) -> laravel::Result<String> {
    Ok(match cell {
        Value::Empty | Value::Null | Value::Bool(false) => String::new(),
        Value::Bool(true) => "1".to_owned(),
        Value::Float(value) => php::float_to_string(*value),
        Value::Interval(_) => {
            return Err(laravel::Error::msg(
                "Object of class DateInterval could not be converted to string",
            ));
        }
        other => other.to_string(),
    })
}

impl FastExcel<'_> {
    /// Import the selected sheet: each row under the headers of the header row.
    ///
    /// The format comes from the file's extension: `xlsx`, `xlsm`, `xlsb`, `xls`, `ods` or `csv`.
    /// A file without a known extension, such as an upload, is recognized by its content.
    ///
    /// # Errors
    ///
    /// Returns an error when the file can't be read or isn't a spreadsheet. A sheet the file
    /// doesn't have imports as no rows, as in PHP.
    pub fn import(&self, source: impl Into<Source>) -> laravel::Result<Vec<Row>> {
        self.import_with(source, Some)
    }

    /// Import the selected sheet, passing each row to `callback` and keeping what it returns.
    /// A row for which it returns `None` is left out, as the PHP package leaves out a falsy
    /// result.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`import`](Self::import).
    pub fn import_with<T>(
        &self,
        source: impl Into<Source>,
        mut callback: impl FnMut(Row) -> Option<T>,
    ) -> laravel::Result<Vec<T>> {
        self.import_with_sheet_name(source, |_, row| callback(row))
    }

    /// Import the selected sheet, passing the sheet's name and each row to `callback`, as the PHP
    /// package's `withSheetContext` does.
    ///
    /// The callback runs as each row is read, so only what it keeps is held in memory. With
    /// [`transpose`](Self::transpose), the sheet is read and transposed first and the callback
    /// sees the transposed rows; the PHP package calls back before transposing.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`import`](Self::import).
    pub fn import_with_sheet_name<T>(
        &self,
        source: impl Into<Source>,
        mut callback: impl FnMut(&str, Row) -> Option<T>,
    ) -> laravel::Result<Vec<T>> {
        self.import_try(source, |name, row| Ok(callback(name, row)))
    }

    /// Import the selected sheet into a type, one item per row, as [`Row::deserialize`] reads
    /// it. Reading stops at the first row that doesn't fit.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`import`](Self::import), and an error naming the row that doesn't
    /// fit the type.
    pub fn import_into<T: DeserializeOwned>(
        &self,
        source: impl Into<Source>,
    ) -> laravel::Result<Vec<T>> {
        let mut number = 0;
        self.import_try(source, |_, row| {
            number += 1;
            row.deserialize()
                .map(Some)
                .map_err(|error| error.context(format!("row {number} doesn't fit the type")))
        })
    }

    /// Import every sheet, each under its name.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`import`](Self::import).
    pub fn import_sheets(&self, source: impl Into<Source>) -> laravel::Result<Vec<Sheet>> {
        let source = source.into();
        let mut workbook = Workbook::open(&source.path, source.kind()?, &self.csv)?;
        let names = workbook.sheet_names().to_vec();
        names
            .into_iter()
            .enumerate()
            .map(|(index, name)| {
                let rows = self.read_sheet(&mut workbook, index)?;
                let rows = if self.transpose {
                    crate::value::transpose(rows.into_iter().map(Ok))?
                } else {
                    rows
                };
                Ok(Sheet { name, rows })
            })
            .collect()
    }

    /// Import the selected sheet one row at a time, on a thread of its own, so a large file never
    /// sits in memory at once. XLSX and CSV files are read as the rows are taken; other formats
    /// are read whole on that thread first.
    ///
    /// # Errors
    ///
    /// Returns an error when [`transpose`](Self::transpose) is set, as the PHP package refuses
    /// to transpose a lazy import, or when the file's format can't be told. Errors reading the
    /// file arrive as the rows do.
    pub fn import_lazy(&self, source: impl Into<Source>) -> laravel::Result<RowStream> {
        if self.transpose {
            return Err(laravel::Error::msg(
                "a lazy import can't be transposed: transposing needs the whole sheet",
            ));
        }
        let source = source.into();
        let kind = source.kind()?;
        let options = self.import.clone();
        let with_header = self.with_header;
        let limit = self.limit_rows;
        let csv = self.csv.clone();
        let (sender, receiver) = mpsc::sync_channel(256);
        let reader = std::thread::Builder::new()
            .name("fast-excel-import".to_owned())
            .spawn(move || {
                let result = (|| {
                    let mut workbook = Workbook::open(&source.path, kind, &csv)?;
                    let Some(index) = workbook.find(&options.sheet) else {
                        return Ok(());
                    };
                    each_imported_row(
                        &mut workbook,
                        index,
                        &options,
                        with_header,
                        limit,
                        &mut |row| Ok(sender.send(Ok(row)).is_ok()),
                    )
                })();
                if let Err(error) = result {
                    let _ = sender.send(Err(error));
                }
            })?;
        Ok(RowStream {
            receiver,
            _reader: reader,
        })
    }

    /// Import the selected sheet through `callback`, which keeps what it returns and stops the
    /// import with an error.
    fn import_try<T>(
        &self,
        source: impl Into<Source>,
        mut callback: impl FnMut(&str, Row) -> laravel::Result<Option<T>>,
    ) -> laravel::Result<Vec<T>> {
        let source = source.into();
        let mut workbook = Workbook::open(&source.path, source.kind()?, &self.csv)?;
        let Some(index) = workbook.find(&self.import.sheet) else {
            return Ok(Vec::new());
        };
        let name = workbook.sheet_names()[index].clone();
        let mut kept = Vec::new();
        if self.transpose {
            let rows = self.read_sheet(&mut workbook, index)?;
            for row in crate::value::transpose(rows.into_iter().map(Ok))? {
                kept.extend(callback(&name, row)?);
            }
        } else {
            each_imported_row(
                &mut workbook,
                index,
                &self.import,
                self.with_header,
                self.limit_rows,
                &mut |row| {
                    kept.extend(callback(&name, row)?);
                    Ok(true)
                },
            )?;
        }
        Ok(kept)
    }

    fn read_sheet(&self, workbook: &mut Workbook, index: usize) -> laravel::Result<Vec<Row>> {
        let mut rows = Vec::new();
        each_imported_row(
            workbook,
            index,
            &self.import,
            self.with_header,
            self.limit_rows,
            &mut |row| {
                rows.push(row);
                Ok(true)
            },
        )?;
        Ok(rows)
    }
}

/// Pass each data row of a sheet to `f`, which returns `false` to stop. Reading stops as soon as
/// `limit` rows were taken, so no record past the limit is read.
fn each_imported_row(
    workbook: &mut Workbook,
    index: usize,
    options: &ImportOptions,
    with_header: bool,
    limit: Option<usize>,
    f: &mut dyn FnMut(Row) -> laravel::Result<bool>,
) -> laravel::Result<()> {
    if limit == Some(0) {
        return Ok(());
    }
    let mut normalizer = Normalizer::new(options, with_header);
    let mut taken = 0;
    workbook.for_each_row(index, &mut |number, cells| {
        let Some(row) = normalizer.push(number, cells)? else {
            return Ok(true);
        };
        taken += 1;
        Ok(f(row)? && limit.is_none_or(|limit| taken < limit))
    })
}

/// The rows of a sheet, read on a thread of their own as they're taken. Dropping the stream
/// stops the reading.
pub struct RowStream {
    receiver: mpsc::Receiver<laravel::Result<Row>>,
    _reader: std::thread::JoinHandle<()>,
}

impl fmt::Debug for RowStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RowStream").finish_non_exhaustive()
    }
}

impl Iterator for RowStream {
    type Item = laravel::Result<Row>;

    fn next(&mut self) -> Option<Self::Item> {
        self.receiver.recv().ok()
    }
}
