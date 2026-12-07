//! Logging to stderr and a rotating file in the data folder (#3).
//!
//! Release builds on Windows hide the console (`windows_subsystem = "windows"`),
//! so stderr goes nowhere there. Writing the same lines to `<data>/logs/monday.log`
//! and capturing panics keeps startup failures and crashes diagnosable.

use std::backtrace::Backtrace;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[cfg(desktop)]
use tauri::AppHandle;
#[cfg(desktop)]
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

const FILE_NAME: &str = "monday.log";
/// Two megabytes per file, with five older files kept (~12 MB worst case).
const MAX_BYTES: u64 = 2 * 1024 * 1024;
const KEEP_ROTATED: usize = 5;

struct Logger;

static START: OnceLock<Instant> = OnceLock::new();
static FILE: Mutex<Option<RotatingFile>> = Mutex::new(None);
static PANICKED: AtomicBool = AtomicBool::new(false);
#[cfg(desktop)]
static APP: OnceLock<AppHandle> = OnceLock::new();

impl log::Log for Logger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::max_level()
            && (metadata.target().starts_with("monday") || metadata.level() <= log::Level::Warn)
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            write_entry(
                record.level().as_str(),
                record.target(),
                &record.args().to_string(),
            );
        }
    }

    fn flush(&self) {
        if let Ok(mut guard) = FILE.lock()
            && let Some(file) = guard.as_mut()
        {
            let _ = file.flush();
        }
    }
}

/// Starts stderr logging and installs the panic hook. Call once at launch,
/// before Tauri builds.
pub fn init() {
    START.get_or_init(Instant::now);
    if log::set_logger(&Logger).is_ok() {
        let level = std::env::var("MONDAY_LOG")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(log::LevelFilter::Info);
        log::set_max_level(level);
    }
    install_panic_hook();
}

/// Begins mirroring log lines and panics into `<dir>/monday.log`, rotating
/// older files in place. Returns the active log file path.
pub fn attach(dir: &Path) -> io::Result<PathBuf> {
    let rotating = RotatingFile::open(dir, MAX_BYTES, KEEP_ROTATED)?;
    let path = rotating.path();
    let mut guard = FILE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *guard = Some(rotating);
    Ok(path)
}

/// Path to the active log file, once [`attach`] has succeeded.
pub fn log_path() -> Option<PathBuf> {
    let guard = FILE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    guard.as_ref().map(RotatingFile::path)
}

/// Stores the desktop app handle so panics can show a native error message.
#[cfg(desktop)]
pub fn set_app_handle(app: AppHandle) {
    let _ = APP.set(app);
}

fn write_entry(level: &str, target: &str, message: &str) {
    let elapsed = START.get_or_init(Instant::now).elapsed().as_millis();
    let line = format!(
        "{} [{elapsed:>7}ms] {level} {target}: {message}",
        format_utc(SystemTime::now()),
    );
    eprintln!("{line}");
    let mut guard = FILE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(file) = guard.as_mut() {
        let _ = file.write_line(&line);
    }
}

fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let backtrace = Backtrace::force_capture();
        let report = format_panic(info, &backtrace);
        write_entry("PANIC", "monday", &report);
        #[cfg(desktop)]
        if !PANICKED.swap(true, Ordering::SeqCst)
            && let Some(app) = APP.get()
        {
            let body = match log_path() {
                Some(path) => format!(
                    "Monday ran into an unexpected error and needs to close.\n\nDetails were saved to:\n{}",
                    path.display()
                ),
                None => "Monday ran into an unexpected error and needs to close.".to_string(),
            };
            app.dialog()
                .message(body)
                .title("Monday stopped unexpectedly")
                .kind(MessageDialogKind::Error)
                .blocking_show();
        }
        #[cfg(not(desktop))]
        let _ = PANICKED.swap(true, Ordering::SeqCst);
        previous(info);
    }));
}

fn format_panic(info: &PanicHookInfo<'_>, backtrace: &Backtrace) -> String {
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("<unnamed>");
    let payload = if let Some(text) = info.payload().downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = info.payload().downcast_ref::<String>() {
        text.clone()
    } else {
        "non-string panic payload".to_string()
    };
    let location = info.location().map_or_else(
        || "<unknown location>".to_string(),
        |loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()),
    );
    format!("thread '{name}' panicked at {location}: {payload}\n{backtrace}")
}

/// Append-only log file that rotates `monday.log` -> `monday.log.1` .. `.N`
/// once the active file exceeds `max_bytes`.
struct RotatingFile {
    dir: PathBuf,
    max_bytes: u64,
    keep: usize,
    /// `None` only briefly during rotation, so Windows can rename the closed handle.
    file: Option<File>,
    written: u64,
}

impl RotatingFile {
    fn open(dir: &Path, max_bytes: u64, keep: usize) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let path = dir.join(FILE_NAME);
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let written = file.metadata()?.len();
        Ok(Self {
            dir: dir.to_path_buf(),
            max_bytes,
            keep,
            file: Some(file),
            written,
        })
    }

    fn path(&self) -> PathBuf {
        self.dir.join(FILE_NAME)
    }

    fn rotated_path(&self, index: usize) -> PathBuf {
        self.dir.join(format!("{FILE_NAME}.{index}"))
    }

    fn write_line(&mut self, line: &str) -> io::Result<()> {
        let len = (line.len() + 1) as u64;
        if self.written > 0 && self.written.saturating_add(len) > self.max_bytes {
            self.rotate()?;
        }
        let file = match self.file.as_mut() {
            Some(file) => file,
            None => self.reopen()?,
        };
        file.write_all(line.as_bytes())?;
        file.write_all(b"\n")?;
        file.flush()?;
        self.written = self.written.saturating_add(len);
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some(file) = self.file.as_mut() {
            file.flush()?;
        }
        Ok(())
    }

    fn reopen(&mut self) -> io::Result<&mut File> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path())?;
        self.written = file.metadata()?.len();
        Ok(self.file.insert(file))
    }

    fn rotate(&mut self) -> io::Result<()> {
        if let Some(mut file) = self.file.take() {
            let _ = file.flush();
        }
        if self.keep == 0 {
            remove_if_exists(&self.path())?;
        } else {
            remove_if_exists(&self.rotated_path(self.keep))?;
            for index in (1..self.keep).rev() {
                let from = self.rotated_path(index);
                let to = self.rotated_path(index + 1);
                if from.exists() {
                    remove_if_exists(&to)?;
                    fs::rename(&from, &to)?;
                }
            }
            let active = self.path();
            let first = self.rotated_path(1);
            if active.exists() {
                remove_if_exists(&first)?;
                fs::rename(&active, &first)?;
            }
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path())?;
        self.file = Some(file);
        self.written = 0;
        Ok(())
    }
}

fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Formats a UTC timestamp (`YYYY-MM-DDTHH:MM:SS.mmmZ`) without extra crates.
fn format_utc(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let total_secs = since.as_secs();
    let millis = since.subsec_millis();
    let days = (total_secs / 86_400).cast_signed();
    let day_secs = total_secs % 86_400;
    let hour = day_secs / 3_600;
    let minute = (day_secs % 3_600) / 60;
    let second = day_secs % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

/// Howard Hinnant's civil-from-days algorithm (days since 1970-01-01).
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097).cast_unsigned();
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe.cast_signed() + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    // `m` is in 1..=12 and `d` is in 1..=31.
    #[expect(clippy::cast_possible_truncation, reason = "month and day fit in u32")]
    (year, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tempfile::tempdir;

    use super::*;

    #[test]
    fn rotates_and_caps_old_files() {
        let dir = tempdir().unwrap();
        let mut log = RotatingFile::open(dir.path(), 25, 2).unwrap();

        log.write_line("first line (22 bytes!)").unwrap();
        log.write_line("second line triggers rot").unwrap();
        log.write_line("third line rotates again").unwrap();
        log.write_line("fourth drops the oldest!").unwrap();

        assert_eq!(
            fs::read_to_string(dir.path().join("monday.log")).unwrap(),
            "fourth drops the oldest!\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("monday.log.1")).unwrap(),
            "third line rotates again\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("monday.log.2")).unwrap(),
            "second line triggers rot\n"
        );
        assert!(!dir.path().join("monday.log.3").exists());
    }

    #[test]
    fn reopens_existing_file_and_rotates_when_full() {
        let dir = tempdir().unwrap();
        {
            let mut log = RotatingFile::open(dir.path(), 20, 1).unwrap();
            log.write_line("0123456789").unwrap();
        }
        let mut log = RotatingFile::open(dir.path(), 20, 1).unwrap();
        log.write_line("abcdefghij").unwrap();

        assert_eq!(
            fs::read_to_string(dir.path().join("monday.log")).unwrap(),
            "abcdefghij\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("monday.log.1")).unwrap(),
            "0123456789\n"
        );
    }

    #[test]
    fn formats_known_utc_timestamps() {
        assert_eq!(format_utc(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
        // 2024-02-29T23:59:59.456Z (leap day)
        let leap = UNIX_EPOCH + Duration::new(1_709_251_199, 456_000_000);
        assert_eq!(format_utc(leap), "2024-02-29T23:59:59.456Z");
    }
}
