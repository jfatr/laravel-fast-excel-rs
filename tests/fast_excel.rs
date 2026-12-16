//! Import and export round trips through real files.

use std::io::Read;
use std::path::{Path, PathBuf};

use laravel::time::civil::DateTime;
use laravel_fast_excel::{ColumnFormat, FastExcel, Format, Row, SheetCollection, Style, Value};

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct User {
    name: String,
    age: i64,
    score: f64,
    active: bool,
    #[serde(with = "laravel_fast_excel::datetime")]
    joined_at: DateTime,
}

fn users() -> Vec<User> {
    vec![
        User {
            name: "Ada".into(),
            age: 36,
            score: 9.5,
            active: true,
            joined_at: "2024-01-31T10:20:30".parse().unwrap(),
        },
        User {
            name: "Grace".into(),
            age: 45,
            score: 7.25,
            active: false,
            joined_at: "2023-06-01T00:00:00".parse().unwrap(),
        },
    ]
}

fn path(dir: &tempfile::TempDir, name: &str) -> PathBuf {
    dir.path().join(name)
}

/// A written CSV file's text, after the UTF-8 byte order mark it starts with by default.
fn csv_text(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap();
    text.strip_prefix('\u{FEFF}')
        .expect("a CSV export starts with a byte order mark")
        .to_owned()
}

fn zip_entry(path: &Path, name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

#[test]
fn xlsx_round_trip_keeps_types() {
    let dir = tempfile::tempdir().unwrap();
    let file = path(&dir, "users.xlsx");
    let written = FastExcel::data(users()).export(&file).unwrap();
    assert!(written.is_absolute());

    let rows = FastExcel::new().import(&file).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0].keys().collect::<Vec<_>>(),
        ["name", "age", "score", "active", "joined_at"]
    );
    assert_eq!(rows[0]["name"], Value::String("Ada".into()));
    assert_eq!(rows[0]["age"], Value::Int(36));
    assert_eq!(rows[0]["score"], Value::Float(9.5));
    assert_eq!(rows[0]["active"], Value::Bool(true));
    assert_eq!(
        rows[0]["joined_at"],
        Value::DateTime("2024-01-31T10:20:30".parse().unwrap())
    );

    let imported: Vec<User> = FastExcel::new().import_into(&file).unwrap();
    assert_eq!(imported, users());
}

#[test]
fn ods_round_trip_keeps_types_and_whitespace() {
    let dir = tempfile::tempdir().unwrap();
    let file = path(&dir, "users.ods");
    let rows = vec![
        Row::new()
            .with("text", "a  b\tc")
            .with("n", 3)
            .with("x", 1.5)
            .with("flag", true)
            .with("date", "2024-02-29T08:00:00".parse::<DateTime>().unwrap()),
        Row::new().with("text", "<&>").with("n", Value::Empty),
    ];
    FastExcel::rows(rows).export(&file).unwrap();

    let imported = FastExcel::new().import(&file).unwrap();
    assert_eq!(imported[0]["text"], Value::String("a  b\tc".into()));
    assert_eq!(imported[0]["n"], Value::Int(3));
    assert_eq!(imported[0]["x"], Value::Float(1.5));
    assert_eq!(imported[0]["flag"], Value::Bool(true));
    assert_eq!(
        imported[0]["date"],
        Value::DateTime("2024-02-29T08:00:00".parse().unwrap())
    );
    assert_eq!(imported[1]["text"], Value::String("<&>".into()));
    assert_eq!(imported[1]["n"], Value::Empty);
    assert_eq!(imported[1]["date"], Value::Empty);
}

#[test]
fn csv_round_trip_reads_text_into_types() {
    let dir = tempfile::tempdir().unwrap();
    let file = path(&dir, "users.csv");
    FastExcel::data(users()).export(&file).unwrap();

    let text = csv_text(&file);
    assert!(
        text.starts_with("name,age,score,active,joined_at\nAda,36,9.5,1,2024-01-31 10:20:30\n")
    );

    let imported: Vec<User> = FastExcel::new().import_into(&file).unwrap();
    assert_eq!(imported, users());
}

#[test]
fn csv_dialect_bom_and_encoding() {
    let dir = tempfile::tempdir().unwrap();
    let file = path(&dir, "semi.csv");
    FastExcel::rows([Row::new().with("a", "x;y").with("b", "z")])
        .configure_csv(';', '\'', "UTF-8", true)
        .unwrap()
        .export(&file)
        .unwrap();
    let bytes = std::fs::read(&file).unwrap();
    assert_eq!(bytes, b"\xEF\xBB\xBFa;b\n'x;y';z\n");

    let rows = FastExcel::new()
        .configure_csv(';', '\'', "utf-8", false)
        .unwrap()
        .import(&file)
        .unwrap();
    assert_eq!(rows, [Row::new().with("a", "x;y").with("b", "z")]);

    let latin = path(&dir, "latin.csv");
    std::fs::write(&latin, b"name\nJos\xE9\n").unwrap();
    let rows = FastExcel::new()
        .configure_csv(',', '"', "ISO-8859-1", false)
        .unwrap()
        .import(&latin)
        .unwrap();
    assert_eq!(rows[0]["name"], Value::String("José".into()));

    assert!(
        FastExcel::new()
            .configure_csv(',', '"', "nope", false)
            .is_err()
    );
    assert!(
        FastExcel::new()
            .configure_csv('é', '"', "UTF-8", false)
            .is_err()
    );
}

#[test]
fn several_sheets_round_trip_by_name() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["book.xlsx", "book.ods"] {
        let file = path(&dir, name);
        let sheets = SheetCollection::new()
            .sheet_data("Users", users())
            .sheet("Teams", [Row::new().with("team", "Engines")])
            .sheet("Empty", []);
        FastExcel::sheets(sheets).export(&file).unwrap();

        let sheets = FastExcel::new().import_sheets(&file).unwrap();
        let names: Vec<_> = sheets.iter().map(|sheet| sheet.name.as_str()).collect();
        assert_eq!(names, ["Users", "Teams", "Empty"], "{name}");
        assert_eq!(sheets[0].rows.len(), 2);
        assert_eq!(sheets[1].rows[0]["team"], Value::String("Engines".into()));

        let teams = FastExcel::new().sheet_named("Teams").import(&file).unwrap();
        assert_eq!(teams, sheets[1].rows);
        let teams = FastExcel::new().sheet(2).import(&file).unwrap();
        assert_eq!(teams, sheets[1].rows);
        assert_eq!(
            FastExcel::new().sheet(4).import(&file).unwrap(),
            [] as [laravel_fast_excel::Row; 0]
        );
        assert_eq!(
            FastExcel::new().sheet_named("Nope").import(&file).unwrap(),
            [] as [laravel_fast_excel::Row; 0]
        );
    }
}

#[test]
fn csv_refuses_several_sheets() {
    let dir = tempfile::tempdir().unwrap();
    let sheets = SheetCollection::new().sheet("a", []).sheet("b", []);
    let error = FastExcel::sheets(sheets)
        .export(path(&dir, "x.csv"))
        .unwrap_err();
    assert!(error.to_string().contains("one sheet"), "{error}");
}

#[test]
fn hidden_columns_and_formats() {
    let dir = tempfile::tempdir().unwrap();
    let file = path(&dir, "formats.xlsx");
    FastExcel::rows([Row::new()
        .with("phone", 600_123_456)
        .with("_secret", "x")
        .with("price", "12.50")
        .with("count", 7)])
    .hide_columns_prefixed_with("_")
    .column_format([("price", ColumnFormat::Number)])
    .string_values()
    .export(&file)
    .unwrap();

    let rows = FastExcel::new().import(&file).unwrap();
    assert_eq!(
        rows[0].keys().collect::<Vec<_>>(),
        ["phone", "price", "count"]
    );
    assert_eq!(rows[0]["phone"], Value::String("600123456".into()));
    assert_eq!(rows[0]["price"], Value::Float(12.5));
    assert_eq!(rows[0]["count"], Value::String("7".into()));
}

#[test]
fn formulas_are_written_unless_escaped() {
    let dir = tempfile::tempdir().unwrap();
    let live = path(&dir, "live.xlsx");
    FastExcel::rows([Row::new().with("a", 1).with("b", "=A2*2")])
        .export(&live)
        .unwrap();
    assert!(zip_entry(&live, "xl/worksheets/sheet1.xml").contains("<f>A2*2</f>"));

    let escaped = path(&dir, "escaped.xlsx");
    FastExcel::rows([Row::new().with("a", 1).with("b", "=A2*2")])
        .escape_formulas()
        .export(&escaped)
        .unwrap();
    assert!(!zip_entry(&escaped, "xl/worksheets/sheet1.xml").contains("<f>"));
    let rows = FastExcel::new().import(&escaped).unwrap();
    assert_eq!(rows[0]["b"], Value::Null);
}

#[test]
fn styles_widths_and_right_to_left() {
    let dir = tempfile::tempdir().unwrap();
    let file = path(&dir, "styled.xlsx");
    FastExcel::rows([Row::new().with("name", "a rather long name").with("n", 1)])
        .header_style(Style::new().bold())
        .rows_style(Style::new().font_color(0x00FF_0000))
        .column_styles([(1, Style::new().number_format("0.00"))])
        .auto_size_columns()
        .column_widths([(1, 30.0)])
        .right_to_left()
        .export(&file)
        .unwrap();
    let sheet = zip_entry(&file, "xl/worksheets/sheet1.xml");
    assert!(sheet.contains("rightToLeft=\"1\""), "{sheet}");
    assert!(sheet.contains("<cols>"), "{sheet}");
    assert!(sheet.contains("width=\"30."), "{sheet}");
    let styles = zip_entry(&file, "xl/styles.xml");
    assert!(styles.contains("<b/>"));
    assert!(styles.contains("FFFF0000"));
    assert!(styles.contains("0.00"));

    assert!(
        FastExcel::new()
            .auto_size_columns_between(0.0, 300.0)
            .is_err()
    );
    assert!(
        FastExcel::new()
            .auto_size_columns_between(10.0, 5.0)
            .is_err()
    );
}

#[test]
fn limit_rows_applies_both_ways() {
    let dir = tempfile::tempdir().unwrap();
    let file = path(&dir, "limit.csv");
    FastExcel::rows((1..=5).map(|n| Row::new().with("n", n)))
        .limit_rows(3)
        .export(&file)
        .unwrap();
    assert_eq!(csv_text(&file), "n\n1\n2\n3\n");

    let rows = FastExcel::new().limit_rows(2).import(&file).unwrap();
    assert_eq!(rows.len(), 2);
}

fn write_csv(dir: &tempfile::TempDir, name: &str, text: &str) -> PathBuf {
    let file = path(dir, name);
    std::fs::write(&file, text).unwrap();
    file
}

#[test]
fn start_row_header_row_and_padding() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_csv(
        &dir,
        "report.csv",
        "Report\nname,age\nAda,36,extra\nGrace\n",
    );

    let rows = FastExcel::new().start_row(2).import(&file).unwrap();
    assert_eq!(rows[0], Row::new().with("name", "Ada").with("age", "36"));
    assert_eq!(
        rows[1],
        Row::new().with("name", "Grace").with("age", Value::Null)
    );

    let rows = FastExcel::new()
        .header_row(2)
        .start_row(4)
        .import(&file)
        .unwrap();
    assert_eq!(
        rows,
        [Row::new().with("name", "Grace").with("age", Value::Null)]
    );

    let rows = FastExcel::new()
        .without_headers()
        .start_row(3)
        .import(&file)
        .unwrap();
    assert_eq!(
        rows[0],
        Row::new()
            .with("0", "Ada")
            .with("1", "36")
            .with("2", "extra")
    );
}

#[test]
fn unique_headers_and_column_selection() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_csv(
        &dir,
        "cols.csv",
        "id,name,,name,city\n1,Ada,x,Lovelace,London\n",
    );

    let rows = FastExcel::new().import(&file).unwrap();
    assert_eq!(
        rows[0].keys().collect::<Vec<_>>(),
        ["id", "name", "column_3", "name_2", "city"]
    );

    let rows = FastExcel::new()
        .only_columns(["E", "C"])
        .unwrap()
        .import(&file)
        .unwrap();
    assert_eq!(
        rows[0],
        Row::new().with("city", "London").with("column_3", "x")
    );

    let rows = FastExcel::new()
        .limit_columns(2)
        .unwrap()
        .import(&file)
        .unwrap();
    assert_eq!(rows[0], Row::new().with("id", "1").with("name", "Ada"));

    assert!(FastExcel::new().only_columns(Vec::<usize>::new()).is_err());
    assert!(FastExcel::new().limit_columns(0).is_err());
    assert!(FastExcel::new().limit_columns("A1").is_err());
}

#[test]
fn import_callbacks_drop_none() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_csv(&dir, "n.csv", "n\n1\n2\n3\n4\n");
    let even: Vec<String> = FastExcel::new()
        .import_with(&file, |row| {
            let n: i64 = row["n"].as_str()?.parse().ok()?;
            (n % 2 == 0).then(|| n.to_string())
        })
        .unwrap();
    assert_eq!(even, ["2", "4"]);

    let named: Vec<String> = FastExcel::new()
        .import_with_sheet_name(&file, |sheet, row| Some(format!("{sheet}:{}", row["n"])))
        .unwrap();
    assert_eq!(named[0], "Sheet1:1");
}

#[test]
fn transpose_both_ways() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_csv(&dir, "t.csv", "a,b\n1,2\n3,4\n");
    let rows = FastExcel::new().transpose().import(&file).unwrap();
    assert_eq!(
        rows,
        [
            Row::new().with("0", "1").with("1", "3"),
            Row::new().with("0", "2").with("1", "4")
        ]
    );

    let out = path(&dir, "out.csv");
    FastExcel::rows([
        Row::new().with("a", 1).with("b", 2),
        Row::new().with("a", 3).with("b", 4),
    ])
    .transpose()
    .export(&out)
    .unwrap();
    assert_eq!(csv_text(&out), "0,1\n1,3\n2,4\n");
}

#[test]
fn import_lazy_streams_rows() {
    let dir = tempfile::tempdir().unwrap();
    let file = path(&dir, "big.xlsx");
    FastExcel::rows((1..=1000).map(|n| Row::new().with("n", n)))
        .export(&file)
        .unwrap();

    let rows: Vec<Row> = FastExcel::new()
        .limit_rows(10)
        .import_lazy(&file)
        .unwrap()
        .collect::<laravel::Result<_>>()
        .unwrap();
    assert_eq!(rows.len(), 10);
    assert_eq!(rows[9]["n"], Value::Int(10));

    let mut stream = FastExcel::new().import_lazy(&file).unwrap();
    assert_eq!(stream.next().unwrap().unwrap()["n"], Value::Int(1));
    drop(stream);

    let missing = FastExcel::new()
        .import_lazy(path(&dir, "missing.xlsx"))
        .unwrap()
        .next()
        .unwrap();
    assert!(missing.is_err());
}

#[test]
fn files_without_an_extension_are_sniffed() {
    let dir = tempfile::tempdir().unwrap();
    for format in [Format::Xlsx, Format::Ods, Format::Csv] {
        let bytes = FastExcel::rows([Row::new().with("n", 1)])
            .to_bytes(format)
            .unwrap();
        let file = path(&dir, &format!("upload-{}", format.extension()));
        std::fs::write(&file, bytes).unwrap();
        let rows = FastExcel::new().import(&file).unwrap();
        let n = rows[0]["n"].to_string();
        assert_eq!(n, "1", "{format:?}");
    }
}

#[test]
fn empty_exports_are_valid_files() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["empty.xlsx", "empty.ods", "empty.csv"] {
        let file = path(&dir, name);
        FastExcel::rows([]).export(&file).unwrap();
        assert!(FastExcel::new().import(&file).unwrap().is_empty(), "{name}");
    }
}

#[test]
fn without_headers_on_export() {
    let dir = tempfile::tempdir().unwrap();
    let file = path(&dir, "plain.csv");
    FastExcel::data([("Ada", 36), ("Grace", 45)])
        .without_headers()
        .export(&file)
        .unwrap();
    assert_eq!(csv_text(&file), "Ada,36\nGrace,45\n");
}

#[test]
fn row_errors_stop_the_export() {
    let dir = tempfile::tempdir().unwrap();
    let rows = vec![
        Ok(Row::new().with("n", 1)),
        Err(laravel::Error::msg("database went away")),
    ];
    let error = FastExcel::try_rows(rows)
        .export(path(&dir, "x.xlsx"))
        .unwrap_err();
    assert!(error.to_string().contains("database went away"));
}

#[test]
fn download_has_the_right_content_type() {
    use laravel::http::IntoResponse;

    let response = FastExcel::data(users())
        .download("users.xlsx")
        .unwrap()
        .into_response();
    let content_type = response
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap();
    assert_eq!(content_type, Format::Xlsx.content_type());
    let disposition = response
        .headers()
        .get("content-disposition")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(disposition.contains("users.xlsx"));
}

#[test]
fn a_multi_byte_character_across_the_decoders_chunk_boundary() {
    let dir = tempfile::tempdir().unwrap();
    let file = path(&dir, "japanese.csv");
    // "name\n", then ASCII padding so the two bytes of the next character sit at offsets 8191
    // and 8192, across the reader's 8 KiB chunks, then more multi-byte text.
    let header = "name\n";
    let padding = "a".repeat(8191 - header.len());
    let text = format!("{header}{padding}日本語のテキスト\n東京\n");
    let (bytes, _, unmappable) = encoding_rs::SHIFT_JIS.encode(&text);
    assert!(!unmappable);
    assert_eq!(
        &bytes[8191..8193],
        &encoding_rs::SHIFT_JIS.encode("日").0[..]
    );
    std::fs::write(&file, &bytes).unwrap();

    let rows = FastExcel::new()
        .configure_csv(',', '"', "Shift_JIS", false)
        .unwrap()
        .import(&file)
        .unwrap();
    assert_eq!(
        rows[0]["name"],
        Value::String(format!("{padding}日本語のテキスト"))
    );
    assert_eq!(rows[1]["name"], Value::String("東京".into()));
}

#[test]
fn selecting_columns_from_a_wide_row_preserves_request_order() {
    let dir = tempfile::tempdir().unwrap();
    let row = (1..=128).fold(Row::new(), |row, i| {
        row.with(format!("col{i}"), format!("value{i}"))
    });
    for extension in ["csv", "xlsx", "ods"] {
        let file = dir.path().join(format!("wide.{extension}"));
        FastExcel::rows([row.clone()]).export(&file).unwrap();
        let rows = FastExcel::new()
            .only_columns([128usize, 1, 64])
            .unwrap()
            .import(&file)
            .unwrap();
        assert_eq!(
            rows[0].keys().collect::<Vec<_>>(),
            ["col128", "col1", "col64"]
        );
        assert_eq!(
            rows[0],
            Row::new()
                .with("col128", "value128")
                .with("col1", "value1")
                .with("col64", "value64")
        );
    }
}
