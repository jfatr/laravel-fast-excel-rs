//! XLSX through `rust_xlsxwriter`, in constant-memory mode: each row is flushed to a temporary
//! file as soon as the next one starts.

use std::collections::HashMap;
use std::io::{Seek, Write};

use rust_xlsxwriter::{Color, Format, FormatAlign, FormatUnderline, Workbook};

use super::{Sink, display_width};
use crate::{Align, ExportOptions, Style, Value};

const DATETIME_FORMAT: &str = "yyyy-mm-dd hh:mm:ss";
const DATE_FORMAT: &str = "yyyy-mm-dd";
const DEFAULT_FONT_SIZE: f64 = 11.0;

/// The formats of one column.
struct Formats {
    plain: Option<Format>,
    datetime: Format,
    date: Format,
    font_scale: f64,
    wraps: bool,
}

impl Formats {
    fn new(style: Option<&Style>) -> Self {
        let base = style.cloned().unwrap_or_default();
        let with_number_format = |default: &str| {
            let mut date_style = base.clone();
            if date_style.number_format.is_none() {
                date_style.number_format = Some(default.to_owned());
            }
            to_format(&date_style)
        };
        let mut font_scale = if base.bold { 1.08 } else { 1.0 };
        if let Some(size) = base.font_size.filter(|size| *size > 0.0) {
            font_scale *= size / DEFAULT_FONT_SIZE;
        }
        Self {
            plain: style.map(to_format),
            datetime: with_number_format(DATETIME_FORMAT),
            date: with_number_format(DATE_FORMAT),
            font_scale,
            wraps: base.wrap_text,
        }
    }
}

fn to_format(style: &Style) -> Format {
    let mut format = Format::new();
    if style.bold {
        format = format.set_bold();
    }
    if style.italic {
        format = format.set_italic();
    }
    if style.underline {
        format = format.set_underline(FormatUnderline::Single);
    }
    if style.strikethrough {
        format = format.set_font_strikethrough();
    }
    if let Some(size) = style.font_size {
        format = format.set_font_size(size);
    }
    if let Some(name) = &style.font_name {
        format = format.set_font_name(name);
    }
    if let Some(color) = style.font_color {
        format = format.set_font_color(Color::RGB(color));
    }
    if let Some(color) = style.background_color {
        format = format.set_background_color(Color::RGB(color));
    }
    if style.wrap_text {
        format = format.set_text_wrap();
    }
    if let Some(align) = style.align {
        format = format.set_align(match align {
            Align::Left => FormatAlign::Left,
            Align::Center => FormatAlign::Center,
            Align::Right => FormatAlign::Right,
            Align::Justify => FormatAlign::Justify,
        });
    }
    if let Some(number_format) = &style.number_format {
        format = format.set_num_format(number_format);
    }
    format
}

pub(super) struct XlsxSink<'o> {
    workbook: Workbook,
    options: &'o ExportOptions,
    sheet: Option<usize>,
    sheets: usize,
    row: u32,
    header_formats: HashMap<u16, Formats>,
    row_formats: HashMap<u16, Formats>,
    widths: HashMap<u16, f64>,
}

fn column(index: usize) -> laravel::Result<u16> {
    u16::try_from(index)
        .ok()
        .filter(|column| *column < 16_384)
        .ok_or_else(|| laravel::Error::msg("an XLSX sheet holds at most 16,384 columns"))
}

impl<'o> XlsxSink<'o> {
    pub(super) fn new(options: &'o ExportOptions) -> Self {
        Self {
            workbook: Workbook::new(),
            options,
            sheet: None,
            sheets: 0,
            row: 0,
            header_formats: HashMap::new(),
            row_formats: HashMap::new(),
            widths: HashMap::new(),
        }
    }

    pub(super) fn finish<W: Write + Seek + Send>(mut self, out: &mut W) -> laravel::Result<()> {
        if self.sheets == 0 {
            self.begin_sheet(None)?;
            self.end_sheet()?;
        }
        self.workbook.save_to_writer(out)?;
        Ok(())
    }

    fn write(&mut self, values: &[Value], header: bool) -> laravel::Result<()> {
        let index = self
            .sheet
            .ok_or_else(|| laravel::Error::msg("a row was written outside a sheet"))?;
        let options = self.options;
        let (formats, line_style) = if header {
            (
                &mut self.header_formats,
                (options.header_style.as_ref(), &options.header_column_styles),
            )
        } else {
            (
                &mut self.row_formats,
                (options.rows_style.as_ref(), &options.column_styles),
            )
        };
        let worksheet = self.workbook.worksheet_from_index(index)?;
        let row = self.row;
        for (position, value) in values.iter().enumerate() {
            let col = column(position)?;
            let formats = formats.entry(col).or_insert_with(|| {
                let style = match (line_style.0, line_style.1.get(&position)) {
                    (Some(line), Some(column)) => Some(line.merged(column)),
                    (line, column) => column.or(line).cloned(),
                };
                Formats::new(style.as_ref())
            });
            match value {
                Value::Interval(interval) => {
                    let text = interval.to_string();
                    match &formats.plain {
                        Some(format) => worksheet
                            .write_string_with_format(row, col, &text, format)
                            .map(drop)?,
                        None => worksheet.write_string(row, col, &text).map(drop)?,
                    }
                }
                Value::Empty | Value::Null => {
                    if let Some(format) = &formats.plain {
                        worksheet.write_blank(row, col, format)?;
                    }
                }
                Value::Bool(value) => match &formats.plain {
                    Some(format) => worksheet
                        .write_boolean_with_format(row, col, *value, format)
                        .map(drop)?,
                    None => worksheet.write_boolean(row, col, *value).map(drop)?,
                },
                Value::Int(_) | Value::Float(_) => {
                    let number = value.as_f64().unwrap_or_default();
                    match &formats.plain {
                        Some(format) => worksheet
                            .write_number_with_format(row, col, number, format)
                            .map(drop)?,
                        None => worksheet.write_number(row, col, number).map(drop)?,
                    }
                }
                // A header name is always text.
                Value::String(text)
                    if !header
                        && !options.escape_formulas
                        && text.starts_with('=')
                        && text.len() > 1 =>
                {
                    match &formats.plain {
                        Some(format) => worksheet
                            .write_formula_with_format(row, col, text.as_str(), format)
                            .map(drop)?,
                        None => worksheet.write_formula(row, col, text.as_str()).map(drop)?,
                    }
                }
                Value::String(text) => match &formats.plain {
                    Some(format) => worksheet
                        .write_string_with_format(row, col, text, format)
                        .map(drop)?,
                    None => worksheet.write_string(row, col, text).map(drop)?,
                },
                Value::DateTime(date) => {
                    let format = if date.time() == laravel::time::civil::Time::midnight() {
                        &formats.date
                    } else {
                        &formats.datetime
                    };
                    worksheet.write_datetime_with_format(row, col, *date, format)?;
                }
            }
            if options.auto_size.is_some() && !formats.wraps {
                let width = display_width(value) * formats.font_scale;
                let widest = self.widths.entry(col).or_default();
                if width > *widest {
                    *widest = width;
                }
            }
        }
        self.row = self
            .row
            .checked_add(1)
            .filter(|row| *row <= 1_048_576)
            .ok_or_else(|| laravel::Error::msg("an XLSX sheet holds at most 1,048,576 rows"))?;
        Ok(())
    }
}

impl Sink for XlsxSink<'_> {
    fn begin_sheet(&mut self, name: Option<&str>) -> laravel::Result<()> {
        let worksheet = self.workbook.add_worksheet_with_constant_memory()?;
        if let Some(name) = name {
            worksheet.set_name(name)?;
        }
        if self.options.right_to_left {
            worksheet.set_right_to_left(true);
        }
        for (position, width) in &self.options.column_widths {
            worksheet.set_column_width(column(*position)?, *width)?;
        }
        self.sheet = Some(self.sheets);
        self.sheets += 1;
        self.row = 0;
        self.widths.clear();
        Ok(())
    }

    fn header(&mut self, names: &[String]) -> laravel::Result<()> {
        let values: Vec<Value> = names
            .iter()
            .map(|name| Value::String(name.clone()))
            .collect();
        self.write(&values, true)
    }

    fn row(&mut self, values: &[Value]) -> laravel::Result<()> {
        self.write(values, false)
    }

    fn placeholder(&mut self) -> laravel::Result<()> {
        let index = self
            .sheet
            .ok_or_else(|| laravel::Error::msg("a row was written outside a sheet"))?;
        self.workbook
            .worksheet_from_index(index)?
            .write_string(self.row, 0, " ")?;
        self.row += 1;
        Ok(())
    }

    fn end_sheet(&mut self) -> laravel::Result<()> {
        let Some((min, max)) = self.options.auto_size else {
            return Ok(());
        };
        let index = self
            .sheet
            .ok_or_else(|| laravel::Error::msg("a sheet was closed before it was opened"))?;
        let worksheet = self.workbook.worksheet_from_index(index)?;
        let mut widths: Vec<_> = self.widths.drain().collect();
        widths.sort_by_key(|(col, _)| *col);
        for (col, width) in widths {
            if width <= 0.0 || self.options.column_widths.contains_key(&usize::from(col)) {
                continue;
            }
            let width = ((width + 2.0).max(min).min(max) * 100.0).round() / 100.0;
            worksheet.set_column_width(col, width)?;
        }
        Ok(())
    }
}
