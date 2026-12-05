//! Helpers shared by the integration tests.

use std::io::{Read, Write};
use std::path::Path;

/// Rewrite one entry of a zip archive with `edit`.
pub fn edit_entry(path: &Path, name: &str, edit: impl Fn(String) -> String) {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut entries = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let entry_name = entry.name().unwrap().into_owned();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        if entry_name == name {
            bytes = edit(String::from_utf8(bytes).unwrap()).into_bytes();
        }
        entries.push((entry_name, bytes));
    }
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (entry, bytes) in entries {
        writer
            .start_file(entry, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(&bytes).unwrap();
    }
    writer.finish().unwrap();
}

/// Make the XLSX cell at `reference` (such as `A4`) a number cell whose value isn't a number, which
/// the reader can't read.
pub fn break_xlsx_cell(path: &Path, reference: &str) {
    edit_entry(path, "xl/worksheets/sheet1.xml", |xml| {
        let marker = format!(r#"<c r="{reference}""#);
        let start = xml.find(&marker).expect("the cell exists");
        let end = start + xml[start..].find("</c>").unwrap() + "</c>".len();
        format!(
            r#"{}<c r="{reference}" t="s"><v>999</v></c>{}"#,
            &xml[..start],
            &xml[end..]
        )
    });
}
