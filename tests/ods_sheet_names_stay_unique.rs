//! Every sheet of an ODS export can be read back on its own.

use laravel_fast_excel::{FastExcel, Row, SheetCollection, Value};

#[test]
fn an_unnamed_sheet_doesnt_take_an_explicit_name() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("report.ods");
    let sheets = SheetCollection::new()
        .sheet("Sheet2", [Row::new().with("n", "first")])
        .unnamed_sheet([Row::new().with("n", "second")]);

    FastExcel::sheets(sheets).export(&file).unwrap();
    let imported = FastExcel::new().import_sheets(&file).unwrap();
    let names: Vec<&str> = imported.iter().map(|sheet| sheet.name.as_str()).collect();
    assert_ne!(names[0], names[1], "two sheets share a name: {names:?}");
    assert_eq!(imported[0].rows[0].get("n"), Some(&Value::from("first")));
    assert_eq!(imported[1].rows[0].get("n"), Some(&Value::from("second")));
}
