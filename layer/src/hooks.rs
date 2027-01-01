//! Changes to the game's code, and calls of its natives, as the Windows layer has them, placed by PengVIn.
//!
//! PengVIn compares what a mod stages with the game's bytes at once, and places it all together after the mod has started.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use crate::{after_load, emptied, image, log, packs, plants, runtime, vicehook};

pub use host::hooks::{HookCallback, Regs};

struct Entry {
    address: usize,
    before: HookCallback,
    user: usize,
    calls: AtomicU32,
    /// Whether the game must have come here before the player is in the world.
    is_early: bool,
}

static PLACED: Mutex<Vec<&'static Entry>> = Mutex::new(Vec::new());

#[derive(Clone, Copy)]
pub struct Hooks;

/// Upstream's `mov eax, 200,000`: for how many models the game makes room. It has some 168,000 of its own, and all our buildings together 33,000.
const MODELS_UPSTREAM: u32 = 200_000;
const MODELS: u32 = 300_000;

/// That code with the larger number, if this is that code.
fn more_models(new_bytes: &[u8]) -> Option<[u8; 5]> {
    let code = |number: u32| {
        let [a, b, c, d] = number.to_le_bytes();
        [0xB8, a, b, c, d]
    };
    (new_bytes == code(MODELS_UPSTREAM)).then(|| code(MODELS))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Says in the log what is at a place that could not be changed.
fn refused(address: usize, expected: &[u8]) {
    let mut there = vec![0; expected.len()];
    if image::read(address, &mut there) && there != expected {
        log::error(&format!("the code at {address:#x} is {}, not {}", hex(&there), hex(expected)));
    } else {
        log::error(&format!("PengVIn does not let the code at {address:#x} be changed: another mod has it already"));
    }
}

impl Hooks {
    /// Stages other bytes for some of the game's code. If they are there already, that is fine.
    ///
    /// # Safety
    /// The new bytes must be sound code at that address.
    pub unsafe fn stage_patch(&self, address: usize, expected: &[u8], new_bytes: &[u8]) -> bool {
        let Some(host) = runtime::host() else { return false };
        let larger = more_models(new_bytes);
        if larger.is_some() {
            log::info(&format!("room for {MODELS} models"));
        }
        let new_bytes = larger.as_ref().map_or(new_bytes, |larger| &larger[..]);
        // SAFETY: the caller's.
        if unsafe { host.hooks().stage_patch(address, expected, new_bytes) } {
            return true;
        }
        let mut there = vec![0; new_bytes.len()];
        if image::read(address, &mut there) && there == new_bytes {
            log::info(&format!("the code at {address:#x} was changed the same way already"));
            return true;
        }
        refused(address, expected);
        false
    }

    /// The same where another mod may well have done it already: then nothing is wrong, and the log has no error.
    ///
    /// # Safety
    /// As for [`Self::stage_patch`].
    pub unsafe fn stage_patch_if_free(&self, address: usize, expected: &[u8], new_bytes: &[u8]) -> bool {
        // SAFETY: the caller's.
        runtime::host().is_some_and(|host| unsafe { host.hooks().stage_patch(address, expected, new_bytes) })
    }

    /// Stages a callback before a function of the game. A callback after it, or a gate, is not used by the loader.
    ///
    /// # Safety
    /// `address` must be the start of a function whose first bytes, all of `expected`, are whole instructions nothing jumps into.
    pub unsafe fn stage_entry(
        &self,
        address: usize,
        expected: &[u8],
        before: Option<HookCallback>,
        after: Option<HookCallback>,
        user: usize,
        gate: Option<&AtomicU64>,
    ) -> bool {
        let Some(before) = before else { return false };
        if after.is_some() || gate.is_some() {
            log::error("this version of the loader needs a hook that the layer does not have yet");
            return false;
        }
        let (before, user) = packs::with_bundles(address, before, user);
        // SAFETY: the caller's.
        unsafe { self.stage_before(address, expected, before, user, true) }
    }

    /// The same for a callback before a function that the game can also come to later (`is_early` is false).
    ///
    /// # Safety
    /// As [`Self::stage_entry`].
    pub(crate) unsafe fn stage_before(&self, address: usize, expected: &[u8], before: HookCallback, user: usize, is_early: bool) -> bool {
        let Some(host) = runtime::host() else { return false };
        // The game can come by until it ends, so this is never freed.
        let hook: &'static Entry = Box::leak(Box::new(Entry { address, before, user, calls: AtomicU32::new(0), is_early }));
        // SAFETY: the caller's; `called` gets the entry above.
        if !unsafe { host.hooks().stage_entry(address, expected, Some(called), None, std::ptr::from_ref(hook) as usize, None) } {
            refused(address, expected);
            return false;
        }
        PLACED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(hook);
        true
    }
}

unsafe extern "C" fn called(hook: usize, regs: *mut Regs) {
    // SAFETY: `stage_before` gave a leaked entry's address; PengVIn made the registers.
    unsafe {
        let hook = &*(hook as *const Entry);
        hook.calls.fetch_add(1, Ordering::Relaxed);
        (hook.before)(hook.user, regs);
    }
}

/// The hooked functions that the game should have called by the time the player is in the world, but has not, by address.
pub fn never_called() -> Vec<usize> {
    let placed = PLACED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    placed.iter().filter(|hook| hook.is_early && hook.calls.load(Ordering::Relaxed) == 0).map(|hook| hook.address).collect()
}

/// The game's natives, by the 64-bit number each has. Only on the script thread.
#[derive(Clone, Copy)]
pub struct Natives;

impl Natives {
    /// Calls a native that gives `N` values of eight bytes, at most 16; `None` if the game has none by that number.
    ///
    /// # Safety
    /// On the script thread; the arguments must be what the native takes.
    pub unsafe fn call<const N: usize>(&self, native: u64, arguments: &[u64]) -> Option<[u64; N]> {
        const { assert!(N <= 16) };
        // SAFETY: the caller's.
        let results = unsafe { vicehook::call(native, arguments) }?;
        Some(std::array::from_fn(|at| results[at]))
    }

    /// Calls a native that gives nothing. Whether the game has it.
    ///
    /// # Safety
    /// As [`Self::call`].
    pub unsafe fn call_void(&self, native: u64, arguments: &[u64]) -> bool {
        let grow = |native, values: &[u64]| {
            // SAFETY: the script thread, as the caller says; the values are those that this native takes.
            unsafe { vicehook::call(native, values) };
        };
        if plants::takes(native, arguments, grow) {
            return true;
        }
        if emptied::takes(native, arguments) {
            return true;
        }
        after_load::note(native, arguments);
        // SAFETY: the caller's.
        unsafe { vicehook::call(native, arguments) }.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upstreams_number_of_models_becomes_ours() {
        assert_eq!(more_models(&[0xB8, 0x40, 0x0D, 0x03, 0]), Some([0xB8, 0xE0, 0x93, 0x04, 0]));
        assert_eq!(more_models(&[0xB8, 1, 0, 0, 0]), None);
    }
}
