//! A file name as long as the file system allows can be exported to.

use laravel_fast_excel::{FastExcel, Row};

#[test]
fn a_255_byte_file_name_exports() {
    let dir = tempfile::tempdir().unwrap();
    let name = format!("{}.csv", "a".repeat(251));
    let file = dir.path().join(&name);
    std::fs::write(&file, "").expect("the file system takes a 255-byte name");

    let result = FastExcel::rows([Row::new().with("name", "Ada")]).export(&file);
    assert!(result.is_ok(), "{result:?}");
}
