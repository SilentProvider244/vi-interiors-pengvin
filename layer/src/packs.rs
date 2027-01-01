//! Lets the game find the packs that are in the mod's data folder, so nothing has to be put in the game's folder: PengVIn shows them there.
//!
//! The game has room for some 215 packs beside its own, and stops while it loads when there are more. So those that the mod made are given to
//! it in bundles, as in the Windows version: one pack that lists the files of ten. A bundle is made at every start: three small files, and the
//! archives of its packs by a second name, which takes no room on the disk.

use std::ffi::{CString, c_char};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::hooks::{HookCallback, Regs};
use crate::{log, made, map_shapes, runtime};

const GAME_FOLDER: &str = "G:/pack/";
/// In the data folder.
const PACKS: &str = "pack";
const BUNDLES: &str = "bundles";
/// PengVIn writes down which files a start reads and opens all of them at the next start, before any mod runs: some 2000 of the bundles', more
/// than many systems allow a process, and then the title does not start. So no start uses a folder's name that an earlier one had, and once the
/// world is there the bundles move to one more: what was written down is then not found, and not opened.
struct Shown {
    data: PathBuf,
    folder: PathBuf,
    bundles: Vec<(String, u64)>,
}

static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);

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

/// A folder for bundles that was never there.
fn new_folder(data: &Path) -> PathBuf {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos());
    (now..).map(|number| data.join(format!("{BUNDLES}-{number:x}"))).find(|folder| !folder.exists()).unwrap_or_default()
}

/// Whether this is what [`new_folder`] puts at the end of a name.
fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|digit| digit.is_ascii_hexdigit())
}

/// Takes away the bundles of earlier starts.
fn clear(data: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(data)?.flatten() {
        let name = entry.file_name();
        let of_ours = name.to_str().and_then(|name| name.strip_prefix(BUNDLES)).is_some_and(|rest| rest.is_empty() || rest.strip_prefix('-').is_some_and(is_number));
        if of_ours && entry.file_type()?.is_dir() {
            std::fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

/// Moves the bundles to another folder, one after the other. `show` has one shown from its new place in place of its old one, which its handle
/// names, and gives the new handle; without one the bundle goes back to where it was. How many moved.
fn move_on(shown: &mut Shown, mut show: impl FnMut(&str, u64, &Path) -> Option<u64>) -> std::io::Result<usize> {
    let to = new_folder(&shown.data);
    std::fs::create_dir(&to)?;
    let mut moved = 0;
    for (name, handle) in &mut shown.bundles {
        let (old, new) = (shown.folder.join(&*name), to.join(&*name));
        std::fs::rename(&old, &new)?;
        if let Some(now) = show(name, *handle, &new) {
            *handle = now;
            moved += 1;
            continue;
        }
        std::fs::rename(&new, &old)?;
        match show(name, 0, &old) {
            Some(now) => *handle = now,
            None => log::error(&format!("{name}: PengVIn no longer shows it in the game's folder")),
        }
    }
    if moved == shown.bundles.len() {
        std::fs::remove_dir(&shown.folder)?;
        shown.folder = to;
    }
    Ok(moved)
}

/// Once the player is in the world. The game has every archive open by then, and those stay open.
pub fn in_world() {
    let Some(mut shown) = SHOWN.lock().unwrap_or_else(|broken| broken.into_inner()).take().filter(|shown| !shown.bundles.is_empty()) else { return };
    let Some(host) = runtime::host() else { return };
    let moved = move_on(&mut shown, |name, handle, place| {
        if handle != 0 {
            host.files().remove(handle);
        }
        host.files().overlay(&format!("pack/{name}"), place.to_str()?)
    });
    match moved {
        Ok(moved) => log::info(&format!("{moved} of {} bundles moved on, so the next start does not open their files at once", shown.bundles.len())),
        Err(problem) => log::error(&format!("the bundles stay where they are, and the next start may open too many files: {problem}")),
    }
}

/// Writes the bundles to this folder.
fn bundle(data: &Path, folder: &Path, names: &[String]) -> std::io::Result<Bundles> {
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

/// What the game gets: the bundles by name, and every folder to show with its name. Without bundles there would be too many packs for the game,
/// so then there is none of it.
fn prepare(data: &Path, folder: &Path, mut names: Vec<String>) -> Result<(Vec<String>, Vec<(String, PathBuf)>), String> {
    let (bundles, inside) = bundle(data, folder, &names).map_err(|problem| format!("the bundles cannot be made: {problem}"))?;
    names.retain(|name| !inside.contains(name));
    log::info(&format!("{} of them are given to the game in {} bundles", inside.len(), bundles.len()));
    let of_bundles = bundles.iter().map(|name| (name.clone(), folder.join(name)));
    let places = of_bundles.chain(names.iter().map(|name| (name.clone(), data.join(PACKS).join(name)))).collect();
    Ok((bundles, places))
}

/// Has every one of them shown, or none: the doors, walls and people of the mod are for all of them. Gives their handles.
fn show_all(places: &[(String, PathBuf)], mut show: impl FnMut(&str, &str) -> Option<u64>, mut hide: impl FnMut(u64)) -> Result<Vec<u64>, String> {
    let mut handles = Vec::new();
    for (name, place) in places {
        match place.to_str().and_then(|place| show(name, place)) {
            Some(handle) => handles.push(handle),
            None => {
                handles.into_iter().for_each(&mut hide);
                return Err(format!("{name}: PengVIn does not show it in the game's folder, perhaps because another mod has the same files. No building is opened"));
            }
        }
    }
    Ok(handles)
}

/// Has PengVIn show the packs in the game's folder, before the game looks for them. With an error the mod does not start, and changes nothing.
pub fn stage(title_base: usize, data: &str) -> Result<(), String> {
    let data = Path::new(data);
    let names = read(&data.join(PACKS));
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
    if let Err(problem) = clear(data) {
        log::warn(&format!("the bundles of the last start stay: {problem}"));
    }
    let folder = new_folder(data);
    let (bundles, places) = prepare(data, &folder, names)?;
    let host = runtime::host().ok_or("PengVIn is not there")?;
    let handles = show_all(
        &places,
        |name, place| host.files().overlay(&format!("pack/{name}"), place),
        |handle| {
            host.files().remove(handle);
        },
    )?;
    // Upstream adds the packs that interiors name; the map's belong to none. The bundles are the first of the places.
    let own = places.iter().map(|(name, _)| name).enumerate().filter(|(at, name)| *at < bundles.len() || name.starts_with(map_shapes::PACK));
    let paths = own.filter_map(|(_, name)| CString::new(format!("{GAME_FOLDER}{name}")).ok()).collect();
    *SHOWN.lock().unwrap_or_else(|broken| broken.into_inner()) = Some(Shown { data: data.to_owned(), folder, bundles: bundles.into_iter().zip(handles).collect() });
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
        let (bundles, inside) = bundle(&folder, &folder.join("bundles-1"), &names).unwrap();
        assert_eq!(bundles, ["vi_bundle_01", "vi_bundle_02"]);
        assert!(inside.len() == 12 && !inside.contains(&"int_hotel".to_owned()));
        let read = |path: &str| std::fs::read_to_string(folder.join("bundles-1").join(path)).unwrap();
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
        clear(&folder).unwrap();
        for number in 0..3 {
            std::fs::remove_dir_all(folder.join(format!("pack/int_home_{number:02}"))).unwrap();
        }
        let names: Vec<String> = (3..12).map(|number| format!("int_home_{number:02}")).collect();
        assert_eq!(bundle(&folder, &folder.join("bundles-1"), &names).unwrap().0, ["vi_bundle_01"]);
        assert!(!folder.join("bundles-1/vi_bundle_02").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_a_start_read_is_not_there_for_the_next_one() {
        let folder = folder("moves");
        for number in 0..12 {
            made(&folder, &format!("int_home_{number:02}"), &[&format!("int_home_{number:02}_models0.rpf")]);
        }
        std::fs::create_dir_all(folder.join("bundles/vi_bundle_01/levels")).unwrap();
        std::fs::create_dir_all(folder.join("bundles-7")).unwrap();
        for name in ["bundlesother", "bundles-my copy", "bundles-"] {
            std::fs::create_dir_all(folder.join(name)).unwrap();
        }
        clear(&folder).unwrap();
        assert!(!folder.join("bundles").exists() && !folder.join("bundles-7").exists() && folder.join("pack").exists());
        assert!(["bundlesother", "bundles-my copy", "bundles-"].iter().all(|name| folder.join(name).exists()), "not ours");
        let names = read(&folder.join("pack"));
        let first = new_folder(&folder);
        let (bundles, _) = bundle(&folder, &first, &names).unwrap();
        let file = "vi_bundle_02/levels/int_home_11_models0.rpf";
        // As PengVIn does: the file is open, and its path is what is written down.
        let open = std::fs::File::open(first.join(file)).unwrap();
        let written = std::fs::read_link(format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(&open))).unwrap();
        let mut shown = Shown { data: folder.clone(), folder: first.clone(), bundles: bundles.iter().cloned().zip(1..).collect() };
        let mut calls = Vec::new();
        let moved = move_on(&mut shown, |name, handle, place| {
            assert!(place.join("setup2.xml").is_file());
            calls.push((name.to_owned(), handle));
            Some(handle + 10)
        });
        assert_eq!(moved.unwrap(), 2);
        assert_eq!(calls, [("vi_bundle_01".to_owned(), 1), ("vi_bundle_02".to_owned(), 2)]);
        assert_eq!(shown.bundles, [("vi_bundle_01".to_owned(), 11), ("vi_bundle_02".to_owned(), 12)]);
        assert!(!written.exists() && !first.exists() && shown.folder.join(file).is_file());
        assert_eq!(std::io::read_to_string(open).unwrap(), "int_home_11");
        // One that PengVIn does not take goes back.
        let second = shown.folder.clone();
        let moved = move_on(&mut shown, |name, handle, _| (name != "vi_bundle_02" || handle == 0).then_some(handle + 20));
        assert_eq!(moved.unwrap(), 1);
        assert!(second.join(file).is_file() && shown.bundles[1].1 == 20);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn without_all_of_the_packs_there_is_none() {
        let folder = folder("refused");
        for number in 0..12 {
            made(&folder, &format!("int_home_{number:02}"), &[&format!("int_home_{number:02}_models0.rpf")]);
        }
        made(&folder, "int_hotel", &["int_hotel_metadata.rpf", "elevators"]);
        let names = read(&folder.join("pack"));
        let (bundles, places) = prepare(&folder, &folder.join("bundles-1"), names.clone()).unwrap();
        assert_eq!(bundles, ["vi_bundle_01", "vi_bundle_02"]);
        assert_eq!(places.iter().map(|(name, _)| &name[..]).collect::<Vec<_>>(), ["vi_bundle_01", "vi_bundle_02", "int_hotel"]);
        let (mut next, mut hidden) = (0, Vec::new());
        let mut number = || {
            next += 1;
            next
        };
        assert_eq!(show_all(&places, |_, _| Some(number()), |_| panic!("nothing to hide")).unwrap(), [1, 2, 3]);
        // Another mod has the files of the last one.
        let refused = show_all(&places, |name, _| (name != "int_hotel").then(&mut number), |handle| hidden.push(handle));
        assert!(refused.unwrap_err().starts_with("int_hotel: "));
        assert_eq!(hidden, [4, 5]);
        // A bundle that cannot be made.
        std::fs::remove_file(folder.join("pack/int_home_10/content.xml")).unwrap();
        assert!(prepare(&folder, &folder.join("bundles-2"), names).unwrap_err().starts_with("the bundles cannot be made"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn upstream_adds_packs_at_the_same_place() {
        let upstream = include_str!("../../loader/src/lib.rs");
        assert!(upstream.contains("const READ_PACK_LIST: usize = 0x1E1_9350;") && upstream.contains("const ADD_PACK: usize = 0x275_9E60;"));
        assert!(upstream.contains("const PACK_FOLDER: i32 = 0;"));
    }
}
