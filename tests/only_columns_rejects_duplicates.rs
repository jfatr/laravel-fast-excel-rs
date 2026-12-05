//! Selecting a column twice is an error, as in the PHP package.

use laravel_fast_excel::FastExcel;

#[test]
fn the_same_column_twice_is_an_error() {
    assert!(FastExcel::new().only_columns(["A", "A"]).is_err());
    assert!(
        FastExcel::new()
            .only_columns([Into::<laravel_fast_excel::Column>::into("B"), 2.into()])
            .is_err()
    );
}
