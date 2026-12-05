//! A CSV export starts with a UTF-8 byte order mark unless configured otherwise.

use laravel_fast_excel::{FastExcel, Row};

#[test]
fn the_default_csv_starts_with_a_byte_order_mark() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("users.csv");
    FastExcel::rows([Row::new().with("name", "Zoë")])
        .export(&file)
        .unwrap();

    assert!(std::fs::read(&file).unwrap().starts_with(b"\xEF\xBB\xBF"));
}
