//! Per-process log files (COM-40).
//!
//! * Each process writes `%LOCALAPPDATA%\Mindoms\Logs\<process>.log`.
//! * At start the previous log is renamed to `<process>.prev.log`, so the last run stays
//!   readable after a restart (COM-40b).
//! * The file is opened for shared read, write and delete: a text editor can open it while
//!   Mindoms runs (COM-40a) and the watchdog can append to it.
//! * Every line starts with the local time.
//! * Logs never contain user content other than window titles (no clipboard, no file contents).

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::time::FormatTime;
use tracing_subscriber::EnvFilter;

const FILE_SHARE_READ: u32 = 0x1;
const FILE_SHARE_WRITE: u32 = 0x2;
const FILE_SHARE_DELETE: u32 = 0x4;

static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();

struct LocalTimer;

impl FormatTime for LocalTimer {
    fn format_time(&self, w: &mut Writer<'_>) -> std::fmt::Result {
        write!(w, "{}", crate::time::log_timestamp())
    }
}

/// Open a log file for appending with full sharing.
pub fn open_shared(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(path)
}

/// Path of a process's log file.
pub fn log_path(process_name: &str) -> PathBuf {
    crate::paths::log_dir().join(format!("{process_name}.log"))
}

/// The log file of this process, once [`init`] ran.
pub fn current_log_path() -> Option<&'static Path> {
    LOG_PATH.get().map(PathBuf::as_path)
}

/// Append one timestamped line to another process's log (used by the watchdog).
pub fn append_line(path: &Path, line: &str) {
    if let Ok(mut f) = open_shared(path) {
        let _ = writeln!(f, "{} {line}", crate::time::log_timestamp());
    }
}

struct SharedFile(Mutex<File>);

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for SharedFile {
    type Writer = SharedFileGuard<'a>;
    fn make_writer(&'a self) -> Self::Writer {
        SharedFileGuard(self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

struct SharedFileGuard<'a>(std::sync::MutexGuard<'a, File>);

impl Write for SharedFileGuard<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

/// Initialise logging to the process's log file (and stderr when attached to a console).
///
/// The filter comes from `MINDOMS_LOG` and defaults to `info`. Calling this more than once is
/// harmless: later calls do nothing.
pub fn init(process_name: &str) {
    if LOG_PATH.get().is_some() {
        return;
    }
    let filter =
        || EnvFilter::try_from_env("MINDOMS_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    let dir = crate::paths::log_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = log_path(process_name);
    let prev = dir.join(format!("{process_name}.prev.log"));
    if path.exists() {
        // Keep the previous run's log. If another process still has it open with delete
        // sharing, the rename still succeeds.
        let _ = std::fs::rename(&path, &prev);
    }
    let _ = LOG_PATH.set(path.clone());

    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;
    let stderr_layer = tracing_subscriber::fmt::layer()
        .with_timer(LocalTimer)
        .with_target(false)
        .with_writer(std::io::stderr)
        .with_filter(filter());
    let registry = tracing_subscriber::registry().with(stderr_layer);
    match open_shared(&path) {
        Ok(file) => {
            let file_layer = tracing_subscriber::fmt::layer()
                .with_timer(LocalTimer)
                .with_target(false)
                .with_ansi(false)
                .with_writer(SharedFile(Mutex::new(file)))
                .with_filter(filter());
            let _ = registry.with(file_layer).try_init();
        }
        Err(e) => {
            let _ = registry.try_init();
            tracing::warn!("cannot open log file {}: {e}", path.display());
        }
    }
    tracing::info!(
        "{} {} {} started (pid {})",
        crate::PRODUCT_NAME,
        process_name,
        crate::VERSION,
        std::process::id()
    );
}

use tracing_subscriber::Layer as _;
