//! Append-only log at `%APPDATA%/SpiritValePluginManager/logs/manager.log`.
//! Release builds have no console (`windows_subsystem = "windows"`), so this is
//! the only place to inspect overlay / IPC failures.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

const MAX_BYTES: u64 = 2 * 1024 * 1024;

static FILE: Mutex<Option<File>> = Mutex::new(None);

pub fn init(log_dir: &Path) {
    let _ = fs::create_dir_all(log_dir);
    let path = log_dir.join("manager.log");
    rotate_if_needed(&path);
    match OpenOptions::new().create(true).append(true).open(&path) {
        Ok(file) => {
            if let Ok(mut slot) = FILE.lock() {
                *slot = Some(file);
            }
            write_line("INFO", "log file opened");
        }
        Err(err) => eprintln!("[SpiritVale] failed to open log file: {err}"),
    }
}

pub fn info(msg: impl AsRef<str>) {
    write_line("INFO", msg.as_ref());
}

pub fn warn(msg: impl AsRef<str>) {
    write_line("WARN", msg.as_ref());
}

pub fn error(msg: impl AsRef<str>) {
    write_line("ERROR", msg.as_ref());
}

fn rotate_if_needed(path: &Path) {
    let Ok(meta) = fs::metadata(path) else {
        return;
    };
    if meta.len() < MAX_BYTES {
        return;
    }
    let backup = path.with_file_name("manager.1.log");
    let _ = fs::remove_file(&backup);
    let _ = fs::rename(path, &backup);
}

fn write_line(level: &str, msg: &str) {
    let ts = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ");
    let line = format!("{ts} [{level}] {msg}\n");
    eprint!("{line}");
    if let Ok(mut slot) = FILE.lock() {
        if let Some(file) = slot.as_mut() {
            let _ = file.write_all(line.as_bytes());
            let _ = file.flush();
        }
    }
}
