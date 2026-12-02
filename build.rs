//! Build glue: the application icon resource, the sign-in helper's manifest
//! and the optional libmpv runtime.
//!
//! `assets/app/xrs.rc` adds the icon resource at id 1, which is the id
//! `gpui-pre-windows` loads for the window and taskbar icon. It carries no
//! manifest on purpose: `gpui-pre` already embeds one (`1 RT_MANIFEST`) into
//! `xrs.exe`, and a second one fails the link with CVT1100.
//!
//! `assets/app/xrs-login.rc` carries that manifest for `xrs-login.exe`, which
//! links none of gpui: without it the `WebView2` sign-in window is DPI unaware.
//! It is linked only into that binary with `cargo:rustc-link-arg-bin`.
//!
//! `vendor/mpv/libmpv-2.dll` is gitignored (121 MB), so a checkout without it
//! still builds and only inline video reports the missing runtime. When it is
//! present the build drops a copy beside the binary, which is where the player
//! looks first, but only after its SHA-256 matches the pin in
//! `scripts/libmpv.sha256`: a replaced DLL is not a runtime update, it is a
//! payload the player would load into the process.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

const DLL: &str = "vendor/mpv/libmpv-2.dll";
const PIN: &str = "scripts/libmpv.sha256";
const RESOURCE: &str = "assets/app/xrs.rc";
const ICON: &str = "assets/app/icon.ico";
const LOGIN_RESOURCE: &str = "assets/app/xrs-login.rc";
const LOGIN_MANIFEST: &str = "assets/app/xrs-login.manifest";

/// The one binary that gets the sign-in manifest; xrs.exe gets gpui-pre's.
const LOGIN_BIN: &str = "xrs-login";

fn main() {
    embed_icon();
    embed_login_manifest();
    emit("rerun-if-changed", DLL);
    emit("rerun-if-changed", PIN);
    let manifest =
        std::env::var("CARGO_MANIFEST_DIR").map_or_else(|_| PathBuf::new(), PathBuf::from);
    let source = manifest.join(DLL);
    if !source.is_file() {
        return;
    }
    if let Some(problem) = integrity_problem(&source, &manifest.join(PIN)) {
        emit(
            "warning",
            &format!("libmpv-2.dll was not copied: {problem}"),
        );
        return;
    }
    let Some(target) = std::env::var_os("OUT_DIR")
        .map(PathBuf::from)
        .and_then(|out| binary_dir(&out))
        .map(|dir| dir.join("libmpv-2.dll"))
    else {
        return;
    };
    if is_current(&source, &target) {
        return;
    }
    if let Err(error) = std::fs::copy(&source, &target) {
        emit(
            "warning",
            &format!("could not copy libmpv-2.dll next to the executable: {error}"),
        );
    }
}

/// Embeds the icon (and the version block) into every binary of the crate.
///
/// A failure is a warning rather than an error: the app runs without an icon,
/// and a toolchain without `rc.exe` should not block a build. `rc.exe` resolves
/// the .ico path in the .rc against the crate root, which is the working
/// directory cargo gives build scripts.
fn embed_icon() {
    for path in [RESOURCE, ICON] {
        emit("rerun-if-changed", path);
    }
    let result = embed_resource::compile(RESOURCE, embed_resource::NONE);
    if let Err(error) = result.manifest_optional() {
        emit(
            "warning",
            &format!("could not embed the application icon: {error}"),
        );
    }
}

/// Embeds the DPI-aware manifest into xrs-login.exe only.
///
/// The icon resource above goes to every binary, but a manifest may appear at
/// most once per executable, so this one is scoped to the sign-in helper with
/// `cargo:rustc-link-arg-bin`. A missing `rc.exe` is a warning: the helper
/// still signs in, just with a blurry window on a scaled display.
fn embed_login_manifest() {
    for path in [LOGIN_RESOURCE, LOGIN_MANIFEST] {
        emit("rerun-if-changed", path);
    }
    let result = embed_resource::compile_for(LOGIN_RESOURCE, [LOGIN_BIN], embed_resource::NONE);
    if let Err(error) = result.manifest_optional() {
        emit(
            "warning",
            &format!("could not embed the sign-in window manifest: {error}"),
        );
    }
}

/// The target directory that holds the binaries, found by matching the profile
/// directory in `OUT_DIR` (`target/debug/build/xrs-<hash>/out`).
fn binary_dir(out: &Path) -> Option<PathBuf> {
    let profile = std::env::var("PROFILE").ok()?;
    out.ancestors()
        .find(|dir| dir.file_name().is_some_and(|name| name == profile.as_str()))
        .map(Path::to_path_buf)
}

/// Why `source` must not be copied, when it does not match the pinned hash.
///
/// An absent pin file or one that names no hash yet draws a warning and lets
/// the copy through, so a checkout that predates the pin still builds; a pin
/// that disagrees with the file stops the copy, because the player loads
/// whatever sits beside the binary. Replace the DLL only together with a
/// re-run of `scripts/pin-mpv.ps1`.
fn integrity_problem(source: &Path, pin: &Path) -> Option<String> {
    let Ok(text) = std::fs::read_to_string(pin) else {
        emit(
            "warning",
            &format!("{PIN} is missing; copying libmpv-2.dll unverified"),
        );
        return None;
    };
    let Some(pinned) = pinned_hash(&text) else {
        emit(
            "warning",
            &format!("{PIN} names no sha-256; copying libmpv-2.dll unverified"),
        );
        return None;
    };
    match file_sha256(source) {
        Some(actual) if actual == pinned => None,
        Some(actual) => Some(format!(
            "sha-256 {actual} does not match the pinned {pinned} in {PIN}"
        )),
        None => Some(format!("its sha-256 could not be read for {PIN}")),
    }
}

/// The first SHA-256 in `text`, as the 64 lowercase hex characters a pin holds.
///
/// The file is sha256sum's shape ("<hash>  <path>"), with comments allowed.
fn pinned_hash(text: &str) -> Option<String> {
    text.split_whitespace()
        .find(|word| word.len() == 64 && word.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
}

/// The SHA-256 of a file, read in 1 MiB pieces so a 121 MB DLL is not held in
/// memory twice.
fn file_sha256(path: &Path) -> Option<String> {
    use std::io::Read as _;

    let mut file = std::fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 1024 * 1024];
    loop {
        let read = file.read(&mut buffer).ok()?;
        if read == 0 {
            break;
        }
        hasher.update(buffer.get(..read)?);
    }
    Some(hex(&hasher.finalize()))
}

/// The lowercase hex spelling of `bytes`.
fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        for shift in [4_u32, 0] {
            let digit = DIGITS
                .get(usize::from((byte >> shift) & 0x0f))
                .copied()
                .unwrap_or(b'?');
            out.push(char::from(digit));
        }
    }
    out
}

/// Whether the copy beside the executable is already the same file, so a
/// rebuild does not rewrite 121 MB.
fn is_current(source: &Path, target: &Path) -> bool {
    let Ok(source) = std::fs::metadata(source) else {
        return false;
    };
    let Ok(target) = std::fs::metadata(target) else {
        return false;
    };
    source.len() == target.len()
        && match (source.modified(), target.modified()) {
            (Ok(source), Ok(target)) => target >= source,
            _ => false,
        }
}

/// Writes one cargo directive; stdout is the build-script protocol.
fn emit(directive: &str, message: &str) {
    println!("cargo:{directive}={message}");
}
