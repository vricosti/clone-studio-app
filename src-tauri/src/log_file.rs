//! Where the log goes when there is no console: a Windows release build is
//! a GUI program (`windows_subsystem = "windows"` in `main.rs`), so its
//! standard error goes nowhere. There the log is written to
//! `<data root>/logs/clone-studio.log`, under the run's one data root
//! (`first_run.rs`), so a first-run test writes its own. The previous run's
//! file is kept as `clone-studio.old.log`; each launch starts a new one.
//! Lines logged before the root is known (the first few at launch) are held
//! in memory and written first. Elsewhere, and in development, the log stays
//! on standard error.

use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

/// Whether this build logs to the file.
pub const TO_FILE: bool = cfg!(all(windows, not(debug_assertions)));

/// Lines held before [`attach`]: at most this many bytes (the rest of the
/// launch's early lines are dropped rather than kept without bound).
const EARLY_BYTES: usize = 64 * 1024;

enum Sink {
    Early(Vec<u8>),
    File(std::fs::File),
}

static SINK: Mutex<Option<Sink>> = Mutex::new(None);

/// The writer `env_logger` is given in [`TO_FILE`] builds.
pub struct LateFile;

impl Write for LateFile {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut g = SINK.lock().unwrap_or_else(|e| e.into_inner());
        match g.get_or_insert_with(|| Sink::Early(Vec::new())) {
            Sink::Early(v) => {
                if v.len() + buf.len() <= EARLY_BYTES {
                    v.extend_from_slice(buf);
                }
                Ok(buf.len())
            }
            Sink::File(f) => f.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match SINK.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            Some(Sink::File(f)) => f.flush(),
            _ => Ok(()),
        }
    }
}

/// Opens this run's log file under `root` and writes what was held.
/// A no-op unless [`TO_FILE`].
pub fn attach(root: &Path) {
    if !TO_FILE {
        return;
    }
    let dir = root.join("logs");
    let path = dir.join("clone-studio.log");
    let opened = std::fs::create_dir_all(&dir).and_then(|()| {
        let _ = std::fs::rename(&path, dir.join("clone-studio.old.log"));
        std::fs::File::create(&path)
    });
    let mut g = SINK.lock().unwrap_or_else(|e| e.into_inner());
    if let Ok(mut f) = opened {
        if let Some(Sink::Early(held)) = g.take() {
            let _ = f.write_all(&held);
        }
        *g = Some(Sink::File(f));
    }
}
