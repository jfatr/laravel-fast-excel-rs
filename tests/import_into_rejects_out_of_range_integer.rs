//! A number outside the field's integer range doesn't fit the type.

use laravel_fast_excel::{FastExcel, Row};

#[derive(Debug, serde::Deserialize)]
struct Item {
    #[allow(dead_code)]
    n: i64,
}

#[test]
fn two_to_the_63_doesnt_fit_an_i64() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("big.xlsx");
    FastExcel::rows([Row::new().with("n", 9_223_372_036_854_775_808.0_f64)])
        .export(&file)
        .unwrap();

    let result = FastExcel::new().import_into::<Item>(&file);
    assert!(result.is_err(), "read as {result:?}");
}
