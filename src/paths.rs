//! Where xrs keeps its local state.
//!
//! Everything lives under one directory: `%LOCALAPPDATA%\xrs` normally, or the
//! `XRS_DATA_DIR` override when it is set. The override exists for screenshot
//! runs, which must not read or write the person's real settings, session
//! fallback, query-id cache or logs.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The app's data directory.
///
/// `XRS_DATA_DIR` wins when it is set and non-empty; otherwise the directory
/// sits next to the other per-user state in `%LOCALAPPDATA%`, or under the
/// profile's own `AppData` when that variable is missing. A world-writable
/// temp folder is never used.
#[expect(
    clippy::disallowed_methods,
    reason = "a machine with no per-user profile has nowhere to keep xrs state"
)]
pub fn data_dir() -> PathBuf {
    if let Some(dir) = data_dir_from(
        crate::dev_aid::aid("XRS_DATA_DIR"),
        std::env::var_os("LOCALAPPDATA"),
        std::env::var_os("USERPROFILE"),
    ) {
        return dir;
    }
    // The temp folder is shared with every other process on the machine, so
    // state (the session fallback, the query-id cache) never goes there.
    log::error!(
        "neither LOCALAPPDATA nor USERPROFILE is set; refusing to keep xrs state in the temp folder"
    );
    std::process::exit(1);
}

/// `name` inside the data directory.
pub fn data_path(name: &str) -> PathBuf {
    data_dir().join(name)
}

/// The most a small state file may carry: settings, the window frame, the
/// zoom, the window marker and the last web page are a few hundred bytes, so
/// 64 KiB is already generous.
pub const SMALL_STATE_LIMIT: u64 = 64 * 1024;

/// Reads a small state file, refusing one larger than [`SMALL_STATE_LIMIT`]
/// instead of growing the heap to its size.
pub fn read_small(path: &Path) -> std::io::Result<Vec<u8>> {
    capped(std::fs::File::open(path)?, SMALL_STATE_LIMIT)
}

/// Up to `limit` bytes from `reader`; one byte more is an error, and the read
/// stops there, so a huge file never lands in memory.
fn capped(mut reader: impl std::io::Read, limit: u64) -> std::io::Result<Vec<u8>> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    reader.by_ref().take(limit + 1).read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "the state file is larger than it may be",
        ));
    }
    Ok(bytes)
}

/// `data_dir` with its environment passed in, so the rule is testable;
/// `None` means there is no per-user location to keep state in.
fn data_dir_from(
    override_dir: Option<OsString>,
    local: Option<OsString>,
    profile: Option<OsString>,
) -> Option<PathBuf> {
    if let Some(dir) = override_dir.filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    if let Some(local) = local.filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(local).join("xrs"));
    }
    profile.filter(|dir| !dir.is_empty()).map(|profile| {
        PathBuf::from(profile)
            .join("AppData")
            .join("Local")
            .join("xrs")
    })
}

#[cfg(test)]
mod tests {
    use super::{SMALL_STATE_LIMIT, capped, data_dir_from};
    use std::ffi::OsString;
    use std::path::PathBuf;

    #[test]
    fn a_state_file_is_read_up_to_the_limit_and_no_further() {
        let small = [b'x'; 32];
        assert_eq!(
            capped(&small[..], SMALL_STATE_LIMIT)
                .expect("a small file")
                .len(),
            32
        );
        let exact = vec![b'x'; usize::try_from(SMALL_STATE_LIMIT).expect("a usize limit")];
        assert!(capped(&exact[..], SMALL_STATE_LIMIT).is_ok());
        let over = vec![b'x'; usize::try_from(SMALL_STATE_LIMIT).expect("a usize limit") + 1];
        let error = capped(&over[..], SMALL_STATE_LIMIT).expect_err("one byte over");
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    }

    #[test]
    fn the_override_wins() {
        assert_eq!(
            data_dir_from(
                Some(OsString::from("D:/shots/state")),
                Some(OsString::from("C:/Users/me/AppData/Local")),
                Some(OsString::from("C:/Users/me"))
            ),
            Some(PathBuf::from("D:/shots/state"))
        );
    }

    #[test]
    fn without_an_override_the_state_lives_under_local_app_data() {
        assert_eq!(
            data_dir_from(
                None,
                Some(OsString::from("C:/Users/me/AppData/Local")),
                Some(OsString::from("C:/Users/me"))
            ),
            Some(PathBuf::from("C:/Users/me/AppData/Local").join("xrs"))
        );
    }

    #[test]
    fn an_empty_override_falls_through() {
        assert_eq!(
            data_dir_from(
                Some(OsString::new()),
                Some(OsString::from("C:/local")),
                None
            ),
            Some(PathBuf::from("C:/local").join("xrs"))
        );
    }

    #[test]
    fn a_missing_local_app_data_uses_the_profile_never_the_temp_folder() {
        assert_eq!(
            data_dir_from(None, None, Some(OsString::from("C:/Users/me"))),
            Some(PathBuf::from("C:/Users/me/AppData/Local/xrs"))
        );
        // Nothing per-user to write to: the caller refuses rather than using
        // a folder every process on the machine can write.
        assert_eq!(data_dir_from(None, None, None), None);
        assert_eq!(
            data_dir_from(None, Some(OsString::new()), Some(OsString::new())),
            None
        );
    }
}
