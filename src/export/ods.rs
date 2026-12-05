//! ODS, written as each row arrives: `content.xml` stays open in the zip archive while the rows
//! stream into it.

use std::fmt::Write as _;
use std::io::{Seek, Write};

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::Sink;
use crate::Value;

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.2"><manifest:file-entry manifest:full-path="/" manifest:version="1.2" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/><manifest:file-entry manifest:full-path="styles.xml" manifest:media-type="text/xml"/></manifest:manifest>"#;

const CONTENT_START: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.2"><office:body><office:spreadsheet>"#;

const CONTENT_END: &str = "</office:spreadsheet></office:body></office:document-content>";

const STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-styles xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" office:version="1.2"/>"#;

pub(super) struct OdsSink<W: Write + Seek> {
    zip: ZipWriter<W>,
    sheets: usize,
    /// The names written so far, lowercased: spreadsheet apps compare sheet names that way.
    names: std::collections::HashSet<String>,
    rows: usize,
    buffer: String,
}

impl<W: Write + Seek> OdsSink<W> {
    pub(super) fn new(out: W) -> laravel::Result<Self> {
        let mut zip = ZipWriter::new(out);
        // The `mimetype` entry comes first and uncompressed, so tools can recognize the file.
        zip.start_file(
            "mimetype",
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
        )?;
        zip.write_all(b"application/vnd.oasis.opendocument.spreadsheet")?;
        let deflated =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("META-INF/manifest.xml", deflated)?;
        zip.write_all(MANIFEST.as_bytes())?;
        zip.start_file("styles.xml", deflated)?;
        zip.write_all(STYLES.as_bytes())?;
        zip.start_file("content.xml", deflated.large_file(true))?;
        zip.write_all(CONTENT_START.as_bytes())?;
        Ok(Self {
            zip,
            sheets: 0,
            names: std::collections::HashSet::new(),
            rows: 0,
            buffer: String::new(),
        })
    }

    pub(super) fn finish(mut self) -> laravel::Result<()> {
        if self.sheets == 0 {
            self.begin_sheet(None)?;
            self.end_sheet()?;
        }
        self.zip.write_all(CONTENT_END.as_bytes())?;
        self.zip.finish()?;
        Ok(())
    }

    fn write_row(&mut self, values: impl Iterator<Item = Value>) -> laravel::Result<()> {
        let buffer = &mut self.buffer;
        buffer.clear();
        buffer.push_str("<table:table-row>");
        for value in values {
            match &value {
                Value::Empty | Value::Null => buffer.push_str("<table:table-cell/>"),
                Value::Interval(interval) => {
                    let _ = write!(
                        buffer,
                        r#"<table:table-cell office:value-type="string"><text:p>{interval}</text:p></table:table-cell>"#,
                    );
                }
                Value::Bool(flag) => {
                    let _ = write!(
                        buffer,
                        r#"<table:table-cell office:value-type="boolean" office:boolean-value="{flag}"><text:p>{}</text:p></table:table-cell>"#,
                        if *flag { "TRUE" } else { "FALSE" }
                    );
                }
                Value::Int(_) | Value::Float(_) => {
                    let _ = write!(
                        buffer,
                        r#"<table:table-cell office:value-type="float" office:value="{value}"><text:p>{value}</text:p></table:table-cell>"#,
                    );
                }
                Value::DateTime(date) => {
                    let _ = write!(
                        buffer,
                        r#"<table:table-cell office:value-type="date" office:date-value="{}"><text:p>{value}</text:p></table:table-cell>"#,
                        date.strftime("%Y-%m-%dT%H:%M:%S%.f"),
                    );
                }
                Value::String(text) => {
                    buffer.push_str(r#"<table:table-cell office:value-type="string">"#);
                    push_paragraphs(buffer, text);
                    buffer.push_str("</table:table-cell>");
                }
            }
        }
        buffer.push_str("</table:table-row>");
        self.zip.write_all(self.buffer.as_bytes())?;
        self.rows += 1;
        Ok(())
    }
}

/// Text as ODF paragraphs: one per line, with runs of spaces and tabs kept, since ODF
/// collapses plain whitespace.
fn push_paragraphs(buffer: &mut String, text: &str) {
    for line in text.split('\n') {
        buffer.push_str("<text:p>");
        let mut spaces = 0;
        for c in line.trim_end_matches('\r').chars() {
            if c == ' ' {
                spaces += 1;
                continue;
            }
            flush_spaces(buffer, &mut spaces);
            match c {
                '\t' => buffer.push_str("<text:tab/>"),
                '&' => buffer.push_str("&amp;"),
                '<' => buffer.push_str("&lt;"),
                '>' => buffer.push_str("&gt;"),
                c if is_xml_char(c) => buffer.push(c),
                _ => {}
            }
        }
        flush_spaces(buffer, &mut spaces);
        buffer.push_str("</text:p>");
    }
}

/// One space as itself, and the rest of a run as `<text:s>`, which ODF keeps.
fn flush_spaces(buffer: &mut String, spaces: &mut usize) {
    match *spaces {
        0 => {}
        1 => buffer.push(' '),
        n => {
            let _ = write!(buffer, r#" <text:s text:c="{}"/>"#, n - 1);
        }
    }
    *spaces = 0;
}

/// Whether XML 1.0 allows the character.
fn is_xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..)
}

/// A sheet name without the characters a table name attribute can't hold: tabs, line breaks
/// and characters XML 1.0 forbids.
fn clean_sheet_name(name: &str) -> String {
    name.chars()
        .filter(|c| is_xml_char(*c) && !matches!(c, '\t' | '\n' | '\r'))
        .collect()
}

fn escape_attribute(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            c if is_xml_char(c) && !matches!(c, '\t' | '\n' | '\r') => escaped.push(c),
            _ => {}
        }
    }
    escaped
}

impl<W: Write + Seek> Sink for OdsSink<W> {
    fn begin_sheet(&mut self, name: Option<&str>) -> laravel::Result<()> {
        self.sheets += 1;
        self.rows = 0;
        let name = if let Some(raw) = name {
            // Check the name as it will be written, so two names that differ only in characters
            // the file can't hold don't end up the same.
            let name = clean_sheet_name(raw);
            if name.is_empty() {
                return Err(laravel::Error::msg(format!(
                    "the sheet name {raw:?} has no character an ODS file can hold"
                )));
            }
            if !self.names.insert(name.to_lowercase()) {
                return Err(laravel::Error::msg(format!(
                    "two sheets are named {name:?}: sheet names must be unique"
                )));
            }
            name
        } else {
            let mut number = self.sheets;
            loop {
                let candidate = format!("Sheet{number}");
                if self.names.insert(candidate.to_lowercase()) {
                    break candidate;
                }
                number += 1;
            }
        };
        let name = escape_attribute(&name);
        write!(self.zip, r#"<table:table table:name="{name}">"#)?;
        Ok(())
    }

    fn header(&mut self, names: &[String]) -> laravel::Result<()> {
        self.write_row(names.iter().map(|name| Value::String(name.clone())))
    }

    fn row(&mut self, values: &[Value]) -> laravel::Result<()> {
        self.write_row(values.iter().cloned())
    }

    fn placeholder(&mut self) -> laravel::Result<()> {
        self.write_row(std::iter::once(Value::String(" ".to_owned())))
    }

    fn end_sheet(&mut self) -> laravel::Result<()> {
        if self.rows == 0 {
            // A table needs at least one row.
            self.zip
                .write_all(b"<table:table-row><table:table-cell/></table:table-row>")?;
        }
        self.zip.write_all(b"</table:table>")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_and_markup_survive() {
        let mut buffer = String::new();
        push_paragraphs(&mut buffer, "a  b\t<c>&\nline\u{1}");
        assert_eq!(
            buffer,
            r#"<text:p>a <text:s text:c="1"/>b<text:tab/>&lt;c&gt;&amp;</text:p><text:p>line</text:p>"#
        );
    }
}
