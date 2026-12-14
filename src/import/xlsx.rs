//! XLSX reading as `OpenSpout` does it: rows padded to the sheet's width, cells typed by their style.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use laravel::time::civil::{Date, DateTime};
use laravel::time::{Span, ToSpan};
use quick_xml::Reader;
use quick_xml::events::Event;
use zip::ZipArchive;

use super::php;
use super::read::RowSink;
use super::xml::{Element, expand, unescape, xml_error};
use crate::{Interval, Value};

const WORKBOOK_RELATIONSHIPS: &str = "xl/_rels/workbook.xml.rels";
const WORKBOOK: &str = "xl/workbook.xml";
const SHARED_STRINGS_TYPES: [&str; 2] = [
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings",
    "http://purl.oclc.org/ooxml/officeDocument/relationships/sharedStrings",
];
const STYLES_TYPES: [&str; 2] = [
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
    "http://purl.oclc.org/ooxml/officeDocument/relationships/styles",
];
const BUILT_IN_DATE_FORMATS: [(i64, &str); 12] = [
    (14, "m/d/yyyy"),
    (15, "d-mmm-yy"),
    (16, "d-mmm"),
    (17, "mmm-yy"),
    (18, "h:mm AM/PM"),
    (19, "h:mm:ss AM/PM"),
    (20, "h:mm"),
    (21, "h:mm:ss"),
    (22, "m/d/yyyy h:mm"),
    (45, "mm:ss"),
    (46, "[h]:mm:ss"),
    (47, "mm:ss.0"),
];
const DURATION_FORMATS: [&str; 12] = [
    "[h]",
    "[hh]",
    "[h]:mm",
    "[hh]:mm",
    "[h]:mm:ss",
    "[hh]:mm:ss",
    "[m]",
    "[mm]",
    "[m]:ss",
    "[mm]:ss",
    "[s]",
    "[ss]",
];
const SECONDS_IN_A_DAY: f64 = 86_400.0;

/// An open XLSX file: its sheets, shared strings and number formats.
pub(crate) struct XlsxBook {
    archive: ZipArchive<BufReader<File>>,
    sheets: Vec<SheetEntry>,
    shared_strings: Vec<String>,
    styles: Styles,
    uses_1904_dates: bool,
}

struct SheetEntry {
    name: String,
    path: String,
}

impl XlsxBook {
    /// Open the file and read what every sheet needs.
    pub(crate) fn open(path: &Path) -> laravel::Result<Self> {
        let file = File::open(path).map_err(|error| {
            laravel::Error::from(error).context(format!("couldn't open {}", path.display()))
        })?;
        let mut archive = ZipArchive::new(BufReader::new(file))?;
        let relationships = relationships(&mut archive)?;
        let by_type = |types: [&str; 2]| {
            types.iter().find_map(|kind| {
                relationships
                    .iter()
                    .rev()
                    .find(|relationship| relationship.kind == *kind)
                    .map(|relationship| in_xl_folder(&relationship.target))
            })
        };
        let shared_strings = match by_type(SHARED_STRINGS_TYPES) {
            Some(target) => shared_strings(&mut archive, &target)?,
            None => Vec::new(),
        };
        let styles = match by_type(STYLES_TYPES) {
            Some(target) => Styles::read(&mut archive, &target)?,
            None => Styles::default(),
        };
        let (sheets, uses_1904_dates) = sheets(&mut archive, &relationships)?;
        Ok(Self {
            archive,
            sheets,
            shared_strings,
            styles,
            uses_1904_dates,
        })
    }

    /// The names of the sheets, hidden ones included, in workbook order.
    pub(crate) fn sheet_names(&self) -> Vec<String> {
        self.sheets.iter().map(|sheet| sheet.name.clone()).collect()
    }

    /// Read the non-empty rows of the sheet at this position, numbered as `OpenSpout` counts them.
    pub(crate) fn for_each_row(
        &mut self,
        index: usize,
        sink: &mut RowSink<'_>,
    ) -> laravel::Result<()> {
        let path = self
            .sheets
            .get(index)
            .map(|sheet| sheet.path.clone())
            .ok_or_else(|| laravel::Error::msg(format!("the file has no sheet {}", index + 1)))?;
        let entry = self
            .archive
            .by_name(&path)
            .map_err(|_| laravel::Error::msg(format!("Could not open \"{path}\".")))?;
        let formatter = CellFormatter {
            shared_strings: &self.shared_strings,
            styles: &self.styles,
            uses_1904_dates: self.uses_1904_dates,
        };
        let mut reader = Reader::from_reader(BufReader::new(entry));
        let mut buffer = Vec::new();
        let mut expanded = Vec::new();
        let mut columns = 0;
        let mut row: Option<RowCells> = None;
        let mut last_column: Option<usize> = None;
        let mut read = 0;
        loop {
            buffer.clear();
            let event = reader.read_event_into(&mut buffer).map_err(xml_error)?;
            let (start, is_empty) = match event {
                Event::Start(start) => (start.into_owned(), false),
                Event::Empty(start) => (start.into_owned(), true),
                Event::End(end) => {
                    match end.local_name().as_ref() {
                        b"row" => {
                            if let Some(cells) = row.take()
                                && let Some(values) = cells.finish(columns)
                            {
                                read += 1;
                                if !sink(read, values)? {
                                    return Ok(());
                                }
                            }
                        }
                        b"worksheet" => return Ok(()),
                        _ => {}
                    }
                    continue;
                }
                Event::Eof => return Ok(()),
                _ => continue,
            };
            match start.local_name().as_ref() {
                b"dimension" => {
                    let head = Element::head(&start);
                    if let Some(last) = head.attribute("ref").and_then(dimension_end) {
                        columns = column_index(last)? + 1;
                    }
                }
                b"row" => {
                    let head = Element::head(&start);
                    let width = head
                        .attribute("spans")
                        .filter(|spans| !spans.is_empty())
                        .map_or(columns, |spans| {
                            usize::try_from(php::int(spans.split(':').nth(1).unwrap_or("")))
                                .unwrap_or(0)
                        });
                    last_column = None;
                    let cells = RowCells::filled(width);
                    if is_empty {
                        if let Some(values) = cells.finish(columns) {
                            read += 1;
                            if !sink(read, values)? {
                                return Ok(());
                            }
                        }
                    } else {
                        row = Some(cells);
                    }
                }
                b"c" => {
                    let cell = if is_empty {
                        Element::head(&start)
                    } else {
                        expand(&mut reader, &start, &mut expanded)?
                    };
                    let column = match cell.attribute("r") {
                        Some(reference) => column_index(reference)?,
                        None => last_column.map_or(0, |column| column + 1),
                    };
                    let value = formatter.format(&cell)?;
                    if let Some(cells) = row.as_mut() {
                        cells.set(column, value);
                    }
                    last_column = Some(column);
                }
                _ => {}
            }
        }
    }
}

/// A cell as `OpenSpout` holds it: its value, and whether it is an `EmptyCell`.
#[derive(Debug, Clone)]
struct ReadCell {
    value: Value,
    empty: bool,
}

impl ReadCell {
    fn empty() -> Self {
        Self {
            value: Value::Empty,
            empty: true,
        }
    }

    fn of(value: Value) -> Self {
        Self {
            value,
            empty: false,
        }
    }

    /// `OpenSpout`'s `Cell::fromValue()`, read as `FastExcel` reads it.
    fn from_value(value: Value) -> Self {
        match value {
            Value::String(text) if text.is_empty() => Self::empty(),
            Value::String(text) if text.starts_with('=') => Self::of(Value::Null),
            other => Self::of(other),
        }
    }
}

/// The cells of a row, by column, in the order `OpenSpout`'s array holds them.
struct RowCells {
    cells: Vec<(usize, ReadCell)>,
    ordered: bool,
}

impl RowCells {
    fn filled(width: usize) -> Self {
        Self {
            cells: (0..width)
                .map(|column| (column, ReadCell::empty()))
                .collect(),
            ordered: true,
        }
    }

    fn set(&mut self, column: usize, cell: ReadCell) {
        // A declared width preallocates slots in column order. Without a width,
        // ascending cells can be appended without searching the row.
        if let Some((index, slot)) = self.cells.get_mut(column)
            && *index == column
        {
            *slot = cell;
            return;
        }
        if self.ordered && self.cells.last().is_none_or(|(last, _)| *last < column) {
            self.cells.push((column, cell));
            return;
        }
        if let Some(slot) = self.cells.iter_mut().find(|(index, _)| *index == column) {
            slot.1 = cell;
        } else {
            self.ordered = false;
            self.cells.push((column, cell));
        }
    }

    /// The row's values, or `None` for an empty row, which `OpenSpout` skips.
    fn finish(mut self, columns: usize) -> Option<Vec<(usize, Value)>> {
        if self.cells.iter().all(|(_, cell)| cell.empty) {
            return None;
        }
        if columns == 0 {
            if !self.ordered {
                self.cells.sort_unstable_by_key(|(index, _)| *index);
            }
            // With no sheet dimension, fill gaps in ascending column order.
            let mut values = Vec::with_capacity(self.cells.len());
            for (column, cell) in self.cells {
                while values.len() < column {
                    values.push((values.len(), Value::Empty));
                }
                values.push((column, cell.value));
            }
            return Some(values);
        }
        Some(
            self.cells
                .into_iter()
                .map(|(column, cell)| (column, cell.value))
                .collect(),
        )
    }
}

struct Relationship {
    id: String,
    kind: String,
    target: String,
}

fn open_entry<'a>(
    archive: &'a mut ZipArchive<BufReader<File>>,
    path: &str,
) -> laravel::Result<zip::read::ZipFile<'a, BufReader<File>>> {
    archive
        .by_name(path.trim_start_matches('/'))
        .map_err(|_| laravel::Error::msg(format!("Could not open \"{path}\".")))
}

fn read_entry(archive: &mut ZipArchive<BufReader<File>>, path: &str) -> laravel::Result<String> {
    let mut text = String::new();
    open_entry(archive, path)?.read_to_string(&mut text)?;
    Ok(text)
}

fn relationships(archive: &mut ZipArchive<BufReader<File>>) -> laravel::Result<Vec<Relationship>> {
    let xml = read_entry(archive, WORKBOOK_RELATIONSHIPS)?;
    let mut reader = Reader::from_str(&xml);
    let mut found = Vec::new();
    loop {
        match reader.read_event().map_err(xml_error)? {
            Event::Start(start) | Event::Empty(start)
                if start.local_name().as_ref() == b"Relationship" =>
            {
                let head = Element::head(&start);
                found.push(Relationship {
                    id: head.attribute("Id").unwrap_or_default().to_owned(),
                    kind: head.attribute("Type").unwrap_or_default().to_owned(),
                    target: head.attribute("Target").unwrap_or_default().to_owned(),
                });
            }
            Event::Eof => return Ok(found),
            _ => {}
        }
    }
}

/// A workbook target under `xl/`, as `OpenSpout` completes it.
fn in_xl_folder(target: &str) -> String {
    if target.contains("xl/") {
        target.to_owned()
    } else {
        format!("xl/{target}")
    }
}

fn sheets(
    archive: &mut ZipArchive<BufReader<File>>,
    relationships: &[Relationship],
) -> laravel::Result<(Vec<SheetEntry>, bool)> {
    let Ok(xml) = read_entry(archive, WORKBOOK) else {
        return Ok((Vec::new(), false));
    };
    let mut reader = Reader::from_str(&xml);
    let mut sheets = Vec::new();
    let mut uses_1904_dates = false;
    loop {
        match reader.read_event().map_err(xml_error)? {
            Event::Start(start) | Event::Empty(start) => match start.local_name().as_ref() {
                b"workbookPr" => {
                    let head = Element::head(&start);
                    uses_1904_dates = head.attribute("date1904").is_some_and(|value| {
                        matches!(
                            php::trim(value).to_ascii_lowercase().as_str(),
                            "1" | "true" | "on" | "yes"
                        )
                    });
                }
                b"sheet" => {
                    let head = Element::head(&start);
                    let id = head
                        .attribute("r:id")
                        .or_else(|| head.attribute_local("id"))
                        .unwrap_or_default();
                    let path = relationships
                        .iter()
                        .find(|relationship| relationship.id == id)
                        .map_or_default(|relationship| {
                            if relationship.target.starts_with("/xl/") {
                                relationship.target.clone()
                            } else {
                                format!("/xl/{}", relationship.target)
                            }
                        });
                    sheets.push(SheetEntry {
                        name: unescape(head.attribute("name").unwrap_or_default()),
                        path: path.trim_start_matches('/').to_owned(),
                    });
                }
                _ => {}
            },
            Event::End(end) if end.local_name().as_ref() == b"sheets" => break,
            Event::Eof => break,
            _ => {}
        }
    }
    Ok((sheets, uses_1904_dates))
}

fn shared_strings(
    archive: &mut ZipArchive<BufReader<File>>,
    path: &str,
) -> laravel::Result<Vec<String>> {
    let entry = open_entry(archive, path)?;
    let mut reader = Reader::from_reader(BufReader::new(entry));
    let mut buffer = Vec::new();
    let mut expanded = Vec::new();
    let mut strings = Vec::new();
    loop {
        buffer.clear();
        match reader.read_event_into(&mut buffer).map_err(|error| {
            laravel::Error::msg(format!(
                "The sharedStrings.xml file is invalid and cannot be read. [{error}]"
            ))
        })? {
            Event::Start(start) if start.local_name().as_ref() == b"si" => {
                let start = start.into_owned();
                let item = expand(&mut reader, &start, &mut expanded)?;
                strings.push(shared_string(&item));
            }
            Event::Empty(start) if start.local_name().as_ref() == b"si" => {
                strings.push(String::new());
            }
            Event::Eof => return Ok(strings),
            _ => {}
        }
    }
}

/// The text of a shared string item: its own and its runs' text, trimmed unless preserved.
fn shared_string(item: &Element) -> String {
    let mut text = String::new();
    for (element, parent) in item.elements_with_parent() {
        if element.local != "t" || !(parent.local == "si" || parent.local == "r") {
            continue;
        }
        let value = element.text();
        if element.attribute("xml:space") == Some("preserve") {
            text.push_str(&value);
        } else {
            text.push_str(php::trim(&value));
        }
    }
    text
}

#[derive(Default)]
struct Styles {
    present: bool,
    custom_formats: HashMap<i64, String>,
    cell_formats: Vec<CellStyle>,
}

struct CellStyle {
    number_format: Option<i64>,
    apply_number_format: Option<bool>,
}

impl Styles {
    fn read(archive: &mut ZipArchive<BufReader<File>>, path: &str) -> laravel::Result<Self> {
        let mut styles = Self {
            present: true,
            ..Self::default()
        };
        let Ok(xml) = read_entry(archive, path) else {
            return Ok(styles);
        };
        let mut reader = Reader::from_str(&xml);
        let mut section = None;
        loop {
            match reader.read_event().map_err(xml_error)? {
                Event::Start(start) | Event::Empty(start) => {
                    let head = Element::head(&start);
                    match (section, head.local.as_str()) {
                        (None, "numFmts") if head.attribute("count") != Some("0") => {
                            section = Some("numFmts");
                        }
                        (None, "cellXfs") => section = Some("cellXfs"),
                        (Some("numFmts"), "numFmt") => {
                            if let Some(code) = head.attribute("formatCode") {
                                styles.custom_formats.insert(
                                    php::int(head.attribute("numFmtId").unwrap_or_default()),
                                    code.to_owned(),
                                );
                            }
                        }
                        (Some("cellXfs"), "xf") => styles.cell_formats.push(CellStyle {
                            number_format: head.attribute("numFmtId").map(php::int),
                            apply_number_format: head.attribute("applyNumberFormat").map(php::bool),
                        }),
                        _ => {}
                    }
                }
                Event::End(end) => {
                    if matches!(
                        (section, end.local_name().as_ref()),
                        (Some("numFmts"), b"numFmts") | (Some("cellXfs"), b"cellXfs")
                    ) {
                        section = None;
                    }
                }
                Event::Eof => return Ok(styles),
                _ => {}
            }
        }
    }

    fn style(&self, id: i64) -> Option<&CellStyle> {
        usize::try_from(id)
            .ok()
            .and_then(|index| self.cell_formats.get(index))
    }

    fn number_format_code(&self, id: i64) -> String {
        if !self.present {
            return String::new();
        }
        let Some(number_format) = self.style(id).and_then(|style| style.number_format) else {
            return String::new();
        };
        built_in_date_format(number_format)
            .map(str::to_owned)
            .or_else(|| self.custom_formats.get(&number_format).cloned())
            .unwrap_or_default()
    }

    fn formats_as_date(&self, id: i64) -> bool {
        if !self.present || id == 0 {
            return false;
        }
        let Some(style) = self.style(id) else {
            return false;
        };
        let Some(number_format) = style.number_format else {
            return false;
        };
        if style.apply_number_format == Some(false) {
            return false;
        }
        built_in_date_format(number_format).is_some()
            || self
                .custom_formats
                .get(&number_format)
                .is_some_and(|code| is_custom_date_format(code))
    }
}

fn built_in_date_format(id: i64) -> Option<&'static str> {
    BUILT_IN_DATE_FORMATS
        .iter()
        .find(|(format_id, _)| *format_id == id)
        .map(|(_, code)| *code)
}

/// `OpenSpout`'s custom date check: a date letter outside brackets, quotes and escapes.
fn is_custom_date_format(code: &str) -> bool {
    if code.eq_ignore_ascii_case("General") || code == "0.00E+00" {
        return false;
    }
    let stripped = without_quoted(&without_bracketed(code));
    ["e", "yy", "m", "d", "h", "s"].iter().any(|letter| {
        let lowered = stripped.to_ascii_lowercase();
        lowered
            .match_indices(letter)
            .any(|(position, _)| position == 0 || stripped.as_bytes()[position - 1] != b'\\')
    })
}

/// The code without `[...]` sections whose brackets are not escaped.
fn without_bracketed(code: &str) -> String {
    let bytes = code.as_bytes();
    let mut kept = Vec::with_capacity(bytes.len());
    let mut position = 0;
    while position < bytes.len() {
        let opens = bytes[position] == b'[' && (position == 0 || bytes[position - 1] != b'\\');
        if opens
            && let Some(close) = (position + 2..bytes.len()).find(|end| {
                bytes[*end] == b']'
                    && bytes[*end - 1] != b'\\'
                    && !bytes[position + 1..*end].contains(&b'\n')
            })
        {
            position = close + 1;
            continue;
        }
        kept.push(bytes[position]);
        position += 1;
    }
    String::from_utf8_lossy(&kept).into_owned()
}

/// The code without `"..."` sections holding at least one character.
fn without_quoted(code: &str) -> String {
    let mut kept = String::with_capacity(code.len());
    let mut rest = code;
    while let Some(open) = rest.find('"') {
        match rest[open + 1..].find('"') {
            Some(length) if length > 0 => {
                kept.push_str(&rest[..open]);
                rest = &rest[open + length + 2..];
            }
            _ => {
                kept.push_str(&rest[..=open]);
                rest = &rest[open + 1..];
            }
        }
    }
    kept.push_str(rest);
    kept
}

/// The last cell of a dimension such as `A1:M13`, when it names a range.
fn dimension_end(reference: &str) -> Option<&str> {
    let bytes = reference.as_bytes();
    for (colon, _) in reference.match_indices(':') {
        let mut start = colon;
        while start > 0 && bytes[start - 1].is_ascii_digit() {
            start -= 1;
        }
        let digits = colon - start;
        let letters_end = start;
        while start > 0 && bytes[start - 1].is_ascii_uppercase() {
            start -= 1;
        }
        if digits == 0 || letters_end == start {
            continue;
        }
        let mut end = colon + 1;
        while end < bytes.len() && bytes[end].is_ascii_uppercase() {
            end += 1;
        }
        let letters = end - colon - 1;
        let digits_start = end;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        if letters > 0 && end > digits_start {
            return Some(&reference[colon + 1..end]);
        }
    }
    None
}

/// The 0-based column of a cell reference such as `AB12`.
fn column_index(reference: &str) -> laravel::Result<usize> {
    let letters: Vec<u8> = reference
        .bytes()
        .take_while(u8::is_ascii_uppercase)
        .collect();
    let digits = &reference[letters.len()..];
    if letters.is_empty()
        || letters.len() > 3
        || digits.is_empty()
        || !digits.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(laravel::Error::msg(
            "Cannot get column index from an invalid cell index.",
        ));
    }
    let value = |letter: u8| usize::from(letter - b'A');
    Ok(match letters.as_slice() {
        [first] => value(*first),
        [first, second] => (value(*first) + 1) * 26 + value(*second),
        [first, second, third] => {
            (value(*first) + 1) * 676 + (value(*second) + 1) * 26 + value(*third)
        }
        _ => 0,
    })
}

struct CellFormatter<'b> {
    shared_strings: &'b [String],
    styles: &'b Styles,
    uses_1904_dates: bool,
}

enum Raw {
    Value(Value),
    Error,
}

impl CellFormatter<'_> {
    /// `OpenSpout`'s `extractAndFormatNodeValue()`.
    fn format(&self, node: &Element) -> laravel::Result<ReadCell> {
        let kind = match node.attribute("t") {
            None | Some("") => "n",
            Some(kind) => kind,
        };
        let value = node.descendants("v").first().map_or_default(|v| v.text());
        if !node.descendants("f").is_empty() {
            return Ok(match self.raw(kind, node, &value)? {
                Raw::Value(computed) => ReadCell::of(computed),
                Raw::Error => ReadCell::of(Value::Null),
            });
        }
        if value.is_empty() && kind != "inlineStr" {
            return Ok(ReadCell::empty());
        }
        Ok(match self.raw(kind, node, &value)? {
            Raw::Value(raw) => ReadCell::from_value(raw),
            Raw::Error => ReadCell::of(Value::Null),
        })
    }

    fn raw(&self, kind: &str, node: &Element, value: &str) -> laravel::Result<Raw> {
        Ok(Raw::Value(match kind {
            "inlineStr" => Value::String(
                node.descendants("t")
                    .iter()
                    .map(|text| unescape(&text.text()))
                    .collect(),
            ),
            "s" => {
                let index = php::int(value);
                let text = usize::try_from(index)
                    .ok()
                    .and_then(|index| self.shared_strings.get(index))
                    .ok_or_else(|| {
                        laravel::Error::msg(format!("Shared string not found for index: {index}"))
                    })?;
                Value::String(unescape(text))
            }
            "str" => Value::String(unescape(php::trim(value))),
            "b" => Value::Bool(php::bool(value)),
            "n" => self.numeric(value, php::int(node.attribute("s").unwrap_or_default()))?,
            "d" => match iso_date(value) {
                Some(date) => Value::DateTime(date),
                None => return Ok(Raw::Error),
            },
            _ => return Ok(Raw::Error),
        }))
    }

    /// `OpenSpout`'s `formatNumericCellValue()`.
    fn numeric(&self, value: &str, style: i64) -> laravel::Result<Value> {
        if DURATION_FORMATS.contains(&self.styles.number_format_code(style).as_str()) {
            return Ok(Value::Interval(interval_from_days(php::float(value))));
        }
        if self.styles.formats_as_date(style) {
            return self.timestamp(php::float(value)).map(Value::DateTime);
        }
        Ok(php_number(value))
    }

    /// `OpenSpout`'s `formatExcelTimestampValue()`: days and seconds after the workbook's base date.
    #[allow(clippy::cast_possible_truncation)]
    fn timestamp(&self, serial: f64) -> laravel::Result<DateTime> {
        let valid = if self.uses_1904_dates {
            (-695_055.0..=2_957_003.999_988_4).contains(&serial)
        } else {
            (-693_593.0..=2_958_465.999_988_4).contains(&serial)
        };
        if !valid {
            return Err(laravel::Error::msg(format!(
                "invalid date value: {}",
                php::float_to_string(serial)
            )));
        }
        let base = if self.uses_1904_dates {
            Date::constant(1904, 1, 1)
        } else {
            Date::constant(1899, 12, 30)
        };
        let days = serial.trunc() as i64;
        let seconds = ((serial % 1.0) * SECONDS_IN_A_DAY).round() as i64;
        base.at(0, 0, 0, 0)
            .checked_add(days.days())
            .and_then(|moment| moment.checked_add(Span::new().seconds(seconds)))
            .map_err(|error| laravel::Error::msg(format!("invalid date value: {error}")))
    }
}

/// PHP's typing of a numeric cell: an int when the number has no fraction, else a float.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::float_cmp
)]
fn php_number(value: &str) -> Value {
    const MAX: &str = "9223372036854775807";
    const MIN: &str = "-9223372036854775808";
    let in_range = match php::numeric(value) {
        Some(php::Number::Int(integer)) => integer < i64::MAX && integer > i64::MIN,
        Some(php::Number::Float(float)) => float < i64::MAX as f64 && float > i64::MIN as f64,
        None => value < MAX && value > MIN,
    };
    let float = php::float(value);
    if !in_range {
        return Value::Float(float);
    }
    let integer = php::int(value);
    if integer as f64 == float {
        Value::Int(integer)
    } else {
        Value::Float(float)
    }
}

/// `OpenSpout`'s `createDateIntervalFromHours()` for a number of days.
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn interval_from_days(days: f64) -> Interval {
    let mut time = days.abs() * 24.0;
    let mut hours = time.floor();
    time = (time - hours) * 60.0;
    let mut minutes = time.floor() as i64;
    time = (time - minutes as f64) * 60.0;
    let mut seconds = time.round() as i64;
    if seconds == 60 {
        seconds = 0;
        minutes += 1;
    }
    if minutes == 60 {
        minutes = 0;
        hours += 1.0;
    }
    Interval {
        hours: hours as i64,
        minutes,
        seconds,
        invert: days < 0.0,
    }
}

fn iso_date(text: &str) -> Option<DateTime> {
    text.parse::<DateTime>()
        .ok()
        .or_else(|| text.parse::<Date>().ok().map(|date| date.at(0, 0, 0, 0)))
}
