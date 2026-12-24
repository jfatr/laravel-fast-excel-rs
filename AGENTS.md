# Conventions for laravel-fast-excel

This crate is a package for [laravel-rust](https://docs.rs/laravel-rust), a port of
[`rap2hpoutre/fast-excel`](https://github.com/rap2hpoutre/fast-excel). It follows the conventions
of the other laravel-rust packages and of the framework itself. Review every change against these
rules.

## Rust API

1. Follow the [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/).
2. Every public type implements `Debug` (the `missing_debug_implementations` lint enforces it).
3. Every public item has documentation (`missing_docs`). A public function whose result fails documents
   its failures in an `# Errors` section (`clippy::missing_errors_doc`, part of `clippy::pedantic`).
4. Expected failures return `laravel::Error`, never panic. A panic is acceptable only for a broken
   invariant of this crate, with `unreachable!` and the reason.
5. No `unsafe` (`unsafe_code = "forbid"`).
6. Method names follow the PHP package in snake case (`hideColumnsPrefixedWith` →
   `hide_columns_prefixed_with`). PHP's callbacks become iterator adapters on export and closures on
   import; PHP's loosely typed arguments become typed ones (`Column`, `ColumnFormat`, `Style`).

## laravel-rust

7. Depend on `laravel-rust` with a caret requirement (`version = "0.5"`), never an exact pin.
8. Use the framework's public facade (`laravel::…`), never one of its internal crates and never a
   `#[doc(hidden)]` item.

## Behaviour

9. Behaviour follows the PHP package unless the README's comparison table says otherwise.
10. Writing streams: an export never collects its rows, except to transpose them. XLSX goes through
    `rust_xlsxwriter` in constant-memory mode, ODS through the streaming writer in `src/export/ods.rs`,
    CSV through `csv`. Reading XLSX and CSV streams too; other formats are read whole by `calamine`.

## Tests and docs

11. A bug fix comes with a regression test. Tests write and read real files in a temporary directory,
    in every format the behaviour touches. The README's database examples are tested in
    `tests/database.rs`, on PostgreSQL and MySQL too (ignored unless their URL is set).
12. A change to the public API updates the README examples and the comparison table with the PHP
    package.
13. `Cargo.lock` stays committed, including for this library, so CI and advisory checks are reproducible.
14. Nothing is pushed or published without the maintainer's say-so.
15. `scripts/check` must pass: formatting, clippy with `-D warnings`, tests, doctests, docs with
    `-D warnings`, and `cargo publish --dry-run`.
