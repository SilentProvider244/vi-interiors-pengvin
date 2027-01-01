//! The mod's own log, which PengVIn keeps.

use std::collections::HashSet;
use std::sync::Mutex;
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

/// Whether this is asked for the first time since the start.
pub fn is_new(message: &str) -> bool {
    static SAID: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    let mut said = SAID.lock().unwrap_or_else(|broken| broken.into_inner());
    let said = said.get_or_insert_default();
    !said.contains(message) && said.insert(message.to_owned())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_new_once() {
        assert!(is_new("a: opened the collision file 1"));
        assert!(!is_new("a: opened the collision file 1"));
        assert!(is_new("a: opened the collision file 2"));
    }

    #[test]
    fn the_loader_still_says_it_this_way() {
        assert!(include_str!("../../loader/src/doorway.rs").contains(crate::PIECE_MOVED));
    }
}
