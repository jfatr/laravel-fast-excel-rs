//! An XLSX import with a row limit reads nothing past the last requested row, even when the next
//! rows hold an empty or a broken cell.

mod common;

use laravel_fast_excel::{FastExcel, Row};

#[test]
fn an_empty_cell_after_the_limit_ends_the_lookahead() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("numbers.xlsx");
    FastExcel::rows((1..=3).map(|n| Row::new().with("n", n)))
        .export(&file)
        .unwrap();
    common::break_xlsx_cell(&file, "A4");
    common::edit_entry(&file, "xl/worksheets/sheet1.xml", |xml| {
        let start = xml.find(r#"<c r="A3""#).expect("the cell exists");
        let end = start + xml[start..].find("</c>").unwrap() + "</c>".len();
        format!(
            r#"{}<c r="A3" t="n"><v></v></c>{}"#,
            &xml[..start],
            &xml[end..]
        )
    });

    let rows = FastExcel::new().limit_rows(1).import(&file);
    assert!(rows.is_ok(), "{rows:?}");
}
