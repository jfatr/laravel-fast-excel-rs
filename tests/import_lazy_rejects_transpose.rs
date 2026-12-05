//! Lazy import refuses to transpose, as the PHP package does.

use laravel_fast_excel::FastExcel;

#[test]
fn transposing_a_lazy_import_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("users.csv");
    std::fs::write(&file, "name,age\nAda,36\nGrace,45\nLinus,30\n").unwrap();

    let refused = match FastExcel::new().transpose().import_lazy(&file) {
        Err(_) => true,
        Ok(rows) => rows.into_iter().any(|row| row.is_err()),
    };
    assert!(refused, "the lazy import ignored transpose");
}
