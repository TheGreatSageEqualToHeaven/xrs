# Development notes

## Building and the gate

```bat
cargo run --bin xrs            :: debug build
scripts\check.cmd              :: rustfmt --check, clippy -D warnings, all tests
scripts\fix.cmd                :: format and apply clippy fixes, then the gate
scripts\package.cmd            :: release build and zip in dist\
```

A change is ready when `scripts\check.cmd` passes. See [STYLE.md](STYLE.md).

## How it fits together

- `api` is a blocking HTTP client for x.com's GraphQL and REST endpoints. Query
  ids are compiled in, with a fallback that re-reads them from the web client
  when X answers "Query not found". `api::parse` turns responses into the plain
  types in `data`.
- `service` owns the session and runs API calls on background threads. The UI
  reads feeds and caches from it and listens for events (sign-in changes,
  optimistic updates that succeeded or failed). Every per-account cache is
  listed in `SESSION_CACHES` so switching accounts clears it.
- `shell` is the window: the responsive rail/column/sidebar layout, routing and
  history, sheets, menus, toasts, the media viewer and the web window. Overlays
  are drawn in the fixed order in `shell::layer`, and Escape closes them in the
  order in `ESCAPE_CHAIN`.
- `ui` holds the theme palettes, design tokens (all sizes come from
  `ui::tokens`; `tests/style_px.rs` rejects pixel literals elsewhere), icons,
  shared components and pages.
- `src/bin/xrs-login.rs` is a tao/wry helper process used for sign-in and the
  web window, so WebView2 never runs inside the GPUI event loop.

## Running without an account

Most screens can be opened with sample data and no network access. Useful
environment variables:

| Variable | Effect |
|---|---|
| `XRS_FIXTURES=1` | use built-in sample data instead of X |
| `XRS_ROUTE=<route>` | open a page at startup, e.g. `profile:XDevelopers`, `search:rust` |
| `XRS_THEME=light\|dim\|dark` | force a theme |
| `XRS_WINDOW_SIZE=1280x900` | set the client size |
| `XRS_DATA_DIR=<dir>` | keep settings and sign-in in another folder |
| `XRS_INSTANCE=<name>` | run a second, isolated instance |
| `XRS_FIXTURE_STATE=loading\|error\|ratelimit` | show a page's loading or error state |
| `XRS_SIGNED_OUT=1`, `XRS_OFFLINE=1` | show the signed-out screen or offline banner |
| `XRS_PHONE=1` | force the phone layout |
| `XRS_HIGH_CONTRAST=1`, `XRS_TEXT_SCALE=150` | simulate Windows accessibility settings |
| `XRS_STARTUP_TIMINGS=1` | log startup phase timings |

Many more `XRS_*` switches open a specific menu, sheet or state for screenshots;
search the source for their names. Every one of them is honoured only by a
debug build (or a build with the `dev-aids` cargo feature): `src/dev_aid.rs`
is the single gate that reads an aid's variable, so a release binary ignores
all of them, including the ones that read local files, write to the account or
open a debugging port. `tests/style_aids.rs` fails on any other read.

## Live tests

Tests that talk to X are marked `#[ignore]` and never run in the gate. They use
the sign-in stored by the app and print what they did. Run one explicitly, for
example:

```bat
cargo test --bin xrs live_list_target_roundtrip -- --ignored --nocapture
```

Write tests post, change or delete things on the signed-in account, then undo
them where X allows. Read each test before running it. Some need extra input:
`XRS_LIVE_COMMUNITY` for the community test, and media files in
`target/live-media` for the upload tests. Stop if X answers 403 or 429.

## Fixtures

Files in `tests/fixtures` are trimmed, anonymised copies of real responses.
Never commit captured cookies, tokens, personal data or message text.

## Security hardening

A security review of the app and the sign-in helper was done before the first
public release. Its findings are fixed: sender checks on both WM_COPYDATA
receivers, bounded queues and state-file reads, image decode limits, X-only
hosts for media and redirects, scheme checks on every external open, DPAPI
entropy, test aids that only work in debug builds, a pinned libmpv checksum,
and a display sanitiser for bidi and zero-width characters. New issues go in
the issue tracker.
