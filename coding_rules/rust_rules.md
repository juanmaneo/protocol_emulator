# Rust rules

These rules add to `generic_rules.md` and win over it for Rust. The baseline is the Rust edition
set in `Cargo.toml`, the toolchain pinned in `rust-toolchain.toml`, and the workspace lints.

## 1. Done means verified
1. Minimum: `cargo check` for each crate touched.
2. Full: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and the tests of the
   workspace.
3. Clippy warnings are errors. The workspace lints deny `clippy::all`, `unwrap_used`, `expect_used`,
   `panic` and `missing_const_for_fn`. Do not weaken them.
4. Each `#[allow(...)]` has a comment saying WHY.
5. Never write `#[allow(dead_code)]`. Delete dead code.

## 2. Errors
1. Propagate with `?`. Library code never calls `unwrap()`, `expect()` or `panic!` on a `Result` or an
   `Option` that can be empty. Delivered code has no `todo!()` or `unimplemented!()`.
2. Tests are the exception. In tests, `expect("what should have happened")` is the assertion.
3. Never swallow an error: no `let _ = fallible()`, no `.ok()`, no `.unwrap_or_default()`, no `is_ok()`
   and no `if let Ok(..)` that drops the `Err`. Only best-effort cleanup may, with a comment saying WHY.
4. Use typed errors through the whole call stack: one `thiserror` enum per crate or per module boundary,
   with `#[from]` or `#[source]` to keep the cause chain. Never use `String`, `bool`, `Option` or
   `Box<dyn Error>` as the error type mid-stack. Use `anyhow` only in a binary's `main` or in a test.
5. Call `to_string()` on an error only at the edges: CLI output or a log line.
6. A function that must return `io::Error` adds context with
   `io::Error::new(err.kind(), format!("{context}: {err}"))`. Never use `io::Error::other(text)`.
7. Every `?` is an error path. Each error path has a test.

## 3. Ownership and allocation
1. Borrow before cloning. Clone only when ownership is really needed, never to satisfy the borrow checker.
2. Parameters take the most general borrowed form: `&str` not `&String`, `&[T]` not `&Vec<T>`,
   `impl AsRef<Path>` for paths, `impl IntoIterator` when only iteration is needed.
3. Return owned values. Let the caller decide what to borrow.
4. Use `Rc` and `Arc` only for real shared ownership, and `RefCell` and `Mutex` only for real shared
   mutation. Keep lock scopes short. Never hold a lock across `.await`.
5. Use iterators instead of index loops. Call `collect()` only when a collection is really needed.

## 4. Types and naming
1. Never shadow a variable, also in an inner scope. Clippy does not catch it; review does.
2. Make invalid states unrepresentable: enums instead of bool flags, newtypes for units and identifiers,
   validated constructors that return `Result`.
3. No lossy `as` casts between numeric types. Use `From` or `TryFrom`. Use `as` only where the conversion
   is lossless and obvious, or for float math with a comment.
4. Put `#[must_use]` on functions whose result must not be ignored. Put `#[non_exhaustive]` on public
   enums that may grow.
5. Derive `Debug` on public types. Derive `Clone`, `PartialEq`, `Eq`, `Hash` and `Default` only where
   they have meaning.
6. Name methods by the Rust API guidelines: `as_` (cheap borrow), `to_` (costly conversion), `into_`
   (consuming), `try_` (fallible), `new`, `with_` and `from_` constructors.
7. Keep `pub` minimal. Use `pub(crate)` by default and `pub` only for the real API.

## 5. `unsafe`
1. Do not write `unsafe` without explicit human approval. Explain why safe alternatives do not apply.
2. Do not relax the `unsafe_code` lint without explicit human approval. If approved, scope the exception
   to the smallest module with `#![allow(unsafe_code)]`, never crate-wide.
3. Use a safe wrapper first: the standard library, then a dependency already in use, then raw `libc`.
4. Where `unsafe` is unavoidable (FFI, hardware registers): one module per boundary, a `// SAFETY:` comment
   on every block that states the invariant, the invariant checked in safe code first, and thin wrappers
   that return typed errors.
5. Never call `std::env::set_var` or `remove_var`, tests included. Use `Command::env`, or pass the value
   to the entry point.
6. A change that adds `unsafe` says so in its summary, and lists the safe alternatives it tried.

## 6. Tests
1. Integration tests live in the crate's `tests/` directory and use the public API only. Do not test
   private functions. Keep unit tests of private code out of the production module.
2. Never add a public test hook: no `foo_with_clock` twin, no `#[doc(hidden)]` helper, no feature flag
   that only tests use. Fake what lies below the API.
3. Shared test helpers live under `tests/` (for example `tests/common/`), never in production code.
4. Coverage never drops.

## 7. Concurrency and async
1. Prefer message passing over shared state.
2. Never call a blocking operation (file, network, `std::thread::sleep`, heavy computation) inside an
   async task.
3. Every spawned thread or task is joined, or owned by something that joins it, and its errors propagate.

## 8. Comments and docs
1. Document every public item with `///`: its contract, `# Errors`, and `# Panics` if it can panic.
   Examples are doctests and must compile.
2. Use `//` comments only to explain WHY.

## 9. Dependencies
1. A new crate needs a reason that the standard library and the existing dependencies cannot meet.
2. Prefer small, maintained, widely used crates with a permissive license.
3. Enable only the features you use. Set `default-features = false` when it matters.
