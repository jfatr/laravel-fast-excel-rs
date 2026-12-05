//! Fast Excel import and export for [laravel-rust](https://crates.io/crates/laravel-rust), ported
//! from [`rap2hpoutre/fast-excel`](https://github.com/rap2hpoutre/fast-excel).
//!
//! Export rows to an XLSX, ODS or CSV file, or send them as a download:
//!
//! ```no_run
//! use laravel_fast_excel::FastExcel;
//!
//! #[derive(serde::Serialize)]
//! struct User {
//!     name: String,
//!     email: String,
//! }
//!
//! # fn main() -> laravel::Result<()> {
//! let users = vec![User { name: "Ada".into(), email: "ada@example.com".into() }];
//!
//! FastExcel::data(&users).export("users.xlsx")?;
//! # Ok(())
//! # }
//! ```
//!
//! Import a file into rows, keyed by the header of each column, or straight into a type:
//!
//! ```no_run
//! use laravel_fast_excel::FastExcel;
//!
//! #[derive(serde::Deserialize)]
//! struct User {
//!     name: String,
//!     email: String,
//! }
//!
//! # fn main() -> laravel::Result<()> {
//! let rows = FastExcel::new().import("users.xlsx")?;
//! let name = &rows[0]["name"];
//!
//! let users: Vec<User> = FastExcel::new().import_into("users.csv")?;
//! # Ok(())
//! # }
//! ```
//!
//! Writing streams the rows: an XLSX file keeps only the current row in memory, so an export
//! of a large table can read the rows lazily, such as from a model's `cursor`. Reading an XLSX or
//! CSV file is streamed too, with [`FastExcel::import_lazy`].

mod de;
mod export;
mod import;
mod ser;
mod sheets;
mod style;
mod value;

pub mod datetime;

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

pub use import::{RowStream, Source};
pub use sheets::{Sheet, SheetCollection};
pub use style::{Align, Style};
pub use value::{Interval, Row, Value};

/// A spreadsheet file format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Format {
    /// An Office Open XML workbook (`.xlsx`).
    Xlsx,
    /// An `OpenDocument` spreadsheet (`.ods`).
    Ods,
    /// Comma-separated values (`.csv`).
    Csv,
}

impl Format {
    /// The format a file of this name is written in: `.csv` and `.ods` files in theirs, and
    /// anything else as XLSX, as the PHP package does.
    #[must_use]
    pub fn for_export(path: impl AsRef<Path>) -> Self {
        let name = path.as_ref().to_string_lossy().to_ascii_lowercase();
        if name.ends_with("csv") {
            Self::Csv
        } else if name.ends_with("ods") {
            Self::Ods
        } else {
            Self::Xlsx
        }
    }

    /// The file extension, without the dot.
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Self::Xlsx => "xlsx",
            Self::Ods => "ods",
            Self::Csv => "csv",
        }
    }

    /// The content type of a file in this format.
    #[must_use]
    pub fn content_type(self) -> &'static str {
        match self {
            Self::Xlsx => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            Self::Ods => "application/vnd.oasis.opendocument.spreadsheet",
            Self::Csv => "text/csv; charset=utf-8",
        }
    }
}

/// How a column's values are written, whatever their type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ColumnFormat {
    /// Write numbers as text, such as phone numbers and long ids that must keep every digit.
    String,
    /// Write text that holds a number, such as `"42"` or `"3.5"`, as a number.
    Number,
}

/// The CSV dialect to read and write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvOptions {
    delimiter: u8,
    enclosure: u8,
    encoding: &'static encoding_rs::Encoding,
    bom: bool,
}

impl Default for CsvOptions {
    fn default() -> Self {
        Self {
            delimiter: b',',
            enclosure: b'"',
            encoding: encoding_rs::UTF_8,
            bom: true,
        }
    }
}

type Rows<'a> = Box<dyn Iterator<Item = laravel::Result<Row>> + 'a>;

/// What to export: nothing, one sheet, or several.
enum Data<'a> {
    None,
    Sheet(Rows<'a>),
    Sheets(SheetCollection<'a>),
}

/// The sheet to import.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SheetSelector {
    Index(usize),
    Name(String),
}

/// Imports and exports spreadsheets. Build one with [`new`](Self::new) to import, or with
/// [`data`](Self::data), [`rows`](Self::rows) or [`sheets`](Self::sheets) to export, then set
/// its options.
///
/// The options mirror the PHP package's: [`without_headers`](Self::without_headers) and
/// [`limit_rows`](Self::limit_rows) apply to both directions, and the others to the one their
/// documentation names.
#[must_use]
pub struct FastExcel<'a> {
    data: Data<'a>,
    with_header: bool,
    limit_rows: Option<usize>,
    transpose: bool,
    csv: CsvOptions,
    import: ImportOptions,
    export: ExportOptions,
}

#[derive(Debug, Clone)]
struct ImportOptions {
    sheet: SheetSelector,
    start_row: usize,
    header_row: Option<usize>,
    limit_columns: Option<usize>,
    only_columns: Option<Vec<usize>>,
}

#[derive(Debug, Clone, Default)]
struct ExportOptions {
    hidden_prefix: Option<String>,
    header_style: Option<Style>,
    rows_style: Option<Style>,
    header_column_styles: BTreeMap<usize, Style>,
    column_styles: BTreeMap<usize, Style>,
    column_widths: BTreeMap<usize, f64>,
    column_formats: BTreeMap<String, ColumnFormat>,
    string_values: bool,
    escape_formulas: bool,
    auto_size: Option<(f64, f64)>,
    right_to_left: bool,
}

impl Default for FastExcel<'_> {
    fn default() -> Self {
        Self {
            data: Data::None,
            with_header: true,
            limit_rows: None,
            transpose: false,
            csv: CsvOptions::default(),
            import: ImportOptions {
                sheet: SheetSelector::Index(1),
                start_row: 1,
                header_row: None,
                limit_columns: None,
                only_columns: None,
            },
            export: ExportOptions::default(),
        }
    }
}

impl fmt::Debug for FastExcel<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let data = match &self.data {
            Data::None => "none",
            Data::Sheet(_) => "one sheet",
            Data::Sheets(_) => "several sheets",
        };
        f.debug_struct("FastExcel")
            .field("data", &data)
            .field("with_header", &self.with_header)
            .field("limit_rows", &self.limit_rows)
            .field("transpose", &self.transpose)
            .field("csv", &self.csv)
            .field("import", &self.import)
            .field("export", &self.export)
            .finish()
    }
}

impl FastExcel<'static> {
    /// A `FastExcel` with nothing to export, to import a file.
    pub fn new() -> Self {
        Self::default()
    }
}

impl<'a> FastExcel<'a> {
    /// Export these items, one row each. Each item is a struct, a map, a tuple or a list, as
    /// [`Row::from_serialize`] reads it, and the header comes from the first row's column names.
    ///
    /// To change or skip rows, as the PHP package's export callback does, `map` or `filter_map`
    /// the items first.
    pub fn data<I>(items: I) -> Self
    where
        I: IntoIterator + 'a,
        I::IntoIter: 'a,
        I::Item: serde::Serialize,
    {
        Self::try_rows(items.into_iter().map(|item| Row::from_serialize(&item)))
    }

    /// Export these rows.
    pub fn rows<I>(rows: I) -> Self
    where
        I: IntoIterator<Item = Row> + 'a,
        I::IntoIter: 'a,
    {
        Self::try_rows(rows.into_iter().map(Ok))
    }

    /// Export rows that may fail, such as rows read from the database one at a time. The export
    /// stops at the first error and returns it.
    pub fn try_rows<I>(rows: I) -> Self
    where
        I: IntoIterator<Item = laravel::Result<Row>> + 'a,
        I::IntoIter: 'a,
    {
        Self {
            data: Data::Sheet(Box::new(rows.into_iter())),
            ..Self::default()
        }
    }

    /// Export several sheets into one workbook. XLSX and ODS files hold several sheets; a CSV
    /// file holds one.
    pub fn sheets(sheets: SheetCollection<'a>) -> Self {
        Self {
            data: Data::Sheets(sheets),
            ..Self::default()
        }
    }

    /// Import the sheet at this position, counted from 1. The first sheet is the default.
    pub fn sheet(mut self, number: usize) -> Self {
        self.import.sheet = SheetSelector::Index(number);
        self
    }

    /// Import the sheet with this name.
    pub fn sheet_named(mut self, name: impl Into<String>) -> Self {
        self.import.sheet = SheetSelector::Name(name.into());
        self
    }

    /// Don't read a header row on import, and don't write one on export. Imported rows then name
    /// their columns by position: `"0"`, `"1"`, and so on.
    pub fn without_headers(mut self) -> Self {
        self.with_header = false;
        self
    }

    /// Start importing at this row, counted from 1. Unless [`header_row`](Self::header_row) says
    /// otherwise, the headers are read from this row too, and the data starts after it.
    pub fn start_row(mut self, row: usize) -> Self {
        self.import.start_row = row.max(1);
        self
    }

    /// Read the headers from this row, counted from 1, wherever the data starts. The data starts
    /// at [`start_row`](Self::start_row), and never before the row after the headers.
    pub fn header_row(mut self, row: usize) -> Self {
        self.import.header_row = Some(row.max(1));
        self
    }

    /// Import or export at most this many data rows per sheet. The header row doesn't count.
    ///
    /// A CSV import stops right after the last row. An XLSX import learns that a row ended by
    /// reading the next cell, so it reads the first cell after the last row too, and a cell there
    /// it can't read is an error.
    pub fn limit_rows(mut self, rows: usize) -> Self {
        self.limit_rows = Some(rows);
        self
    }

    /// Import only the first columns, up to and including this one: a number counted from 1, or
    /// a letter such as `"C"`. This replaces [`only_columns`](Self::only_columns).
    ///
    /// # Errors
    ///
    /// Returns an error when the column is neither a number from 1 nor a column letter.
    pub fn limit_columns(mut self, column: impl Into<Column>) -> laravel::Result<Self> {
        self.import.limit_columns = Some(column.into().number()?);
        self.import.only_columns = None;
        Ok(self)
    }

    /// Import only these columns, in this order: numbers counted from 1, or letters such as
    /// `"B"`. A column missing from a row reads as empty. This replaces
    /// [`limit_columns`](Self::limit_columns).
    ///
    /// # Errors
    ///
    /// Returns an error when the list is empty, names a column twice, or holds a column that is
    /// neither a number from 1 nor a column letter.
    pub fn only_columns<C: Into<Column>>(
        mut self,
        columns: impl IntoIterator<Item = C>,
    ) -> laravel::Result<Self> {
        let columns = columns
            .into_iter()
            .map(|column| column.into().number())
            .collect::<laravel::Result<Vec<_>>>()?;
        if columns.is_empty() {
            return Err(laravel::Error::msg(
                "only_columns needs at least one column",
            ));
        }
        let mut seen = std::collections::HashSet::new();
        if let Some(repeated) = columns.iter().find(|column| !seen.insert(**column)) {
            return Err(laravel::Error::msg(format!(
                "only_columns lists column {repeated} more than once"
            )));
        }
        self.import.only_columns = Some(columns);
        self.import.limit_columns = None;
        Ok(self)
    }

    /// Swap rows and columns. On import, each column becomes a row whose values are named by the
    /// row they came from, counted from 0. On export, each column of the data becomes a row.
    ///
    /// Transposing has to hold the whole sheet in memory, so [`import_lazy`](Self::import_lazy)
    /// refuses it. An import callback sees the transposed rows.
    pub fn transpose(mut self) -> Self {
        self.transpose = true;
        self
    }

    /// The CSV dialect: the field delimiter, the enclosure character, the encoding to read, and
    /// whether to start a written file with a UTF-8 byte order mark. The defaults are `,`, `"`,
    /// `UTF-8` and a mark, as in the PHP package. CSV files are always written in UTF-8.
    ///
    /// # Errors
    ///
    /// Returns an error when the delimiter or the enclosure isn't one ASCII character, or the
    /// encoding isn't one the WHATWG Encoding Standard names, such as `ISO-8859-1` or
    /// `windows-1252`.
    pub fn configure_csv(
        mut self,
        delimiter: char,
        enclosure: char,
        encoding: &str,
        bom: bool,
    ) -> laravel::Result<Self> {
        let ascii = |c: char, what: &str| {
            u8::try_from(c).ok().filter(u8::is_ascii).ok_or_else(|| {
                laravel::Error::msg(format!(
                    "the CSV {what} must be one ASCII character, not {c:?}"
                ))
            })
        };
        let encoding = encoding_rs::Encoding::for_label(encoding.trim().as_bytes())
            .ok_or_else(|| laravel::Error::msg(format!("{encoding:?} isn't an encoding")))?;
        self.csv = CsvOptions {
            delimiter: ascii(delimiter, "delimiter")?,
            enclosure: ascii(enclosure, "enclosure")?,
            encoding,
            bom,
        };
        Ok(self)
    }

    /// Leave out every column whose name starts with this prefix, such as `_`, from the export
    /// and its header. Columns named by position are never left out.
    pub fn hide_columns_prefixed_with(mut self, prefix: impl Into<String>) -> Self {
        let prefix = prefix.into();
        self.export.hidden_prefix = (!prefix.is_empty()).then_some(prefix);
        self
    }

    /// The style of the header row.
    pub fn header_style(mut self, style: Style) -> Self {
        self.export.header_style = Some(style);
        self
    }

    /// The style of every data row.
    pub fn rows_style(mut self, style: Style) -> Self {
        self.export.rows_style = Some(style);
        self
    }

    /// Styles for the header's columns, by position counted from 0. They go over the
    /// [`header_style`](Self::header_style).
    pub fn header_column_styles(
        mut self,
        styles: impl IntoIterator<Item = (usize, Style)>,
    ) -> Self {
        self.export.header_column_styles = styles.into_iter().collect();
        self
    }

    /// Styles for the data rows' columns, by position counted from 0. They go over the
    /// [`rows_style`](Self::rows_style).
    pub fn column_styles(mut self, styles: impl IntoIterator<Item = (usize, Style)>) -> Self {
        self.export.column_styles = styles.into_iter().collect();
        self
    }

    /// Write every number as text, to keep leading zeros or every digit of a long id.
    /// [`column_format`](Self::column_format) rules win over this.
    pub fn string_values(mut self) -> Self {
        self.export.string_values = true;
        self
    }

    /// How the columns with these names are written, whatever their values' types. These rules
    /// win over [`string_values`](Self::string_values).
    pub fn column_format<K: Into<String>>(
        mut self,
        formats: impl IntoIterator<Item = (K, ColumnFormat)>,
    ) -> Self {
        self.export.column_formats = formats
            .into_iter()
            .map(|(name, format)| (name.into(), format))
            .collect();
        self
    }

    /// Write text that starts with `=` as text. Without this, an XLSX export writes it as a
    /// formula, as the PHP package does, so a value a user typed could run as one.
    pub fn escape_formulas(mut self) -> Self {
        self.export.escape_formulas = true;
        self
    }

    /// Size each XLSX column to fit its widest value, between 0 and 60 characters. This is an
    /// estimate from the number of characters, as in the PHP package, not Excel's own fit.
    pub fn auto_size_columns(self) -> Self {
        self.auto_size_columns_between(0.0, 60.0)
            .unwrap_or_else(|_| unreachable!("0 to 60 is a valid range"))
    }

    /// Size each XLSX column to fit its widest value, between these widths in characters.
    ///
    /// # Errors
    ///
    /// Returns an error unless `0 <= min <= max` and `0 < max <= 255`, as Excel caps a column at
    /// 255 characters.
    pub fn auto_size_columns_between(mut self, min: f64, max: f64) -> laravel::Result<Self> {
        if !(max > 0.0 && max <= 255.0) {
            return Err(laravel::Error::msg(
                "the widest auto-sized column must be between 0 and 255",
            ));
        }
        if !(min >= 0.0 && min <= max) {
            return Err(laravel::Error::msg(
                "the narrowest auto-sized column must be between 0 and the widest",
            ));
        }
        self.export.auto_size = Some((min, max));
        Ok(self)
    }

    /// The width of XLSX columns, by position counted from 0, in characters. These win over
    /// [`auto_size_columns`](Self::auto_size_columns).
    pub fn column_widths(mut self, widths: impl IntoIterator<Item = (usize, f64)>) -> Self {
        self.export.column_widths = widths.into_iter().collect();
        self
    }

    /// Lay XLSX sheets out from right to left, for languages such as Arabic and Hebrew.
    pub fn right_to_left(mut self) -> Self {
        self.export.right_to_left = true;
        self
    }
}

/// A column: a number counted from 1, or a letter such as `"C"` or `"AA"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Column {
    /// A column number, counted from 1.
    Number(usize),
    /// A column letter.
    Letter(String),
}

impl Column {
    fn number(self) -> laravel::Result<usize> {
        match self {
            Self::Number(0) => Err(laravel::Error::msg("columns are counted from 1")),
            Self::Number(number) => Ok(number),
            Self::Letter(letter) => {
                let letter = letter.trim();
                if letter.is_empty()
                    || letter.len() > 3
                    || !letter.chars().all(|c| c.is_ascii_alphabetic())
                {
                    return Err(laravel::Error::msg(format!(
                        "{letter:?} isn't a column letter"
                    )));
                }
                Ok(letter.chars().fold(0, |number, c| {
                    number * 26 + usize::from(c.to_ascii_uppercase() as u8 - b'A' + 1)
                }))
            }
        }
    }
}

impl From<usize> for Column {
    fn from(number: usize) -> Self {
        Self::Number(number)
    }
}

impl From<&str> for Column {
    fn from(letter: &str) -> Self {
        Self::Letter(letter.to_owned())
    }
}

impl From<String> for Column {
    fn from(letter: String) -> Self {
        Self::Letter(letter)
    }
}

impl From<char> for Column {
    fn from(letter: char) -> Self {
        Self::Letter(letter.to_string())
    }
}
