//! The inline-video runtime is pinned by hash.
//!
//! `vendor/mpv/libmpv-2.dll` is gitignored, so the repository carries its
//! SHA-256 in `scripts/libmpv.sha256` instead. build.rs refuses to copy a DLL
//! that disagrees and scripts\package.ps1 refuses to bundle one, so the pin
//! file's shape is part of the build and is checked here.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// The pin file, at the repository root.
fn pin_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/libmpv.sha256")
}

/// The first SHA-256 in `text`, as the 64 lowercase hex characters the pin
/// holds (sha256sum's shape, comments allowed).
fn pinned_hash(text: &str) -> Option<String> {
    text.split_whitespace()
        .find(|word| word.len() == 64 && word.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
}

/// The SHA-256 of `path`, in lowercase hex.
fn file_sha256(path: &Path) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let bytes = std::fs::read(path).expect("read the vendored runtime");
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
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

#[test]
fn the_pin_names_the_vendored_runtime() {
    let text = std::fs::read_to_string(pin_path()).expect("scripts/libmpv.sha256 is missing");
    let pinned = pinned_hash(&text).expect("scripts/libmpv.sha256 names no sha-256");
    assert_eq!(pinned.len(), 64);
    assert!(
        text.contains("vendor/mpv/libmpv-2.dll"),
        "the pin must name the file it covers"
    );
}

#[test]
fn the_local_runtime_matches_the_pin_when_it_is_present() {
    // The DLL is gitignored: only a machine that builds the video runtime has
    // it, and there the pin has to describe that exact file.
    let dll = Path::new(env!("CARGO_MANIFEST_DIR")).join("vendor/mpv/libmpv-2.dll");
    if !dll.is_file() {
        return;
    }
    let text = std::fs::read_to_string(pin_path()).expect("scripts/libmpv.sha256 is missing");
    let pinned = pinned_hash(&text).expect("scripts/libmpv.sha256 names no sha-256");
    assert_eq!(
        file_sha256(&dll),
        pinned,
        "vendor/mpv/libmpv-2.dll does not match scripts/libmpv.sha256"
    );
}
