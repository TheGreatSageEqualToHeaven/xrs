# xrs style guide

Every rule here is either enforced by tooling or checked in review. The gate is:

```
scripts\check.cmd    # cargo fmt --check, clippy -D warnings, tests
scripts\fix.cmd      # cargo fmt + clippy --fix, then the gate
```

A branch merges into `main` only when `scripts\check.cmd` passes.

## 1. Tooling

- **rustfmt** (`rustfmt.toml`): 100 columns, edition 2024 style. Never hand-format against it.
- **clippy** (`Cargo.toml [lints]` + `clippy.toml`): `clippy::all` + `clippy::pedantic` as
  warnings, with a few restriction lints added, and warnings are errors in the gate.
- **Silencing a lint**: only with `#[expect(lint_name, reason = "why")]` on the smallest item.
  `#[allow]`, crate-wide allows, and expects without a reason are rejected.
  (Exception: `#![allow(...)]` inside tests modules is fine.)

## 2. Errors and panics

- No `unwrap()`, `expect()`, `panic!`, `todo!`, or `unimplemented!` outside tests.
  Propagate with `?`, fall back with `unwrap_or`/`unwrap_or_default`, or log and degrade.
- Library-like modules (`api`, `auth`, `data`) return typed errors defined with
  `thiserror` (`ApiError`, `AuthError`). App and shell glue may use `anyhow::Result`
  with `.context("what we were doing")`.
- Error messages are lowercase, have no trailing period, and say what failed:
  `"failed to parse HomeTimeline entry"`.
- Index slicing that can panic (`&s[..1]`, `v[0]`) is a bug. Use `chars().next()`, `.first()`, `.get(..)`.

## 3. Logging and output

- Use `log::{error, warn, info, debug, trace}`; `env_logger` is initialised in `main`.
- No `println!`/`eprintln!`/`dbg!`. The one exception is `src/bin/xrs-login.rs`, whose
  stdout is a protocol (one JSON line). It uses a single `#[expect(clippy::print_stdout, reason = ...)]`.
- Never log secrets: no `auth_token`, `ct0`, cookies, or full request headers. The `Debug` impl
  of `Session` must redact them.

## 4. Concurrency

- Never block the UI thread: no network, disk, keyring or sleep calls in `render`, listeners,
  or `update` closures. Do the work in `cx.background_spawn` (or the API worker) and apply the
  result with `this.update(cx, ..)` from `cx.spawn`.
- Use `parking_lot::{Mutex, RwLock}`; `std::sync::Mutex` is disallowed in `clippy.toml`.
- Guard stale async results with a generation counter so an old response can't overwrite a newer one.

## 5. UI code (GPUI)

### 5.1 No magic numbers
All sizes, spacing, radii, font sizes and weights come from `ui::tokens`, and all colours come
from `theme::pal(cx)` (`Pal`). A literal `px(…)`, `rgba(0x…)` or `gap_3()` in UI code needs a
token. If the value is new, add it to `tokens.rs` with its source.

```rust
// bad
div().px(px(16.0)).text_size(px(15.0)).text_color(rgba(0x999999ff))
// good
div().px(space::LG()).text_size(type_scale::BODY().size).text_color(pal.fg_secondary)
```

Sizes are **functions, not constants**. Every size token is a `fn NAME() -> Pixels` (and every
type token a `fn NAME() -> TextStyle`) so the page zoom can scale it; a constant would freeze the
value at 100%. Call them with parentheses wherever a size is used - in arithmetic, comparisons and
struct fields alike - and add new tokens the same way (`pub fn FOO() -> Pixels { scaled(...) }`).
There are deliberately no back-compat constants, so a constant-style use is a compile error.

Text uses a helper that sets size and line height together. Never set one without the other.

### 5.2 Small, named pieces
- A `render` function or element builder stays under about 60 lines and about 4 levels of nested
  `.child(div()…)`. When it gets deeper, extract a function named for what it draws
  (`post_header`, `action_bar`, `media_grid`).
- Reusable widgets are `#[derive(IntoElement)] struct X { … }` + `impl RenderOnce`, or a
  free function `fn x(…) -> impl IntoElement`. Stateful widgets (inputs, lists, pages) are
  entities with `impl Render`.
- Pages never draw post rows, avatars, tabs or buttons themselves; they use `ui::components`.
- Pass `Pal` (it's `Copy`) and data by reference into builders. Don't pass `&mut Context`
  unless the builder registers listeners.

### 5.3 Element ids
Ids must be stable and unique among siblings. Build them as `("post-like", index)` or
`ElementId::from((name, ix))`, not with `format!` on every frame where avoidable. Never use
user-visible labels as ids.

### 5.4 State and events
- Views hold state. Builders are pure functions of (data, pal, handler).
- Mutate state only in listeners and `update` closures, and call `cx.notify()` after a change
  that affects rendering.
- Cross-view communication goes through `EventEmitter`/`cx.subscribe`, the `Navigator` global,
  or explicit handler callbacks (`PostActionHandler`), not by reaching into another view's fields.

## 6. Naming and layout

- Standard Rust naming. No Hungarian or one-letter names except `cx`, `ix`, `i` in short loops,
  `p`/`pal` for the palette, and closure args such as `|s| s.bg(..)`.
- Booleans read as predicates: `is_pinned`, `has_media`, `show_sidebar`.
- Module layout: `foo/mod.rs` for directories, one primary type or concern per file.
  Order inside a file: imports, constants, types, `impl`s, free functions, `#[cfg(test)] mod tests`.
- Imports are grouped std, then external crates, then `crate::`, with one `use` per crate root
  using nested braces. No glob imports except `gpui::prelude::*` and `super::*` in tests.
- Visibility: `pub(crate)` by default for items used across modules, plain private otherwise.
  `pub` only on the contract modules (`data`, `api`, `auth`, `ui::nav`, `ui::components`).

## 7. Documentation and comments

- Every module starts with a `//!` line saying what it is for.
- Every `pub` item has a `///` doc comment that explains behaviour, not the type signature.
- Comments explain *why*. Delete commented-out code, and don't leave `// TODO` without an owner
  and a reason (`// TODO(api): …`).
- Values taken from the APK or the web stylesheet cite their source in a comment.

## 8. Data and API

- Models in `data::models` are plain `serde` structs with `#[serde(default)]`. No UI types
  in `data`, and no `gpui` imports in `data`, `api` or `auth`.
- Parsers are pure functions from `&serde_json::Value` to models, and are tested against JSON
  fixtures in `tests/fixtures/`. They skip a malformed entry (with `log::debug!`) rather
  than failing the whole page.
- Every HTTP call goes through `XClient`; nothing else builds requests or headers.

## 9. Tests

- Unit tests live in `#[cfg(test)] mod tests` beside the code; integration and fixture tests
  live in `tests/`. Test names state the behaviour: `parses_quoted_post_inside_repost`.
- `unwrap`/`expect` are allowed in tests (`clippy.toml`).
- No network in tests.

## 10. Commits

- Run `scripts\check.cmd` before committing.
- Imperative subject line of 72 characters or fewer, e.g. `api: parse note_tweet long text`
  (`<area>: <change>`).
