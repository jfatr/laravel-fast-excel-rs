//! An export through a symlink chain succeeds only when the exported path can be opened.
#![cfg(unix)]

use laravel_fast_excel::{FastExcel, Row};

#[test]
fn a_successful_export_can_be_opened_at_its_path() {
    let dir = tempfile::tempdir().unwrap();
    let links = 33;
    for index in 0..links {
        let next = format!("link{}.csv", index + 1);
        let target = if index + 1 == links {
            "report.csv".to_owned()
        } else {
            next
        };
        std::os::unix::fs::symlink(target, dir.path().join(format!("link{index}.csv"))).unwrap();
    }
    let path = dir.path().join("link0.csv");

    let exported = FastExcel::rows([Row::new().with("name", "Ada")]).export(&path);
    if exported.is_ok() {
        let opened = std::fs::File::open(&path);
        assert!(
            opened.is_ok(),
            "export succeeded but the path can't be opened: {opened:?}"
        );
    }
}
