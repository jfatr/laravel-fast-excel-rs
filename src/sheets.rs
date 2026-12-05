//! Several sheets in one workbook.

use std::fmt;

use crate::{Row, Rows};

/// The sheets of a workbook to export, in order.
///
/// ```no_run
/// use laravel_fast_excel::{FastExcel, Row, SheetCollection};
///
/// # fn main() -> laravel::Result<()> {
/// let sheets = SheetCollection::new()
///     .sheet("Users", [Row::new().with("name", "Ada")])
///     .sheet("Teams", [Row::new().with("name", "Engines")]);
///
/// FastExcel::sheets(sheets).export("report.xlsx")?;
/// # Ok(())
/// # }
/// ```
#[derive(Default)]
#[must_use]
pub struct SheetCollection<'a> {
    pub(crate) sheets: Vec<(Option<String>, Rows<'a>)>,
}

impl<'a> SheetCollection<'a> {
    /// No sheets yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a sheet with this name and these rows.
    pub fn sheet<I>(self, name: impl Into<String>, rows: I) -> Self
    where
        I: IntoIterator<Item = Row> + 'a,
        I::IntoIter: 'a,
    {
        self.push(Some(name.into()), Box::new(rows.into_iter().map(Ok)))
    }

    /// Add a sheet with this name, one row for each item, as [`FastExcel::data`](crate::FastExcel::data)
    /// reads items.
    pub fn sheet_data<I>(self, name: impl Into<String>, items: I) -> Self
    where
        I: IntoIterator + 'a,
        I::IntoIter: 'a,
        I::Item: serde::Serialize,
    {
        self.push(
            Some(name.into()),
            Box::new(items.into_iter().map(|item| Row::from_serialize(&item))),
        )
    }

    /// Add a sheet whose rows may fail, with this name.
    pub fn try_sheet<I>(self, name: impl Into<String>, rows: I) -> Self
    where
        I: IntoIterator<Item = laravel::Result<Row>> + 'a,
        I::IntoIter: 'a,
    {
        self.push(Some(name.into()), Box::new(rows.into_iter()))
    }

    /// Add a sheet and let the file format name it: `Sheet1`, `Sheet2`, and so on.
    pub fn unnamed_sheet<I>(self, rows: I) -> Self
    where
        I: IntoIterator<Item = Row> + 'a,
        I::IntoIter: 'a,
    {
        self.push(None, Box::new(rows.into_iter().map(Ok)))
    }

    /// The number of sheets.
    #[must_use]
    pub fn len(&self) -> usize {
        self.sheets.len()
    }

    /// Whether there are no sheets.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sheets.is_empty()
    }

    fn push(mut self, name: Option<String>, rows: Rows<'a>) -> Self {
        self.sheets.push((name, rows));
        self
    }
}

impl fmt::Debug for SheetCollection<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.sheets.iter().map(|(name, _)| name))
            .finish()
    }
}

/// One imported sheet: its name and its rows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sheet {
    /// The sheet's name. A CSV file has one sheet, named after the file.
    pub name: String,
    /// The sheet's rows.
    pub rows: Vec<Row>,
}

/// Export imported sheets again, under the same names.
impl From<Vec<Sheet>> for SheetCollection<'static> {
    fn from(sheets: Vec<Sheet>) -> Self {
        sheets.into_iter().fold(Self::new(), |collection, sheet| {
            collection.sheet(sheet.name, sheet.rows)
        })
    }
}
