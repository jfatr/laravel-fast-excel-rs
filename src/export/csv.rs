//! CSV, written as each row arrives.

use std::io::Write;

use super::Sink;
use crate::{CsvOptions, Value};

pub(super) struct CsvSink<W: Write> {
    writer: csv::Writer<W>,
}

impl<W: Write> CsvSink<W> {
    pub(super) fn new(mut out: W, options: &CsvOptions) -> laravel::Result<Self> {
        if options.bom {
            out.write_all(b"\xEF\xBB\xBF")?;
        }
        let writer = csv::WriterBuilder::new()
            .delimiter(options.delimiter)
            .quote(options.enclosure)
            .flexible(true)
            .from_writer(out);
        Ok(Self { writer })
    }

    pub(super) fn finish(mut self) -> laravel::Result<()> {
        self.writer.flush()?;
        Ok(())
    }
}

impl<W: Write> Sink for CsvSink<W> {
    fn begin_sheet(&mut self, _: Option<&str>) -> laravel::Result<()> {
        Ok(())
    }

    fn header(&mut self, names: &[String]) -> laravel::Result<()> {
        self.writer.write_record(names)?;
        Ok(())
    }

    fn row(&mut self, values: &[Value]) -> laravel::Result<()> {
        self.writer
            .write_record(values.iter().map(ToString::to_string))?;
        Ok(())
    }

    fn placeholder(&mut self) -> laravel::Result<()> {
        Ok(())
    }

    fn end_sheet(&mut self) -> laravel::Result<()> {
        Ok(())
    }
}
