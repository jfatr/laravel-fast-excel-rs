# laravel-fast-excel

Fast XLSX, ODS and CSV import and export for [laravel-rust](https://docs.rs/laravel-rust), ported
from [`rap2hpoutre/fast-excel`](https://github.com/rap2hpoutre/fast-excel).

Exports stream their rows: an XLSX file is written in constant memory, so a large table can be
exported straight from a database cursor. Imports read XLSX and CSV files a row at a time, and also
read ODS, XLS and XLSB files.

```toml
[dependencies]
laravel = { package = "laravel-rust", version = "0.2" }
laravel-fast-excel = "0.1"
```

Requires Rust 1.99 and laravel-rust 0.2.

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
stops at the first error.

### Downloads

`download` builds the file in memory and returns a `laravel::http::Download`, so a route returns it
as it is.

```rust,ignore
async fn export(State(app): State<App>) -> laravel::Result<Download> {
    let users = User::query().get().await?;
    FastExcel::data(users).download("users.xlsx")
}
```

`to_bytes(Format::Csv)` gives the bytes instead, for storage or an attachment.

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
    let rows = FastExcel::new().import(&form.file)?;
    Ok(format!("{} rows", rows.len()))
}
```

### Large files

`import_lazy` reads the sheet on a thread of its own and hands the rows over one at a time:

```rust,ignore
for row in FastExcel::new().import_lazy("huge.xlsx")? {
    let row = row?;
    // ...
}
```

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
| `sheet($n)` | `sheet(n)`, `sheet_named(name)` | |
| `withoutHeaders`, `startRow`, `headerRow`, `limitRows`, `transpose` | same, in snake case | `limit_rows` and `transpose` apply to export too, as in PHP. |
| `limitColumns`, `onlyColumns` | `limit_columns`, `only_columns` | Return an error for an invalid column, as PHP throws. |
| `configureCsv($delimiter, $enclosure, $encoding, $bom)` | `configure_csv(...)` | Encodings by WHATWG label. CSV is always written in UTF-8, as OpenSpout writes it. |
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

## License

MIT, as the PHP package.
