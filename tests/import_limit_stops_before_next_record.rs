//! Importing a limited number of rows doesn't read the record after the last one.

use laravel_fast_excel::FastExcel;

#[test]
fn an_unreadable_record_after_the_limit_is_never_read() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("users.csv");
    let mut bytes = b"name\nAda\n".to_vec();
    bytes.extend_from_slice(b"Gr\xFF\xFEce\n");
    std::fs::write(&file, bytes).unwrap();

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
