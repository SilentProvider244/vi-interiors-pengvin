//! What VI Interiors for Windows adds to the loader, on PengVIn's own mod interface.
//!
//! CrumbleCode wrote a stand-in for PengVIn's `pengvin-mod` crate, so that the loader runs on Windows, and put a lot into it that the first
//! version for PengVIn does not have: buildings made from the player's own game, people, locks, markers and mended faults of the game. Here that
//! crate stands on PengVIn's real one. The files that work with the game are his; [`hooks`], [`image`], [`log`], [`packs`], [`runtime`],
//! [`settings`] and [`vicehook`] are new, and use what PengVIn gives a mod.

mod after_load;
mod borrow;
mod diary;
mod emptied;
mod fake_doors;
mod held_lights;
pub mod hooks;
mod image;
mod kept_whole;
mod locked;
mod log;
mod made;
mod map_shapes;
mod markers;
mod notice;
mod packs;
mod people;
mod plants;
#[doc(hidden)]
mod recipe;
mod room;
pub mod runtime;
mod seats;
mod settings;
mod share;
mod vicehook;

pub use hooks::{Hooks, Natives};
pub use host::LogLevel;
#[doc(hidden)]
pub use host as real;

/// Why the mod is off when the game's code is not as expected.
const NOT_THIS_GAME: &str = "not game build 1.0.2.1, or another mod changed the same code";

/// In the loader's line for a piece of a wall, before the file's number.
const PIECE_MOVED: &str = ": opened the collision file ";

/// What a mod gets to work with.
#[derive(Clone, Copy)]
pub struct Host {
    title_base: usize,
    mod_dir: &'static str,
}

impl Host {
    /// Where the game's image is in memory.
    pub fn title_base(&self) -> usize {
        self.title_base
    }

    /// The folder with `interiors` in it: the mod's data folder, as the packs are made there.
    pub fn mod_dir(&self) -> &str {
        self.mod_dir
    }

    /// What the loader has to say. It has a line for every piece of a wall that it moves aside, hundreds for a villa each time that the game loads
    /// the file: one for each file is enough.
    pub fn log(&self, level: LogLevel, message: &str) {
        if !message.contains(PIECE_MOVED) || log::is_full() || log::is_new(message) {
            log::write(level, message);
        }
    }

    pub fn natives(&self) -> Natives {
        Natives
    }

    pub fn hooks(&self) -> Hooks {
        Hooks
    }
}

/// A mod, as PengVIn's trait of this name.
pub trait NativeMod: Sized + Send + Sync + 'static {
    /// Makes the mod, before the game runs the code it hooks. Nothing it staged is placed if this fails.
    fn init(host: Host) -> Result<Self, String>;

    fn register(&self, _host: Host) -> Result<(), String> {
        Ok(())
    }

    /// Every frame, on the game's script thread. player_ready: the player is in the world.
    fn tick(&self, _frame: u32, _dt: f64, _player_ready: bool) {}

    fn shutdown(&self) {}
}

/// Makes the library a mod of PengVIn's.
#[macro_export]
macro_rules! declare_mod {
    ($ty:ty) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn pengvin_mod_entry(host: *const $crate::real::HostApi, callbacks: *mut $crate::real::ModCallbacks) -> bool {
            // SAFETY: forwarded from the host's own call.
            unsafe { $crate::real::run_entry::<$crate::runtime::Runner<$ty>>(host, callbacks) }
        }
    };
}
