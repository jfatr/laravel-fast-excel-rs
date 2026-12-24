//! The README's upload and download routes, in an application whose requests are in Spanish: the
//! language laravel-rust 0.5 gives a request changes no number, date or boolean of a file.

#![allow(missing_docs)]

use laravel::Application;
use laravel::http::client::Attachment;
use laravel::http::{Download, UploadedFile};
use laravel::lang;
use laravel::routing::Router;
use laravel::testing::MakesHttpRequests;
use laravel::validation::Valid;
use laravel_fast_excel::{FastExcel, Format, Row};

#[laravel::input]
#[validate(anyone)]
struct UploadForm {
    #[validate(required)]
    file: UploadedFile,
}

fn rows() -> [Row; 2] {
    [
        Row::new()
            .with("name", "Ada")
            .with("price", 1234.5)
            .with("active", true)
            .with(
                "joined",
                laravel::time::civil::date(2024, 1, 31).at(10, 20, 30, 0),
            )
            .with("note", None::<String>),
        Row::new()
            .with("name", "Íñigo")
            .with("price", 0.25)
            .with("active", false)
            .with(
                "joined",
                laravel::time::civil::date(2023, 6, 1).at(8, 0, 0, 0),
            )
            .with("note", "x"),
    ]
}

fn json(rows: &[Row]) -> String {
    let rows: Vec<_> = rows.iter().map(Row::to_json).collect();
    serde_json::Value::from(rows).to_string()
}

async fn upload(Valid(form): Valid<UploadForm>) -> laravel::Result<String> {
    lang::set_locale("es");
    let rows = laravel::task::spawn_blocking(move || {
        assert_eq!(lang::locale(), "es");
        FastExcel::new().import(&form.file)
    })
    .await??;
    Ok(json(&rows))
}

async fn download() -> laravel::Result<Download> {
    lang::set_locale("es");
    laravel::task::spawn_blocking(|| FastExcel::rows(rows()).download("users.csv")).await?
}

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_routing(|routing, _| {
            routing.api(|route: &mut Router| {
                route.post("/upload", upload);
                route.get("/download", download);
            });
        })
        .create()
}

#[laravel::test(app = app)]
async fn an_uploaded_file_imports_the_same_in_another_language(
    app: Application,
) -> laravel::Result<()> {
    for format in [Format::Xlsx, Format::Ods, Format::Csv] {
        let bytes = FastExcel::rows(rows()).to_bytes(format)?;
        let path = tempfile::tempdir()?;
        let path = path.path().join("users");
        std::fs::write(&path, &bytes)?;
        let expected = json(&FastExcel::new().import(&path)?);
        assert!(expected.contains("1234.5"), "{expected}");

        let name = format!("users.{}", format.extension());
        let response = app
            .post("/api/upload")
            .attach("file", Attachment::from_data(bytes, name))
            .await;
        response.assert_ok();
        assert_eq!(response.text(), expected, "{format:?}");
    }
    Ok(())
}

#[laravel::test(app = app)]
async fn a_download_is_the_same_in_another_language(app: Application) {
    let response = app.get("/api/download").await;
    response.assert_ok();
    assert_eq!(
        response.text().trim_start_matches('\u{FEFF}'),
        "name,price,active,joined,note\n\
         Ada,1234.5,1,2024-01-31 10:20:30,\n\
         Íñigo,0.25,0,2023-06-01 08:00:00,x\n"
    );
}
