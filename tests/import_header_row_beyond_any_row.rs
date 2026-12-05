//! A header row past the end of the sheet is an ordinary option, not a panic.

use laravel_fast_excel::FastExcel;

#[test]
fn the_largest_header_row_doesnt_panic() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("users.csv");
    std::fs::write(&file, "name\nAda\nGrace\n").unwrap();

    let result = std::panic::catch_unwind(|| {
        FastExcel::new()
            .header_row(usize::MAX)
            .import(&file)
            .map(|rows| rows.len())
    });
    assert!(result.is_ok(), "import panicked");
}
