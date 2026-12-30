//! Replacing a dash that somebody uses: a safe copy first, then the new files, then a first start
//! that is watched. If any of it fails, the earlier version and its data are back.
//!
//! dash's program file is swapped in one step, so there is always a whole one, also after a power
//! cut. Whoever starts the setup again then begins from the start.

use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::atomic::AtomicBool,
    thread,
    time::{Duration, Instant},
};

use update::{
    Version,
    notes::{Journal, Place, Stage, drop_folder},
};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

use crate::{
    FILES, Found, Job, PROGRAM, Result, Trouble, VERSION, Wishes, add_entry, icons_of, install,
    leave_earlier, running, safe, undo_move,
};

/// dash says within two seconds that it is there. A slow PC, or a virus scanner that looks at a
/// new program first, needs longer.
const FIRST_START: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Copying,
    Installing,
    Starting,
}

fn other(error: impl std::fmt::Display) -> Trouble {
    Trouble::Other(error.to_string())
}

fn own_version() -> Result<Version> {
    Version::parse(VERSION).ok_or_else(|| other("this setup has no version"))
}

/// Puts the new version in place of the one that was `found`, or beside the data that a portable
/// dash has left. Tells the phase, and thousandths of it. Without any data this only installs.
pub fn replace(
    found: Option<&Found>,
    wishes: &Wishes,
    job: &Job,
    tell: &dyn Fn(Phase, u32),
) -> Result<Option<String>> {
    if running::is_open(wishes.home(), wishes.data.as_deref()) {
        return Err(Trouble::Open);
    }
    let to = own_version()?;
    let is_older = |it: &Found| {
        let there = it.version.as_deref().and_then(Version::parse);
        there.is_some_and(|there| to < there)
    };
    if found.is_some_and(is_older) {
        return Err(Trouble::Older);
    }
    // Only one move can be remembered at a time.
    if wishes.from.is_some()
        && let Some(earlier) = leave_earlier()
    {
        return Err(Trouble::Held(earlier.join(PROGRAM)));
    }
    let Some(data) = wishes.data.as_deref() else {
        return install_or_undo(found, wishes, job);
    };
    let place = Place::of(data);
    // Until the new files are in place, nobody may open the data and change it.
    let held = safe::lock(data)?;
    let before = place.journal();
    if let Some(it) = before.as_ref().filter(|it| it.stage == Stage::Returning) {
        // The last time ended in the middle of the way back. Its copy is the only good one.
        return_all(wishes.home(), data, &place, it)?;
    }
    // Placed, but nobody has seen it start: the version before is still the one to return to.
    let unproven = before.filter(|it| {
        it.stage == Stage::Placed
            && !place.has_started(&it.to)
            && place.program().join(PROGRAM).is_file()
    });
    let copied = copy_data(&place, data, job.stop, tell).and_then(|()| match unproven {
        Some(_) => Ok(()),
        None => copy_program(&place, found),
    });
    let from = match &unproven {
        Some(it) => it.from,
        None => found.and_then(|it| Version::parse(it.version.as_deref()?)),
    };
    let journal = |stage| Journal { from, to, stage };
    let done = copied.and_then(|()| {
        place
            .write_journal(&journal(Stage::Changing))
            .map_err(other)?;
        tell(Phase::Installing, 0);
        let note = install_or_undo(found, wishes, job)?;
        place
            .write_journal(&journal(Stage::Placed))
            .map_err(other)?;
        place.drop_setup();
        Ok(note)
    });
    if done.is_err() && unproven.is_none() {
        // The files are as before, and the data was only read.
        place.forget();
    }
    drop(held);
    done
}

/// A move that stops in the middle leaves nothing in the new folder.
fn install_or_undo(found: Option<&Found>, wishes: &Wishes, job: &Job) -> Result<Option<String>> {
    let (Some(from), Some(earlier)) = (&wishes.from, found) else {
        return install(wishes, job);
    };
    let icons = icons_of(from);
    install(wishes, job).inspect_err(|trouble| {
        // Files of something else are there, and none of ours yet.
        if !matches!(trouble, Trouble::Taken(_)) {
            // What went wrong first is worth more than this.
            let _ = undo_move(earlier, &wishes.folder, &icons);
        }
    })
}

fn copy_data(
    place: &Place,
    data: &Path,
    stop: &AtomicBool,
    tell: &dyn Fn(Phase, u32),
) -> Result<()> {
    tell(Phase::Copying, 0);
    fs::create_dir_all(place.folder()).map_err(|error| Trouble::of(&error, place.folder()))?;
    safe::copy(data, &place.copy(), stop, &|part| {
        tell(Phase::Copying, part)
    })
}

fn copy_program(place: &Place, found: Option<&Found>) -> Result<()> {
    let to = place.program();
    drop_folder(&to).map_err(other)?;
    let Some(found) = found else { return Ok(()) };
    fs::create_dir_all(&to).map_err(|error| Trouble::of(&error, &to))?;
    for name in FILES {
        let (file, kept) = (found.folder.join(name), to.join(name));
        if file.is_file() {
            fs::copy(&file, &kept).map_err(|error| Trouble::of(&error, &kept))?;
        }
    }
    Ok(())
}

/// Starts the new version and waits until it says that it is there. Then the folder is emptied that
/// it has moved out of. Returns what is left there. If it does not start, the one that was `found`
/// is back.
pub fn first_start(
    found: Option<&Found>,
    wishes: &Wishes,
    tell: &dyn Fn(Phase, u32),
) -> Result<Option<String>> {
    // They lead to the new folder by now, and to the earlier one again if this goes wrong.
    let icons = icons_of(&wishes.folder);
    match watched_start(wishes, tell) {
        Ok(()) => Ok(empty_earlier()),
        Err(trouble) => {
            // Without a way back, everything stays where it is.
            if !matches!(trouble, Trouble::NoWayBack(..))
                && let (Some(_), Some(earlier)) = (&wishes.from, found)
            {
                undo_move(earlier, &wishes.folder, &icons)?;
            }
            Err(trouble)
        }
    }
}

/// What to say if something stays in the folder that dash has moved out of.
pub fn empty_earlier() -> Option<String> {
    leave_earlier().map(|it| {
        format!(
            "dash works in its new folder. Another program holds a file in the earlier one, which \
             goes with the next update:\n{}",
            it.display()
        )
    })
}

fn watched_start(wishes: &Wishes, tell: &dyn Fn(Phase, u32)) -> Result<()> {
    let to = own_version()?;
    let waited = wishes.data.as_deref().and_then(|data| {
        let place = Place::of(data);
        let journal = place.journal()?;
        let waits = journal.stage == Stage::Placed && journal.to == to;
        waits.then_some((data, place, journal))
    });
    let Some((data, place, journal)) = waited else {
        // Nobody's data is in danger.
        return start(&wishes.folder).map(drop).map_err(other);
    };
    tell(Phase::Starting, 0);
    place.forget_start();
    if start(&wishes.folder).is_ok_and(|dash| is_there(dash, &place, &to)) {
        let stage = Stage::Good;
        // If this cannot be written, the copy only stays longer.
        let _ = place.write_journal(&Journal { stage, ..journal });
        let _ = drop_folder(&place.program());
        return Ok(());
    }
    let is_back = place.program().join(PROGRAM).is_file();
    let _held = wait_for_lock(data)?;
    return_all(wishes.home(), data, &place, &journal)?;
    Err(Trouble::DidNotStart { is_back })
}

fn is_there(mut dash: Child, place: &Place, version: &Version) -> bool {
    let end = Instant::now() + FIRST_START;
    loop {
        if place.has_started(version) {
            return true;
        }
        if !matches!(dash.try_wait(), Ok(None)) {
            // It may have managed at the last moment.
            return place.has_started(version);
        }
        if Instant::now() > end {
            // The one that was started here, by its handle, after two minutes without an answer.
            let _ = dash.kill();
            let _ = dash.wait();
            return false;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// The data first and the program last: as long as this is not finished, no dash that works has
/// changed the data.
fn return_all(folder: &Path, data: &Path, place: &Place, journal: &Journal) -> Result<()> {
    let note = |stage| {
        let journal = journal.clone();
        place.write_journal(&Journal { stage, ..journal })
    };
    let restore = || -> std::io::Result<()> {
        note(Stage::Returning)?;
        safe::bring_back(&place.copy(), data)?;
        if place.program().join(PROGRAM).is_file() {
            let others = FILES.into_iter().filter(|it| *it != PROGRAM);
            for name in others.chain([PROGRAM]) {
                put_back(&place.program().join(name), &folder.join(name))?;
            }
            if let Some(from) = journal.from {
                // The list of apps is not worth stopping for.
                let _ = add_entry(folder, None, &from.to_string());
            }
        }
        note(Stage::Back)
    };
    if let Err(error) = restore() {
        // Both copies stay where they are.
        return Err(Trouble::NoWayBack(place.folder().into(), error.to_string()));
    }
    let _ = place.drop_copy();
    place.drop_setup();
    Ok(())
}

fn wait_for_lock(data: &Path) -> Result<File> {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        match safe::lock(data) {
            Err(_) if Instant::now() < end => thread::sleep(Duration::from_millis(200)),
            done => return done,
        }
    }
}

/// One file of the earlier version, or none if it had none.
fn put_back(kept: &Path, file: &Path) -> std::io::Result<()> {
    if !kept.is_file() {
        return match fs::remove_file(file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }
    let mut name = file.as_os_str().to_owned();
    name.push(".new");
    let beside = PathBuf::from(name);
    fs::copy(kept, &beside)?;
    let written = fs::OpenOptions::new().write(true).open(&beside)?;
    written.sync_all()?;
    drop(written);
    fs::rename(&beside, file)
}

pub fn start(folder: &Path) -> std::io::Result<Child> {
    crate::guard::stay_out(folder);
    let dash = Command::new(folder.join(PROGRAM))
        .current_dir(folder)
        .spawn()?;
    // SAFETY: Only a number. dash may come to the front, because the user has asked for it.
    let _ = unsafe { AllowSetForegroundWindow(dash.id()) };
    Ok(dash)
}
