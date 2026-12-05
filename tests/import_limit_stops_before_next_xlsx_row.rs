//! An XLSX import with a row limit stops at the end of the last requested row, as `OpenSpout`
//! stops reading once `FastExcel` has taken it.

mod common;

use laravel_fast_excel::{FastExcel, Row};

fn numbers(dir: &tempfile::TempDir) -> std::path::PathBuf {
    let file = dir.path().join("numbers.xlsx");
    FastExcel::rows((1..=3).map(|n| Row::new().with("n", n)))
        .export(&file)
        .unwrap();
    file
}

#[test]
fn a_broken_cell_right_after_the_limit_is_never_read() {
    let dir = tempfile::tempdir().unwrap();
    let file = numbers(&dir);
    common::break_xlsx_cell(&file, "A3");
    assert!(
        FastExcel::new().import(&file).is_err(),
        "the edited cell reads fine"
    );

    let rows = FastExcel::new().limit_rows(1).import(&file).unwrap();
    assert_eq!(rows.len(), 1);

    let lazy: Vec<_> = FastExcel::new()
        .limit_rows(1)
        .import_lazy(&file)
        .unwrap()
        .collect();
    assert_eq!(lazy.len(), 1);
    assert!(lazy[0].is_ok());
}

#[test]
fn a_broken_cell_in_the_last_requested_row_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let file = numbers(&dir);
    common::break_xlsx_cell(&file, "A2");

    assert!(FastExcel::new().limit_rows(1).import(&file).is_err());
}
