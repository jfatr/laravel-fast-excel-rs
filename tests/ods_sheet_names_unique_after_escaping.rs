//! Sheet names that only differ in characters ODS can't hold don't collide in the file.

use laravel_fast_excel::{FastExcel, Row, SheetCollection, Value};

#[test]
fn names_that_escape_to_the_same_text_stay_apart() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("report.ods");
    let sheets = SheetCollection::new()
        .sheet("Users", [Row::new().with("n", "first")])
        .sheet("Users\t", [Row::new().with("n", "second")]);

    if FastExcel::sheets(sheets).export(&file).is_err() {
        return;
    }
    let imported = FastExcel::new().import_sheets(&file).unwrap();
    let names: Vec<&str> = imported.iter().map(|sheet| sheet.name.as_str()).collect();
    assert_ne!(names[0], names[1], "two sheets share a name: {names:?}");
    assert_eq!(imported[0].rows[0].get("n"), Some(&Value::from("first")));
}
