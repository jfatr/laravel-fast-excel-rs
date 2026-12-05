//! Raw rows out of a file: their 1-based position and their cells from column A.

use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;

use calamine::{Data, DataRef, ExcelDateTime, Ods, Reader, Sheets, Xls, Xlsb, Xlsx};
use laravel::time::civil::{Date, DateTime};

use crate::{CsvOptions, SheetSelector, Value};

type FileReader = BufReader<File>;

/// A file format that can be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Xlsx,
    Xlsb,
    Xls,
    Ods,
    Csv,
}

/// The format of a file: from its extension when it has a known one, else from its content.
pub(crate) fn detect(path: &Path, hint: Option<&str>) -> laravel::Result<Kind> {
    let by_name = hint.and_then(|extension| match extension.to_ascii_lowercase().as_str() {
        "xlsx" | "xlsm" | "xltx" | "xltm" | "xlam" => Some(Kind::Xlsx),
        "xlsb" => Some(Kind::Xlsb),
        "xls" | "xla" => Some(Kind::Xls),
        "ods" => Some(Kind::Ods),
        "csv" | "tsv" | "txt" => Some(Kind::Csv),
        _ => None,
    });
    if let Some(kind) = by_name {
        return Ok(kind);
    }
    let mut signature = [0; 4];
    let mut file = open(path)?;
    let read = file.read(&mut signature)?;
    match &signature[..read] {
        b"PK\x03\x04" => sniff_zip(path),
        [0xD0, 0xCF, 0x11, 0xE0] => Ok(Kind::Xls),
        _ => Ok(Kind::Csv),
    }
}

/// An XLSX, XLSB and ODS file are all zip archives: tell them apart by their entries.
fn sniff_zip(path: &Path) -> laravel::Result<Kind> {
    let mut archive = zip::ZipArchive::new(open(path)?)?;
    if let Ok(mut mimetype) = archive.by_name("mimetype") {
        let mut text = String::new();
        let _ = mimetype.by_ref().take(256).read_to_string(&mut text);
        if text.contains("opendocument.spreadsheet") {
            return Ok(Kind::Ods);
        }
    }
    if archive.by_name("xl/workbook.bin").is_ok() {
        return Ok(Kind::Xlsb);
    }
    Ok(Kind::Xlsx)
}

fn open(path: &Path) -> laravel::Result<File> {
    File::open(path).map_err(|error| {
        laravel::Error::from(error).context(format!("couldn't open {}", path.display()))
    })
}

pub(crate) enum Workbook {
    Xlsx(Box<Xlsx<FileReader>>, Vec<String>),
    Other(Box<Sheets<FileReader>>, Vec<String>),
    Csv(Box<dyn BufRead + Send>, CsvOptions, Vec<String>),
}

/// Receives each raw row; returns `false` to stop reading.
pub(crate) type RowSink<'s> = dyn FnMut(usize, Vec<Value>) -> laravel::Result<bool> + 's;

impl Workbook {
    pub(crate) fn open(path: &Path, kind: Kind, csv: &CsvOptions) -> laravel::Result<Self> {
        let reader = || -> laravel::Result<FileReader> { Ok(BufReader::new(open(path)?)) };
        Ok(match kind {
            Kind::Xlsx => {
                let workbook = Xlsx::new(reader()?)?;
                let names = workbook.sheet_names();
                Self::Xlsx(Box::new(workbook), names)
            }
            Kind::Xlsb => Self::other(Sheets::Xlsb(Xlsb::new(reader()?)?)),
            Kind::Xls => Self::other(Sheets::Xls(Xls::new(reader()?)?)),
            Kind::Ods => Self::other(Sheets::Ods(Ods::new(reader()?)?)),
            Kind::Csv => Self::Csv(
                csv_reader(path, csv)?,
                csv.clone(),
                vec!["Sheet1".to_owned()],
            ),
        })
    }

    fn other(sheets: Sheets<FileReader>) -> Self {
        let names = sheets.sheet_names();
        Self::Other(Box::new(sheets), names)
    }

    pub(crate) fn sheet_names(&self) -> &[String] {
        match self {
            Self::Xlsx(_, names) | Self::Other(_, names) | Self::Csv(_, _, names) => names,
        }
    }

    /// The position of the selected sheet, counted from 0.
    pub(crate) fn find(&self, selector: &SheetSelector) -> laravel::Result<usize> {
        let names = self.sheet_names();
        match selector {
            SheetSelector::Index(number) => number
                .checked_sub(1)
                .filter(|index| *index < names.len())
                .ok_or_else(|| {
                    laravel::Error::msg(format!(
                        "the file has no sheet {number}: its sheets are counted from 1 and it has {}",
                        names.len()
                    ))
                }),
            SheetSelector::Name(name) => names
                .iter()
                .position(|candidate| candidate == name)
                .ok_or_else(|| laravel::Error::msg(format!("the file has no sheet named {name:?}"))),
        }
    }

    /// Read the rows of the sheet at this position, skipping empty rows.
    pub(crate) fn for_each_row(
        &mut self,
        index: usize,
        sink: &mut RowSink<'_>,
    ) -> laravel::Result<()> {
        let name =
            self.sheet_names().get(index).cloned().ok_or_else(|| {
                laravel::Error::msg(format!("the file has no sheet {}", index + 1))
            })?;
        match self {
            Self::Xlsx(workbook, _) => stream_xlsx(workbook, &name, sink),
            Self::Other(workbook, _) => {
                let range = workbook.worksheet_range(&name)?;
                let Some((first_row, first_column)) = range.start() else {
                    return Ok(());
                };
                for (offset, cells) in range.rows().enumerate() {
                    let mut row = vec![Value::Empty; first_column as usize];
                    row.extend(cells.iter().map(from_data));
                    trim_end(&mut row);
                    if row.is_empty() {
                        continue;
                    }
                    if !sink(first_row as usize + offset + 1, row)? {
                        break;
                    }
                }
                Ok(())
            }
            Self::Csv(reader, options, _) => {
                let mut csv = csv::ReaderBuilder::new()
                    .has_headers(false)
                    .flexible(true)
                    .delimiter(options.delimiter)
                    .quote(options.enclosure)
                    .from_reader(reader);
                let mut record = csv::StringRecord::new();
                let mut number = 0;
                while csv.read_record(&mut record)? {
                    number += 1;
                    if record.iter().all(str::is_empty) {
                        continue;
                    }
                    let row = record
                        .iter()
                        .map(|field| Value::String(field.to_owned()))
                        .collect();
                    if !sink(number, row)? {
                        break;
                    }
                }
                Ok(())
            }
        }
    }
}

/// Stream an XLSX sheet cell by cell, one row at a time.
fn stream_xlsx(
    workbook: &mut Xlsx<FileReader>,
    name: &str,
    sink: &mut RowSink<'_>,
) -> laravel::Result<()> {
    let mut cells = workbook.worksheet_cells_reader(name)?;
    let mut current: Option<(u32, Vec<Value>)> = None;
    while let Some(cell) = cells.next_cell()? {
        let (row, column) = cell.get_position();
        // A new row ends the one before, even on an empty cell: so a row limit reads one cell
        // past the last requested row, and no more.
        if current.as_ref().is_some_and(|(number, _)| *number != row) {
            let (number, values) = current.take().unwrap_or_default();
            if !sink(number as usize + 1, values)? {
                return Ok(());
            }
        }
        let value = from_data_ref(cell.get_value());
        if value.is_empty() {
            continue;
        }
        let (_, values) = current.get_or_insert_with(|| (row, Vec::new()));
        let column = column as usize;
        if values.len() <= column {
            values.resize(column + 1, Value::Empty);
        }
        values[column] = value;
    }
    if let Some((number, values)) = current {
        sink(number as usize + 1, values)?;
    }
    Ok(())
}

fn trim_end(row: &mut Vec<Value>) {
    while row.last().is_some_and(Value::is_empty) {
        row.pop();
    }
}

/// A CSV file as UTF-8 text without its byte order mark.
fn csv_reader(path: &Path, options: &CsvOptions) -> laravel::Result<Box<dyn BufRead + Send>> {
    if options.encoding == encoding_rs::UTF_8 {
        let mut reader = BufReader::new(open(path)?);
        if reader.fill_buf()?.starts_with(b"\xEF\xBB\xBF") {
            reader.consume(3);
        }
        return Ok(Box::new(reader));
    }
    Ok(Box::new(BufReader::new(DecodingReader {
        inner: open(path)?,
        decoder: options.encoding.new_decoder_with_bom_removal(),
        output: Vec::new(),
        position: 0,
        done: false,
    })))
}

/// Decodes a file in another encoding to UTF-8 as it's read, a chunk at a time.
struct DecodingReader<R> {
    inner: R,
    decoder: encoding_rs::Decoder,
    output: Vec<u8>,
    position: usize,
    done: bool,
}

impl<R: Read> Read for DecodingReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if self.position < self.output.len() {
                let available = &self.output[self.position..];
                let count = available.len().min(buffer.len());
                buffer[..count].copy_from_slice(&available[..count]);
                self.position += count;
                return Ok(count);
            }
            if self.done {
                return Ok(0);
            }
            let mut chunk = [0; 8192];
            let read = self.inner.read(&mut chunk)?;
            let last = read == 0;
            // Room for the worst case, so the decoder always takes the whole chunk.
            let room = self
                .decoder
                .max_utf8_buffer_length(read)
                .ok_or_else(|| std::io::Error::other("a CSV chunk is too large to decode"))?;
            self.output.clear();
            self.output.resize(room, 0);
            self.position = 0;
            let (_, _, written, _) =
                self.decoder
                    .decode_to_utf8(&chunk[..read], &mut self.output, last);
            self.output.truncate(written);
            self.done = last;
        }
    }
}

/// A whole number stored as a float, such as every number in an XLSX file, reads as an integer,
/// as the PHP package reads it.
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() < 9_007_199_254_740_992.0 {
        Value::Int(value as i64)
    } else {
        Value::Float(value)
    }
}

fn excel_date(date: &ExcelDateTime) -> Value {
    if !date.is_datetime() {
        return number(date.as_f64());
    }
    let (year, month, day, hour, minute, second, milli) = date.to_ymd_hms_milli();
    let parts = (
        i16::try_from(year),
        i8::try_from(month),
        i8::try_from(day),
        i8::try_from(hour),
        i8::try_from(minute),
        i8::try_from(second),
    );
    if let (Ok(year), Ok(month), Ok(day), Ok(hour), Ok(minute), Ok(second)) = parts
        && let Ok(date) = DateTime::new(
            year,
            month,
            day,
            hour,
            minute,
            second,
            i32::from(milli) * 1_000_000,
        )
    {
        return Value::DateTime(date);
    }
    number(date.as_f64())
}

fn iso_date(text: &str) -> Value {
    if let Ok(date) = text.parse::<DateTime>() {
        return Value::DateTime(date);
    }
    if let Ok(date) = text.parse::<Date>() {
        return Value::from(date);
    }
    Value::String(text.to_owned())
}

fn from_data(data: &Data) -> Value {
    match data {
        Data::Empty => Value::Empty,
        Data::Int(value) => Value::Int(*value),
        Data::Float(value) => number(*value),
        Data::String(value) => Value::String(value.clone()),
        Data::Bool(value) => Value::Bool(*value),
        Data::DateTime(serial) => excel_date(serial),
        Data::DateTimeIso(text) => iso_date(text),
        Data::DurationIso(text) => Value::String(text.clone()),
        Data::Error(error) => Value::String(error.to_string()),
    }
}

fn from_data_ref(data: &DataRef<'_>) -> Value {
    match data {
        DataRef::Empty => Value::Empty,
        DataRef::Int(value) => Value::Int(*value),
        DataRef::Float(value) => number(*value),
        DataRef::String(value) => Value::String(value.clone()),
        DataRef::SharedString(value) => Value::String((*value).to_owned()),
        DataRef::Bool(value) => Value::Bool(*value),
        DataRef::DateTime(serial) => excel_date(serial),
        DataRef::DateTimeIso(text) => iso_date(text),
        DataRef::DurationIso(text) => Value::String(text.clone()),
        DataRef::Error(error) => Value::String(error.to_string()),
    }
}
