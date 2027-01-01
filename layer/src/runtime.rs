//! Starts the mod in PengVIn, and runs its frame.
//!
//! PengVIn calls [`Runner::init`] before the game runs, so new packs are in their place and shown in the game's folder before it looks. The frame
//! runs in a fiber of PengVIn's on the script thread, as making a person takes some frames.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Instant;

use crate::settings::Settings;
use crate::{Host, LogLevel, NativeMod, after_load, diary, emptied, fake_doors, held_lights, hooks, kept_whole, locked, log, made, map_shapes, markers, packs, people, room, seats, share, vicehook};

const PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
const FRAMES_BETWEEN_MARKER_CHECKS: u32 = 120;
const RECIPES: &str = "recipes";
/// What a recipe that the mod switched off has after its name.
const OFF: &str = "off";

type Tick = Box<dyn Fn(u32, f64, bool) + Send + Sync>;
static HOST: OnceLock<host::Host> = OnceLock::new();
static TICK: OnceLock<Tick> = OnceLock::new();
static FRAME: AtomicU32 = AtomicU32::new(0);
static STARTED: AtomicBool = AtomicBool::new(false);
static STOPPED: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
static IN_WORLD: AtomicBool = AtomicBool::new(false);

/// What PengVIn gives the mod, once it has started.
pub fn host() -> Option<&'static host::Host> {
    HOST.get()
}

/// The mod as PengVIn knows it.
pub struct Runner<T: NativeMod> {
    host: Host,
    settings: Settings,
    state: &'static T,
}

fn reason(panic: &Box<dyn std::any::Any + Send>) -> &str {
    let text = panic.downcast_ref::<String>().map(String::as_str);
    text.or_else(|| panic.downcast_ref::<&str>().copied()).unwrap_or("for no known reason")
}

/// Makes the recipes in the data folder those that come with the mod; one that was switched off there stays so. The packs are made and kept in
/// the data folder, which stays when the mod is replaced by a newer one.
fn take_recipes(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    let names = |folder: &Path| std::fs::read_dir(folder).map(|all| all.flatten().map(|entry| entry.file_name()).collect::<Vec<_>>());
    let wanted = names(from)?;
    for name in names(to)? {
        let plain = Path::new(&name).with_extension("");
        let is_off = Path::new(&name).extension().is_some_and(|kind| kind == OFF);
        if !wanted.contains(&name) && !(is_off && wanted.iter().any(|wanted| *wanted == plain.as_os_str())) {
            std::fs::remove_file(to.join(&name))?;
        }
    }
    for name in wanted {
        let mut off = name.clone();
        off.push(".");
        off.push(OFF);
        let (from, to, off) = (from.join(&name), to.join(&name), to.join(off));
        if !off.exists() && std::fs::read(&from)? != std::fs::read(&to).unwrap_or_default() {
            std::fs::copy(from, to)?;
        }
    }
    Ok(())
}

impl<T: NativeMod> host::NativeMod for Runner<T> {
    fn init(real: host::Host) -> Result<Self, String> {
        let real = HOST.get_or_init(|| real);
        let settings = Settings::register(&real.config());
        log::set_full(settings.full_log);
        let folder: &'static str = Box::leak(real.data_dir().to_owned().into_boxed_str());
        take_recipes(&Path::new(real.mod_dir()).join(RECIPES), &Path::new(folder).join(RECIPES)).map_err(|problem| format!("the recipes cannot be read: {problem}"))?;
        let title_base = real.title_base();
        let host = Host { title_base, mod_dir: folder };
        room::stage(title_base);
        made::stage(title_base, folder)?;
        packs::stage(title_base, folder)?;
        kept_whole::stage(title_base)?;
        held_lights::stage(title_base)?;
        fake_doors::stage(title_base, folder)?;
        if settings.map_buildings {
            map_shapes::stage(title_base, folder);
        }
        let state = Box::leak(Box::new(T::init(host)?));
        Ok(Self { host, settings, state })
    }

    fn register(&self, real: host::Host) -> Result<(), String> {
        self.state.register(self.host)?;
        let folder = Path::new(self.host.mod_dir);
        diary::prepare(folder);
        let names: Vec<String> = diary::with(|rooms, _| rooms.iter().map(|room| room.name.clone()).collect());
        locked::prepare(self.host.title_base, folder, self.settings.locked_homes, &names);
        if self.settings.people {
            people::prepare(folder);
        }
        if self.settings.map_markers {
            markers::prepare(folder, self.settings.map_markers_within);
        }
        share::offer(&real);
        let state = self.state;
        let _ = TICK.set(Box::new(move |frame, seconds, ready| state.tick(frame, seconds, ready)));
        Ok(())
    }

    fn tick(&self, _frame: u32, _dt: f64, player_ready: bool) {
        READY.store(player_ready, Ordering::Relaxed);
        if !STARTED.swap(true, Ordering::Relaxed) && host().is_none_or(|host| host.fibers().spawn(script, 0).is_none()) {
            log::error("the mod is off: PengVIn does not start its fiber");
        }
    }

    fn shutdown(&self) {
        STOPPED.store(true, Ordering::Relaxed);
        self.state.shutdown();
    }
}

/// Runs for as long as the game does, and gives every frame back.
unsafe extern "C" fn script(_: usize) {
    let mut last = Instant::now();
    let mut known = [0, 0];
    while !STOPPED.load(Ordering::Relaxed) {
        let seconds = last.elapsed().as_secs_f64();
        last = Instant::now();
        // SAFETY: this is the script thread.
        if let Err(panic) = catch_unwind(AssertUnwindSafe(|| unsafe { one_frame(seconds, &mut known) })) {
            STOPPED.store(true, Ordering::Relaxed);
            log::error(&format!("the mod stopped: {}", reason(&panic)));
        }
        if !vicehook::next_frame() {
            return;
        }
    }
    // What still waits to be thrown away does so with the game.
}

/// # Safety
/// In the mod's fiber, on the script thread.
unsafe fn one_frame(seconds: f64, known: &mut [u64; 2]) {
    // SAFETY: the caller's, for all of these.
    unsafe {
        held_lights::frame();
        let Some(tick) = TICK.get() else { return };
        let player = hooks::Natives.call::<2>(PLAYER_PED_ID, &[]).filter(|player| *player != [0, 0]);
        let ready = READY.load(Ordering::Relaxed) && player.is_some();
        if ready && !IN_WORLD.swap(true, Ordering::Relaxed) {
            vicehook::ask_language();
            in_world();
        }
        if let (true, Some(player)) = (ready, player)
            && player != *known
        {
            // Another player character: a save was loaded, or Jason and Lucia changed places.
            *known = player;
            people::start_over();
            let count = after_load::again(|native, values| {
                vicehook::call(native, values);
            });
            if count > 0 {
                log::info(&format!("another player character, as after loading a save: {count} changes of the world made again"));
            }
        }
        let frame = FRAME.fetch_add(1, Ordering::Relaxed);
        made::frame(frame, seconds, ready);
        if ready && frame % FRAMES_BETWEEN_MARKER_CHECKS == 0 {
            markers::keep(player.filter(|_| markers::by_distance()).and_then(|player| markers::place_of(player)));
        }
        if let (true, Some(player)) = (ready, player) {
            // `call_void` keeps in mind what has to be made again after a load.
            emptied::keep(|native, values| {
                if native == emptied::HAS_MODEL_LOADED {
                    return hooks::Natives.call::<1>(native, values).map_or(0, |[loaded]| loaded);
                }
                hooks::Natives.call_void(native, values);
                0
            });
            diary::keep(player, frame, seconds);
            locked::keep();
            people::keep(player, seconds);
            seats::keep(player, seconds);
            map_shapes::keep(frame);
        }
        tick(frame, seconds, ready);
    }
}

fn in_world() {
    log::write(LogLevel::Info, "the player is in the world");
    made::in_world();
    packs::in_world();
    if !hooks::never_called().is_empty() {
        log::error("the game read its packs without the mod, so no interior is loaded");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recipes_are_those_of_the_mod_and_what_is_off_stays_off() {
        let folder = std::env::temp_dir().join(format!("vi-interiors-{}-recipes", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let (from, to) = (folder.join("from"), folder.join("to"));
        std::fs::create_dir_all(&from).unwrap();
        for name in ["int_a.recipe", "int_a.people.json", "int_b.recipe"] {
            std::fs::write(from.join(name), name).unwrap();
        }
        take_recipes(&from, &to).unwrap();
        std::fs::rename(to.join("int_b.recipe"), to.join("int_b.recipe.off")).unwrap();
        std::fs::write(to.join("int_old.recipe"), "").unwrap();
        std::fs::write(from.join("int_a.recipe"), "newer").unwrap();
        take_recipes(&from, &to).unwrap();
        let mut names: Vec<_> = std::fs::read_dir(&to).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names, ["int_a.people.json", "int_a.recipe", "int_b.recipe.off"]);
        assert_eq!(std::fs::read_to_string(to.join("int_a.recipe")).unwrap(), "newer");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
