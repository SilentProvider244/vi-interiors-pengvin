//! What the Windows version has ViceHook do, done with PengVIn: natives, waiting a frame, a message on the screen, and making a person.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::{log, runtime};

const NOTICE_MS: u32 = 9_000;
const GET_CURRENT_LANGUAGE: u64 = 0x397C_A033_246E_825A;
/// What the native gives for German: the hash of the language's short name, "de" or "de-de"; 2 is its number in older lists.
const GERMAN: [u64; 3] = [0x64CB_58DA, 0x2FCD_635A, 2];

const CREATE_PED: u64 = 0x84FA_C91E_D5FE_7B56;
const SET_ENTITY_VISIBLE: u64 = 0x37B2_7ED0_E86B_4B03;
/// The type of the task that makes a person, as the running script's program names it.
const PED_TASK: u64 = 0x50C4_00F3_3D4A_0D55;
/// The game's functions that hold on to a task and let go of it: `(holder of 16 bytes, task)`.
const PIN: usize = 0x381_A110;
const UNPIN: usize = 0x205_D410;
const MOST_FRAMES: u32 = 300;
/// State of a task that is done.
const IS_DONE: u64 = 5;

static IS_GERMAN: AtomicBool = AtomicBool::new(false);

/// Asks the game for its language.
///
/// # Safety
/// On the script thread.
pub unsafe fn ask_language() {
    // SAFETY: the caller's; the native takes nothing.
    let language = unsafe { call(GET_CURRENT_LANGUAGE, &[]) }.map(|found| found[0] & 0xFFFF_FFFF);
    IS_GERMAN.store(language.is_some_and(|language| GERMAN.contains(&language)), Ordering::Relaxed);
}

/// The text in the game's language: German, or English for every other one.
pub fn text(english: &str, german: &str) -> String {
    if IS_GERMAN.load(Ordering::Relaxed) { german } else { english }.into()
}

/// Gives the frame back to the game, from the mod's fiber.
pub fn next_frame() -> bool {
    runtime::host().is_some_and(|host| host.fibers().wait(0.0))
}

/// A message on the screen.
pub fn notify(message: &str) {
    if let Some(host) = runtime::host() {
        for line in crate::notice::lines(message) {
            host.toast(&line, NOTICE_MS);
        }
    }
}

/// # Safety
/// On the script thread; the arguments must be what the native takes.
pub unsafe fn call(native: u64, arguments: &[u64]) -> Option<[u64; 16]> {
    let natives = runtime::host()?.natives();
    let mut results = [0; 16];
    // SAFETY: the caller's.
    (natives.exists(native) && unsafe { natives.invoke(native, arguments, &mut results) }).then_some(results)
}

/// Reads one value of the game's, if it can be read.
fn value(address: usize) -> Option<u64> {
    let mut bytes = [0; 8];
    (address > 0x1_0000 && crate::image::read(address, &mut bytes)).then(|| u64::from_le_bytes(bytes))
}

fn short(address: usize) -> Option<u32> {
    value(address & !7).map(|both| if address & 4 == 0 { both as u32 } else { (both >> 32) as u32 })
}

/// The program of the script that runs now. The thread's own block of memory has its context, whose fifth function gives it.
fn program() -> Option<usize> {
    let host = runtime::host()?;
    let context = value(host.memory().title_tls_block().checked_add(0x1478)?)? as usize;
    let function = value(value(context)? as usize + 0x20)? as usize;
    let title = host.title_base();
    if !(title..title + host.title_image_size() as usize).contains(&function) {
        return None;
    }
    // SAFETY: a function of the game's that takes only the context, on its own thread.
    let program = unsafe { host.memory().call_win64(function, &[context as u64]) }.ok()? as usize;
    (program != 0).then_some(program)
}

/// The number that this script's program has for a type. It is looked for once in a program, as that is a long list.
fn number_of(kind: u64) -> Option<u32> {
    static KNOWN: Mutex<Option<(usize, u64, u32)>> = Mutex::new(None);
    let program = program()?;
    let mut known = KNOWN.lock().unwrap_or_else(|broken| broken.into_inner());
    if let Some((_, _, number)) = known.filter(|(of, what, _)| (*of, *what) == (program, kind)) {
        return Some(number);
    }
    let number = look_up(program, kind)?;
    *known = Some((program, kind, number));
    Some(number)
}

fn look_up(program: usize, kind: u64) -> Option<u32> {
    const RECORD: usize = 136;
    let (count, table) = (short(program + 0x144)?, value(program + 0x148)? as usize);
    for entry in (0..count.min(64) as usize).map(|at| table + at * 24) {
        let (module, first, end) = (value(entry)? as usize, short(entry + 0x10)?, short(entry + 0x14)?);
        let Some(records) = value(module + 0x30).filter(|records| *records != 0) else { continue };
        if end <= first || end - first > 200_000 {
            continue;
        }
        let mut names = vec![0; (end - first) as usize * RECORD];
        if !crate::image::read(records as usize, &mut names) {
            continue;
        }
        let is_it = |record: &[u8]| record[0x10..0x18] == kind.to_le_bytes();
        if let Some(at) = names.chunks_exact(RECORD).position(is_it) {
            return Some(first + at as u32);
        }
    }
    None
}

/// Where a held task is now.
fn task_at(handle: u32) -> Option<usize> {
    let heap = value(runtime::host()?.memory().title_tls_block().checked_add(0x1470)?)? as usize;
    let (slots, size) = (value(heap + 0x1610)? as usize, short(heap + 0x161C)? as usize);
    if !(8..=0x1000).contains(&size) {
        return None;
    }
    let task = value(slots + (handle >> 4 & 0xFF_FFFF) as usize * size)? & 0x00FF_FFFF_FFFF_FFFF;
    (task != 0).then_some(task as usize)
}

/// Waits until the game has done a task, and gives what it made.
unsafe fn finish(task: usize) -> Option<[u64; 2]> {
    let host = runtime::host()?;
    let base = host.title_base();
    let mut holder = [0u64; 4];
    let mut hold = |function: usize, task: usize| {
        // SAFETY: the game's own functions for this, on its script thread; the holder is there until the end.
        unsafe { host.memory().call_win64(base + function, &[holder.as_mut_ptr() as u64, task as u64]) }.ok().map(|_| holder[0] as u32)
    };
    if !crate::image::is_readable(task, 0x40) {
        return None;
    }
    let handle = hold(PIN, task).filter(|handle| *handle != 0)?;
    for _ in 0..MOST_FRAMES {
        if let Some(at) = task_at(handle)
            && value(at + 0x10).is_some_and(|state| state >> 16 & 0xFF == IS_DONE)
        {
            let result = (value(at + 0x20), value(at + 0x28), value(at + 0x30));
            hold(UNPIN, 0);
            return match result {
                (Some(0), Some(a), Some(b)) => Some([a, b]),
                _ => None,
            };
        }
        if !next_frame() {
            break;
        }
    }
    hold(UNPIN, 0);
    None
}

/// Makes a person, which takes a few frames.
///
/// # Safety
/// In the mod's fiber on the script thread, for a model of a person that is loaded.
pub unsafe fn spawn_ped(model: u64, [x, y, z]: [f32; 3], heading: f32) -> Option<[u64; 2]> {
    static TOLD: AtomicBool = AtomicBool::new(false);
    let Some(number) = number_of(PED_TASK) else {
        if !TOLD.swap(true, Ordering::Relaxed) {
            log::error("nobody can be made: the script that runs does not know the task for it");
        }
        return None;
    };
    let [x, y, z, heading] = [x, y, z, heading].map(|value| u64::from(value.to_bits()));
    // As ViceHook asks for it: a colour of -15793149, and flags as the game's own scripts give them.
    let values = [model, x | y << 32, z, heading, 1, 0, 1, 0, 0, u64::from(-15_793_149i32 as u32), 1, 0, 0, u64::from(number)];
    // SAFETY: the caller's; the values are what the native takes.
    unsafe {
        let task = call(CREATE_PED, &values)?[0] as usize;
        let made = finish(task).filter(|made| *made != [0; 2])?;
        call(SET_ENTITY_VISIBLE, &[made[0], made[1], 1]);
        Some(made)
    }
}
