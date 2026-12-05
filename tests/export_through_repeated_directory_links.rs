//! An export through a path that expands more symlinks than the OS opens succeeds only when the
//! exported path can be opened.
#![cfg(unix)]

use laravel_fast_excel::{FastExcel, Row};

#[test]
fn a_successful_export_through_tmp_can_be_opened_at_its_path() {
    // On macOS `/tmp` is a symlink: each `tmp/../..` expands it once and returns to `/`.
    if !std::path::Path::new("/tmp").is_symlink() {
        return;
    }
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let name = dir.path().file_name().unwrap().to_owned();
    std::fs::write(dir.path().join("report.csv"), "name\nGrace\n").unwrap();
    let mut path = std::path::PathBuf::from("/");
    for _ in 0..32 {
        path.push("tmp");
        path.push("..");
        path.push("..");
    }
    path.push("tmp");
    path.push(name);
    path.push("report.csv");

    let exported = FastExcel::rows([Row::new().with("name", "Ada")]).export(&path);
    if exported.is_ok() {
        let opened = std::fs::File::open(&path);
        assert!(
            opened.is_ok(),
            "export succeeded but the path can't be opened: {opened:?}"
        );
    }
}
