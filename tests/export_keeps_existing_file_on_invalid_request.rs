//! An export the request alone makes invalid leaves the file it would have replaced untouched.

use laravel_fast_excel::{FastExcel, Row, SheetCollection};

#[test]
fn several_sheets_to_an_existing_csv_keep_its_content() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("report.csv");
    std::fs::write(&file, "name\nAda\n").unwrap();

    let sheets = SheetCollection::new()
        .sheet("Users", [Row::new().with("name", "Grace")])
        .sheet("Teams", [Row::new().with("name", "Engines")]);
    assert!(FastExcel::sheets(sheets).export(&file).is_err());

    assert_eq!(std::fs::read_to_string(&file).unwrap(), "name\nAda\n");
}

#[test]
fn a_row_failing_mid_write_is_reported_in_every_format() {
    // As in the PHP package, the file is already open by then: only the error is promised.
    let dir = tempfile::tempdir().unwrap();
    for name in ["report.csv", "report.xlsx", "report.ods"] {
        let file = dir.path().join(name);
        let rows = vec![
            Ok(Row::new().with("name", "Grace")),
            Err(laravel::Error::msg("database went away")),
        ];
        let error = FastExcel::try_rows(rows).export(&file).unwrap_err();
        assert!(
            error.to_string().contains("database went away"),
            "{name}: {error}"
        );
    }
}
