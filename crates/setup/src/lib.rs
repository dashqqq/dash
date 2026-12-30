//! What the installer and the uninstaller share. Everything belongs to the current
//! Windows account, so no administrator rights are needed.

pub mod bo;
pub mod careful;
pub mod engine;
pub mod guard;
pub mod installer;
pub mod look;
pub mod pack;
pub mod remover;
pub mod running;
pub mod safe;
pub mod trouble;
pub mod window;

use std::{
    ffi::OsString,
    fs, io,
    os::windows::ffi::OsStringExt,
    path::{Component, Path, PathBuf, Prefix},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, MAX_PATH},
        Storage::FileSystem::{GetDiskFreeSpaceExW, WIN32_FIND_DATAW},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                IPersistFile, STGM_READ,
            },
            Environment::ExpandEnvironmentStringsW,
            LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories},
            Threading::CreateMutexW,
        },
        UI::{
            Shell::{IShellLinkW, ShellLink},
            WindowsAndMessaging::{FindWindowW, SetForegroundWindow},
        },
    },
    core::{HSTRING, Interface, Owned, w},
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_SET_VALUE},
};

use guard::{ENTRY, stay_out};
use pack::Packed;
pub use trouble::Trouble;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const PROGRAM: &str = "dash.exe";
pub const UNINSTALLER: &str = "dash-uninstall.exe";
/// Every file that a version of dash has installed. Nothing else is ever deleted.
const FILES: [&str; 11] = [
    PROGRAM,
    UNINSTALLER,
    "FRIENDS.md",
    "FRIENDS.txt",
    "INSTALL.txt",
    "LICENSE-APACHE",
    "LICENSE-MIT",
    "PRIVACY.md",
    "PRIVACY.txt",
    "README.md",
    "THIRD-PARTY-NOTICES.txt",
];

type Result<T> = std::result::Result<T, Trouble>;

fn known(name: &str) -> Result<PathBuf> {
    if cfg!(test) {
        return Ok(std::env::temp_dir().join("dash-setup-nobody").join(name));
    }
    std::env::var_os(name)
        .map(PathBuf::from)
        .ok_or_else(|| Trouble::Other(format!("{name} is not set")))
}

/// Runs first. Program parts that are loaded later come from Windows' folder. The linker flag in
/// `build.rs` covers the ones loaded at the start.
pub fn load_only_from_windows() {
    // SAFETY: It only changes where Windows looks.
    if let Err(error) = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) } {
        eprintln!("{error}");
    }
}

/// Where dash goes, unless the user wants another place.
pub fn usual_folder() -> Result<PathBuf> {
    Ok(known("LOCALAPPDATA")?.join("Programs").join("dash"))
}

/// The data of this account, if dash was ever used: also what a portable dash has left. Only
/// `Wishes::new` asks for it, so that a test decides whose data it works with.
fn profile() -> Option<PathBuf> {
    // The tests of this part never get to see the data of whoever runs them.
    if cfg!(test) {
        return None;
    }
    let profile = known("LOCALAPPDATA").ok()?.join("dash").join("prototype");
    profile.is_dir().then_some(profile)
}

/// An installed dash.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub folder: PathBuf,
    /// As Windows' list of apps has it.
    pub version: Option<String>,
}

/// Where Windows' list of apps says, where the icons lead, or in the usual place.
pub fn found() -> Option<Found> {
    let entry = RegKey::predef(HKEY_CURRENT_USER).open_subkey(ENTRY).ok();
    let read = |name: &str| entry.as_ref()?.get_value::<String, _>(name).ok();
    let recorded = read("InstallLocation").and_then(|it| folder_from(&it).ok());
    let links = [start_link(), desktop_link()].into_iter().flatten();
    let linked = links.filter_map(|link| Some(target_of(&link)?.parent()?.to_path_buf()));
    recorded
        .into_iter()
        .chain(linked)
        .chain(usual_folder().ok())
        .find(|it| it.join(PROGRAM).is_file() && it.join(UNINSTALLER).is_file())
        .map(|folder| Found {
            folder,
            version: read("DisplayVersion"),
        })
}

/// The value of dash's entry that names the folder it has moved out of, until that one is empty.
const MOVED_FROM: &str = "MovedFrom";

/// Where a dash still lies that has moved, because the PC went off or a file was in use.
pub fn left_behind() -> Option<PathBuf> {
    let entry = RegKey::predef(HKEY_CURRENT_USER).open_subkey(ENTRY).ok()?;
    let read = |name: &str| folder_from(&entry.get_value::<String, _>(name).ok()?).ok();
    let earlier = read(MOVED_FROM)?;
    let is_other = !read("InstallLocation").is_some_and(|it| is_same(&it, &earlier));
    // Without the uninstaller the other files may be somebody else's by now.
    (is_other && earlier.join(UNINSTALLER).is_file()).then_some(earlier)
}

/// Deletes what is left of a dash that has moved. The folder, if that did not work: it is
/// remembered, and the next setup and the uninstaller try again.
pub fn leave_earlier() -> Option<PathBuf> {
    let earlier = left_behind();
    if let Some(earlier) = &earlier
        && (in_use(&earlier.join(PROGRAM)) || remove_files(earlier).is_err())
    {
        return Some(earlier.clone());
    }
    forget_earlier();
    None
}

fn forget_earlier() {
    let entry = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(ENTRY, KEY_SET_VALUE);
    if let Ok(entry) = entry {
        // Mostly there is none.
        let _ = entry.delete_value(MOVED_FROM);
    }
}

/// Whether both are one folder. It can have a long and a short name, or a link that leads to it.
pub fn is_same(one: &Path, two: &Path) -> bool {
    let whole = |it: &Path| fs::canonicalize(it).unwrap_or_else(|_| it.into());
    whole(one)
        .as_os_str()
        .eq_ignore_ascii_case(whole(two).as_os_str())
}

/// A folder that somebody typed.
pub fn folder_from(text: &str) -> Result<PathBuf> {
    let path = PathBuf::from(text.trim().trim_matches('"').trim());
    let mut parts = path.components();
    let on_a_drive = matches!(parts.next(), Some(Component::Prefix(it)) if matches!(it.kind(), Prefix::Disk(_)))
        && matches!(parts.next(), Some(Component::RootDir));
    let names: Vec<_> = parts.collect();
    let bad = |it: &Component| match it {
        Component::Normal(name) => name
            .to_string_lossy()
            .contains(['<', '>', '"', '|', '?', '*', ':', '/']),
        _ => true,
    };
    if !on_a_drive || names.is_empty() || names.iter().any(bad) {
        return Err(Trouble::NoFolder);
    }
    Ok(path)
}

/// A folder of its own in the one that the user has picked.
pub fn folder_in(picked: &Path) -> PathBuf {
    let is_own = picked
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("dash"));
    if is_own {
        picked.into()
    } else {
        picked.join("dash")
    }
}

/// Whether files of something else would be replaced there.
fn is_taken(folder: &Path) -> bool {
    let usual = usual_folder().is_ok_and(|it| it == folder);
    !usual
        && !folder.join(UNINSTALLER).exists()
        && FILES.iter().any(|name| folder.join(name).exists())
}

pub fn start_link() -> Result<PathBuf> {
    Ok(known("APPDATA")?.join(r"Microsoft\Windows\Start Menu\Programs\dash.lnk"))
}

/// The desktop can be somewhere else, such as in OneDrive.
pub fn desktop_link() -> Result<PathBuf> {
    const FOLDERS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders";
    let set = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(FOLDERS)
        .and_then(|it| it.get_value::<String, _>("Desktop"))
        .ok()
        .and_then(|it| folder_from(&expand(&it)).ok());
    let desktop = match set {
        Some(folder) => folder,
        None => known("USERPROFILE")?.join("Desktop"),
    };
    Ok(desktop.join("dash.lnk"))
}

/// Puts the values of %NAMES% into it.
fn expand(text: &str) -> String {
    let mut long = vec![0; 4096];
    // SAFETY: Windows gets the length with the buffer.
    let count = unsafe { ExpandEnvironmentStringsW(&HSTRING::from(text), Some(&mut long)) };
    let count = (count as usize).saturating_sub(1).min(long.len());
    String::from_utf16_lossy(&long[..count])
}

/// Where dash keeps the tabs, history, settings and passwords of this account, what an update has
/// left, and where the window for an agent keeps its own. Only those that are there.
pub fn data() -> Vec<PathBuf> {
    let Ok(base) = known("LOCALAPPDATA") else {
        return Vec::new();
    };
    let all = ["prototype", "prototype.update", "agent"].map(|name| base.join("dash").join(name));
    all.into_iter().filter(|it| it.is_dir()).collect()
}

/// Nothing, if this program runs already. Then that one comes to the front.
pub fn only_one() -> Option<impl Sized> {
    // SAFETY: A name for this Windows session. The handle is closed when the program ends.
    unsafe {
        let own = CreateMutexW(None, false, w!(r"Local\dash-setup")).ok()?;
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return Some(Owned::new(own));
        }
        let _ = CloseHandle(own);
        if let Ok(window) = FindWindowW(window::CLASS, None) {
            let _ = SetForegroundWindow(window);
        }
        None
    }
}

/// How the files get to their place.
pub struct Job<'a> {
    pub files: &'a [Packed],
    /// How many bytes of how many are written.
    pub progress: &'a dyn Fn(usize, usize),
    /// Counts until the files change places, which takes no time.
    pub stop: &'a AtomicBool,
    pub write: &'a dyn Fn(&mut fs::File, &[u8]) -> io::Result<()>,
}

pub fn write_all(file: &mut fs::File, data: &[u8]) -> io::Result<()> {
    io::Write::write_all(file, data)
}

fn free_space(folder: &Path) -> Option<u64> {
    let there = folder.ancestors().find(|it| it.is_dir())?;
    let mut free = 0;
    // SAFETY: Windows writes one number.
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(there), Some(&raw mut free), None, None) }.ok()?;
    Some(free)
}

/// Puts the files in place, or changes nothing.
pub fn put_files(folder: &Path, job: &Job) -> Result<()> {
    stay_out(folder);
    let files = job.files;
    if files.is_empty() || files.iter().any(|it| !FILES.contains(&it.name)) {
        return Err(Trouble::Damaged);
    }
    if is_taken(folder) {
        return Err(Trouble::Taken(folder.into()));
    }
    if in_use(&folder.join(PROGRAM)) {
        return Err(Trouble::Open);
    }
    let total: usize = files.iter().map(|it| it.size).sum();
    if free_space(folder).is_some_and(|free| free < total as u64) {
        return Err(Trouble::Full(folder.into()));
    }
    let is_new = !folder.exists();
    fs::create_dir_all(folder).map_err(|error| Trouble::of(&error, folder))?;
    let new = |name: &str| folder.join(format!("{name}.new"));
    let old = |name: &str| folder.join(format!("{name}.old"));
    let clean = |place: &dyn Fn(&str) -> PathBuf| {
        for file in files {
            // Most of them do not exist.
            let _ = fs::remove_file(place(file.name));
        }
    };
    let give_up = |trouble: Trouble| {
        clean(&new);
        if is_new {
            // Fails if somebody has put something there by now.
            let _ = fs::remove_dir(folder);
        }
        Err(trouble)
    };
    let mut written = 0;
    for file in files {
        if let Err(trouble) = write_new(file, &new(file.name), job, &mut written, total) {
            return give_up(trouble);
        }
    }
    if in_use(&folder.join(PROGRAM)) {
        return give_up(Trouble::Open);
    }
    if job.stop.load(Ordering::Relaxed) {
        return give_up(Trouble::Stopped);
    }
    clean(&old);
    let mut moved = Vec::new();
    // Each place always has a whole file, also if the power goes now. The program comes last: as
    // long as it is the old one, so is dash.
    let (programs, others): (Vec<_>, Vec<_>) = files.iter().partition(|it| it.name == PROGRAM);
    for file in others.into_iter().chain(programs) {
        let place = folder.join(file.name);
        let changed = keep(&place, &old(file.name))
            .and_then(|kept| fs::rename(new(file.name), &place).map(|()| kept));
        match changed {
            Ok(kept) => moved.push((place, file.name, kept)),
            Err(error) => {
                put_back(&moved, &old);
                clean(&old);
                return give_up(Trouble::of(&error, &place));
            }
        }
    }
    clean(&old);
    // What an earlier version had and this one has not. It may stay if it must.
    for name in FILES {
        if !files.iter().any(|it| it.name == name) {
            let _ = fs::remove_file(folder.join(name));
        }
    }
    Ok(())
}

/// A second name for the file, or a copy where a drive knows no such thing. Whether there was one.
fn keep(place: &Path, old: &Path) -> io::Result<bool> {
    if !place.exists() {
        return Ok(false);
    }
    fs::hard_link(place, old).or_else(|_| fs::copy(place, old).map(drop))?;
    Ok(true)
}

fn write_new(
    file: &Packed,
    place: &Path,
    job: &Job,
    written: &mut usize,
    total: usize,
) -> Result<()> {
    let bad = |error: io::Error| Trouble::of(&error, place);
    let mut whole = Vec::with_capacity(file.size);
    let mut target = fs::File::create(place).map_err(bad)?;
    for part in file.parts {
        let data = pack::unpack(part).map_err(|_| Trouble::Damaged)?;
        for piece in data.chunks(256 << 10) {
            if job.stop.load(Ordering::Relaxed) {
                return Err(Trouble::Stopped);
            }
            (job.write)(&mut target, piece).map_err(bad)?;
            *written += piece.len();
            (job.progress)(*written, total);
        }
        whole.extend(data);
    }
    if whole.len() != file.size || pack::hash(&whole) != file.hash {
        return Err(Trouble::Damaged);
    }
    // Some of the errors of a disk come only now.
    target.sync_all().map_err(bad)
}

fn put_back(moved: &[(PathBuf, &str, bool)], old: &dyn Fn(&str) -> PathBuf) {
    for (place, name, kept) in moved {
        // Best effort: the error that led here is the one worth reporting.
        let _ = if *kept {
            fs::rename(old(name), place)
        } else {
            fs::remove_file(place)
        };
    }
}

/// A program that runs cannot be opened for writing.
fn in_use(program: &Path) -> bool {
    match fs::OpenOptions::new().write(true).open(program) {
        Ok(_) => false,
        // Also if the folder is not there yet.
        Err(error) => !matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        ),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Wishes {
    pub folder: PathBuf,
    /// The folder of the dash that moves to this one. It stays whole until the new one works.
    pub from: Option<PathBuf>,
    /// The user's data, if there is any. It is copied before a new version may change it.
    pub data: Option<PathBuf>,
    pub start_menu: bool,
    pub desktop: bool,
}

impl Wishes {
    /// What is there already stays as it is.
    pub fn new(found: Option<&Found>) -> Result<Self> {
        let Some(found) = found else {
            return Ok(Self {
                folder: usual_folder()?,
                from: None,
                data: profile(),
                start_menu: true,
                desktop: false,
            });
        };
        // If the PC went off in the middle of a move, they still lead to the earlier folder.
        let folders = [Some(found.folder.clone()), left_behind()];
        let leads = |link: &Path| {
            let mut programs = folders.iter().flatten().map(|it| it.join(PROGRAM));
            programs.any(|program| leads_to(link, &program))
        };
        Ok(Self {
            folder: found.folder.clone(),
            from: None,
            data: profile(),
            start_menu: leads(&start_link()?),
            desktop: leads(&desktop_link()?),
        })
    }

    /// The folder in which the dash works that is there until now.
    pub fn home(&self) -> &Path {
        self.from.as_deref().unwrap_or(&self.folder)
    }
}

/// Installs dash or replaces an earlier one. Returns what did not work although dash is installed.
pub fn install(wishes: &Wishes, job: &Job) -> Result<Option<String>> {
    if wishes.from.is_some() && FILES.iter().any(|it| wishes.folder.join(it).exists()) {
        return Err(Trouble::Taken(wishes.folder.clone()));
    }
    put_files(&wishes.folder, job)?;
    let program = wishes.folder.join(PROGRAM);
    let earlier = wishes.from.clone().or_else(left_behind);
    let earlier = earlier.map(|it| it.join(PROGRAM));
    let is_earlier = |link: &Path| earlier.as_ref().is_some_and(|it| leads_to(link, it));
    // From here on, both folders are known, whatever happens.
    let bytes = job.files.iter().map(|it| it.size).sum();
    if let Some(from) = &wishes.from {
        let noted =
            note_earlier(from).and_then(|()| add_entry(&wishes.folder, Some(bytes), VERSION));
        noted.map_err(|error| Trouble::Other(error.to_string()))?;
    }
    let mut missing = Vec::new();
    for (wanted, link, name) in [
        (wishes.start_menu, start_link()?, "the Start menu"),
        (wishes.desktop, desktop_link()?, "the desktop"),
    ] {
        if wanted {
            // One that is there already stays as the user has it, with its keys and its picture.
            if !leads_to(&link, &program)
                && make_shortcut(&link, &program, is_earlier(&link)).is_err()
            {
                missing.push(name);
            }
        } else if leads_to(&link, &program) || is_earlier(&link) {
            // An icon that the user does not want any more. It does no harm if it stays.
            stay_out(&link);
            let _ = fs::remove_file(&link);
        }
    }
    if wishes.from.is_none() && add_entry(&wishes.folder, Some(bytes), VERSION).is_err() {
        missing.push("Windows' list of apps");
    }
    Ok((!missing.is_empty()).then(|| {
        format!(
            "Only {} could not be changed. You can start dash.exe in {}.",
            missing.join(" and "),
            wishes.folder.display()
        )
    }))
}

fn note_earlier(from: &Path) -> io::Result<()> {
    let (entry, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(ENTRY)?;
    entry.set_value(MOVED_FROM, &from.display().to_string())
}

/// Which icons lead to a dash.
pub(crate) fn icons_of(folder: &Path) -> Vec<PathBuf> {
    let links = [start_link(), desktop_link()].into_iter().flatten();
    links
        .filter(|link| leads_to(link, &folder.join(PROGRAM)))
        .collect()
}

/// The move did not work: the dash in `from`, whose files nobody has touched, is the one that
/// counts again, with these icons, and nothing stays in the new folder.
pub(crate) fn undo_move(from: &Found, to: &Path, icons: &[PathBuf]) -> Result<()> {
    let bad = |error: io::Error| Trouble::Other(error.to_string());
    let version = from.version.as_deref().unwrap_or(VERSION);
    add_entry(&from.folder, None, version).map_err(bad)?;
    // The new folder is now the one to be emptied, also if the PC goes off here.
    note_earlier(to).map_err(bad)?;
    for link in icons_of(to) {
        if !icons.contains(&link) {
            stay_out(&link);
            let _ = fs::remove_file(&link);
        }
    }
    for link in icons {
        // It led to that dash before, or has been taken away. An icon is not worth stopping for.
        if !leads_to(link, &from.folder.join(PROGRAM)) {
            let _ = make_shortcut(link, &from.folder.join(PROGRAM), link.is_file());
        }
    }
    leave_earlier();
    Ok(())
}

/// Deletes what dash installed, and this data. Other files stay, and then so does the folder.
/// Nothing is deleted if dash is open.
pub fn remove(folder: &Path, data: &[PathBuf], progress: &dyn Fn(usize, usize)) -> Result<()> {
    let program = folder.join(PROGRAM);
    if in_use(&program) {
        return Err(Trouble::Open);
    }
    let mut ours = icons_of(folder);
    ours.extend(left_behind().iter().flat_map(|it| icons_of(it)));
    // First what a move has left somewhere else: afterwards nobody would know about it.
    if let Some(earlier) = leave_earlier() {
        return Err(Trouble::Held(earlier.join(PROGRAM)));
    }
    let aside = move_aside(data)?;
    if let Err(trouble) = remove_files(folder) {
        move_back(&aside);
        return Err(trouble);
    }
    for link in ours {
        stay_out(&link);
        let _ = fs::remove_file(link);
    }
    remove_entry().map_err(|error| Trouble::Other(error.to_string()))?;
    delete_all(&aside, progress)?;
    if let Some(base) = data.first().and_then(|it| it.parent()) {
        // Fails if something else is in there.
        let _ = fs::remove_dir(base);
    }
    Ok(())
}

/// Where data was, and where it is now.
type Aside = Vec<(PathBuf, PathBuf)>;

/// Out of the way, and still whole.
const ASIDE: &str = "removing";
/// From here on it is being deleted, and nothing brings it back.
const GOING: &str = "deleting";

/// The whole name stays, because "prototype" and "prototype.update" are two folders.
fn beside(place: &Path, what: &str) -> PathBuf {
    let mut name = place.as_os_str().to_owned();
    name.push(format!(".{what}-{}", std::process::id()));
    name.into()
}

/// If the PC went off while dash was being removed: data that was only set aside comes back, and
/// what was being deleted already goes for good.
pub fn tidy() {
    if let Ok(base) = known("LOCALAPPDATA") {
        tidy_in(&base.join("dash"));
    }
}

fn tidy_in(base: &Path) {
    for entry in fs::read_dir(base).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let part = |what: &str| Some(name.rsplit_once(&format!(".{what}-"))?.0.to_owned());
        if let Some(before) = part(ASIDE) {
            // If dash has begun anew since then, both stay.
            let place = base.join(before);
            stay_out(&place);
            if !place.exists() {
                let _ = fs::rename(entry.path(), place);
            }
        } else if part(GOING).is_some() {
            stay_out(&entry.path());
            delete(&entry.path(), &mut || {});
        }
    }
}

/// Windows moves no folder in which a program has a file open. So all of it goes, or nothing.
fn move_aside(data: &[PathBuf]) -> Result<Aside> {
    let mut aside = Aside::new();
    for place in data {
        stay_out(place);
        let to = beside(place, ASIDE);
        if let Err(error) = fs::rename(place, &to) {
            move_back(&aside);
            // Windows has three words for a file that a program has open.
            let is_open = matches!(error.raw_os_error(), Some(5 | 32 | 33));
            return Err(match is_open {
                true => Trouble::DataOpen,
                false => Trouble::of(&error, place),
            });
        }
        aside.push((place.clone(), to));
    }
    Ok(aside)
}

fn move_back(aside: &Aside) {
    for (from, to) in aside {
        let _ = fs::rename(to, from);
    }
}

fn delete_all(aside: &Aside, progress: &dyn Fn(usize, usize)) -> Result<()> {
    let going = aside.iter().map(|(from, to)| {
        let going = beside(from, GOING);
        // If that does not work, it is deleted where it is.
        let to = fs::rename(to, &going).map_or_else(|_| to.clone(), |()| going);
        (from.clone(), to)
    });
    let aside: &Aside = &going.collect();
    let total: usize = aside.iter().map(|(_, to)| count(to)).sum();
    let mut done = 0;
    for (_, to) in aside {
        delete(to, &mut || {
            done += 1;
            progress(done, total);
        });
        // What the first round could not delete, it says why.
        if to.exists() {
            fs::remove_dir_all(to).map_err(|error| Trouble::Left(to.clone(), error.to_string()))?;
        }
    }
    Ok(())
}

/// A folder of its own, and not a link to one that lies elsewhere.
fn is_folder(place: &fs::DirEntry) -> bool {
    place.file_type().is_ok_and(|it| it.is_dir())
}

fn count(folder: &Path) -> usize {
    let inside = fs::read_dir(folder).into_iter().flatten().flatten();
    1 + inside
        .map(|it| if is_folder(&it) { count(&it.path()) } else { 1 })
        .sum::<usize>()
}

fn delete(folder: &Path, each: &mut dyn FnMut()) {
    for place in fs::read_dir(folder).into_iter().flatten().flatten() {
        if is_folder(&place) {
            delete(&place.path(), each);
        } else {
            // A link to a folder is deleted like a folder, and what it leads to stays.
            let _ = fs::remove_file(place.path()).or_else(|_| fs::remove_dir(place.path()));
            each();
        }
    }
    let _ = fs::remove_dir(folder);
    each();
}

fn remove_files(folder: &Path) -> Result<()> {
    stay_out(folder);
    // What a power cut may have left.
    for name in FILES {
        for end in ["new", "old"] {
            let _ = fs::remove_file(folder.join(format!("{name}.{end}")));
        }
    }
    for name in FILES {
        let place = folder.join(name);
        // An uninstaller that has started another one is still there for a moment.
        let tries = if name == UNINSTALLER { 50 } else { 1 };
        for left in (0..tries).rev() {
            match fs::remove_file(&place) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    if left == 0 {
                        return Err(Trouble::of(&error, &place));
                    }
                    thread::sleep(Duration::from_millis(100));
                }
                _ => break,
            }
        }
    }
    // Fails if the user keeps something else there.
    let _ = fs::remove_dir(folder);
    Ok(())
}

/// If the user has it already, everything else in it stays, such as its keys.
fn make_shortcut(link: &Path, program: &Path, is_there: bool) -> windows::core::Result<()> {
    stay_out(link);
    // SAFETY: Ordinary use of the shell's own object on this thread, which is prepared
    // for it first. The strings outlive the calls.
    unsafe {
        // Preparing it twice is harmless.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        if is_there {
            shell
                .cast::<IPersistFile>()?
                .Load(&HSTRING::from(link), STGM_READ)?;
        }
        shell.SetPath(&HSTRING::from(program))?;
        if let Some(folder) = program.parent() {
            shell.SetWorkingDirectory(&HSTRING::from(folder))?;
        }
        shell.SetDescription(w!("Web browser"))?;
        shell
            .cast::<IPersistFile>()?
            .Save(&HSTRING::from(link), true)?;
    }
    Ok(())
}

/// Where an icon leads.
fn target_of(link: &Path) -> Option<PathBuf> {
    let mut target = [0; MAX_PATH as usize];
    let mut about = WIN32_FIND_DATAW::default();
    // SAFETY: As in `make_shortcut`. The buffers outlive the calls.
    let mut read = || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shell
            .cast::<IPersistFile>()?
            .Load(&HSTRING::from(link), STGM_READ)?;
        shell.GetPath(&mut target, &raw mut about, 0)
    };
    if !link.is_file() || read().is_err() {
        return None;
    }
    let end = target
        .iter()
        .position(|&it| it == 0)
        .unwrap_or(target.len());
    Some(OsString::from_wide(&target[..end]).into())
}

/// Whether this is a link to that program.
fn leads_to(link: &Path, program: &Path) -> bool {
    target_of(link).is_some_and(|target| is_same(&target, program))
}

/// Adds dash to the list of apps in Windows Settings.
fn add_entry(folder: &Path, bytes: Option<usize>, version: &str) -> io::Result<()> {
    let (entry, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(ENTRY)?;
    let path = |name: &str| folder.join(name).display().to_string();
    let uninstall = format!("\"{}\"", path(UNINSTALLER));
    entry.set_value("DisplayName", &"dash")?;
    entry.set_value("DisplayVersion", &version)?;
    entry.set_value("Publisher", &"dash")?;
    entry.set_value("DisplayIcon", &path(PROGRAM))?;
    entry.set_value("InstallLocation", &folder.display().to_string())?;
    entry.set_value("UninstallString", &uninstall)?;
    entry.set_value("QuietUninstallString", &format!("{uninstall} --silent"))?;
    if let Some(bytes) = bytes {
        entry.set_value("EstimatedSize", &((bytes / 1024) as u32))?;
    }
    entry.set_value("NoModify", &1u32)?;
    entry.set_value("NoRepair", &1u32)?;
    Ok(())
}

fn remove_entry() -> io::Result<()> {
    match RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(ENTRY) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("dash-setup-{name}-{}", std::process::id());
            Self(std::env::temp_dir().join(name))
        }

        fn names(&self) -> Vec<String> {
            let files = fs::read_dir(&self.0).into_iter().flatten().flatten();
            let mut names: Vec<_> = files
                .map(|file| file.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn packed(name: &'static str, data: &[u8]) -> Packed {
        let parts: Vec<&'static [u8]> = data
            .chunks(pack::PART)
            .map(|part| &*pack::pack(part).unwrap().leak())
            .collect();
        Packed {
            name,
            size: data.len(),
            hash: pack::hash(data),
            parts: parts.leak(),
        }
    }

    fn first() -> [Packed; 2] {
        [packed(PROGRAM, b"one"), packed("README.md", b"read one")]
    }

    fn second() -> [Packed; 2] {
        [packed(PROGRAM, b"two"), packed("README.md", b"read two")]
    }

    fn put_files(folder: &Path, files: &[Packed]) -> Result<()> {
        put_until(folder, files, &|_, _| {}, &AtomicBool::new(false))
    }

    fn put_until(
        folder: &Path,
        files: &[Packed],
        progress: &dyn Fn(usize, usize),
        stop: &AtomicBool,
    ) -> Result<()> {
        // The folder of a test is not the usual one.
        if folder.join(PROGRAM).exists() {
            fs::write(folder.join(UNINSTALLER), "").unwrap();
        }
        let done = super::put_files(
            folder,
            &Job {
                files,
                progress,
                stop,
                write: &write_all,
            },
        );
        let _ = fs::remove_file(folder.join(UNINSTALLER));
        done
    }

    /// Larger than one part, and not the same everywhere.
    fn large(start: u32) -> Vec<u8> {
        let numbers = (start..start + 1_500_000).map(|it| it.wrapping_mul(2_654_435_761) >> 12);
        numbers.flat_map(u32::to_le_bytes).collect()
    }

    #[test]
    fn stopping_in_the_middle_leaves_everything_as_it_was() {
        let place = Folder::new("stop");
        let new = [packed("LICENSE-MIT", b"small"), packed(PROGRAM, &large(7))];
        for old in [false, true] {
            if old {
                put_files(&place.0, &first()).unwrap();
            }
            let stop = AtomicBool::new(false);
            let seen = std::cell::RefCell::new(Vec::new());
            let progress = |done, total| {
                seen.borrow_mut().push(done);
                stop.store(done > total / 2, Ordering::Relaxed);
            };
            let done = put_until(&place.0, &new, &progress, &stop);
            assert_eq!(done, Err(Trouble::Stopped));
            // In many steps, each a little further, and then no more.
            let seen = seen.into_inner();
            assert!(seen.len() > 8 && seen.is_sorted() && *seen.last().unwrap() < 4_000_000);
            if old {
                assert_eq!(place.names(), ["README.md", PROGRAM]);
                assert_eq!(fs::read(place.0.join(PROGRAM)).unwrap(), b"one");
            } else {
                assert!(!place.0.exists());
            }
        }
        let stop = AtomicBool::new(false);
        put_until(&place.0, &new, &|_, _| {}, &stop).unwrap();
        assert!(fs::read(place.0.join(PROGRAM)).unwrap() == large(7));
        // The new version has no README.
        assert_eq!(place.names(), ["LICENSE-MIT", PROGRAM]);
    }

    #[test]
    fn a_full_disk_leaves_everything_as_it_was() {
        let place = Folder::new("full");
        put_files(&place.0, &first()).unwrap();
        fs::write(place.0.join(UNINSTALLER), "").unwrap();
        let left = std::cell::Cell::new(2_000_000_usize);
        let done = super::put_files(
            &place.0,
            &Job {
                files: &[packed(PROGRAM, &large(3))],
                progress: &|_, _| {},
                stop: &AtomicBool::new(false),
                write: &|file, data| {
                    // As Windows says it.
                    let Some(rest) = left.get().checked_sub(data.len()) else {
                        return Err(io::Error::from_raw_os_error(112));
                    };
                    left.set(rest);
                    write_all(file, data)
                },
            },
        );
        assert_eq!(done, Err(Trouble::Full(place.0.join("dash.exe.new"))));
        assert_eq!(place.names(), ["README.md", UNINSTALLER, PROGRAM]);
        assert_eq!(fs::read(place.0.join(PROGRAM)).unwrap(), b"one");
        // Known before anything is written.
        let mut huge = packed(PROGRAM, b"x");
        huge.size = usize::MAX / 2;
        let done = put_files(&place.0, &[huge]);
        assert_eq!(done, Err(Trouble::Full(place.0.clone())));
    }

    #[test]
    fn a_damaged_setup_installs_nothing() {
        let place = Folder::new("damaged");
        let mut files = [packed(PROGRAM, b"one")];
        files[0].hash[0] ^= 1;
        assert_eq!(put_files(&place.0, &files), Err(Trouble::Damaged));
        assert_eq!(put_files(&place.0, &[]), Err(Trouble::Damaged));
        assert!(!place.0.exists());
    }

    #[test]
    fn files_of_something_else_are_not_replaced() {
        let place = Folder::new("taken");
        fs::create_dir_all(&place.0).unwrap();
        fs::write(place.0.join("README.md"), "mine").unwrap();
        let taken = Err(Trouble::Taken(place.0.clone()));
        assert_eq!(put_files(&place.0, &first()), taken);
        assert_eq!(fs::read(place.0.join("README.md")).unwrap(), b"mine");
        // Other files are in nobody's way.
        fs::rename(place.0.join("README.md"), place.0.join("a.txt")).unwrap();
        put_files(&place.0, &first()).unwrap();
        assert_eq!(place.names(), ["README.md", "a.txt", PROGRAM]);
    }

    #[test]
    fn only_folders_on_a_drive_count() {
        for good in [r"D:\dash", r#" "C:\My programs\dash" "#, r"c:\a\b\"] {
            assert!(folder_from(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "dash",
            r"D:",
            r"D:\",
            r"D:dash",
            r"\\server\share\dash",
            r"C:\a\..\b",
            r"C:\a*b",
            r"\dash",
        ] {
            assert_eq!(folder_from(bad), Err(Trouble::NoFolder), "{bad}");
        }
        assert_eq!(folder_in(Path::new(r"D:\")), Path::new(r"D:\dash"));
        assert_eq!(folder_in(Path::new(r"D:\Dash")), Path::new(r"D:\Dash"));
    }

    #[test]
    fn a_new_version_replaces_the_old_one() {
        let place = Folder::new("replace");
        put_files(&place.0, &first()).unwrap();
        put_files(&place.0, &second()).unwrap();
        assert_eq!(place.names(), ["README.md", PROGRAM]);
        assert_eq!(fs::read(place.0.join(PROGRAM)).unwrap(), b"two");
    }

    #[test]
    fn a_running_dash_is_left_alone() {
        use std::os::windows::fs::OpenOptionsExt;

        let place = Folder::new("running");
        put_files(&place.0, &first()).unwrap();
        // Windows holds a running program like this: others may read it.
        let running = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(place.0.join(PROGRAM))
            .unwrap();
        assert!(put_files(&place.0, &second()).is_err());
        assert!(remove_files(&place.0).is_err());
        drop(running);
        assert_eq!(place.names(), ["README.md", PROGRAM]);
        assert_eq!(fs::read(place.0.join("README.md")).unwrap(), b"read one");
    }

    #[test]
    fn a_failure_halfway_brings_the_old_version_back() {
        use std::os::windows::fs::OpenOptionsExt;

        let place = Folder::new("halfway");
        put_files(&place.0, &first()).unwrap();
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(place.0.join("README.md"))
            .unwrap();
        assert!(put_files(&place.0, &second()).is_err());
        drop(held);
        assert_eq!(place.names(), ["README.md", PROGRAM]);
        assert_eq!(fs::read(place.0.join(PROGRAM)).unwrap(), b"one");
    }

    #[test]
    fn removing_keeps_what_dash_did_not_install() {
        let place = Folder::new("remove");
        put_files(&place.0, &first()).unwrap();
        fs::write(place.0.join("mine.txt"), "mine").unwrap();
        remove_files(&place.0).unwrap();
        assert_eq!(place.names(), ["mine.txt"]);
        fs::remove_file(place.0.join("mine.txt")).unwrap();
        remove_files(&place.0).unwrap();
        assert!(!place.0.exists());
    }

    #[test]
    fn data_goes_completely_or_not_at_all() {
        use std::os::windows::fs::OpenOptionsExt;

        let place = Folder::new("data");
        let (data, other) = (place.0.join("prototype"), place.0.join("other"));
        fs::create_dir_all(data.join("engine")).unwrap();
        fs::create_dir_all(&other).unwrap();
        fs::write(data.join("a.sqlite"), "tabs").unwrap();
        fs::write(other.join("mine.txt"), "mine").unwrap();
        // A folder in there that is really somewhere else.
        let link = data.join("engine").join("link");
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([&link, &other])
            .output()
            .unwrap();
        assert!(made.status.success());

        let program = place.0.join("program");
        put_files(&program, &first()).unwrap();
        let all = std::slice::from_ref(&data);
        let open = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(data.join("a.sqlite"))
            .unwrap();
        assert_eq!(remove(&program, all, &|_, _| {}), Err(Trouble::DataOpen));
        assert!(data.join("a.sqlite").exists() && program.join(PROGRAM).exists());
        drop(open);
        let seen = std::cell::RefCell::new(Vec::new());
        let aside = move_aside(all).unwrap();
        delete_all(&aside, &|done, total| seen.borrow_mut().push((done, total))).unwrap();
        // The file, the link, their folder and the whole.
        assert_eq!(seen.into_inner(), [(1, 4), (2, 4), (3, 4), (4, 4)]);
        assert_eq!(place.names(), ["other", "program"]);
        assert_eq!(fs::read(other.join("mine.txt")).unwrap(), b"mine");
    }

    /// Both are there after every update. Their names were mixed up once, and then nobody could
    /// delete their data.
    #[test]
    fn the_folder_of_an_update_goes_as_well() {
        let place = Folder::new("both");
        let both = ["prototype", "prototype.update"].map(|name| place.0.join(name));
        for folder in &both {
            fs::create_dir_all(folder).unwrap();
            fs::write(folder.join("file"), "x").unwrap();
        }
        let aside = move_aside(&both).unwrap();
        assert_eq!(place.names().len(), 2);
        // The power goes here: everything comes back.
        tidy_in(&place.0);
        assert_eq!(place.names(), ["prototype", "prototype.update"]);
        // And here it goes in the middle of deleting: nothing half comes back.
        let aside_again = move_aside(&both).unwrap();
        assert_eq!(aside, aside_again);
        for (from, to) in &aside_again {
            fs::rename(to, beside(from, GOING)).unwrap();
        }
        tidy_in(&place.0);
        assert!(place.names().is_empty());
    }

    #[test]
    fn only_known_files_are_installed() {
        let place = Folder::new("unknown");
        assert!(put_files(&place.0, &[packed(r"..\evil.exe", b"")]).is_err());
        assert!(!place.0.exists());
    }

    #[test]
    fn the_shortcut_can_be_written() {
        let place = Folder::new("shortcut");
        put_files(&place.0, &first()).unwrap();
        let link = place.0.join("dash.lnk");
        assert!(!leads_to(&link, &place.0.join(PROGRAM)));
        make_shortcut(&link, &place.0.join(PROGRAM), false).unwrap();
        assert!(leads_to(&link, &place.0.join("DASH.exe")));
        // After a move, it leads to the other one.
        let other = Folder::new("shortcut-moved");
        put_files(&other.0, &first()).unwrap();
        make_shortcut(&link, &other.0.join(PROGRAM), true).unwrap();
        assert!(leads_to(&link, &other.0.join(PROGRAM)));
        make_shortcut(&link, &place.0.join(PROGRAM), true).unwrap();
        assert!(!leads_to(&link, &place.0.join("README.md")));
    }
}
