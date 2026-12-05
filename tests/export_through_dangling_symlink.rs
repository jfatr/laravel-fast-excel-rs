//! Exporting through a symlink whose target doesn't exist yet creates the target.
#![cfg(unix)]

use laravel_fast_excel::{FastExcel, Row};

#[test]
fn a_dangling_link_gets_its_target_written() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("current.csv");
    let link = dir.path().join("report.csv");
    std::os::unix::fs::symlink(&target, &link).unwrap();

    FastExcel::rows([Row::new().with("name", "Ada")])
        .export(&link)
        .unwrap();

    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink(),
        "the export replaced the link"
    );
    assert!(target.exists(), "the link's target wasn't written");
}
