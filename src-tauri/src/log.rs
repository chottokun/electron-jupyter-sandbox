use chrono::Utc;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024; // 5 MiB
pub const MAX_LOG_BACKUPS: usize = 3;

static LOGGER: OnceLock<Mutex<FileLogger>> = OnceLock::new();

pub struct FileLogger {
    path: PathBuf,
    file: Option<File>,
    bytes_written: u64,
    max_bytes: u64,
    max_backups: usize,
}

impl FileLogger {
    pub fn open(path: PathBuf, max_bytes: u64, max_backups: usize) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let existing_len = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let mut logger = Self {
            path,
            file: None,
            bytes_written: existing_len,
            max_bytes,
            max_backups,
        };
        if logger.bytes_written >= logger.max_bytes {
            logger.rotate()?;
        } else {
            logger.open_append()?;
        }
        Ok(logger)
    }

    fn open_append(&mut self) -> io::Result<()> {
        let f = OpenOptions::new().create(true).append(true).open(&self.path)?;
        self.file = Some(f);
        Ok(())
    }

    fn backup_path(&self, index: usize) -> PathBuf {
        let mut os = self.path.as_os_str().to_os_string();
        os.push(format!(".{index}"));
        PathBuf::from(os)
    }

    fn rotate(&mut self) -> io::Result<()> {
        // Close handle first (required on Windows before renaming).
        self.file = None;
        if self.max_backups > 0 {
            let oldest = self.backup_path(self.max_backups);
            let _ = fs::remove_file(&oldest);
            for i in (1..self.max_backups).rev() {
                let src = self.backup_path(i);
                let dst = self.backup_path(i + 1);
                if src.exists() {
                    let _ = fs::rename(&src, &dst);
                }
            }
            if self.path.exists() {
                let _ = fs::rename(&self.path, self.backup_path(1));
            }
        }
        let f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&self.path)?;
        self.file = Some(f);
        self.bytes_written = 0;
        Ok(())
    }

    pub fn write_entry(&mut self, level: &str, msg: &str) {
        let ts = Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ");
        let line = format!("[{ts}] [{level}] {msg}\n");
        let len = line.len() as u64;
        if self.bytes_written + len > self.max_bytes {
            let _ = self.rotate();
        }
        if let Some(f) = self.file.as_mut() {
            if f.write_all(line.as_bytes()).is_ok() {
                self.bytes_written += len;
            }
        }
    }
}

pub fn init(data_dir: &Path) {
    let log_path = data_dir.join("logs").join("app.log");
    match FileLogger::open(log_path, MAX_LOG_BYTES, MAX_LOG_BACKUPS) {
        Ok(logger) => {
            let _ = LOGGER.set(Mutex::new(logger));
        }
        Err(e) => {
            eprintln!("failed to initialize file logger: {e}");
        }
    }
}

fn append_file(level: &str, msg: &str) {
    if let Some(lock) = LOGGER.get() {
        if let Ok(mut guard) = lock.lock() {
            guard.write_entry(level, msg);
        }
    }
}

pub fn info(msg: &str) {
    println!("{msg}");
    append_file("INFO", msg);
}

pub fn stderr_info(msg: &str) {
    eprintln!("{msg}");
    append_file("INFO", msg);
}

pub fn error(msg: &str) {
    eprintln!("{msg}");
    append_file("ERROR", msg);
}

#[macro_export]
macro_rules! log_info {
    ($($arg:tt)*) => {
        $crate::log::info(&format!($($arg)*))
    };
}

#[macro_export]
macro_rules! log_stderr_info {
    ($($arg:tt)*) => {
        $crate::log::stderr_info(&format!($($arg)*))
    };
}

#[macro_export]
macro_rules! log_error {
    ($($arg:tt)*) => {
        $crate::log::error(&format!($($arg)*))
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("ejs-{label}-{}-{nanos}", std::process::id()))
    }

    #[test]
    fn rotates_and_bounds_active_log_file() {
        let dir = unique_temp_dir("log-rotate");
        let log_path = dir.join("app.log");
        let max_bytes = 128;
        let max_backups = 3;

        {
            let mut logger =
                FileLogger::open(log_path.clone(), max_bytes, max_backups).expect("open logger");
            for i in 0..30 {
                logger.write_entry("INFO", &format!("log entry number {i:02} padding"));
            }
        }

        assert!(log_path.exists(), "active app.log should exist");
        for i in 1..=3 {
            let backup = dir.join(format!("app.log.{i}"));
            assert!(backup.exists(), "backup app.log.{i} should exist");
        }
        assert!(
            !dir.join("app.log.4").exists(),
            "app.log.4 should not exist when max_backups=3"
        );

        let active = fs::read_to_string(&log_path).expect("read active app.log");
        assert!(
            active.len() as u64 <= max_bytes,
            "active log size {} exceeded max_bytes {}",
            active.len(),
            max_bytes
        );
        for line in active.lines() {
            assert!(line.starts_with('['), "line missing timestamp: {line}");
            assert!(line.contains("] [INFO] "), "line missing level: {line}");
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn allows_single_oversized_line() {
        let dir = unique_temp_dir("log-oversized");
        let log_path = dir.join("app.log");
        let max_bytes = 64;

        let mut logger = FileLogger::open(log_path.clone(), max_bytes, 3).expect("open logger");
        let big_msg = "x".repeat(120);
        logger.write_entry("ERROR", &big_msg);

        let active = fs::read_to_string(&log_path).expect("read active app.log");
        assert!(active.contains(&big_msg));
        assert!(active.contains("] [ERROR] "));

        let _ = fs::remove_dir_all(&dir);
    }
}
