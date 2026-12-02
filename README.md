# xrs

A native desktop client for X (Twitter) on Windows, written in Rust with
[GPUI](https://www.gpui.rs/), the UI framework behind Zed.

There is no Electron and no browser drawing the interface: every page is
rendered by the app on the GPU. The look and behaviour follow x.com closely,
including the Light, Dim and Lights out themes, the responsive layout from
phone width up to wide screens, and keyboard navigation.

![Explore in a wide window](docs/images/explore-wide.jpg)

![A profile page](docs/images/profile-wide.png)

<p align="center">
  <img src="docs/images/profile-narrow.png" alt="A profile in a narrow window" width="45%">
  &nbsp;
  <img src="docs/images/explore-narrow.png" alt="Explore in a narrow window" width="45%">
</p>

It stays light, too: here is xrs sitting on Explore in Task Manager.

![xrs in Task Manager: 0.1% CPU and 86.4 MB of memory](docs/images/task-manager.png)

> **Unofficial.** xrs is not affiliated with, endorsed by or connected to X Corp.
> "X" and "Twitter" are trademarks of X Corp. xrs talks to the same private web
> API that x.com uses, signed in with your own browser session. That is against
> X's terms of service, it can break whenever X changes something, and X may
> limit or suspend accounts that use it. Use it at your own risk.

## Features

- **Timelines:** For you and Following, with the "Show N posts" pill, lists,
  communities, bookmarks and search (Top, Latest, People, Media, Lists and
  advanced search).
- **Posting:** text, replies, quotes and threads; up to four photos with ALT
  text and cropping, or a GIF (with GIF search) or a video; polls, emoji,
  scheduled posts and drafts; @mention and #hashtag suggestions; paste and
  drag-and-drop media; an x.com-accurate character counter.
- **Post actions:** like, repost, bookmark, share, pin and unpin, delete, change
  who can reply, translate, Post activity (quotes, reposts, likes), embed,
  mute, block, Not interested, and editing for X Premium accounts.
- **Profiles:** posts, replies and media tabs, followers and
  following lists, hover cards, Edit profile (text, avatar, banner, date of
  birth), About this account and bio translation.
- **Explore:** trends, news, sports scores and Explore settings.
- **Notifications:** All and Mentions, marked as read when viewed,
  with optional Windows notifications and a taskbar badge.
- **Several accounts:** add, switch between and sign out of accounts.
- **Windows integration:** single instance, `xrs:` links, remembered window
  size and position, per-monitor DPI, high contrast, the Windows text-size setting,
  reduced motion and a "use device setting" theme.
- **Web window:** Messages, Grok, Spaces, Premium and X's own settings pages open
  in a separate WebView2 window that shares your session, because those parts
  of X are end-to-end encrypted or not worth re-drawing.

See [docs/LIMITATIONS.md](docs/LIMITATIONS.md) for what doesn't work yet and
where xrs differs from x.com.

## Requirements

- Windows 10 or 11, x64.
- The Microsoft Edge WebView2 runtime, for sign-in and the web window. It ships
  with Windows 11; on Windows 10 you may need the Evergreen runtime.
- Optional: `libmpv-2.dll` for video playback (see [Video](#video)).
- To build: Rust 1.95 or newer with the stable MSVC toolchain
  (`rustup default stable-msvc`).

## Install

Download the zip from the releases page, extract it anywhere and run `xrs.exe`.
Keep `xrs-login.exe` (and `libmpv-2.dll`, if present) next to it.

To install for the current user with a Start menu shortcut:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\install.ps1
```

`scripts\uninstall.ps1` removes it again. Your settings and sign-in stay in
`%LOCALAPPDATA%\xrs` unless you pass `-PurgeData`.

## Build from source

```bat
cargo run --bin xrs
```

A release build (`cargo build --release --bins`) uses thin LTO and strips
symbols, and opens no console window.

`scripts\package.cmd` builds the release binaries and writes `dist\xrs\` plus
`dist\xrs-<version>-windows-x64.zip`. Pass `--no-video` to leave libmpv out.
`packaging\xrs.iss` is an optional [Inno Setup](https://jrsoftware.org/isinfo.php)
script for a per-user installer.

## Signing in

xrs never sees your password. Signing in opens `xrs-login.exe`, a small WebView2
window showing x.com's own login page, so two-factor authentication and passkeys
work as they do in a browser. When it finishes, the session cookies are stored
with the Windows Credential Manager (or, failing that, a DPAPI-protected file in
`%LOCALAPPDATA%\xrs`). The web window keeps its own WebView2 profile in
`%LOCALAPPDATA%\xrs\webview`; your Edge profile is never touched. Signing out
removes the stored session and that profile.

## Video

Video playback uses libmpv. Download an `mpv-dev-x86_64-*.7z` archive from
[shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake/releases),
extract `libmpv-2.dll` and put it in `vendor\mpv\` (the build copies it next to the
executable) or next to an installed `xrs.exe`. Without it, everything except
video playback still works.

## Logs and data

Settings, the stored sign-in and logs live in `%LOCALAPPDATA%\xrs`. Logs go to
`logs\xrs.log` (rotated at 1 MiB), or to the terminal when xrs is started from
one. Set `RUST_LOG=debug` for more detail. Cookies, tokens and request headers
are never logged.

## Contributing

The quality gate is `scripts\check.cmd` (rustfmt, clippy with warnings as
errors, and the tests); `scripts\fix.cmd` formats and applies clippy fixes first.
Read [docs/STYLE.md](docs/STYLE.md) for the code style and
[docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) for the source layout, test aids and
live tests.

## Project layout

- `src/api` - the X web API client and response parsing
- `src/auth` - sign-in and credential storage
- `src/service` - session, background requests, feeds and caches
- `src/data` - plain data types shared by the API and the UI
- `src/shell` - window layout, navigation, sheets, menus and the web window
- `src/ui` - theme, design tokens, icons, components and pages
- `src/bin/xrs-login.rs` - the WebView2 helper for sign-in and the web window
- `tests/` - parser, fixture and style tests, with anonymised fixtures
- `assets/` - icons and the application mark
- `scripts/`, `packaging/` - the gate, packaging and install scripts

## License

xrs is released under the MIT license; see [LICENSE](LICENSE). The character
counter includes data derived from twitter-text, see
[docs/THIRD-PARTY-TWITTER-TEXT.md](docs/THIRD-PARTY-TWITTER-TEXT.md).

The icons in `assets/icons` are taken from X's Android app so the interface can
match the official client. They belong to X Corp and are not covered by the MIT
license.

## Model Disclosure

The following models were used during development:

- Claude Opus 5.5
- DeepSeek V4.1 Flash
- GPT-6.2 Sol
- GPT-6 Luna
- GLM-5.3
- Nemotron 3.5 Lightning
- Hy4 Flash
