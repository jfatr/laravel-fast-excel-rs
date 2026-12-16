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

#[test]
fn sparse_rows_without_dimensions_keep_gaps_and_last_writes() {
    use laravel_fast_excel::Value;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("sparse.xlsx");
    FastExcel::rows([Row::new().with("n", 1)])
        .export(&file)
        .unwrap();
    common::edit_entry(&file, "xl/worksheets/sheet1.xml", |_| {
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
        <row r="1"><c r="D1"><v>4</v></c><c r="A1"><v>1</v></c><c r="D1"><v>8</v></c></row>
        </sheetData></worksheet>"#
            .to_owned()
    });
    let rows = FastExcel::new()
        .without_headers()
        .only_columns(["D", "B", "A", "E"])
        .unwrap()
        .import(&file)
        .unwrap();
    assert_eq!(
        rows,
        [Row::new()
            .with("0", 8)
            .with("1", Value::Empty)
            .with("2", 1)
            .with("3", Value::Null)]
    );
}

#[test]
fn cells_beyond_the_declared_dimension_keep_their_columns() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("understated.xlsx");
    FastExcel::rows([Row::new().with("n", 1)])
        .export(&file)
        .unwrap();
    common::edit_entry(&file, "xl/worksheets/sheet1.xml", |_| {
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:B1"/><sheetData>
        <row r="1"><c r="A1"><v>1</v></c><c r="B1"><v>2</v></c><c r="D1"><v>4</v></c><c r="C1"><v>3</v></c></row>
        </sheetData></worksheet>"#
            .to_owned()
    });
    let rows = FastExcel::new()
        .without_headers()
        .only_columns(["C", "D", "A"])
        .unwrap()
        .import(&file)
        .unwrap();
    assert_eq!(rows, [Row::new().with("0", 3).with("1", 4).with("2", 1)]);
}
