//! A safe copy of the user's data, and the way back to it.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use crate::{Trouble, free_space, is_folder};

/// What the engine makes again by itself. Most of a profile is this.
const REMADE: [&str; 10] = [
    "cache",
    "code cache",
    "gpucache",
    "grshadercache",
    "graphitedawncache",
    "shadercache",
    "dawngraphitecache",
    "dawnwebgpucache",
    "component_crx_cache",
    "crashpad",
];
/// The engine lets go of its files a little after dash has closed.
const PATIENCE: Duration = Duration::from_secs(20);
/// So much must stay free besides the copy.
const RESERVE: u64 = 100 << 20;

fn is_remade(place: &Path) -> bool {
    let name = place.file_name().unwrap_or_default().to_string_lossy();
    REMADE.contains(&name.to_lowercase().as_str())
}

/// Held by whoever changes the data. An open dash holds the same file.
pub fn lock(profile: &Path) -> Result<fs::File, Trouble> {
    crate::guard::stay_out(profile);
    let place = profile.join("lock");
    let file = fs::File::create(&place).map_err(|error| Trouble::of(&error, &place))?;
    file.try_lock().map_err(|_| Trouble::Open)?;
    Ok(file)
}

fn size(folder: &Path) -> u64 {
    let inside = fs::read_dir(folder).into_iter().flatten().flatten();
    let sizes = inside.map(|it| {
        let place = it.path();
        if !is_folder(&it) {
            it.metadata().map_or(0, |it| it.len())
        } else if is_remade(&place) {
            0
        } else {
            size(&place)
        }
    });
    sizes.sum()
}

/// Copies the profile. Afterwards `to` is there completely, or not at all.
pub fn copy(
    from: &Path,
    to: &Path,
    stop: &AtomicBool,
    progress: &dyn Fn(u32),
) -> Result<(), Trouble> {
    let total = size(from);
    let _ = fs::remove_dir_all(to);
    if free_space(to).is_some_and(|free| free < total + RESERVE) {
        return Err(Trouble::NoRoomForCopy(to.into(), total + RESERVE));
    }
    let unfinished = to.with_extension("unfinished");
    let _ = fs::remove_dir_all(&unfinished);
    let mut done = 0;
    let end = Instant::now() + PATIENCE;
    let copied = copy_all(from, &unfinished, end, &mut |bytes| {
        done += bytes;
        progress((done * 1000 / total.max(1)).min(1000) as u32);
        !stop.load(Ordering::Relaxed)
    });
    let copied =
        copied.and_then(|()| fs::rename(&unfinished, to).map_err(|error| Trouble::of(&error, to)));
    if copied.is_err() {
        let _ = fs::remove_dir_all(&unfinished);
    }
    copied
}

/// Links are left out: what they lead to is not dash's.
fn is_link(place: &fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const REPARSE_POINT: u32 = 0x400;
    place
        .metadata()
        .is_ok_and(|it| it.file_attributes() & REPARSE_POINT != 0)
}

fn copy_all(
    from: &Path,
    to: &Path,
    end: Instant,
    each: &mut dyn FnMut(u64) -> bool,
) -> Result<(), Trouble> {
    fs::create_dir_all(to).map_err(|error| Trouble::of(&error, to))?;
    let inside = fs::read_dir(from).map_err(|error| Trouble::of(&error, from))?;
    for place in inside {
        let place = place.map_err(|error| Trouble::of(&error, from))?;
        let (path, target) = (place.path(), to.join(place.file_name()));
        if is_link(&place) || is_remade(&path) {
            continue;
        }
        if is_folder(&place) {
            copy_all(&path, &target, end, each)?;
            continue;
        }
        let bytes = loop {
            match fs::copy(&path, &target) {
                Ok(bytes) => break bytes,
                // It was one of the engine's own passing files.
                Err(error) if error.kind() == io::ErrorKind::NotFound && !path.exists() => break 0,
                Err(error) if is_held(&error) && Instant::now() < end => {
                    if !each(0) {
                        return Err(Trouble::Stopped);
                    }
                    thread::sleep(Duration::from_millis(200));
                }
                // Our own lock. Nothing is in it.
                Err(error) if is_held(&error) && place.file_name() == "lock" => break 0,
                Err(error) if is_held(&error) => return Err(Trouble::DataOpen),
                Err(error) => return Err(Trouble::of(&error, &target)),
            }
        };
        if !each(bytes) {
            return Err(Trouble::Stopped);
        }
    }
    Ok(())
}

fn is_held(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(32 | 33))
}

/// Puts the copy back: every file as it was, and none that came since. What the engine makes
/// again by itself stays.
pub fn bring_back(copy: &Path, profile: &Path) -> io::Result<()> {
    let end = Instant::now() + PATIENCE;
    drop_new(copy, profile, end)?;
    put_all(copy, profile, end)
}

fn wait_for<T>(end: Instant, mut action: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    loop {
        match action() {
            Err(error) if is_held(&error) && Instant::now() < end => {
                thread::sleep(Duration::from_millis(200));
            }
            done => return done,
        }
    }
}

fn drop_new(copy: &Path, profile: &Path, end: Instant) -> io::Result<()> {
    for place in fs::read_dir(profile)? {
        let place = place?;
        let (path, before) = (place.path(), copy.join(place.file_name()));
        if is_link(&place) || is_remade(&path) || place.file_name() == "lock" {
            continue;
        }
        match (is_folder(&place), before.exists()) {
            (true, true) => drop_new(&before, &path, end)?,
            (true, false) => wait_for(end, || fs::remove_dir_all(&path))?,
            (false, true) => {}
            (false, false) => wait_for(end, || fs::remove_file(&path))?,
        }
    }
    Ok(())
}

fn put_all(copy: &Path, profile: &Path, end: Instant) -> io::Result<()> {
    fs::create_dir_all(profile)?;
    for place in fs::read_dir(copy)? {
        let place = place?;
        let target = profile.join(place.file_name());
        if is_folder(&place) {
            put_all(&place.path(), &target, end)?;
        } else if place.file_name() != "lock" {
            wait_for(end, || put_one(&place.path(), &target))?;
        }
    }
    Ok(())
}

/// Never half a file, also after a power cut.
fn put_one(from: &Path, to: &Path) -> io::Result<()> {
    let mut name = to.file_name().unwrap_or_default().to_owned();
    name.push(".back");
    let beside: PathBuf = to.with_file_name(name);
    fs::copy(from, &beside)?;
    fs::OpenOptions::new()
        .write(true)
        .open(&beside)?
        .sync_all()?;
    fs::rename(&beside, to)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("dash-safe-{name}-{}", std::process::id());
            let folder = Self(std::env::temp_dir().join(name));
            let _ = fs::remove_dir_all(&folder.0);
            let profile = folder.profile();
            for place in [
                "engine/Default/Cache",
                "engine/Default/Local Storage",
                "logs",
            ] {
                fs::create_dir_all(profile.join(place)).unwrap();
            }
            for (name, text) in FILES {
                fs::write(profile.join(name), text).unwrap();
            }
            folder
        }

        fn profile(&self) -> PathBuf {
            self.0.join("prototype")
        }

        fn copy(&self) -> PathBuf {
            self.0.join("copy")
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const FILES: [(&str, &str); 5] = [
        ("dash.db", "tabs"),
        ("lock", ""),
        ("logs/dash.log", "log"),
        ("engine/Default/Local Storage/a", "signed in"),
        ("engine/Default/Cache/big", "a picture"),
    ];

    fn read(place: PathBuf) -> String {
        fs::read_to_string(place).unwrap_or("-".into())
    }

    #[test]
    fn everything_comes_back_as_it_was() {
        let folder = Folder::new("back");
        let (profile, copied) = (folder.profile(), folder.copy());
        let seen = std::cell::Cell::new(0);
        let held = lock(&profile).unwrap();
        copy(&profile, &copied, &AtomicBool::new(false), &|it| {
            seen.set(it)
        })
        .unwrap();
        assert_eq!(seen.get(), 1000);
        assert!(!copied.join("engine/Default/Cache").exists());
        // The new version changes, adds and deletes.
        fs::write(profile.join("dash.db"), "ruined").unwrap();
        fs::write(profile.join("dash.db-wal"), "new").unwrap();
        fs::create_dir(profile.join("new")).unwrap();
        fs::write(profile.join("new/file"), "new").unwrap();
        fs::remove_file(profile.join("logs/dash.log")).unwrap();
        fs::write(profile.join("engine/Default/Cache/big"), "another").unwrap();
        bring_back(&copied, &profile).unwrap();
        drop(held);
        for (name, text) in &FILES[..4] {
            assert_eq!(read(profile.join(name)), *text, "{name}");
        }
        assert_eq!(read(profile.join("engine/Default/Cache/big")), "another");
        assert!(!profile.join("dash.db-wal").exists() && !profile.join("new").exists());
        assert!(!profile.join("dash.db.back").exists());
    }

    #[test]
    fn stopping_leaves_no_half_copy() {
        let folder = Folder::new("stop");
        let stopped = copy(
            &folder.profile(),
            &folder.copy(),
            &AtomicBool::new(true),
            &|_| {},
        );
        assert_eq!(stopped, Err(Trouble::Stopped));
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
    }

    #[test]
    fn an_open_dash_is_seen_by_its_lock() {
        let folder = Folder::new("lock");
        let held = lock(&folder.profile()).unwrap();
        assert_eq!(lock(&folder.profile()).unwrap_err(), Trouble::Open);
        drop(held);
        lock(&folder.profile()).unwrap();
    }

    #[test]
    fn links_are_not_followed() {
        let folder = Folder::new("links");
        let other = folder.0.join("other");
        fs::create_dir(&other).unwrap();
        fs::write(other.join("mine.txt"), "mine").unwrap();
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([&folder.profile().join("link"), &other])
            .output()
            .unwrap();
        assert!(made.status.success());
        copy(
            &folder.profile(),
            &folder.copy(),
            &AtomicBool::new(false),
            &|_| {},
        )
        .unwrap();
        assert!(!folder.copy().join("link").exists());
        bring_back(&folder.copy(), &folder.profile()).unwrap();
        assert_eq!(read(other.join("mine.txt")), "mine");
        assert!(folder.profile().join("link").exists());
    }
}
