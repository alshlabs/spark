# Rust

Architecture and conventions for the Rust server under `src/`.

# Layout

| Path | Holds |
|---|---|
| `src/main.rs` | Process entrypoint: global set up, the top-level CLI, hand-off to a `cmd` entrypoint. |
| `src/cmd/<name>/main.rs` | One CLI subcommand and its CLI arguments (e.g. `spark serve` runs `src/cmd/serve/main.rs`). |
| `src/cmd/<name>/*` | Code used only by that subcommand. |
| `src/cmd/serve/main.rs` | The HTTP server: route table and static file server. |
| `src/cmd/serve/handlers/` | One file per route, named `<path>_<method>.rs` (e.g. `api_health_live_get.rs` for `GET /api/healthy/live`), re-exported from `mod.rs`. Shared handler state is `HandlerContext`. |
| `src/platform/<package>/` | Packages shared across entrypoints. |
| `src/repository/` | Persistence, only when the application needs a database. |

# Architecture

The code is split into three layers. A layer imports only its own layer or a layer below it:

| Layer | Path | May import |
|---|---|---|
| 1. Entrypoint | `src/main.rs`, `src/cmd/` | 1, 2, 3 |
| 2. Platform | `src/platform/` | 2, 3 |
| 3. Repository | `src/repository/` | 3 |

Layers are modules of one crate, so the compiler enforces neither this rule nor the absence of cycles; check the `use` lines.

## Layer 1: entrypoint

`src/main.rs` and `src/cmd/<name>/`: each subcommand's `main.rs` and, for `serve`, its handlers.

- Owns initialization, configuration, dependency injection (constructor parameters, no framework) and orchestration.
- Use cases live in handlers: parse the request, call platform and repository functions, map the result to the response.
- A `cmd` entrypoint never imports another `cmd` entrypoint, and a handler never calls another handler. Code two of them need moves to layer 2.

## Layer 2: platform

`src/platform/<package>/`: packages with one well-defined responsibility each, designed as if they were standalone crates.

- Contract first: write the public API to serve the responsibility, then the implementation. The public API is what the package is measured against and what its tests exercise.
- Layer 1 orchestrates business logic by calling these public APIs.
- Packages may use each other's public APIs, without cycles.

## Layer 3: repository

`src/repository/`: all persistence, shared in one place so it stays centralized. It exists only when the application needs a database. No SQL outside this layer.

```
src/repository/
  mod.rs        module declarations, re-exports, RepositoryError and migrate_all
  <table>.rs    one per table or group of tables that change together
```

- Uses `sqlx` through `sqlx::AnyPool`, so one build runs on every backend enabled in `Cargo.toml` (Postgres and SQLite). The connection URL chooses the backend at runtime. Write SQL every enabled backend accepts; no backend-specific types or syntax.
- Repository functions are free functions, not a struct or trait. Each takes a connection as its first parameter (`conn: &mut AnyConnection`), never a pool, and never opens a transaction. Both a pooled connection and a transaction dereference to `AnyConnection`, so the caller decides what is atomic. Pass the connection on as `&mut *conn` for each query.
- Each `<table>.rs` has a `pub(super) async fn migrate(conn: &mut AnyConnection) -> Result<(), RepositoryError>` that creates its tables if they do not exist (`CREATE TABLE IF NOT EXISTS`) and applies every later schema change as a migration step after it. Never edit a released `CREATE` statement; add a step.
- `mod.rs` declares the private submodules, re-exports their public functions and types (`pub use users::get_user;`), defines `RepositoryError`, the one error type every repository file shares, and contains one function: `migrate_all`, which calls every file's `migrate` in dependency order.
- `src/cmd/serve/main.rs` connects at startup, after `sqlx::any::install_default_drivers()`, runs `repository::migrate_all` inside one transaction before serving requests, and puts the `AnyPool` in `HandlerContext` as `db`.
- Transactions belong to layer 1. A handler that only reads acquires a connection; a handler that writes opens one transaction at its top with `pool.begin()`, passes `&mut tx` to every call (deref coercion turns it into `&mut AnyConnection`), and commits at the end. Dropping the transaction without committing rolls it back. Layers 2 and 3 take `&mut AnyConnection` and never open their own.

```rust
// a handler in src/cmd/serve/handlers/
let mut tx = ctx.db.begin().await?;
let user = repository::insert_user(&mut tx, &new_user).await?;
repository::create_session(&mut tx, &user.id).await?;
tx.commit().await?;

let user = repository::get_user(&mut ctx.db.acquire().await?, id).await?;
```

```rust
// src/repository/mod.rs
#[cfg(test)]
mod test;
mod users;

use sqlx::AnyConnection;

pub use users::User;
pub use users::get_user;

/// Failure to read or write the database.
#[derive(Debug, thiserror::Error)]
pub enum RepositoryError {
  #[error("unable to migrate the database")]
  Migrate(#[source] sqlx::Error),
  #[error("unable to read user")]
  GetUser(#[source] sqlx::Error),
}

/// Creates or upgrades every table the repository owns.
pub async fn migrate_all(conn: &mut AnyConnection) -> Result<(), RepositoryError> {
  users::migrate(&mut *conn).await
}
```

## Modules

- Submodules private; public items re-exported from the parent `mod.rs` (`mod x; pub use x::Y;`). Use `pub(crate)` for items shared inside the crate.
- No crate-level `allow(dead_code)`.
- Name what a module provides, not what it contains. Not `utils`, `types`, `models`, `common`, `helpers`.

## Errors

- `cmd` entrypoints may return `anyhow::Result`.
- Every `platform` package, and the repository, defines its own error type with `thiserror`, even when it has a single error. No `anyhow` or `Box<dyn Error>` in a layer 2 or 3 public signature. Variants name the operation that failed and carry the cause as `#[source]`.

## Traits

Concrete by default. A trait is justified only by two real implementations or by injecting nondeterminism.

## Tests

- A `platform` package's or the repository's tests live in a `#[cfg(test)] mod test` submodule and import only the items its `mod.rs` re-exports. Algorithmic code may also have internal tests.
- Repository tests run against an in-memory SQLite database (`sqlite::memory:`) after `migrate_all`, on one connection: each new in-memory connection is a separate, empty database.
- Test the platform and repository code handlers call rather than the handlers.

# Rust conventions

These rules win over the shortest diff. Where they overlap with *Architecture*, *Architecture* decides.

## Safety and correctness

Non-test code contains no `unsafe` and nothing that can panic.

- No `unsafe` blocks, functions, traits or impls (`unsafe_code = "forbid"`). This also rules out manual `Send`/`Sync` impls.
- No `unwrap`, `expect`, `panic!`, `unreachable!`, `todo!` or `unimplemented!`.
- No indexing or slicing (`v[i]`, `&v[a..b]`, `&s[a..b]`). Use `get`, `get_mut`, `first`, `split_first`, `chunks` or iterators, and propagate failure with `?`.
- Integer arithmetic that can overflow, underflow or divide by zero uses `checked_*` and handles `None`. Use `saturating_*` or `wrapping_*` only when that behavior is intended.
- Convert between integer types with `try_from`, not `as`. Do not assume `usize`, `u32` and `u64` convert losslessly into each other.
- A poisoned lock is an error to handle, not one to ignore.
- Handle enum variants explicitly. Adding a variant means updating every `match` on it. A `_ =>` arm is permitted when appropriate, never as a way to silently absorb future variants.

## Error handling

- `anyhow` only in `cmd`; layers 2 and 3 return typed errors (see *Architecture*, Errors).
- Never discard an error with `let _ =`, `.ok()` or an empty `Err` arm. If dropping one is genuinely correct, report it on stderr with `eprintln!`.
- Use bare `?` only when the caller can still tell what failed. Otherwise map into a variant that names the operation and returns the cause from `source()`.

## Ownership and API shape

- Restructure rather than reach for `clone()`, `Rc`, `Arc` or `RefCell` to get past the borrow checker.
- Take `&str`, `&[T]`, `impl AsRef<_>` or `impl Into<_>` instead of `String` or `Vec<T>` when ownership is not needed. Never `&String`, `&Vec<T>` or `&Box<T>` in a signature.
- Visibility as narrow as the use requires (see *Architecture*, Modules).
- Add `#[must_use]` where the surrounding crate uses it.
- Generics over `dyn Trait`; traits only as *Architecture*, Traits allows. No `Box<dyn …>` on a hot path.

## Async and concurrency

- No blocking inside `async fn`: `std::fs`, `std::thread::sleep`, long sync-mutex sections and CPU-bound loops use the async equivalent or `spawn_blocking`.
- Never hold a `MutexGuard`, `RefCell` borrow or other non-`Send` value across `.await`.
- Every spawned task's `JoinHandle` is awaited or its errors are otherwise observed.
- Calls to external systems have a timeout and handle cancellation.

## Performance

- No allocation in hot loops. Avoid `collect()`ing into an intermediate `Vec` only to iterate it again. No repeated `to_string()`/`to_owned()`. Use `write!` into an existing buffer where `format!` would allocate.
- Use an existing indexed structure instead of a linear scan.

## Security

- Validate untrusted input before it reaches `std::process::Command`, a filesystem path or deserialization. SQL takes untrusted values as bound parameters, never by string interpolation.
- No secrets or credentials in source, config files or log lines.
- New dependencies: none with known advisories, none without recent maintenance, none that duplicate an existing dependency.

## Style

- Prefer a `for` loop over an iterator chain once the chain does more than one simple step. A short chain such as `.iter().map(f).collect()` or `.filter(p).count()` is fine. Use a loop when the body has branches, side effects, early returns or error handling, needs more than one accumulator, or would need closures nested inside the chain.

## Tests

- Tests exercise a module's public API (see *Architecture*, Tests).
- New non-trivial logic (a branch, a loop, a parser, a security check) is covered through the public API: the fewest tests that exercise each behavior it adds and each edge case it handles. Trivial changes need none.
- A bug fix leaves a test that fails without the fix.

## Comments

Do not leave comments unless absolutely necessary. The default is no comment; code carries the meaning. A comment earns its place only when it states something the code cannot — a non-obvious reason, a constraint, or an OS or external-tool quirk — and nothing else will do.

- Never comment the obvious: no narration of the next line, no restating a name, type or signature, no section banners or `//` separators.
- When in doubt, omit the comment. A missing comment is the normal case; an added one must be defensible.
- Comment intent or a reason, never a description of what the code does — if a comment merely restates the code, delete the comment, not the code.
- Doc comments are required on public items. Keep them to what the name and type do not already say; do not add them to private items that read clearly.
- Add a comment only when omitting it would plausibly cause a wrong "fix" later.
- Leave existing comments alone. Removing or rewriting them is a separate, explicit request.

# Validation

A change to Rust code or a manifest is unfinished until it compiles, passes clippy and the tests, and is formatted. The verifier runs this procedure:

1. `cargo check --quiet --all-targets`; fix errors.
2. `cargo clippy --quiet --all-targets -- -D warnings`; fix warnings (`cargo clippy --fix --all-targets --allow-dirty` first, then by hand).
3. `cargo test --quiet`; fix failures. Never weaken or delete a test to make it pass.
4. `cargo xfmt` (`cargo install cargo-xfmt`).
5. Repeat from 1 until all pass, at most 5 iterations. Report a short summary: pass, or the remaining error and what was tried.

# Commands

| Command | Purpose |
|---|---|
| `cargo build --quiet` | Build. |
| `cargo test --quiet` | Run all tests. |
| `bin/spark serve` | Run the server from source. |
| `bin/sparkw serve` | Run it and restart on `.rs` changes (needs `watchexec`). |
