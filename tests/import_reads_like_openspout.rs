//! Imports give the values the PHP package gives for the same files.

use laravel_fast_excel::{FastExcel, Interval, Row, Value};
use rust_xlsxwriter::{ExcelDateTime, Format, Workbook};

fn csv(dir: &tempfile::TempDir, bytes: &[u8]) -> std::path::PathBuf {
    let file = dir.path().join("data.csv");
    std::fs::write(&file, bytes).unwrap();
    file
}

fn import_csv(file: &std::path::Path) -> Vec<Row> {
    FastExcel::new()
        .configure_csv(';', '"', "UTF-8", false)
        .unwrap()
        .import(file)
        .unwrap()
}

#[test]
fn csv_fields_follow_fgetcsv() {
    let dir = tempfile::tempdir().unwrap();
    let file = csv(
        &dir,
        b"a;b;c\n  \"x\" ; \"y\"z;\t\"w\"\n\"a\"\"b\";=SUM(A1)\n\n3;\"open\nrest",
    );
    let rows = import_csv(&file);
    assert_eq!(
        rows,
        [
            Row::new().with("a", "x ").with("b", "yz").with("c", "w"),
            Row::new()
                .with("a", "a\"b")
                .with("b", Value::Null)
                .with("c", Value::Null),
            Row::new()
                .with("a", "3")
                .with("b", "open\nrest")
                .with("c", Value::Null),
        ]
    );
}

#[test]
fn csv_rows_without_headers_keep_empty_fields() {
    let dir = tempfile::tempdir().unwrap();
    let file = csv(&dir, b";;\nlast\n");
    let rows = FastExcel::new()
        .configure_csv(';', '"', "UTF-8", false)
        .unwrap()
        .without_headers()
        .import(&file)
        .unwrap();
    assert_eq!(
        rows,
        [
            Row::new()
                .with("0", Value::Empty)
                .with("1", Value::Empty)
                .with("2", Value::Empty),
            Row::new().with("0", "last"),
        ]
    );
}

#[test]
fn xlsx_cells_are_typed_by_their_number_format() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("book.xlsx");
    let mut book = Workbook::new();
    let sheet = book.add_worksheet();
    for (column, header) in ["date", "clock", "lapse", "number", "whole"]
        .iter()
        .enumerate()
    {
        sheet
            .write_string(0, u16::try_from(column).unwrap(), *header)
            .unwrap();
    }
    let day = Format::new().set_num_format("yyyy-mm-dd");
    let clock = Format::new().set_num_format("hh:mm");
    let lapse = Format::new().set_num_format("[hh]:mm:ss");
    sheet
        .write_datetime_with_format(1, 0, ExcelDateTime::from_ymd(2024, 3, 5).unwrap(), &day)
        .unwrap();
    sheet.write_number_with_format(1, 1, 0.25, &clock).unwrap();
    sheet.write_number_with_format(1, 2, 1.5, &lapse).unwrap();
    sheet.write_number(1, 3, 1.5).unwrap();
    sheet.write_number(1, 4, 2.0).unwrap();
    sheet.write_string(1, 6, "beyond the headers").unwrap();
    book.save(&file).unwrap();

    let rows = FastExcel::new().import(&file).unwrap();
    assert_eq!(
        rows[0]["date"],
        Value::DateTime("2024-03-05T00:00:00".parse().unwrap())
    );
    assert_eq!(
        rows[0]["clock"],
        Value::DateTime("1899-12-30T06:00:00".parse().unwrap())
    );
    assert_eq!(
        rows[0]["lapse"],
        Value::Interval(Interval {
            hours: 36,
            minutes: 0,
            seconds: 0,
            invert: false
        })
    );
    assert_eq!(rows[0]["number"], Value::Float(1.5));
    assert_eq!(rows[0]["whole"], Value::Int(2));
    assert_eq!(rows[0]["column_6"], Value::Empty);
    assert_eq!(
        rows[0]["column_7"],
        Value::String("beyond the headers".into())
    );
}
