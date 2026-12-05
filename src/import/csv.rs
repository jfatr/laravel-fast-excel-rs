//! CSV reading as `OpenSpout` does it, through PHP's `fgetcsv()` with no escape character.

use std::io::BufRead;

use super::read::RowSink;
use crate::Value;

/// A file read line by line as PHP's stream does, knowing when a read reached its end.
struct Lines<R> {
    reader: R,
    at_end: bool,
}

impl<R: BufRead> Lines<R> {
    /// The next line with its line ending, or `None` at the end of the file.
    fn next(&mut self) -> laravel::Result<Option<Vec<u8>>> {
        let mut line = Vec::new();
        if self.reader.read_until(b'\n', &mut line)? == 0 {
            self.at_end = true;
            return Ok(None);
        }
        if !line.ends_with(b"\n") {
            self.at_end = true;
        }
        Ok(Some(line))
    }
}

/// Read the rows of a CSV file, numbered as `OpenSpout` counts them: empty lines are skipped.
pub(crate) fn for_each_row(
    reader: impl BufRead,
    delimiter: u8,
    enclosure: u8,
    sink: &mut RowSink<'_>,
) -> laravel::Result<()> {
    let mut lines = Lines {
        reader,
        at_end: false,
    };
    let mut read = 0;
    while !lines.at_end {
        let fields = loop {
            match fgetcsv(&mut lines, delimiter, enclosure)? {
                None if lines.at_end => break None,
                None => {}
                Some(fields) if matches!(fields.as_slice(), [None]) => {}
                Some(fields) => break Some(fields),
            }
        };
        let Some(fields) = fields else {
            return Ok(());
        };
        read += 1;
        let values = fields.into_iter().map(field_value).enumerate().collect();
        if !sink(read, values)? {
            return Ok(());
        }
    }
    Ok(())
}

/// The value `FastExcel` reads from a field: `OpenSpout`'s `Cell::fromValue(strval($field))`.
fn field_value(field: Option<Vec<u8>>) -> Value {
    let text = field.map_or_default(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    if text.is_empty() {
        Value::Empty
    } else if text.starts_with('=') {
        Value::Null
    } else {
        Value::String(text)
    }
}

/// Where a line ends once its trailing `\r\n`, `\n` or `\r` is left out.
fn without_line_end(line: &[u8]) -> usize {
    if line.ends_with(b"\r\n") {
        line.len() - 2
    } else if line.ends_with(b"\n") || line.ends_with(b"\r") {
        line.len() - 1
    } else {
        line.len()
    }
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r')
}

/// PHP's `fgetcsv()`: the fields of the next record, `None` for each field of an empty line,
/// or `None` when no record could be read.
fn fgetcsv<R: BufRead>(
    lines: &mut Lines<R>,
    delimiter: u8,
    enclosure: u8,
) -> laravel::Result<Option<Vec<Option<Vec<u8>>>>> {
    let Some(mut buffer) = lines.next()? else {
        return Ok(None);
    };
    let mut limit = without_line_end(&buffer);
    let mut position = 0;
    let mut fields = Vec::new();
    let mut first_field = true;
    loop {
        let mut field = Vec::new();
        let has_character = position < limit;
        if has_character {
            let mut ahead = position;
            while ahead < buffer.len() && buffer[ahead] != delimiter && is_space(buffer[ahead]) {
                ahead += 1;
            }
            if ahead < limit && buffer[ahead] == enclosure {
                position = ahead;
            }
        }
        if first_field && position == limit {
            fields.push(None);
            break;
        }
        first_field = false;
        if has_character && buffer[position] == enclosure {
            let mut closing = false;
            position += 1;
            let mut hunk = position;
            loop {
                if position >= limit {
                    if closing {
                        field.extend_from_slice(&buffer[hunk..position - 1]);
                        hunk = position;
                        break;
                    }
                    field.extend_from_slice(&buffer[hunk..position]);
                    field.extend_from_slice(&buffer[limit..]);
                    if let Some(next) = lines.next()? {
                        buffer = next;
                        position = 0;
                        hunk = 0;
                        limit = without_line_end(&buffer);
                    } else {
                        hunk = position;
                        break;
                    }
                    continue;
                }
                if closing {
                    if buffer[position] != enclosure {
                        field.extend_from_slice(&buffer[hunk..position - 1]);
                        hunk = position;
                        break;
                    }
                    field.extend_from_slice(&buffer[hunk..position]);
                    position += 1;
                    hunk = position;
                    closing = false;
                } else {
                    closing = buffer[position] == enclosure;
                    position += 1;
                }
            }
            while position < limit && buffer[position] != delimiter {
                position += 1;
            }
            field.extend_from_slice(&buffer[hunk..position]);
            let more = position < limit;
            fields.push(Some(field));
            if !more {
                break;
            }
            position += 1;
        } else {
            let hunk = position;
            while position < limit && buffer[position] != delimiter {
                position += 1;
            }
            field.extend_from_slice(&buffer[hunk..position]);
            field.truncate(without_line_end(&field));
            let more = position < limit;
            fields.push(Some(field));
            if !more {
                break;
            }
            position += 1;
        }
    }
    Ok(Some(fields))
}
