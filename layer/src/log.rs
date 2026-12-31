//! The mod's own log, which PengVIn keeps.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::{LogLevel, runtime};

static FULL: AtomicBool = AtomicBool::new(false);

/// Whether to write the details too.
pub fn set_full(full: bool) {
    FULL.store(full, Ordering::Relaxed);
}

pub fn is_full() -> bool {
    FULL.load(Ordering::Relaxed)
}

pub fn write(level: LogLevel, message: &str) {
    if matches!(level, LogLevel::Debug) && !is_full() {
        return;
    }
    if let Some(host) = runtime::host() {
        host.log(level, message);
    }
}

pub fn info(message: &str) {
    write(LogLevel::Info, message);
}

pub fn warn(message: &str) {
    write(LogLevel::Warn, message);
}

/// For the full log only.
pub fn debug(message: &str) {
    write(LogLevel::Debug, message);
}

pub fn error(message: &str) {
    write(LogLevel::Error, message);
}
