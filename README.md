# laravel-fast-excel

Fast XLSX, ODS and CSV import and export for [laravel-rust](https://docs.rs/laravel-rust), ported
from [`rap2hpoutre/fast-excel`](https://github.com/rap2hpoutre/fast-excel).

Exports stream their rows: an XLSX file is written in constant memory, so a large table can be
exported straight from a database cursor. Imports read XLSX and CSV files a row at a time, and also
read ODS, XLS and XLSB files.

```toml
[dependencies]
laravel = { package = "laravel-rust", version = "0.7" }
laravel-fast-excel = "0.6"
```

For Laravel Rust 0.5 applications, keep `laravel-fast-excel` on the 0.5.x series.

Requires Rust 1.99 and laravel-rust 0.7. Applications still on laravel-rust 0.4 use
`laravel-fast-excel = "0.4"`, and those on 0.3 use `"0.3"`.

## Export

Pass any items serde can write: structs, maps, tuples. Each becomes a row, and the header comes
from the first row's column names.

```rust,ignore
use laravel_fast_excel::FastExcel;

#[derive(serde::Serialize)]
struct User {
    name: String,
    email: String,
    #[serde(with = "laravel_fast_excel::datetime")]
    created_at: laravel::time::civil::DateTime,
}

let path = FastExcel::data(&users).export("users.xlsx")?;  // absolute path
FastExcel::data(&users).export("users.csv")?;              // the name picks the format
FastExcel::data(&users).export("users.ods")?;
```

A struct's date fields are text unless they're marked with `laravel_fast_excel::datetime` (or
`datetime::option`), which writes them as date cells. Nested lists and structs are left out, as the
PHP package leaves out arrays and objects.

PHP's export callback is an iterator adapter: `map` to reshape each item, `filter_map` to skip some.

```rust,ignore
use laravel_fast_excel::{FastExcel, Row};

FastExcel::rows(users.iter().filter(|user| user.active).map(|user| {
    Row::new()
        .with("Email", &user.email)
        .with("First Name", &user.first_name)
        .with("Signed up", user.created_at)
}))
.export("users.xlsx")?;
```

Rows that may fail, such as rows read lazily from the database, go through `try_rows`; the export
stops at the first error. As in the PHP package, the file is created before the rows are read, so
an error found while writing, such as a failing row or a sheet name the format refuses, leaves it
empty (XLSX) or partly written (CSV, ODS). Only several sheets to CSV are refused before the file
is touched.

### From a database cursor

A model's `cursor` streams its rows from one query. The export runs on a blocking thread and takes
them from the stream one at a time:

```rust,ignore
use laravel::stream::StreamExt;
use laravel_fast_excel::{FastExcel, Row};

let mut users = User::query().order_by(User::id).cursor();
let runtime = tokio::runtime::Handle::current();
laravel::task::spawn_blocking(move || {
    let rows = std::iter::from_fn(|| runtime.block_on(users.next()));
    FastExcel::try_rows(rows.map(|user| Row::from_serialize(&user?))).export("users.xlsx")
})
.await??;
```

laravel-rust runs a query again when its connection drops, but not a cursor: the export then stops
with the error, and has to start over.

### Downloads

`download` builds the file in memory and returns a `laravel::http::Download`, so a route returns it
as it is. Building a spreadsheet is blocking work, so in an async handler run it with
`laravel::task::spawn_blocking`, which keeps it off the threads that serve requests.

```rust,ignore
async fn export(State(app): State<App>) -> laravel::Result<Download> {
    let users = User::query().get().await?;
    laravel::task::spawn_blocking(move || FastExcel::data(users).download("users.xlsx")).await?
}
```

`to_bytes(Format::Csv)` gives the bytes instead, for storage or an attachment.

### Storage disks

`export` writes to a path on this machine. For a local disk, `Disk::path` gives that path; the
directory has to exist first. A disk with no local path, such as S3, returns `None`: put the bytes
there instead.

```rust,ignore
use laravel::storage;

let disk = storage::disk("local")?;
match disk.path("exports/users.xlsx")? {
    Some(path) => {
        disk.make_directory("exports").await?;
        laravel::task::spawn_blocking(move || FastExcel::data(users).export(path)).await??;
    }
    None => {
        let bytes = laravel::task::spawn_blocking(move || {
            FastExcel::data(users).to_bytes(Format::Xlsx)
        })
        .await??;
        disk.put("exports/users.xlsx", bytes).await?;
    }
}
```

### Several sheets

```rust,ignore
use laravel_fast_excel::{FastExcel, SheetCollection};

let sheets = SheetCollection::new()
    .sheet_data("Users", &users)
    .sheet_data("Projects", &projects);

FastExcel::sheets(sheets).export("report.xlsx")?;
```

A CSV file holds one sheet, so exporting several to CSV is an error. A sheet with no rows gets a
placeholder row, so XLSX and ODS keep it.

### Export options

```rust,ignore
use laravel_fast_excel::{Align, ColumnFormat, FastExcel, Style};

FastExcel::data(&users)
    .header_style(Style::new().bold().background_color(0x1F4E78).font_color(0xFFFFFF))
    .rows_style(Style::new().font_size(10.0))
    .column_styles([(2, Style::new().number_format("0.00").align(Align::Right))])
    .hide_columns_prefixed_with("_")     // `_internal` columns stay out of the file
    .column_format([("phone", ColumnFormat::String), ("price", ColumnFormat::Number)])
    .string_values()                      // every other number as text
    .escape_formulas()                    // `=...` is text, not a formula
    .auto_size_columns()                  // XLSX widths from the content, up to 60
    .column_widths([(0, 30.0)])
    .right_to_left()
    .without_headers()
    .limit_rows(1000)
    .export("users.xlsx")?;
```

## Import

```rust,ignore
use laravel_fast_excel::FastExcel;

let rows = FastExcel::new().import("users.xlsx")?;      // Vec<Row>, keyed by header
let email = &rows[0]["email"];                           // a Value

#[derive(serde::Deserialize)]
struct User {
    email: String,
    age: u32,
}
let users: Vec<User> = FastExcel::new().import_into("users.csv")?;
```

A `Row` keeps its columns in order. Each `Value` has the type the file stores: `Int`, `Float`,
`String`, `Bool`, `DateTime` or `Empty`. A CSV file stores only text, so its values are strings,
and `import_into` reads `"42"` into a number field.

A callback keeps what it returns and drops a row for which it returns `None`:

```rust,ignore
let users = FastExcel::new().import_with("users.xlsx", |row| {
    Some(NewUser {
        name: row["name"].to_string(),
        email: row["email"].to_string(),
    })
})?;
```

`import_with_sheet_name` passes the sheet's name too, as PHP's `withSheetContext` does.

An uploaded file imports as it is: its type comes from the name it had on the user's computer, then
from its content.

```rust,ignore
async fn upload(Form(form): Form<UploadForm>) -> laravel::Result<String> {
    // Reading the file blocks, so it runs on a blocking thread.
    let rows = laravel::task::spawn_blocking(move || FastExcel::new().import(&form.file)).await??;
    Ok(format!("{} rows", rows.len()))
}
```

### Into a table

Insert the rows of a file in one transaction. Since 0.5, laravel-rust runs a statement again when
its connection drops, inserts included, so outside a transaction a page of rows can be stored twice.
In a transaction nothing is repeated: the import fails, stores nothing and can run again.

```rust,ignore
use laravel::db::{self, Values};

let users: Vec<NewUser> =
    laravel::task::spawn_blocking(|| FastExcel::new().import_into("users.xlsx")).await??;

db::transaction(async |_| {
    for page in users.chunks(500) {
        let rows: Vec<Values> = page
            .iter()
            .map(|user| Values::new().set("name", user.name.clone()).set("email", user.email.clone()))
            .collect();
        db::table("users").insert(rows).await?;
    }
    Ok(())
})
.await?;
```

### Large files

`import_lazy` reads the sheet on a thread of its own and hands the rows over one at a time. It
refuses `transpose`, as the PHP package does:

```rust,ignore
for row in FastExcel::new().import_lazy("huge.xlsx")? {
    let row = row?;
    // ...
}
```

An XLSX file keeps each distinct text once, in a shared table, and its cells point into it. That
table is read whole before the first row, so its size, not the number of rows, sets the memory an
XLSX import needs. CSV files are read a row at a time; ODS, XLS and XLSB files are read whole.

### Sheets

```rust,ignore
let rows = FastExcel::new().sheet(3).import("book.xlsx")?;            // counted from 1
let rows = FastExcel::new().sheet_named("Users").import("book.xlsx")?;

for sheet in FastExcel::new().import_sheets("book.xlsx")? {
    println!("{}: {} rows", sheet.name, sheet.rows.len());
}
```

`import_sheets` gives a `Vec<Sheet>`, which turns back into a `SheetCollection` to export again.

### Import options

```rust,ignore
FastExcel::new()
    .start_row(3)                    // data starts at row 3; headers too, unless:
    .header_row(2)                   // headers on row 2
    .without_headers()               // columns named "0", "1", ...
    .limit_rows(100)
    .limit_columns("D")?             // or a number: 4
    .only_columns(["A", "C", "F"])?  // pick columns, in this order
    .transpose()
    .configure_csv(';', '"', "ISO-8859-1", false)?
    .import("file.csv")?;
```

Empty headers become `column_N` after their sheet column, and repeated ones get a suffix: `name`,
`name_2`. A row shorter than the headers is padded with empty values, and a longer one is cut.

## Comparison with the PHP package

| PHP | Rust | Notes |
| --- | --- | --- |
| `new FastExcel($data)`, `->data($data)` | `FastExcel::data(items)`, `rows`, `try_rows` | Items are anything `Serialize`; `Row` builds a row by hand. |
| `(new FastExcel)->import(...)` | `FastExcel::new().import(...)` | |
| `export($path, $callback)` | `export(path)` | The callback is `map`/`filter_map` on the items. |
| `download($name, $callback)` | `download(name)` | Built in memory, then returned as a `Download`. |
| `import($path, $callback)` | `import`, `import_with`, `import_into` | A callback returns `Option`: `None` drops the row, as a falsy result does. |
| `importLazy` | `import_lazy` | An iterator over `Result<Row>`, read on its own thread. |
| `importSheets`, `withSheetsNames` | `import_sheets` | Every `Sheet` carries its name. |
| `withSheetContext` | `import_with_sheet_name` | |
| `SheetCollection` | `SheetCollection` | Named sheets; `unnamed_sheet` for `Sheet1`, `Sheet2`, ... |
| `sheet($n)` | `sheet(n)`, `sheet_named(name)` | A sheet the file doesn't have imports as no rows, as in PHP. |
| Cell values on import | `Value` | XLSX and CSV are read as OpenSpout reads them: rows as wide as the sheet's dimension, cells typed by their number format (`Value::DateTime`, `Value::Interval` for `[h]:mm:ss`), `Value::Null` for errors, text starting with `=` and the padding of short rows, and PHP's `fgetcsv()` quoting rules. |
| `withoutHeaders`, `startRow`, `headerRow`, `limitRows`, `transpose` | same, in snake case | `limit_rows` and `transpose` apply to export too, as in PHP. |
| `transpose()` with an import callback: the callback runs before transposing | the callback runs on the transposed rows | A callback's results can be any type, which can't be transposed. Without `transpose`, the callback runs as each row is read. |
| `export` with rows that fail | the same: the error is returned and the file is left empty or partly written | Several sheets to CSV are refused before the file is opened; other errors, sheet names included, come after it is emptied, as in PHP. |
| OpenSpout can cache a large XLSX shared strings table in temporary files | the table is held in memory | calamine, the XLSX reader, works that way; rows still stream. |
| `limitColumns`, `onlyColumns` | `limit_columns`, `only_columns` | Return an error for an invalid or repeated column, as PHP throws. |
| `configureCsv($delimiter, $enclosure, $encoding, $bom)` | `configure_csv(...)` | Encodings by WHATWG label. A written CSV starts with a UTF-8 byte order mark unless `bom` is `false`, as in PHP. CSV is always written in UTF-8, as OpenSpout writes it. |
| `headerStyle`, `rowsStyle`, `setColumnStyles`, `setHeaderColumnStyles` | `header_style`, `rows_style`, `column_styles`, `header_column_styles` | `Style` covers font, colors, wrapping, alignment and number format. Styles apply to XLSX only. |
| `hideColumnsPrefixedWith`, `stringValues`, `setColumnFormat`, `escapeFormulas`, `autoSizeColumns`, `rightToLeft` | same, in snake case | `column_format` takes `ColumnFormat::String` or `Number`. `auto_size_columns_between(min, max)` sets the bounds. |
| `configureOptionsUsing(fn ($o) => $o->setColumnWidth(...))` | `column_widths([(column, width)])` | XLSX only. |
| `configureReaderUsing`, `configureWriterUsing`, `configureOptionsUsing` | none | There is no OpenSpout to configure. |
| Carbon dates | `laravel::time::civil::DateTime` | Mark struct fields with `#[serde(with = "laravel_fast_excel::datetime")]` to write date cells. |
| Booleans are dropped from exported rows | written as boolean cells | `1`/`0` in CSV. |
| A string starting with `=` in the header is a formula | the header is always text | |
| Formulas in ODS exports | written as text | ODS formulas use their own syntax. |
| Imported formula cells | their computed values | As in PHP. |

## Development

`scripts/check` runs formatting, clippy, the tests, the docs and a publish dry run. See
[AGENTS.md](AGENTS.md) for the conventions.

The crate runs no queries of its own. `tests/database.rs` checks the examples above that read from
or write to a database, on in-memory SQLite and, when their URL is set, on PostgreSQL and MySQL,
where it also loses the connection. Each test replaces the `users` table of the URL's database:

```sh
FAST_EXCEL_TEST_POSTGRES_URL=postgres://postgres:secret@127.0.0.1/fast_excel_test \
  cargo test --test database postgres -- --ignored --test-threads=1
FAST_EXCEL_TEST_MYSQL_URL=mysql://root:secret@127.0.0.1/fast_excel_test \
  cargo test --test database mysql -- --ignored --test-threads=1
```

## License

MIT, as the PHP package.
