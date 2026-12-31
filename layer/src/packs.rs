//! Lets the game find the packs that are in the mod's data folder, so nothing has to be put in the game's folder: PengVIn shows them there.
//!
//! The game has room for some 215 packs beside its own, and stops while it loads when there are more. So those that the mod made are given to
//! it in bundles, as in the Windows version: one pack that lists the files of ten. A bundle is made at every start: three small files, and the
//! archives of its packs by a second name, which takes no room on the disk.

use std::ffi::{CString, c_char};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::hooks::{HookCallback, Regs};
use crate::{log, made, map_shapes, runtime};

const GAME_FOLDER: &str = "G:/pack/";
/// In the data folder.
const PACKS: &str = "pack";
const BUNDLES: &str = "bundles";
/// What the names of the bundles begin with, and how many packs are in one.
const BUNDLE: &str = "vi_bundle_";
const IN_ONE: usize = 10;

/// Upstream's, in the loader: where the game reads its pack list, and its function that adds one, `(manager, path, type, 0, 0, 0)`.
const READ_PACK_LIST: usize = 0x1E1_9350;
const ADD_PACK: usize = 0x275_9E60;
type AddPack = unsafe extern "win64" fn(u64, *const c_char, i32, usize, usize, usize) -> u8;

/// The bundles to add before upstream adds its packs, and what upstream runs there.
struct ToAdd {
    title_base: usize,
    paths: Vec<CString>,
    then: OnceLock<(HookCallback, usize)>,
}

static TO_ADD: OnceLock<ToAdd> = OnceLock::new();

/// What to run before the function at this address in place of `before`: where the game reads its pack list, the bundles are added first.
pub fn with_bundles(address: usize, before: HookCallback, user: usize) -> (HookCallback, usize) {
    match TO_ADD.get() {
        Some(add) if address == add.title_base + READ_PACK_LIST && add.then.set((before, user)).is_ok() => (add_bundles, 0),
        _ => (before, user),
    }
}

/// Runs before the game reads its pack list, on the game's own thread.
unsafe extern "C" fn add_bundles(_user: usize, regs: *mut Regs) {
    let Some(add) = TO_ADD.get() else { return };
    // SAFETY: the signature of the title function at this address in 1.0.2.1; upstream compares the bytes of the one that is hooked.
    let add_pack: AddPack = unsafe { std::mem::transmute(add.title_base + ADD_PACK) };
    // The game reads its list twice; the second time they are there already.
    let added = add.paths.iter().filter(|path| {
        // SAFETY: rcx is the pack manager the hooked function was called with; the path outlives the call.
        unsafe { add_pack((*regs).rcx, path.as_ptr(), 0, 0, 0, 0) != 0 }
    });
    match added.count() {
        0 => {}
        count => log::info(&format!("{count} of {} bundles added: the packs in them are \"not added\" by themselves", add.paths.len())),
    }
    if let Some((then, user)) = add.then.get() {
        // SAFETY: what upstream staged for this place, with the same registers.
        unsafe { then(*user, regs) };
    }
}

/// The packs in a folder.
fn read(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten().filter(|entry| entry.path().join("setup2.xml").is_file());
    let mut names: Vec<String> = entries.map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// What a pack's list of files says between its first and last tag, if it is a pack that can be in a bundle: one that the mod made, and
/// without lifts, whose files have the same name in every pack.
fn list_of(pack: &Path, name: &str) -> Option<String> {
    if !pack.join(made::MADE_FROM).is_file() || pack.join("levels/elevators").exists() {
        return None;
    }
    let text = std::fs::read_to_string(pack.join(format!("changesets/ccs_{name}_vehicle.meta"))).ok()?;
    let (_, after) = text.split_once("<fileList>")?;
    Some(after.split_once("</fileList>")?.0.trim_matches(['\r', '\n']).to_owned())
}

/// The bundles by name, and the packs that are in them.
type Bundles = (Vec<String>, Vec<String>);

/// Writes the bundles.
fn bundle(data: &Path, names: &[String]) -> std::io::Result<Bundles> {
    let folder = data.join(BUNDLES);
    if folder.exists() {
        std::fs::remove_dir_all(&folder)?;
    }
    let (mut made, mut inside) = (Vec::new(), Vec::new());
    let place_of = |name: &str| data.join(PACKS).join(name);
    let packs: Vec<(&String, String)> = names.iter().filter_map(|name| Some((name, list_of(&place_of(name), name)?))).collect();
    for (number, ten) in packs.chunks(IN_ONE).enumerate() {
        let name = format!("{BUNDLE}{:02}", number + 1);
        let place = folder.join(&name);
        std::fs::create_dir_all(place.join("changesets"))?;
        std::fs::create_dir_all(place.join("levels"))?;
        let first = ten[0].0;
        let list = format!("changesets/ccs_{first}_vehicle.meta");
        for file in ["setup2.xml", "content.xml", &list] {
            let mut text = std::fs::read_to_string(place_of(first).join(file))?;
            if file == list
                && let (Some(from), Some(to)) = (text.find("<fileList>"), text.find("</fileList>"))
            {
                let files: Vec<&str> = ten.iter().map(|(_, files)| &files[..]).collect();
                text = format!("{}<fileList>\n{}\n  {}", &text[..from].replace(&first[..], &name), files.join("\n"), &text[to..]);
            } else {
                text = text.replace(&first[..], &name);
            }
            std::fs::write(place.join(file.replace(&first[..], &name)), text)?;
        }
        for (pack, _) in ten {
            for entry in std::fs::read_dir(place_of(pack).join("levels"))? {
                let entry = entry?;
                let to = place.join("levels").join(entry.file_name());
                // A disk without second names for files gets a copy.
                std::fs::hard_link(entry.path(), &to).or_else(|_| std::fs::copy(entry.path(), &to).map(|_| ()))?;
            }
            inside.push((*pack).clone());
        }
        made.push(name);
    }
    Ok((made, inside))
}

/// How many files a process may have open, as PengVIn itself asks for with some cards, and how many of them are left to everything else.
const OPEN_FILES: u64 = 16_384;
const OTHER_FILES: u64 = 1024;

/// The game keeps every archive of every pack open, some 2000, and stops when one cannot be opened. Many systems allow a process 1024 until it
/// asks for more. Gives how many it may have open now.
fn allow_open_files(wanted: u64) -> u64 {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: both calls get a limit of our own.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) != 0 {
            return 0;
        }
        let before = limit.rlim_cur;
        limit.rlim_cur = before.max(wanted.min(limit.rlim_max));
        if limit.rlim_cur > before && libc::setrlimit(libc::RLIMIT_NOFILE, &limit) != 0 {
            return before;
        }
    }
    limit.rlim_cur
}

/// How many files the packs have.
fn count_files(packs: &Path, names: &[String]) -> u64 {
    names.iter().map(|name| std::fs::read_dir(packs.join(name).join("levels")).map_or(0, |files| files.count() as u64) + 3).sum()
}

/// Has PengVIn show the packs in the game's folder, before the game looks for them.
pub fn stage(title_base: usize, data: &str) -> Result<(), String> {
    let data = Path::new(data);
    let mut names = read(&data.join(PACKS));
    if names.is_empty() {
        log::info("there are no buildings yet: they are made once you are in the world");
        return Ok(());
    }
    log::info(&format!("{} packs in the mod's data folder", names.len()));
    let (files, allowed) = (count_files(&data.join(PACKS), &names), allow_open_files(OPEN_FILES));
    log::info(&format!("they have {files} files; the game may have {allowed} open"));
    if allowed < files + OTHER_FILES {
        return Err(format!("the system lets the game open {allowed} files, and the buildings need {}", files + OTHER_FILES));
    }
    let (bundles, inside) = match bundle(data, &names) {
        Ok(made) => made,
        Err(problem) => {
            log::error(&format!("the packs go to the game one by one, and it stops if they are more than some 215: no bundles, {problem}"));
            Default::default()
        }
    };
    names.retain(|name| !inside.contains(name));
    log::info(&format!("{} of them are given to the game in {} bundles", inside.len(), bundles.len()));
    let shown: Vec<(&String, PathBuf)> =
        bundles.iter().map(|name| (name, data.join(BUNDLES).join(name))).chain(names.iter().map(|name| (name, data.join(PACKS).join(name)))).collect();
    let host = runtime::host().ok_or("PengVIn is not there")?;
    for (name, place) in &shown {
        let place = place.to_str().ok_or("the data folder's name is not text")?;
        if host.files().overlay(&format!("pack/{name}"), place).is_none() {
            log::error(&format!("{name}: PengVIn does not show it in the game's folder, so what is in it stays shut"));
        }
    }
    // Upstream adds the packs that interiors name; the map's belong to none.
    let own = bundles.iter().chain(names.iter().filter(|name| name.starts_with(map_shapes::PACK)));
    let paths = own.filter_map(|name| CString::new(format!("{GAME_FOLDER}{name}")).ok()).collect();
    let _ = TO_ADD.set(ToAdd { title_base, paths, then: OnceLock::new() });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("vi-interiors-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// A pack as the mod makes them, with these archives.
    fn made(folder: &Path, name: &str, files: &[&str]) {
        let pack = folder.join("pack").join(name);
        std::fs::create_dir_all(pack.join("levels")).unwrap();
        std::fs::create_dir_all(pack.join("changesets")).unwrap();
        let items: String = files.iter().map(|file| format!("    <Item><filename>$(root)/levels/{file}</filename></Item>\n")).collect();
        std::fs::write(pack.join("setup2.xml"), format!("<deviceName>{name}</deviceName>")).unwrap();
        std::fs::write(pack.join("content.xml"), format!("$(root)/changesets/ccs_{name}_vehicle.meta")).unwrap();
        std::fs::write(pack.join(format!("changesets/ccs_{name}_vehicle.meta")), format!("<id>{name}_vehicle</id>\n  <fileList>\n{items}  </fileList>\n  <flags />\n")).unwrap();
        std::fs::write(pack.join("made-from.txt"), "00000001").unwrap();
        for file in files {
            std::fs::write(pack.join("levels").join(file), name).unwrap();
        }
    }

    #[test]
    fn a_process_may_open_more_files_than_at_first() {
        let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        // SAFETY: a limit of our own.
        unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) };
        limit.rlim_cur = 1024.min(limit.rlim_max);
        // SAFETY: as above.
        unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) };
        let allowed = allow_open_files(OPEN_FILES);
        assert_eq!(allowed, OPEN_FILES.min(limit.rlim_max));
        assert_eq!(allow_open_files(100), allowed, "never fewer than before");
        let open: Vec<_> = (0..3000).map_while(|_| std::fs::File::open("/dev/null").ok()).collect();
        assert_eq!(open.len(), 3000);
    }

    #[test]
    fn packs_go_to_the_game_ten_at_a_time() {
        let folder = folder("bundles");
        for number in 0..12 {
            made(&folder, &format!("int_home_{number:02}"), &[&format!("int_home_{number:02}_models0.rpf"), &format!("int_home_{number:02}_metadata.rpf")]);
        }
        made(&folder, "int_hotel", &["int_hotel_metadata.rpf", "elevators"]);
        std::fs::create_dir_all(folder.join("pack/empty")).unwrap();
        let names = read(&folder.join("pack"));
        assert_eq!(names.len(), 13);
        let (bundles, inside) = bundle(&folder, &names).unwrap();
        assert_eq!(bundles, ["vi_bundle_01", "vi_bundle_02"]);
        assert!(inside.len() == 12 && !inside.contains(&"int_hotel".to_owned()));
        let read = |path: &str| std::fs::read_to_string(folder.join("bundles").join(path)).unwrap();
        assert_eq!(read("vi_bundle_02/setup2.xml"), "<deviceName>vi_bundle_02</deviceName>");
        assert_eq!(read("vi_bundle_02/content.xml"), "$(root)/changesets/ccs_vi_bundle_02_vehicle.meta");
        let list = read("vi_bundle_02/changesets/ccs_vi_bundle_02_vehicle.meta");
        assert!(list.starts_with("<id>vi_bundle_02_vehicle</id>") && list.trim_end().ends_with("<flags />"), "{list}");
        for file in ["int_home_10_models0.rpf", "int_home_10_metadata.rpf", "int_home_11_models0.rpf", "int_home_11_metadata.rpf"] {
            assert_eq!(list.matches(&format!("$(root)/levels/{file}<")).count(), 1, "{list}");
            assert_eq!(read(&format!("vi_bundle_02/levels/{file}")), file[..11]);
        }
        assert_eq!(list.matches("<Item>").count(), 4);
        // The next start, with fewer.
        for number in 0..3 {
            std::fs::remove_dir_all(folder.join(format!("pack/int_home_{number:02}"))).unwrap();
        }
        let names: Vec<String> = (3..12).map(|number| format!("int_home_{number:02}")).collect();
        assert_eq!(bundle(&folder, &names).unwrap().0, ["vi_bundle_01"]);
        assert!(!folder.join("bundles/vi_bundle_02").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn upstream_adds_packs_at_the_same_place() {
        let upstream = include_str!("../../loader/src/lib.rs");
        assert!(upstream.contains("const READ_PACK_LIST: usize = 0x1E1_9350;") && upstream.contains("const ADD_PACK: usize = 0x275_9E60;"));
        assert!(upstream.contains("const PACK_FOLDER: i32 = 0;"));
    }
}
