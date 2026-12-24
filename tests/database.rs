//! The README's database examples: exporting a query and a cursor, and importing a file into a
//! table. This crate runs no queries of its own; the application does, around it.
//!
//! laravel-rust 0.5 repeats a statement once when its connection drops, except a cursor and a
//! statement inside a transaction. So these tests also lose the connection, on the databases that
//! have one, and check that no row is exported twice, left out in silence, or stored twice.
//!
//! SQLite runs in memory. The servers' tests are ignored by default:
//!
//! ```sh
//! FAST_EXCEL_TEST_POSTGRES_URL=postgres://postgres:secret@127.0.0.1/fast_excel_test \
//!   cargo test --test database postgres -- --ignored --test-threads=1
//! FAST_EXCEL_TEST_MYSQL_URL=mysql://root:secret@127.0.0.1/fast_excel_test \
//!   cargo test --test database mysql -- --ignored --test-threads=1
//! ```
//!
//! Each test replaces the `users` table of the URL's database.

#![allow(missing_docs)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use laravel::Application;
use laravel::config::database::ConnectionConfig;
use laravel::db::{self, Values};
use laravel::model::model;
use laravel::stream::{BoxStream, StreamExt};
use laravel::time::civil::DateTime;
use laravel_fast_excel::{FastExcel, Format, Row, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const FORMATS: [Format; 3] = [Format::Xlsx, Format::Ods, Format::Csv];

#[model]
pub struct User {
    pub id: i64,
    pub name: String,
    pub email: Option<String>,
    pub score: f64,
    pub active: bool,
    #[serde(with = "laravel_fast_excel::datetime")]
    pub joined_at: DateTime,
}

/// A user as a file holds it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct Person {
    id: i64,
    name: String,
    email: Option<String>,
    score: f64,
    active: bool,
    #[serde(with = "laravel_fast_excel::datetime")]
    joined_at: DateTime,
}

/// The users in the table, by id.
async fn stored() -> laravel::Result<Vec<Person>> {
    let users = User::query().order_by(User::id).get().await?;
    Ok(users
        .into_iter()
        .map(|user| Person {
            id: user.id,
            name: user.name,
            email: user.email,
            score: user.score,
            active: user.active,
            joined_at: user.joined_at,
        })
        .collect())
}

fn person(id: i64) -> Person {
    Person {
        id,
        name: format!("User {id} {}", "ñ".repeat(100)),
        email: (id % 2 == 0).then(|| format!("user{id}@example.com")),
        score: 7.25,
        active: id % 3 == 0,
        joined_at: "2024-01-31T10:20:30".parse().unwrap(),
    }
}

fn values(user: &Person) -> Values {
    Values::new()
        .set("id", user.id)
        .set("name", user.name.clone())
        .set("email", user.email.clone())
        .set("score", user.score)
        .set("active", user.active)
        .set("joined_at", user.joined_at)
}

fn app(connection: &str, url: &str) -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DB_CONNECTION", connection)
        .with_env("DATABASE_URL", url)
        .create()
}

/// An empty `users` table.
async fn create_table() -> laravel::Result<()> {
    let connection = db::default_connection()?;
    connection.schema().drop_if_exists("users").await?;
    connection
        .schema()
        .create("users", |table| {
            table.id();
            table.string("name");
            table.string("email").nullable();
            table.double("score");
            table.boolean("active");
            table.date_time("joined_at");
        })
        .await
}

/// Users 1 to `count`.
async fn seed(count: i64) -> laravel::Result<Vec<Person>> {
    let users: Vec<Person> = (1..=count).map(person).collect();
    for page in users.chunks(500) {
        db::table("users")
            .insert(page.iter().map(values).collect::<Vec<_>>())
            .await?;
    }
    Ok(users)
}

fn file(dir: &tempfile::TempDir, format: Format) -> PathBuf {
    dir.path().join(format!("users.{}", format.extension()))
}

/// The README's export of a cursor.
async fn export_cursor(
    mut users: BoxStream<'static, laravel::Result<User>>,
    path: PathBuf,
) -> laravel::Result<PathBuf> {
    let runtime = tokio::runtime::Handle::current();
    laravel::task::spawn_blocking(move || {
        let rows = std::iter::from_fn(|| runtime.block_on(users.next()));
        FastExcel::try_rows(rows.map(|user| Row::from_serialize(&user?))).export(path)
    })
    .await?
}

/// The README's import into a table.
async fn import_users(path: PathBuf) -> laravel::Result<()> {
    let users: Vec<Person> =
        laravel::task::spawn_blocking(move || FastExcel::new().import_into(path)).await??;
    db::transaction(async |_| {
        for page in users.chunks(500) {
            db::table("users")
                .insert(page.iter().map(values).collect::<Vec<_>>())
                .await?;
        }
        Ok(())
    })
    .await
}

async fn exports_a_query() -> laravel::Result<()> {
    create_table().await?;
    let seeded = seed(3).await?;
    let dir = tempfile::tempdir()?;
    for format in FORMATS {
        let users = User::query().order_by(User::id).get().await?;
        let path = file(&dir, format);
        let bytes = laravel::task::spawn_blocking(move || FastExcel::data(users).to_bytes(format))
            .await??;
        std::fs::write(&path, bytes)?;
        let read: Vec<Person> = FastExcel::new().import_into(path)?;
        assert_eq!(read, seeded, "{format:?}");
    }
    Ok(())
}

async fn exports_a_cursor() -> laravel::Result<()> {
    create_table().await?;
    let seeded = seed(1200).await?;
    let dir = tempfile::tempdir()?;
    for format in FORMATS {
        let cursor = User::query().order_by(User::id).cursor();
        let path = export_cursor(cursor, file(&dir, format)).await?;
        let read: Vec<Person> = FastExcel::new().import_into(&path)?;
        assert_eq!(read, seeded, "{format:?}");
    }
    // A date column is a date cell, and a NULL an empty one.
    let rows = FastExcel::new().import(file(&dir, Format::Xlsx))?;
    assert_eq!(
        rows[0]["joined_at"],
        Value::DateTime("2024-01-31T10:20:30".parse().unwrap())
    );
    assert_eq!(rows[0]["email"].to_string(), "");
    Ok(())
}

async fn imports_into_a_table() -> laravel::Result<()> {
    let users: Vec<Person> = (1..=1200).map(person).collect();
    let dir = tempfile::tempdir()?;
    for format in FORMATS {
        create_table().await?;
        let path = FastExcel::data(&users).export(file(&dir, format))?;
        import_users(path.clone()).await?;
        assert_eq!(stored().await?, users, "{format:?}");

        // The second import repeats the keys, so it fails and stores nothing.
        db::table("users").filter(User::id.le(600)).delete().await?;
        let error = import_users(path).await.unwrap_err();
        assert!(db::is_unique_violation(&error), "{error:?}");
        assert_eq!(db::table("users").count().await?, 600, "{format:?}");
    }
    Ok(())
}

/// A proxy in front of the database server that closes a connection once it has passed on a number
/// of bytes of the server's replies.
#[derive(Clone, Default)]
struct Proxy {
    /// The bytes left to pass on, while a loss is due.
    budget: Arc<Mutex<Option<usize>>>,
    losses: Arc<AtomicUsize>,
}

impl Proxy {
    /// Start the proxy and connect the application's database through it.
    async fn start() -> laravel::Result<Self> {
        let driver = db::default_connection()?.driver();
        let url = server_url(driver == db::Driver::Postgres);
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let (url, server) = through(&url, listener.local_addr()?.port());
        let proxy = Self::default();
        let serving = proxy.clone();
        tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                tokio::spawn(serving.clone().serve(client, server.clone()));
            }
        });
        db::manager().add_connection("proxied", ConnectionConfig::new(url));
        Ok(proxy)
    }

    /// Lose the connection after `bytes` more bytes of replies: with 0, the server runs the next
    /// message and its reply is lost.
    fn lose_after(&self, bytes: usize) {
        *self.budget.lock().unwrap_or_else(PoisonError::into_inner) = Some(bytes);
    }

    fn losses(&self) -> usize {
        self.losses.load(Ordering::SeqCst)
    }

    /// Whether a reply of this many bytes is the one to lose.
    fn loses(&self, bytes: usize) -> bool {
        let mut budget = self.budget.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(left) = *budget else { return false };
        *budget = left.checked_sub(bytes);
        if budget.is_none() {
            self.losses.fetch_add(1, Ordering::SeqCst);
        }
        budget.is_none()
    }

    async fn serve(self, mut client: TcpStream, server: String) -> std::io::Result<()> {
        let mut server = TcpStream::connect(server).await?;
        let (mut from_client, mut from_server) = (vec![0; 16384], vec![0; 16384]);
        loop {
            tokio::select! {
                read = client.read(&mut from_client) => match read? {
                    0 => return Ok(()),
                    read => server.write_all(&from_client[..read]).await?,
                },
                read = server.read(&mut from_server) => match read? {
                    0 => return Ok(()),
                    read if self.loses(read) => return Ok(()),
                    read => client.write_all(&from_server[..read]).await?,
                },
            }
        }
    }
}

/// `url` pointed at `port` on this machine without TLS, and the server it named.
fn through(url: &str, port: u16) -> (String, String) {
    let (default_port, plain) = if url.starts_with("mysql") {
        (":3306", "ssl-mode=disabled")
    } else {
        (":5432", "sslmode=disable")
    };
    let start = url.find("://").expect("a URL") + 3;
    let end = url[start..].find('/').map_or(url.len(), |at| start + at);
    let host = url[start..end]
        .rfind('@')
        .map_or(start, |at| start + at + 1);
    let mut server = url[host..end].to_owned();
    if !server.contains(':') {
        server.push_str(default_port);
    }
    let path = url[end..].split('?').next().unwrap_or_default();
    (
        format!("{}127.0.0.1:{port}{path}?{plain}", &url[..host]),
        server,
    )
}

/// A query whose connection drops is repeated, and the export has each row once.
async fn exports_a_query_once_after_a_lost_connection() -> laravel::Result<()> {
    create_table().await?;
    let seeded = seed(3).await?;
    let proxy = Proxy::start().await?;
    let query = db::connection("proxied")?.table("users").order_by("id");
    query.get::<User>().await?;

    proxy.lose_after(0);
    let users = query.get::<User>().await?;
    assert_eq!(proxy.losses(), 1);
    let bytes = FastExcel::data(users).to_bytes(Format::Xlsx)?;
    let dir = tempfile::tempdir()?;
    let path = file(&dir, Format::Xlsx);
    std::fs::write(&path, bytes)?;
    let read: Vec<Person> = FastExcel::new().import_into(path)?;
    assert_eq!(read, seeded);
    Ok(())
}

/// A cursor whose connection drops isn't repeated: the export stops with the error, never with a
/// file that looks whole.
async fn a_cursor_that_loses_its_connection_fails_the_export() -> laravel::Result<()> {
    create_table().await?;
    seed(20_000).await?;
    let proxy = Proxy::start().await?;
    let query = db::connection("proxied")?.table("users").order_by("id");
    let dir = tempfile::tempdir()?;
    for (losses, format) in (1..).zip(FORMATS) {
        query.clone().limit(1).get::<User>().await?;
        proxy.lose_after(100_000);
        let read = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&read);
        let cursor = query.cursor::<User>().inspect(move |user| {
            counted.fetch_add(usize::from(user.is_ok()), Ordering::SeqCst);
        });
        let error = export_cursor(Box::pin(cursor), file(&dir, format))
            .await
            .unwrap_err();
        // Not `db::is_lost_connection`: it's false when the loss cuts a message of the server's.
        let error = error.to_string();
        assert!(error.contains("Connection: proxied"), "{format:?}: {error}");
        assert_eq!(proxy.losses(), losses, "{format:?}");
        let read = read.load(Ordering::SeqCst);
        assert!((1..20_000).contains(&read), "{format:?}: {read} rows");
    }
    Ok(())
}

/// An import in a transaction whose connection drops stores nothing, so it can run again.
async fn an_import_that_loses_its_connection_stores_nothing() -> laravel::Result<()> {
    create_table().await?;
    let users: Vec<Person> = (1..=10).map(person).collect();
    let proxy = Proxy::start().await?;
    let import = async |lose: bool| {
        let connection = db::connection("proxied")?;
        connection
            .transaction(async |_| {
                for (index, page) in users.chunks(5).enumerate() {
                    if lose && index == 1 {
                        proxy.lose_after(0);
                    }
                    // Without the ids, a repeated insert would store its rows twice.
                    let page = page
                        .iter()
                        .map(|user| {
                            Values::new()
                                .set("name", user.name.clone())
                                .set("score", user.score)
                                .set("active", user.active)
                                .set("joined_at", user.joined_at)
                        })
                        .collect::<Vec<_>>();
                    connection.table("users").insert(page).await?;
                }
                Ok(())
            })
            .await
    };
    let error: laravel::Error = import(true).await.unwrap_err();
    assert!(db::is_lost_connection(&error), "{error:?}");
    assert_eq!(proxy.losses(), 1);
    assert_eq!(db::table("users").count().await?, 0);
    import(false).await?;
    assert_eq!(db::table("users").count().await?, 10);
    Ok(())
}

fn server_url(postgres: bool) -> String {
    let name = if postgres {
        "FAST_EXCEL_TEST_POSTGRES_URL"
    } else {
        "FAST_EXCEL_TEST_MYSQL_URL"
    };
    std::env::var(name).unwrap_or_else(|_| panic!("set {name} to run this test"))
}

/// The named scenarios as tests, each with the attribute given: the servers' need `#[ignore]`, and
/// SQLite's `#[cfg(test)]` changes nothing.
macro_rules! tests {
    (#[$attribute:meta] $module:ident = $app:expr; $($name:ident),* $(,)?) => {
        mod $module {
            fn create() -> laravel::Application {
                $app
            }

            $(
                #[laravel::test(app = create)]
                #[$attribute]
                async fn $name() -> laravel::Result<()> {
                    super::$name().await
                }
            )*
        }
    };
}

tests!(
    #[cfg(test)]
    sqlite = super::app("sqlite", "sqlite::memory:");
    exports_a_query,
    exports_a_cursor,
    imports_into_a_table,
);

tests!(
    #[ignore = "needs FAST_EXCEL_TEST_POSTGRES_URL"]
    postgres = super::app("postgres", &super::server_url(true));
    exports_a_query,
    exports_a_cursor,
    imports_into_a_table,
    exports_a_query_once_after_a_lost_connection,
    a_cursor_that_loses_its_connection_fails_the_export,
    an_import_that_loses_its_connection_stores_nothing,
);

tests!(
    #[ignore = "needs FAST_EXCEL_TEST_MYSQL_URL"]
    mysql = super::app("mysql", &super::server_url(false));
    exports_a_query,
    exports_a_cursor,
    imports_into_a_table,
    exports_a_query_once_after_a_lost_connection,
    a_cursor_that_loses_its_connection_fails_the_export,
    an_import_that_loses_its_connection_stores_nothing,
);
