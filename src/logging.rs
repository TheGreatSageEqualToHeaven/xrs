//! Logging setup: a console when there is one, otherwise a rolling file.
//!
//! Release builds are windows-subsystem binaries, so a launch from Explorer has
//! no console and `env_logger`'s stderr would silently drop every record. In that
//! case records go to `logs/xrs.log` in the data directory (`%LOCALAPPDATA%\xrs`
//! or `$XRS_DATA_DIR`), capped by rotating the
//! file at startup, which also gives a user something to attach to a bug report.
//! A terminal launch (the debug build under development) keeps coloured console
//! output.
//!
//! Nothing here redacts anything: `docs/STYLE.md` forbids logging secrets, so the
//! file never holds a token or a cookie.

use std::fs::{self, File, OpenOptions};
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};

use parking_lot::Mutex;

/// Records are appended until the file passes this size, then it rotates once at
/// the next start. Two files of at most this size is a few weeks of normal use.
const MAX_BYTES: u64 = 1 << 20;
/// The live log, under `%LOCALAPPDATA%\xrs\logs`.
const LOG_NAME: &str = "xrs.log";
/// The rotated log from the previous session.
const PREVIOUS_NAME: &str = "xrs.log.1";
/// Default filter: `info`, overridable with `RUST_LOG`.
const FILTER: &str = "info";

/// Starts `env_logger` on the right target for this launch.
pub(crate) fn init() {
    let environment = env_logger::Env::default().default_filter_or(FILTER);
    let mut builder = env_logger::Builder::from_env(environment);
    let mut failure = None;
    if !io::stderr().is_terminal() {
        match file_target() {
            Ok(target) => {
                builder.target(env_logger::Target::Pipe(Box::new(target)));
            }
            Err(error) => failure = Some(error),
        }
    }
    builder.init();
    if let Some(error) = failure {
        log::warn!("{error}; logging to stderr only");
    }
}

/// The directory holding the log and the rotated copy.
fn log_dir() -> PathBuf {
    crate::paths::data_path("logs")
}

/// Opens the log file, rotating the previous one when it grew too large.
fn file_target() -> Result<FileSink, String> {
    let directory = log_dir();
    fs::create_dir_all(&directory)
        .map_err(|error| format!("failed to create {}: {error}", directory.display()))?;
    let path = directory.join(LOG_NAME);
    rotate(&path);
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|error| format!("failed to open {}: {error}", path.display()))?;
    Ok(FileSink {
        file: Mutex::new(file),
    })
}

/// Moves an oversized log aside so the new session starts a fresh file, keeping
/// exactly one previous session for context.
fn rotate(path: &Path) {
    let too_large = fs::metadata(path).is_ok_and(|meta| meta.len() > MAX_BYTES);
    if !too_large {
        return;
    }
    let previous = path.with_file_name(PREVIOUS_NAME);
    fs::remove_file(&previous).ok();
    fs::rename(path, &previous).ok();
}

/// An unbuffered writer: `env_logger` writes whole records, and an interactive
/// app never emits enough of them for a buffer to matter.
struct FileSink {
    file: Mutex<File>,
}

impl Write for FileSink {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.file.lock().write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.lock().flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A directory no other test uses, so the rotation test is safe to run in
    /// parallel with the rest of the suite.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join("xrs-logging-test")
            .join(format!("{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn rotation_keeps_the_previous_session_and_replaces_it() {
        let dir = scratch("rotate");
        let live = dir.join(LOG_NAME);
        let previous = dir.join(PREVIOUS_NAME);
        let length = usize::try_from(MAX_BYTES).unwrap() + 1;
        fs::write(&live, vec![b'x'; length]).unwrap();
        fs::write(&previous, "the session before that").unwrap();

        rotate(&live);

        assert!(!live.exists(), "the oversized log stays in place");
        assert_eq!(fs::metadata(&previous).unwrap().len(), MAX_BYTES + 1);
    }

    #[test]
    fn a_small_log_is_kept() {
        let dir = scratch("keep");
        let live = dir.join(LOG_NAME);
        fs::write(&live, "short").unwrap();

        rotate(&live);

        assert_eq!(fs::read_to_string(&live).unwrap(), "short");
        assert!(!dir.join(PREVIOUS_NAME).exists());
    }

    #[test]
    fn an_oversized_log_rotates() {
        let dir = scratch("oversize");
        let live = dir.join(LOG_NAME);
        let length = usize::try_from(MAX_BYTES).unwrap() + 1;
        fs::write(&live, vec![b'x'; length]).unwrap();

        rotate(&live);

        assert!(!live.exists());
        assert!(dir.join(PREVIOUS_NAME).exists());
    }
}
