//! With transpose, the import callback sees the transposed rows, as the README's comparison table
//! documents: a callback's results can be any type, which can't be transposed afterwards.

mod common;

use laravel_fast_excel::{FastExcel, Row};

#[test]
fn the_callback_runs_once_per_transposed_row() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("users.csv");
    std::fs::write(&file, "name,age\nAda,36\nGrace,45\nLinus,30\n").unwrap();

    let mut seen = Vec::new();
    FastExcel::new()
        .transpose()
        .import_with(&file, |row| {
            seen.push(row.len());
            Some(row)
        })
        .unwrap();
    assert_eq!(seen, vec![3, 3]);
}

#[test]
fn without_transpose_the_callback_runs_once_per_data_row() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("users.csv");
    std::fs::write(&file, "name,age\nAda,36\nGrace,45\nLinus,30\n").unwrap();

    let mut seen = Vec::new();
    FastExcel::new()
        .import_with(&file, |row| {
            seen.push(row.len());
            Some(row)
        })
        .unwrap();
    assert_eq!(seen, vec![2, 2, 2]);
}

#[test]
fn the_callback_runs_before_a_later_csv_row_fails() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("users.csv");
    std::fs::write(&file, b"name\nAda\nJos\xE9\n").unwrap();

    let mut seen = Vec::new();
    let result = FastExcel::new().import_with(&file, |row| {
        seen.push(row["name"].to_string());
        Some(())
    });
    assert!(result.is_err(), "invalid UTF-8 reads fine");
    assert_eq!(
        seen,
        ["Ada"],
        "the callback didn't run as the rows were read"
    );
}

#[test]
fn the_callback_runs_before_a_later_xlsx_row_fails() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("numbers.xlsx");
    FastExcel::rows((1..=3).map(|n| Row::new().with("n", n)))
        .export(&file)
        .unwrap();
    common::break_xlsx_cell(&file, "A4");

    let mut seen = Vec::new();
    let result = FastExcel::new().import_with(&file, |row| {
        seen.push(row["n"].to_string());
        Some(())
    });
    assert!(result.is_err(), "the edited cell reads fine");
    // Row 3 is still waiting for its end when row 4's cell fails; row 2 was already handed over.
    assert_eq!(seen, ["1"], "the callback didn't run as the rows were read");
}
