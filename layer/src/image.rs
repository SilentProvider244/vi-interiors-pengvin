//! Reads the game's memory through PengVIn, which looks whether it can be read.

use crate::runtime;

/// Copies memory that another thread may be freeing. Whether all of it could be read.
pub fn read(address: usize, out: &mut [u8]) -> bool {
    runtime::host().is_some_and(|host| host.memory().read(address, out))
}

pub fn is_readable(address: usize, size: usize) -> bool {
    #[cfg(test)]
    if runtime::host().is_none() {
        // The tests have no game: what is far below any program's memory cannot be read, and what they made themselves can.
        return address > 0x1_0000;
    }
    runtime::host().is_some_and(|host| host.memory().is_readable(address, size))
}
