//! Recognizing the part of a file that a download left behind.
//!
//! If the engine is stopped together with dash, as in a power cut, the part it had stays
//! under the name of the whole file. dash gives such a part another name, and does nothing
//! else to any file: it never replaces or changes one, and deletes only what a private window
//! left (see `private.rs`). A name alone does not say
//! whose file it is, so everything here has to fit, or the file is left alone:
//!
//! - While the download ran, the engine itself had this very file open. Windows numbers
//!   files, and a file that takes its place has another number.
//! - Nothing has changed the file since the moment dash last saw it, give or take the few
//!   seconds that dash looks every time.
//! - It is smaller than the server said, does not have the mark that a complete download
//!   gets, and nobody has it open.
//!
//! Right after a failure (`settle_failed`) dash can also know the file by when it was made.

use std::{
    ffi::c_void,
    fs::{File, OpenOptions},
    io,
    mem::{MaybeUninit, offset_of, size_of},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
};

use windows::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, HANDLE},
        Storage::FileSystem::{
            DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_READONLY,
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO, FILE_DISPOSITION_INFO,
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO, FILE_INFO_BY_HANDLE_CLASS,
            FILE_READ_ATTRIBUTES, FILE_RENAME_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ,
            FILE_SHARE_WRITE, FILE_STANDARD_INFO, FileBasicInfo, FileDispositionInfo, FileIdInfo,
            FileRenameInfo, FileStandardInfo, GetFileInformationByHandleEx,
            SetFileInformationByHandle,
        },
        System::{
            RestartManager::{
                CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources,
                RmStartSession,
            },
            SystemInformation::GetSystemTimeAsFileTime,
        },
    },
    core::{PCWSTR, PWSTR},
};

use crate::UNFINISHED;

/// How much later than dash's last look the engine may still have written. dash looks
/// every two seconds.
const LATER: i64 = 3 * SECOND;
/// Windows counts time in steps of 100 nanoseconds.
const SECOND: i64 = 10_000_000;
/// Its first year is 1601.
const TO_1970: i64 = 11_644_473_600;

/// What dash saw of a file while the engine was writing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    pub volume: u64,
    pub file: u128,
    /// When anything about the file last changed, by its disk.
    pub changed: i64,
    /// When dash looked, by this PC's clock.
    pub at: i64,
    /// How large the whole file will be.
    pub total: i64,
}

/// What became of a file whose download did not end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// There is no file with this name.
    Nothing,
    /// It was the part, and has this name now.
    Renamed(String),
    /// There is a file, and it is not certain that it is the part. It was not touched.
    Unsure,
    /// Its drive or folder is not there.
    Unreachable,
}

/// Looks at a file that is being downloaded. Returns nothing unless `writer` has it open,
/// or dash saw before that it does.
pub fn look(path: &str, total: i64, writer: u32, before: Option<Seen>) -> Option<Seen> {
    let path = Path::new(path);
    let file = open(path, FILE_READ_ATTRIBUTES.0, ANYONE).ok()?;
    let at = now();
    let (volume, number) = number(&file)?;
    let changed = info::<FILE_BASIC_INFO>(&file, FileBasicInfo)?.ChangeTime;
    let same = |seen: &Seen| (seen.volume, seen.file) == (volume, number);
    match before {
        // Nothing new. A later time of looking would only make a later change by someone
        // else look like the engine's.
        Some(seen) if same(&seen) && seen.changed == changed => return Some(seen),
        Some(seen) if same(&seen) => {}
        _ if !is_open_in(path, writer) => return None,
        _ => {}
    }
    Some(Seen {
        volume,
        file: number,
        changed,
        at,
        total,
    })
}

/// Call after a start, for a download that was not over when dash ended.
pub fn settle(path: &str, seen: Option<Seen>) -> Found {
    name_as_part(path, |file| seen.is_some_and(|seen| is_part(file, seen)))
}

/// A download that has just failed, and whose file may still be there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    /// In seconds since 1970.
    pub began: i64,
    pub received: i64,
    pub total: i64,
    /// The engine may have called it complete, so its file may have the mark of one. Then the size
    /// must be right to the byte instead.
    pub is_marked: bool,
    pub seen: Option<Seen>,
}

/// The number of the file that was there at the first look.
#[derive(Debug, Default)]
pub struct First(Option<(u64, u128)>);

impl First {
    /// It is the part, but could not be renamed, as when a virus scanner still has it open.
    pub fn is_known(&self) -> bool {
        self.0.is_some()
    }
}

/// Call right after a download has failed, and again with the same `first` while the answer is
/// `Unsure`. The engine chose a name that was free, so what is there at the first look is its part
/// if the file was made after the download began. Later only that very file counts.
pub fn settle_failed(path: &str, ended: &Ended, first: &mut First) -> Found {
    let mark = format!("{path}:Zone.Identifier");
    let is_right = |file: &File| {
        let made = info::<FILE_BASIC_INFO>(file, FileBasicInfo).map(|it| it.CreationTime);
        let made_since = made.is_some_and(|made| made / SECOND - TO_1970 >= ended.began);
        let size = info::<FILE_STANDARD_INFO>(file, FileStandardInfo).map(|it| it.EndOfFile);
        let looks_right = match ended.is_marked {
            true => size == Some(ended.received),
            false => !Path::new(&mark).exists(),
        };
        // If dash saw the engine write a file, it must be that one.
        let is_seen = |seen: Seen| number(file) == Some((seen.volume, seen.file));
        let is_its_own = ended.seen.is_none_or(is_seen);
        let is_certain = made_since || ended.seen.is_some_and(|seen| is_part(file, seen));
        is_usual(file, ended.total) && looks_right && is_its_own && is_certain
    };
    if first.0.is_none() {
        let file = open(Path::new(path), FILE_READ_ATTRIBUTES.0, ANYONE).ok();
        first.0 = file.filter(|file| is_right(file)).as_ref().and_then(number);
    }
    let known = first.0;
    name_if(path, |file| {
        // Where files have no numbers, the first look is the only one.
        is_right(file) && known.is_none_or(|known| number(file) == Some(known))
    })
}

/// Deletes the file of a private download if it is still the part that the engine wrote.
/// Returns whether nothing is left to do: it is gone, or it is another file.
pub(crate) fn drop_part(path: &Path, seen: Seen) -> bool {
    let same = |file: &File| is_part(file, seen);
    let Ok(file) = open(path, FILE_READ_ATTRIBUTES.0, ANYONE) else {
        // Nobody can say which file it is.
        return true;
    };
    if number(&file) != Some((seen.volume, seen.file)) {
        return true;
    }
    let mut mark = path.as_os_str().to_owned();
    mark.push(":Zone.Identifier");
    if Path::new(&mark).exists() || !same(&file) {
        return true;
    }
    drop(file);
    // As in `name_as_part`: from here on nobody can open or replace it.
    let Ok(file) = open(path, DELETE.0 | FILE_READ_ATTRIBUTES.0, 0) else {
        return false;
    };
    if !same(&file) {
        return true;
    }
    let gone = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: The handle is open with the right to delete, and the buffer is the structure
    // that belongs to this class.
    let set = unsafe {
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileDispositionInfo,
            (&raw const gone).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    set.is_ok()
}

fn name_as_part(path: &str, sure: impl Fn(&File) -> bool) -> Found {
    let mark = format!("{path}:Zone.Identifier");
    name_if(path, |file| !Path::new(&mark).exists() && sure(file))
}

/// Gives the file a name that nobody takes for the whole one, if it is surely the right one.
fn name_if(path: &str, sure: impl Fn(&File) -> bool) -> Found {
    let place = Path::new(path);
    // First without getting in the way of anyone.
    let file = match open(place, FILE_READ_ATTRIBUTES.0, ANYONE) {
        Ok(file) => file,
        Err(error) => {
            let folder = place.parent().is_some_and(Path::is_dir);
            return match error.kind() {
                _ if !folder => Found::Unreachable,
                io::ErrorKind::NotFound => Found::Nothing,
                _ => Found::Unsure,
            };
        }
    };
    if !sure(&file) {
        return Found::Unsure;
    }
    drop(file);
    // Again, and now nobody can open or replace it until it has its new name. This fails
    // if anyone has it open.
    let Ok(file) = open(place, DELETE.0 | FILE_READ_ATTRIBUTES.0, 0) else {
        return Found::Unsure;
    };
    if !sure(&file) {
        return Found::Unsure;
    }
    for number in 1..100 {
        let name = match number {
            1 => format!("{path}{UNFINISHED}"),
            _ => format!("{path} ({number}){UNFINISHED}"),
        };
        match rename(&file, Path::new(&name)) {
            Ok(()) => return Found::Renamed(name),
            Err(error) if is_taken(&error) => {}
            Err(error) => {
                tracing::warn!(code = error.code().0, "a part could not be renamed");
                break;
            }
        }
    }
    Found::Unsure
}

fn is_part(file: &File, seen: Seen) -> bool {
    let basic = info::<FILE_BASIC_INFO>(file, FileBasicInfo);
    let times = seen.changed..=seen.at.saturating_add(LATER);
    number(file) == Some((seen.volume, seen.file))
        && basic.is_some_and(|it| times.contains(&it.ChangeTime))
        && is_usual(file, seen.total)
}

/// A plain file with one name, and not as large as the whole one.
fn is_usual(file: &File, total: i64) -> bool {
    let (Some(basic), Some(standard)) = (
        info::<FILE_BASIC_INFO>(file, FileBasicInfo),
        info::<FILE_STANDARD_INFO>(file, FileStandardInfo),
    ) else {
        return false;
    };
    let unusual = FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY;
    basic.FileAttributes & unusual.0 == 0
        && standard.EndOfFile < total
        && standard.NumberOfLinks == 1
        && !standard.DeletePending
}

const ANYONE: u32 = FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0;

/// Opens what is there, and never makes a file.
fn open(path: &Path, access: u32, share: u32) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(access)
        .share_mode(share)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
}

fn number(file: &File) -> Option<(u64, u128)> {
    // Fails where files have no lasting numbers, such as on many USB sticks.
    let id = info::<FILE_ID_INFO>(file, FileIdInfo)?;
    let number = u128::from_le_bytes(id.FileId.Identifier);
    (number != 0 && number != u128::MAX).then_some((id.VolumeSerialNumber, number))
}

/// `T` must be the structure that belongs to `class`.
fn info<T>(file: &File, class: FILE_INFO_BY_HANDLE_CLASS) -> Option<T> {
    let mut info = MaybeUninit::<T>::zeroed();
    // SAFETY: The handle is open, and the buffer is as large as stated. Windows fills it,
    // or fails. The structures used here are plain numbers, valid from zeros on.
    unsafe {
        GetFileInformationByHandleEx(
            HANDLE(file.as_raw_handle()),
            class,
            info.as_mut_ptr().cast(),
            size_of::<T>() as u32,
        )
        .ok()?;
        Some(info.assume_init())
    }
}

/// Fails if the name is taken.
fn rename(file: &File, name: &Path) -> windows::core::Result<()> {
    let name: Vec<u16> = name.as_os_str().encode_wide().collect();
    let bytes = name.len() * 2;
    let size = offset_of!(FILE_RENAME_INFO, FileName) + bytes + 2;
    // Zeros: no replacing, no other folder, and an end after the name.
    let mut buffer = vec![0_u64; size.div_ceil(8).max(size_of::<FILE_RENAME_INFO>() / 8 + 1)];
    let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: The buffer is aligned for the structure and has room for it with the name.
    // The handle is open with the right to rename.
    unsafe {
        (*info).FileNameLength = bytes as u32;
        let text = (&raw mut (*info).FileName).cast::<u16>();
        text.copy_from_nonoverlapping(name.as_ptr(), name.len());
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileRenameInfo,
            info.cast::<c_void>(),
            size as u32,
        )
    }
}

fn is_taken(error: &windows::core::Error) -> bool {
    [ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS]
        .iter()
        .any(|taken| error.code() == taken.to_hresult())
}

/// Whether this process has the file open. Asks Windows' Restart Manager, which closes
/// nothing unless told to.
fn is_open_in(path: &Path, process: u32) -> bool {
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut session = 0;
    let mut key = [0_u16; CCH_RM_SESSION_KEY as usize + 1];
    // SAFETY: Valid out pointers, a key buffer of the documented size, and a path with an
    // end. The session is closed below. `users` has room for `count` entries.
    unsafe {
        if RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr())).is_err() {
            return false;
        }
        let files = [PCWSTR(path.as_ptr())];
        let mut users = vec![RM_PROCESS_INFO::default(); 16];
        let (mut needed, mut count, mut reasons) = (0, users.len() as u32, 0);
        let known = RmRegisterResources(session, Some(&files), None, None).is_ok();
        let result = RmGetList(
            session,
            &mut needed,
            &mut count,
            Some(users.as_mut_ptr()),
            &mut reasons,
        );
        let _ = RmEndSession(session);
        // More than that many programs have it open: unclear, so no.
        if !known || result.is_err() {
            return false;
        }
        let mut users = users.iter().take(count as usize);
        users.any(|user| user.Process.dwProcessId == process)
    }
}

fn now() -> i64 {
    // SAFETY: No conditions.
    let time = unsafe { GetSystemTimeAsFileTime() };
    (i64::from(time.dwHighDateTime) << 32) | i64::from(time.dwLowDateTime)
}

#[cfg(test)]
mod tests {
    use std::{fs, io::Write};

    use super::*;
    use crate::tests::Folder;

    const TOTAL: i64 = 100;

    /// What the engine left, and what dash saw of it.
    fn part(folder: &Folder) -> (String, Seen) {
        let path = folder.0.join("photos.zip").to_str().unwrap().to_owned();
        let mut file = File::create(&path).unwrap();
        file.write_all(b"half").unwrap();
        let seen = look(&path, TOTAL, std::process::id(), None).unwrap();
        (path, seen)
    }

    /// As if dash had stopped a while ago.
    fn earlier(seen: Seen) -> Seen {
        let ago = 10 * SECOND;
        Seen {
            changed: seen.changed - ago,
            at: seen.at - ago,
            ..seen
        }
    }

    /// Every file with its content.
    fn all(folder: &Folder) -> Vec<(String, String)> {
        let files = fs::read_dir(&folder.0).unwrap().flatten();
        let read = |file: fs::DirEntry| {
            let content = fs::read_to_string(file.path()).unwrap_or("a folder".into());
            (file.file_name().into_string().unwrap(), content)
        };
        let mut files: Vec<_> = files.map(read).collect();
        files.sort();
        files
    }

    #[track_caller]
    fn is_left_alone(folder: &Folder, path: &str, seen: Option<Seen>) {
        let before = all(folder);
        assert_eq!(settle(path, seen), Found::Unsure);
        assert_eq!(all(folder), before);
    }

    #[test]
    fn a_part_gets_another_name_and_nothing_else() {
        let folder = Folder::new("part");
        let (path, seen) = part(&folder);
        let name = format!("{path}.unfinished");
        assert_eq!(settle(&path, Some(seen)), Found::Renamed(name));
        assert_eq!(
            all(&folder),
            [("photos.zip.unfinished".into(), "half".into())]
        );
        assert_eq!(settle(&path, Some(seen)), Found::Nothing);
    }

    #[test]
    fn a_name_that_is_taken_is_never_replaced() {
        let folder = Folder::new("taken");
        let (path, seen) = part(&folder);
        fs::write(format!("{path}.unfinished"), "someone's").unwrap();
        fs::create_dir(format!("{path} (2).unfinished")).unwrap();
        let name = format!("{path} (3).unfinished");
        assert_eq!(settle(&path, Some(seen)), Found::Renamed(name));
        let expected = [
            ("photos.zip (2).unfinished", "a folder"),
            ("photos.zip (3).unfinished", "half"),
            ("photos.zip.unfinished", "someone's"),
        ];
        assert_eq!(
            all(&folder),
            expected.map(|(name, text)| (name.into(), text.into()))
        );
    }

    /// A download that began a minute ago and got four bytes.
    fn ended() -> Ended {
        Ended {
            began: crate::now() - 60,
            received: 4,
            total: TOTAL,
            is_marked: false,
            seen: None,
        }
    }

    fn at_once(path: &str, ended: &Ended) -> Found {
        settle_failed(path, ended, &mut First::default())
    }

    fn mark(path: &str) {
        fs::write(format!("{path}:Zone.Identifier"), "[ZoneTransfer]").unwrap();
    }

    #[test]
    fn a_part_of_this_session_is_known_by_when_it_was_made() {
        let folder = Folder::new("failed");
        let (path, _) = part(&folder);
        // Made before the download, or as large as the whole.
        let began = crate::now() + 60;
        assert_eq!(at_once(&path, &Ended { began, ..ended() }), Found::Unsure);
        let whole = Ended {
            total: 4,
            ..ended()
        };
        assert_eq!(at_once(&path, &whole), Found::Unsure);
        let name = format!("{path}.unfinished");
        assert_eq!(at_once(&path, &ended()), Found::Renamed(name));
    }

    /// A virus scanner has it for a while, and somebody else may be quicker.
    #[test]
    fn a_part_that_is_in_use_waits_and_nothing_else_takes_its_place() {
        let folder = Folder::new("busy");
        let (path, _) = part(&folder);
        let ended = ended();
        let mut first = First::default();
        let reader = OpenOptions::new().read(true).share_mode(ANYONE).open(&path);
        assert_eq!(settle_failed(&path, &ended, &mut first), Found::Unsure);
        assert!(first.is_known());
        // The user moves it away and puts another file there, just like it.
        let kept = folder.0.join("kept.zip");
        fs::rename(&path, &kept).unwrap();
        fs::write(&path, "mine").unwrap();
        drop(reader.unwrap());
        assert_eq!(settle_failed(&path, &ended, &mut first), Found::Unsure);
        assert_eq!(fs::read_to_string(&path).unwrap(), "mine");
        // Without that it gets its name as soon as it is free.
        fs::remove_file(&path).unwrap();
        fs::rename(&kept, &path).unwrap();
        let name = format!("{path}.unfinished");
        assert_eq!(
            settle_failed(&path, &ended, &mut first),
            Found::Renamed(name)
        );
        assert_eq!(settle_failed(&path, &ended, &mut first), Found::Nothing);
        // What was never right is not waited for.
        fs::write(&path, "larger than what came, and more than all of it").unwrap();
        let small = Ended { total: 9, ..ended };
        let mut first = First::default();
        assert_eq!(settle_failed(&path, &small, &mut first), Found::Unsure);
        assert!(!first.is_known());
    }

    #[test]
    fn a_piece_that_the_engine_calls_complete_gets_another_name() {
        let folder = Folder::new("short");
        let (path, seen) = part(&folder);
        mark(&path);
        // Usually the mark says that it is whole.
        assert_eq!(at_once(&path, &ended()), Found::Unsure);
        let ended = Ended {
            is_marked: true,
            ..ended()
        };
        // Another size than what came, or all of it.
        let more = Ended {
            received: 5,
            ..ended.clone()
        };
        assert_eq!(at_once(&path, &more), Found::Unsure);
        let whole = Ended {
            total: 4,
            ..ended.clone()
        };
        assert_eq!(at_once(&path, &whole), Found::Unsure);
        // dash saw the engine write another file than this one.
        let other = Seen {
            file: seen.file ^ 1,
            ..seen
        };
        let other = Ended {
            seen: Some(other),
            ..ended.clone()
        };
        assert_eq!(at_once(&path, &other), Found::Unsure);
        // One that was there before.
        let old = Ended {
            began: crate::now() + 60,
            ..ended.clone()
        };
        assert_eq!(at_once(&path, &old), Found::Unsure);
        fs::write(format!("{path}.unfinished"), "someone's").unwrap();
        let name = format!("{path} (2).unfinished");
        assert_eq!(at_once(&path, &ended), Found::Renamed(name));
        let expected = [
            ("photos.zip (2).unfinished", "half"),
            ("photos.zip.unfinished", "someone's"),
        ];
        assert_eq!(
            all(&folder),
            expected.map(|(name, text)| (name.into(), text.into()))
        );
    }

    #[test]
    fn a_whole_file_keeps_its_name() {
        let folder = Folder::new("whole");
        let (path, mut seen) = part(&folder);
        // The download had ended, and dash was stopped before it knew.
        seen.total = 4;
        is_left_alone(&folder, &path, Some(seen));
        // Larger than announced.
        seen.total = 3;
        is_left_alone(&folder, &path, Some(seen));
        // Smaller than announced, but the engine has marked it as complete.
        let (path, seen) = part(&folder);
        fs::write(format!("{path}:Zone.Identifier"), "[ZoneTransfer]").unwrap();
        is_left_alone(&folder, &path, Some(seen));
        // dash never learned the size, or never saw the file.
        is_left_alone(&folder, &path, None);
    }

    #[test]
    fn a_changed_file_keeps_its_name() {
        let folder = Folder::new("changed");
        let (path, seen) = part(&folder);
        let written = fs::metadata(&path).unwrap().modified().unwrap();
        // The same size, and even the old time.
        fs::write(&path, "mine").unwrap();
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(written).unwrap();
        drop(file);
        is_left_alone(&folder, &path, Some(earlier(seen)));
        // The clock was set back, or the disk lost something.
        let mut seen = seen;
        seen.changed += 10 * SECOND;
        is_left_alone(&folder, &path, Some(seen));
    }

    #[test]
    fn another_file_with_the_name_is_left_alone() {
        let folder = Folder::new("other");
        let (path, seen) = part(&folder);
        // At once, so that only the number of the file tells.
        fs::remove_file(&path).unwrap();
        fs::write(&path, "half").unwrap();
        is_left_alone(&folder, &path, Some(seen));
        // The part was moved away, and a program saved its own file by renaming it.
        let (path, seen) = part(&folder);
        fs::rename(&path, folder.0.join("kept.zip")).unwrap();
        fs::write(folder.0.join("new"), "half").unwrap();
        fs::rename(folder.0.join("new"), &path).unwrap();
        is_left_alone(&folder, &path, Some(seen));
        // A folder with that name.
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        is_left_alone(&folder, &path, Some(seen));
    }

    #[test]
    fn a_file_in_use_is_left_alone() {
        let folder = Folder::new("in-use");
        let (path, seen) = part(&folder);
        for share in [ANYONE, FILE_SHARE_READ.0, FILE_SHARE_DELETE.0] {
            let reader = OpenOptions::new().read(true).share_mode(share).open(&path);
            assert_eq!(settle(&path, Some(seen)), Found::Unsure, "{share}");
            drop(reader.unwrap());
        }
        assert_eq!(all(&folder), [("photos.zip".into(), "half".into())]);
        assert!(matches!(settle(&path, Some(seen)), Found::Renamed(_)));
    }

    #[test]
    fn a_protected_file_is_left_alone() {
        let folder = Folder::new("protected");
        let (path, seen) = part(&folder);
        let protect = |readonly| {
            let mut rights = fs::metadata(&path).unwrap().permissions();
            rights.set_readonly(readonly);
            fs::set_permissions(&path, rights).unwrap();
        };
        protect(true);
        is_left_alone(&folder, &path, Some(seen));
        assert!(fs::metadata(&path).unwrap().permissions().readonly());
        protect(false);
        // The same file under a second name.
        fs::hard_link(&path, folder.0.join("second.zip")).unwrap();
        is_left_alone(&folder, &path, Some(seen));
    }

    #[test]
    fn a_drive_or_folder_that_is_gone_is_told_from_a_missing_file() {
        let folder = Folder::new("gone");
        let (path, seen) = part(&folder);
        fs::remove_file(&path).unwrap();
        assert_eq!(settle(&path, Some(seen)), Found::Nothing);
        let inside = folder.0.join("gone").join("photos.zip");
        let inside = inside.to_str().unwrap();
        assert_eq!(settle(inside, Some(seen)), Found::Unreachable);
        let free = (b'D'..=b'Z')
            .rev()
            .map(|letter| format!("{}:\\", char::from(letter)))
            .find(|drive| !Path::new(drive).exists())
            .unwrap();
        let there = format!("{free}photos.zip");
        assert_eq!(settle(&there, Some(seen)), Found::Unreachable);
        assert!(all(&folder).is_empty());
    }

    #[test]
    fn only_a_file_that_the_engine_has_open_is_remembered() {
        let folder = Folder::new("writer");
        let path = folder.0.join("a.zip").to_str().unwrap().to_owned();
        let me = std::process::id();
        assert_eq!(look(&path, TOTAL, me, None), None);
        let mut file = File::create(&path).unwrap();
        assert_eq!(look(&path, TOTAL, me ^ 4, None), None);
        let first = look(&path, TOTAL, me, None).unwrap();
        // Unchanged, so the time of the first look stays.
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(look(&path, TOTAL, me, Some(first)), Some(first));
        file.write_all(b"more").unwrap();
        file.sync_all().unwrap();
        let second = look(&path, TOTAL, me, Some(first)).unwrap();
        assert!(second.changed > first.changed && second.at > first.at);
        drop(file);
        // Nobody has it open, and dash has not seen this one before.
        assert_eq!(look(&path, TOTAL, me, None), None);
        let other = Seen { file: 1, ..second };
        assert_eq!(look(&path, TOTAL, me, Some(other)), None);
    }
}
