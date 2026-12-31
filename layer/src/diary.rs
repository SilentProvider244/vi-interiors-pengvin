//! What the log needs so that one can tell afterwards what happened: with which build and other mods, when the player went into an
//! interior and out, and in the full log a sign of life every minute.

use std::path::{Path, PathBuf};
use std::sync::Mutex;


use crate::hooks::Natives;
use crate::log;

const GET_ENTITY_COORDS: u64 = 0x6C66_0BB2_5792_A0F9;
const GET_INTERIOR_FROM_ENTITY: u64 = 0xA89B_909E_4BE8_9767;
const GET_INTERIOR_AT_COORDS: u64 = 0xA3B9_6F8F_322C_9361;
const FRAMES_BETWEEN_LOOKS: u32 = 15;
const SECONDS_BETWEEN_SIGNS: f64 = 60.0;

pub struct Room {
    pub name: String,
    pub inside: [f32; 3],
}

struct Diary {
    rooms: Vec<Room>,
    /// The game's number of the interior that the player is in, 0 outside, and its name if it is one of the mod's.
    now: (u32, Option<String>),
    seconds: f64,
    frames: u32,
    slowest: f64,
}

static DIARY: Mutex<Diary> = Mutex::new(Diary { rooms: Vec::new(), now: (0, None), seconds: 0.0, frames: 0, slowest: 0.0 });

/// Reads the interiors' names and a place in each. Upstream's part of the mod tells what is wrong with a file.
pub fn prepare(mod_dir: &Path) {
    let files = std::fs::read_dir(mod_dir.join("interiors")).into_iter().flatten().flatten().map(|entry| entry.path());
    let room = |path: PathBuf| {
        let file: serde_json::Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        let inside = file.get("inside")?.as_array()?.iter().map(|v| Some(v.as_f64()? as f32)).collect::<Option<Vec<_>>>()?;
        Some(Room { name: file.get("pack")?.as_str()?.to_owned(), inside: inside.try_into().ok()? })
    };
    let rooms = files.filter(|path| path.extension().is_some_and(|kind| kind == "json")).filter_map(room).collect();
    DIARY.lock().unwrap_or_else(|broken| broken.into_inner()).rooms = rooms;
}

/// What is known of the interiors, and the name of the one that the player is in.
pub fn with<T>(ask: impl FnOnce(&[Room], Option<&str>) -> T) -> T {
    let diary = DIARY.lock().unwrap_or_else(|broken| broken.into_inner());
    ask(&diary.rooms, diary.now.1.as_deref())
}

/// What to write when the player goes from one interior to another; those of the game itself have no name here.
fn change(before: &Option<String>, now: &Option<String>) -> Option<String> {
    match (before, now) {
        (before, now) if before == now => None,
        (_, Some(name)) => Some(format!("the player is in {name}")),
        (Some(name), None) => Some(format!("the player left {name}")),
        (None, None) => None,
    }
}

/// # Safety
/// On the script thread, with the player in the world.
pub unsafe fn keep(player: [u64; 2], frame: u32, seconds: f64) {
    let mut diary = DIARY.lock().unwrap_or_else(|broken| broken.into_inner());
    diary.seconds += seconds;
    diary.frames += 1;
    diary.slowest = diary.slowest.max(seconds);
    // SAFETY: the caller's; an entity's 16-byte handle, or a 16-byte place.
    let number = |native, values: &[u64]| unsafe { Natives.call::<1>(native, values) }.map_or(0, |[number]| number as u32);
    if frame % FRAMES_BETWEEN_LOOKS == 0 {
        let interior = number(GET_INTERIOR_FROM_ENTITY, &player);
        if interior != diary.now.0 {
            let at = |[x, y, z]: [f32; 3]| [u64::from(x.to_bits()) | u64::from(y.to_bits()) << 32, u64::from(z.to_bits())];
            let is_it = |room: &&Room| interior != 0 && number(GET_INTERIOR_AT_COORDS, &at(room.inside)) == interior;
            let name = diary.rooms.iter().find(is_it).map(|room| room.name.clone());
            if let Some(text) = change(&diary.now.1, &name) {
                log::info(&text);
            }
            diary.now = (interior, name);
        }
    }
    if diary.seconds >= SECONDS_BETWEEN_SIGNS {
        if log::is_full() {
            // SAFETY: as above; the last value is a flag.
            let [xy, z] = unsafe { Natives.call::<2>(GET_ENTITY_COORDS, &[player[0], player[1], 1]) }.unwrap_or_default();
            let [x, y, z] = [xy as u32, (xy >> 32) as u32, z as u32].map(f32::from_bits);
            let (rate, slowest) = (f64::from(diary.frames) / diary.seconds, diary.slowest * 1000.0);
            let place = diary.now.1.as_deref().unwrap_or("outside");
            log::debug(&format!("{rate:.0} frames a second, the slowest {slowest:.0} ms; player at {x:.1} {y:.1} {z:.1}, {place}; {} MB in use; {}", memory(), crate::held_lights::told()));
        }
        (diary.seconds, diary.frames, diary.slowest) = (0.0, 0, 0.0);
    }
}

/// How much memory the program has, in MB: the second number of `statm`, in pages.
fn memory() -> usize {
    const PAGE: usize = 4096;
    let pages = std::fs::read_to_string("/proc/self/statm").ok().and_then(|text| text.split(' ').nth(1)?.parse::<usize>().ok());
    pages.unwrap_or(0) * PAGE >> 20
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn going_in_and_out_is_told_once() {
        let [hotel, church] = ["int_hotel", "int_church"].map(|name| Some(name.to_owned()));
        assert_eq!(change(&None, &hotel).as_deref(), Some("the player is in int_hotel"));
        assert_eq!(change(&hotel, &hotel), None);
        assert_eq!(change(&hotel, &church).as_deref(), Some("the player is in int_church"));
        assert_eq!(change(&church, &None).as_deref(), Some("the player left int_church"));
        assert_eq!(change(&None, &None), None, "one of the game's own");
    }
}
