//! `bench trust`: what dash promises about private windows and settings also holds when nothing
//! is open, when dash ends in the middle, and when the engine has nothing to say.

use std::{
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, ensure};
use windows::{
    Win32::{
        Foundation::{
            CompareObjectHandles, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE,
            HANDLE_FLAG_INHERIT, SetHandleInformation,
        },
        System::Threading::{CreateEventW, GetCurrentProcess, OpenProcess, PROCESS_DUP_HANDLE},
    },
    core::Owned,
};

use crate::{
    Profile,
    choices::Test,
    downloads::end_and_keep,
    hand::Hand,
    leave::{Checks, print},
    place::windows_of,
    private::holds,
    processes::{self, Group},
    speed::server::{Habits, Site},
};

const LIMIT: Duration = Duration::from_secs(20);
/// The first tab of the first private window is blank.
const PRIVATE: u64 = (1 << 40) + 2;
const PRIVACY: u32 = 7;
const MEMORY: u32 = 4;

pub fn run(port: u16) -> Result<()> {
    crate::KEYBOARD.store(true, std::sync::atomic::Ordering::Relaxed);
    type Part = fn(u16) -> Result<Checks>;
    let parts: [(&'static str, Part); 20] = [
        ("closed", |port| downloads(port, End::Closed)),
        ("quit", |port| downloads(port, End::Quit)),
        ("crashed", |port| downloads(port, End::Crash)),
        ("power", |port| downloads(port, End::Power)),
        ("passwords", passwords),
        ("offers", offers),
        ("forms", forms),
        ("look", look),
        ("folder", folder),
        ("deleting", deleting),
        ("blocker", blocker),
        ("refused", refused),
        ("measuring", measuring),
        ("asleep", measuring_asleep),
        ("private-settings", private_settings),
        ("camera", camera),
        ("framed", framed),
        ("graphics", graphics),
        ("graphics-asks", graphics_asks),
        ("graphics-fails", graphics_fails),
    ];
    let only = std::env::var("DASH_TRUST").ok();
    let mut checks = Checks::new();
    let wanted: Vec<_> = parts
        .iter()
        .filter(|(name, _)| only.as_ref().is_none_or(|only| only == name))
        .collect();
    ensure!(!wanted.is_empty(), "there is no such part");
    thread::scope(|scope| {
        for some in wanted.chunks(4) {
            let running: Vec<_> = some
                .iter()
                .map(|(name, part)| (*name, scope.spawn(move || part(port))))
                .collect();
            for (name, part) in running {
                match part.join().map_err(|_| anyhow!("a test panicked"))? {
                    Ok(some) => checks.extend(some),
                    Err(error) => checks.push((name, format!("{error:#}"), "an end")),
                }
            }
        }
        anyhow::Ok(())
    })?;
    print(checks)
}

// The graphics card

const CARD: &str = "Use the graphics card for websites";

fn drawn(test: &mut Test, tab: usize) -> Result<&'static str> {
    let start = format!("title {tab} drawn by ");
    let line = test.wait(&start)?;
    let slow = ["Basic Render", "WARP", "SwiftShader"];
    let none = line.ends_with("none");
    Ok(match slow.iter().any(|name| line.contains(name)) || none {
        true => "the processor",
        false => "the graphics card",
    })
}

fn card(test: &mut Test) -> Result<String> {
    // Settings measure when they are opened.
    test.log.quiet(&test.dash, 2500);
    test.tell("graphics")?;
    test.wait("card ")
}

fn press_restart(test: &mut Test, hand: &mut Hand) -> Result<Hand> {
    hand.press("Restart now")?;
    let line = test.wait("again ")?;
    test.wait("window")?;
    test.log.quiet(&test.dash, 1500);
    // The hand of the last one would press nothing.
    test.dash.hand = None;
    Hand::new(line.rsplit(' ').next().unwrap_or_default().parse()?)
}

/// Opens the section and turns the wheel over it until its end is there.
fn to_graphics(test: &mut Test, hand: &Hand) -> Result<()> {
    test.run(&["settings", &format!("section {MEMORY}")])?;
    let (x, y) = hand.find("Memory limit")?.middle();
    for _ in 0..12 {
        hand.wheel(x, y, -120)?;
    }
    test.log.quiet(&test.dash, 700);
    Ok(())
}

/// Whether that process has what this one has under the same number.
fn has_the_same(process: u32, mine: HANDLE) -> Result<bool> {
    // SAFETY: Only copies a handle to this process, where it is owned at once.
    unsafe {
        let other = Owned::new(OpenProcess(PROCESS_DUP_HANDLE, false, process)?);
        let mut copy = HANDLE::default();
        let own = GetCurrentProcess();
        let there = DuplicateHandle(
            *other,
            mine,
            own,
            &mut copy,
            0,
            false,
            DUPLICATE_SAME_ACCESS,
        );
        if there.is_err() {
            return Ok(false);
        }
        let copy = Owned::new(copy);
        Ok(CompareObjectHandles(*copy, mine).as_bool())
    }
}

/// It counts after a restart, which brings all tabs back and loses no other option.
fn graphics(port: u16) -> Result<Checks> {
    let home = Profile::new()?;
    // Something that a library left open, and that every program started from there gets.
    // SAFETY: An event without a name, owned at once.
    let stray = unsafe { Owned::new(CreateEventW(None, false, false, None)?) };
    // SAFETY: The handle is open.
    unsafe { SetHandleInformation(*stray, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT)? };
    let mut checks = Checks::new();
    let folder = home.0.join("downloads").display().to_string();
    let more = ["--fake-devices", "--downloads", &folder];
    let mut test = Test::start_with(port, &home.0, &more)?;
    // Whatever goes wrong: nothing that comes after a restart stays open.
    let group = Group::of(&test.dash.running.child)?;
    let mut hand = Hand::new(test.dash.running.id())?;
    // Otherwise only pinned tabs would come back.
    test.run(&["companion off", "start-new-tab on"])?;
    test.tell("open HERE/article")?;
    test.wait("title 2 ")?;
    test.tell("open HERE/drawn")?;
    checks.push((
        "at first drawn by",
        drawn(&mut test, 3)?.into(),
        "the graphics card",
    ));
    let before = processes::engine_options(test.dash.running.id())?;
    to_graphics(&mut test, &hand)?;
    checks.push(("at first", card(&mut test)?, "card true true used"));
    hand.press(CARD)?;
    checks.push(("turned off", card(&mut test)?, "card false true used"));

    let had = has_the_same(hand.process(), *stray)?;
    let mut hand = press_restart(&mut test, &mut hand)?;
    checks.push(("the first one has a stray handle", had.to_string(), "true"));
    let has = has_the_same(hand.process(), *stray)?;
    checks.push(("the next one does not get it", has.to_string(), "false"));
    let back = hand.look("tab:Article")?.is_some() && hand.look("tab:drawn")?.is_some();
    checks.push(("all pages are back", back.to_string(), "true"));
    test.tell("open HERE/drawn")?;
    let title = test
        .log
        .wait_until(&test.dash, "a drawing", LIMIT, |line| {
            line.contains(" drawn by ")
        })?;
    println!("  after the restart: {title}");
    let software = title.contains("Basic Render") || title.contains("SwiftShader");
    checks.push(("then the processor draws", software.to_string(), "true"));
    to_graphics(&mut test, &hand)?;
    checks.push((
        "after a restart",
        card(&mut test)?,
        "card false false not used",
    ));
    let after = processes::engine_options(hand.process())?;
    let lost: Vec<_> = before.iter().filter(|it| !after.contains(it)).collect();
    let new: Vec<_> = after.iter().filter(|it| !before.contains(it)).collect();
    println!("  {} options, of them {before:?}", before.len());
    checks.push(("options that are lost", format!("{lost:?}"), "[]"));
    checks.push((
        "options that are new",
        format!("{new:?}"),
        "[\"disable-gpu\"]",
    ));
    let fake = after.iter().any(|it| it.starts_with("use-fake-device"));
    checks.push(("the camera for tests is there", fake.to_string(), "true"));

    hand.press(CARD)?;
    let mut hand = press_restart(&mut test, &mut hand)?;
    // The engine starts with the first page.
    test.tell("open HERE/drawn")?;
    test.wait("title ")?;
    to_graphics(&mut test, &hand)?;
    checks.push(("turned on again", card(&mut test)?, "card true true used"));
    let back = processes::engine_options(hand.process())?;
    checks.push(("as at the start", (back == before).to_string(), "true"));

    test.run(&["graphics-card off"])?;
    let running = processes::tree(hand.process())?;
    test.tell("quit")?;
    let end = Instant::now() + Duration::from_secs(15);
    let mut left = running.clone();
    while !left.is_empty() && Instant::now() < end {
        test.log.quiet(&test.dash, 250);
        left = processes::still_running(&running)?
            .into_iter()
            .map(|pid| (pid, 0))
            .collect();
    }
    checks.push((
        "it ends by itself, after two restarts",
        left.len().to_string(),
        "0",
    ));
    group.stop()?;
    let mut test = Test::start_with(port, &home.0, &more)?;
    hand = Hand::new(test.dash.running.id())?;
    test.tell("open HERE/drawn")?;
    test.wait("title ")?;
    to_graphics(&mut test, &hand)?;
    checks.push((
        "the choice survives",
        card(&mut test)?,
        "card false false not used",
    ));
    let old = hand.look("tab:Article")?.is_some();
    checks.push(("a normal start does as chosen", old.to_string(), "false"));
    test.end(&home.0)?;
    Ok(checks)
}

/// Before a restart, dash says what it interrupts. Staying changes nothing.
fn graphics_asks(port: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let folder = home.0.join("downloads").display().to_string();
    let more = ["--fake-devices", "--downloads", &folder];
    let mut test = Test::start_with(port, &home.0, &more)?;
    let group = Group::of(&test.dash.running.child)?;
    let mut hand = Hand::new(test.dash.running.id())?;
    test.run(&["companion off", "graphics-card off"])?;
    let asked = |test: &mut Test, hand: &mut Hand| -> Result<String> {
        to_graphics(test, hand)?;
        hand.press("Restart now")?;
        test.log.quiet(&test.dash, 1500);
        test.tell("notice")?;
        let said = test.wait("notice ")?;
        hand.press("Cancel")?;
        test.log.quiet(&test.dash, 500);
        Ok(said)
    };
    test.tell("open HERE/video-call")?;
    allow(&mut test, &mut hand)?;
    test.log.quiet(&test.dash, 1000);
    let said = asked(&mut test, &mut hand)?;
    println!("  {said}");
    let call = said.contains("The call or recording in") && said.contains("would end");
    checks.push(("a call", call.to_string(), "true"));
    test.tell("close 2")?;
    test.log.quiet(&test.dash, 800);

    let site = Site::start(Habits {
        size: 64 << 20,
        each: Some(1 << 20),
        ..Habits::default()
    });
    test.tell(&format!("open {}", site.url()))?;
    test.log
        .wait_until(&test.dash, "a download", LIMIT, |line| {
            line.starts_with("file ") && line.contains("unning")
        })?;
    let said = asked(&mut test, &mut hand)?;
    println!("  {said}");
    checks.push((
        "a download",
        said.contains("would pause and go on").to_string(),
        "true",
    ));
    test.tell("private-window")?;
    test.wait("private window")?;
    test.log.quiet(&test.dash, 800);
    to_graphics(&mut test, &hand)?;
    hand.press("Restart now")?;
    test.log.quiet(&test.dash, 800);
    let first = hand.look("Close your private windows first")?.is_some();
    checks.push(("a private window", first.to_string(), "true"));
    let runs = test.dash.running.child.try_wait()?.is_none();
    checks.push(("dash is still open", runs.to_string(), "true"));
    group.stop()?;
    Ok(checks)
}

/// The process that draws pages fails again and again.
fn graphics_fails(port: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let mut test = Test::start(port, &home.0, &["untouched"])?;
    let mut hand = Hand::new(test.dash.running.id())?;
    test.run(&["companion off"])?;
    let fail = |test: &mut Test| -> Result<String> {
        let noticed = |test: &Test| {
            let log = test.dash.full_log();
            log.matches("the graphics process of the engine failed")
                .count()
        };
        let before = noticed(test);
        let end = Instant::now() + Duration::from_secs(30);
        // On a busy PC the process of the last failure is not back yet, and nothing fails.
        while noticed(test) == before {
            ensure!(Instant::now() < end, "dash does not notice the failure");
            test.tell("test-fail graphics")?;
            test.log.quiet(&test.dash, 2500);
        }
        test.tell("notice")?;
        test.wait("notice")
    };
    let quiet = [fail(&mut test)?, fail(&mut test)?];
    println!("  {quiet:?}");
    let said = fail(&mut test)?;
    println!("  {said}");
    checks.push((
        "twice",
        quiet[1].contains("graphics card").to_string(),
        "false",
    ));
    checks.push((
        "three times",
        said.contains("graphics card").to_string(),
        "true",
    ));
    hand.press("Show the setting")?;
    checks.push((
        "nothing changed",
        card(&mut test)?[..14].into(),
        "card true true",
    ));
    checks.push((
        "it is on screen",
        hand.look(CARD)?.is_some().to_string(),
        "true",
    ));
    // The settings have no page that could fail.
    test.tell("select 1")?;
    test.log.quiet(&test.dash, 1000);
    let again = [
        fail(&mut test)?,
        fail(&mut test)?,
        fail(&mut test)?,
        fail(&mut test)?,
    ];
    let again = again.iter().any(|said| said.contains("graphics card"));
    checks.push(("said again", again.to_string(), "false"));
    test.end(&home.0)?;
    Ok(checks)
}

// Private downloads

#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    /// Only the private window. dash goes on.
    Closed,
    Quit,
    Crash,
    /// dash and the engine end in the same moment.
    Power,
}

/// Everything in the folder for downloads, with the folders in it.
fn files(folder: &Path) -> Result<String> {
    let mut names = Vec::new();
    for file in fs::read_dir(folder)? {
        let file = file?;
        names.push(file.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(match names.is_empty() {
        true => "nothing".into(),
        false => names.join(", "),
    })
}

fn any_file_with(folder: &Path, mark: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if fs::read(&path).is_ok_and(|content| holds(&content, mark)) {
                found.push(path.display().to_string());
            }
        }
    }
    found
}

/// One file that dash fetches itself, one that the engine fetches, and one that is complete.
fn downloads(port: u16, end: End) -> Result<Checks> {
    let home = Profile::new()?;
    let site = Site::start(Habits {
        size: 64 << 20,
        each: Some(1 << 20),
        ..Habits::default()
    });
    let mark = format!("secret{}{port}", end as u8);
    let folder = home.0.join("downloads");
    let mut test = Test::start(port, &home.0, &["untouched"])?;
    let mut hand = Hand::new(test.dash.running.id())?;
    // Something of the user's that only looks like a part.
    fs::write(folder.join("mine.unfinished"), "mine")?;
    test.tell("private-window")?;
    test.wait("private window")?;
    test.tell(&format!("private open HERE/get/{mark}done"))?;
    let done = |line: &str| line.starts_with("file ") && line.contains(" done ");
    let limit = Duration::from_secs(30);
    test.log
        .wait_until(&test.dash, "a whole file", limit, done)?;
    // This one has no site that could give pieces, so the engine keeps it.
    test.tell("private open HERE/slow")?;
    test.log.quiet(&test.dash, 500);
    test.tell(&format!("private open {}", site.url()))?;
    test.log.quiet(&test.dash, 5000);
    let before = files(&folder)?;
    println!("  meanwhile: {before}");
    ensure!(
        before.contains("slow") && before.contains("file.bin."),
        "both should run: {before}"
    );
    let group = Group::of(&test.dash.running.child)?;
    let mut checks = Checks::new();
    match end {
        End::Closed | End::Quit => {
            match end {
                End::Quit => test.tell("quit")?,
                _ => test.tell("private quit")?,
            }
            test.log.quiet(&test.dash, 1500);
            let start = Instant::now();
            hand.press("Close anyway")?;
            if end == End::Quit {
                test.dash.ended_within(LIMIT)?;
            } else {
                test.log.quiet(&test.dash, 3500);
            }
            println!("  closed after {:?}", start.elapsed());
        }
        End::Crash => test.dash.running.child.kill()?,
        End::Power => group.stop()?,
    }
    let whole = format!("mine.unfinished, {mark}done.bin");
    if matches!(end, End::Closed | End::Quit) {
        let left = files(&folder)?;
        let name = match end {
            End::Closed => "left by a closed private window",
            _ => "left by a private window when dash quits",
        };
        checks.push((name, (left == whole).to_string(), "true"));
        println!("  left: {left}");
    }
    if end == End::Closed {
        let sent = site.sent.load(std::sync::atomic::Ordering::SeqCst);
        test.log.quiet(&test.dash, 1500);
        let later = site.sent.load(std::sync::atomic::Ordering::SeqCst);
        checks.push(("bytes still coming", (later - sent).to_string(), "0"));
        test.tell("quit")?;
        test.dash.ended_within(LIMIT)?;
    }
    let data = home.0.join("data");
    end_and_keep(test.dash, &home.0)?;
    let port_mark = site.port.to_string();
    let site_mark = format!("127.0.0.1:{port_mark}");
    let mut told = any_file_with(&data, &mark);
    told.extend(any_file_with(&data, &site_mark));
    checks.push(("its name or site is written", told.join(", "), ""));

    let mut test = Test::start(port, &home.0, &[])?;
    test.log.quiet(&test.dash, 4000);
    let left = files(&folder)?;
    println!("  after the next start: {left}");
    let name = match end {
        End::Closed => "after closing and a new start",
        End::Quit => "after quitting and a new start",
        End::Crash => "after a crash and a new start",
        End::Power => "after a power cut and a new start",
    };
    checks.push((name, (left == whole).to_string(), "true"));
    test.end(&home.0)?;
    let notes = files(&data.join("downloads")).unwrap_or("nothing".into());
    checks.push(("notes about them", notes, "nothing"));
    Ok(checks)
}

// Settings

/// How a setting is changed while no page could tell the engine.
#[derive(Clone, Copy, PartialEq, Eq)]
enum When {
    NoPage,
    Asleep,
}

/// A dash on its settings, with the hand that changes them. The first page has prepared the
/// engine, and is gone or asleep.
fn settings(port: u16, home: &Path, when: When, section: u32) -> Result<(Test, Hand)> {
    let mut test = Test::start(port, home, &["untouched"])?;
    let hand = Hand::new(test.dash.running.id())?;
    test.run(&["companion off", "settings", &format!("section {section}")])?;
    leave_page(&mut test, 1, when)?;
    Ok((test, hand))
}

fn leave_page(test: &mut Test, tab: usize, when: When) -> Result<()> {
    match when {
        When::NoPage => {
            test.tell(&format!("close {tab}"))?;
            // Until the engine has ended its processes, too.
            test.log.quiet(&test.dash, 3500);
        }
        When::Asleep => {
            test.tell(&format!("sleep {tab}"))?;
            test.wait(&format!("slept {tab}"))?;
        }
    }
    Ok(())
}

/// What the engine itself has written down. It does so when it ends.
fn engine_says(home: &Path, names: &[&str]) -> Result<String> {
    let file = home.join("data/engine/EBWebView/Default/Preferences");
    let text = fs::read_to_string(file).context("the engine has no settings")?;
    let mut found: &serde_json::Value = &serde_json::from_str(&text)?;
    for name in names {
        found = &found[name];
    }
    Ok(found.to_string())
}

const PASSWORDS: [&str; 1] = ["credentials_enable_service"];
const SAVE: &str = "Offer to save new passwords";

fn passwords(port: u16) -> Result<Checks> {
    let mut checks = Checks::new();
    for (when, off, on) in [
        (
            When::NoPage,
            "passwords turned off without a page",
            "passwords turned on without a page",
        ),
        (
            When::Asleep,
            "passwords turned off while all sleep",
            "passwords turned on while all sleep",
        ),
    ] {
        let home = Profile::new()?;
        // On, with a page that can tell the engine.
        let mut test = Test::start(port, &home.0, &["untouched"])?;
        let mut hand = Hand::new(test.dash.running.id())?;
        test.run(&["companion off", "settings", &format!("section {PRIVACY}")])?;
        hand.press(SAVE)?;
        test.log.quiet(&test.dash, 500);
        leave_page(&mut test, 1, when)?;
        hand.press(SAVE)?;
        test.log.quiet(&test.dash, 500);
        test.tell("open HERE/login")?;
        test.wait("loaded 3")?;
        test.end(&home.0)?;
        checks.push((off, engine_says(&home.0, &PASSWORDS)?, "false"));

        // Another profile, or the tabs of the first one would come back.
        let home = Profile::new()?;
        let (mut test, mut hand) = settings(port, &home.0, when, PRIVACY)?;
        hand.press(SAVE)?;
        test.log.quiet(&test.dash, 500);
        test.tell("open HERE/login")?;
        test.log.quiet(&test.dash, 2500);
        test.end(&home.0)?;
        checks.push((on, engine_says(&home.0, &PASSWORDS)?, "true"));
    }
    // Saving is on, and dash starts again without a page.
    let home = Profile::new()?;
    let mut test = Test::start(port, &home.0, &["untouched"])?;
    let mut hand = Hand::new(test.dash.running.id())?;
    test.run(&["companion off", "settings", &format!("section {PRIVACY}")])?;
    hand.press(SAVE)?;
    test.log.quiet(&test.dash, 500);
    leave_page(&mut test, 1, When::NoPage)?;
    test.end(&home.0)?;
    let on = engine_says(&home.0, &PASSWORDS)?;
    checks.push(("passwords were on", on, "true"));
    let mut test = Test::start(port, &home.0, &[])?;
    let mut hand = Hand::new(test.dash.running.id())?;
    test.run(&["settings", &format!("section {PRIVACY}")])?;
    hand.press(SAVE)?;
    test.log.quiet(&test.dash, 500);
    test.tell("open HERE/login")?;
    test.log.quiet(&test.dash, 2500);
    test.end(&home.0)?;
    let off = "passwords turned off after a restart, before any page";
    checks.push((off, engine_says(&home.0, &PASSWORDS)?, "false"));
    Ok(checks)
}

/// What dash did between two looks at the switch for passwords.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Away {
    /// A page stays open.
    Never,
    /// No page, but the engine still runs.
    Shortly,
    /// No page, until the engine has ended.
    Long,
    /// No page, except one in a private window.
    Private,
    Asleep,
}

/// Signs in on the first page after the change. The engine shows its question in a window of
/// its own.
fn is_asked(port: u16, away: Away, on: bool) -> Result<bool> {
    let home = Profile::new()?;
    let mut test = Test::start(port, &home.0, &["untouched"])?;
    let mut hand = Hand::new(test.dash.running.id())?;
    test.run(&["companion off", "settings", &format!("section {PRIVACY}")])?;
    if !on {
        hand.press(SAVE)?;
        test.log.quiet(&test.dash, 500);
    }
    let normal = hand.main()?;
    if away == Away::Private {
        test.tell("private-window")?;
        test.wait("private window")?;
        test.tell("private open HERE/article")?;
        test.log.quiet(&test.dash, 1500);
    }
    match away {
        Away::Never => {}
        Away::Long => leave_page(&mut test, 1, When::NoPage)?,
        Away::Asleep => leave_page(&mut test, 1, When::Asleep)?,
        Away::Shortly | Away::Private => {
            test.tell("close 1")?;
            test.log.quiet(&test.dash, 300);
        }
    }
    // A private window lies above it.
    hand.raise(normal)?;
    hand.press(SAVE)?;
    test.log.quiet(&test.dash, 300);
    test.tell("open HERE/sign-in")?;
    test.wait("title 3 sign in")?;
    test.log.quiet(&test.dash, 500);
    let windows = |test: &Test| -> Result<usize> {
        let root = test.dash.running.id();
        let engine = processes::tree(root)?.into_iter().map(|(pid, _)| pid);
        let engine: Vec<_> = engine.filter(|&pid| pid != root).collect();
        Ok(windows_of(&engine).len())
    };
    let before = windows(&test)?;
    test.tell("type someone")?;
    test.wait("title 3 name")?;
    test.tell("type made-up-word-71")?;
    test.wait("title 3 inside")?;
    test.log.quiet(&test.dash, 2000);
    let after = windows(&test)?;
    let group = Group::of(&test.dash.running.child)?;
    group.stop()?;
    Ok(after > before)
}

/// Whether the engine really offers to save a password, not only what it has written down.
fn offers(port: u16) -> Result<Checks> {
    let mut checks = Checks::new();
    let cases = [
        ("on, a page is open: it asks", Away::Never, true, "true"),
        ("off, a page is open", Away::Never, false, "false"),
        (
            "off, the last page just closed",
            Away::Shortly,
            false,
            "false",
        ),
        ("off, the engine has ended", Away::Long, false, "false"),
        ("off, only a private page", Away::Private, false, "false"),
        ("off, all asleep", Away::Asleep, false, "false"),
        ("on, the last page just closed", Away::Shortly, true, "true"),
        ("on, the engine has ended", Away::Long, true, "true"),
        ("on, only a private page", Away::Private, true, "true"),
    ];
    for some in cases.chunks(3) {
        thread::scope(|scope| {
            let running = some.iter().map(|&(what, away, on, wanted)| {
                (what, wanted, scope.spawn(move || is_asked(port, away, on)))
            });
            for (what, wanted, it) in running.collect::<Vec<_>>() {
                let asked = it.join().map_err(|_| anyhow!("a test panicked"))?;
                checks.push((what, asked?.to_string(), wanted));
            }
            anyhow::Ok(())
        })?;
    }
    Ok(checks)
}

const FORMS: [&str; 2] = ["autofill", "profile_enabled"];

fn forms(port: u16) -> Result<Checks> {
    const SWITCH: &str = "Remember what you enter in forms";
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let (mut test, mut hand) = settings(port, &home.0, When::NoPage, PRIVACY)?;
    hand.press(SWITCH)?;
    test.log.quiet(&test.dash, 500);
    test.tell("open HERE/login")?;
    test.wait("loaded 3")?;
    test.run(&["close 3"])?;
    test.end(&home.0)?;
    checks.push((
        "forms turned on without a page",
        engine_says(&home.0, &FORMS)?,
        "true",
    ));
    // Turned off, and dash ends before any page opens.
    let mut test = Test::start(port, &home.0, &[])?;
    let mut hand = Hand::new(test.dash.running.id())?;
    test.run(&[&format!("section {PRIVACY}")])?;
    hand.press(SWITCH)?;
    test.log.quiet(&test.dash, 500);
    test.end(&home.0)?;
    let test = Test::start(port, &home.0, &["login"])?;
    test.end(&home.0)?;
    checks.push((
        "forms turned off before a restart",
        engine_says(&home.0, &FORMS)?,
        "false",
    ));
    Ok(checks)
}

/// Opens a page and waits for a title that starts like this.
fn title(test: &mut Test, tab: u64, page: &str, start: &str) -> Result<String> {
    test.tell(&format!("open HERE/{page}"))?;
    let line = test.wait(&format!("title {tab} {start}"))?;
    let words: Vec<_> = line.splitn(3, ' ').collect();
    Ok(words.last().copied().unwrap_or_default().to_owned())
}

fn look(port: u16) -> Result<Checks> {
    let mut checks = Checks::new();
    let home = Profile::new()?;
    let (mut test, mut hand) = settings(port, &home.0, When::NoPage, 0)?;
    let mut press = |test: &mut Test, name: &str| -> Result<()> {
        hand.press(name)?;
        test.log.quiet(&test.dash, 400);
        Ok(())
    };
    press(&mut test, "Light or dark: Dark")?;
    let seen = title(&mut test, 3, "look", "look ")?;
    checks.push(("dark without a page", seen, "look dark"));
    // Nothing is changed now, but the engine has ended in between and must be told again.
    test.run(&["settings"])?;
    leave_page(&mut test, 3, When::NoPage)?;
    let seen = title(&mut test, 4, "look", "look ")?;
    checks.push(("still dark after the last page", seen, "look dark"));
    test.run(&["settings"])?;
    leave_page(&mut test, 4, When::Asleep)?;
    press(&mut test, "Light or dark: Light")?;
    let seen = title(&mut test, 5, "look", "look ")?;
    checks.push(("light while all sleep", seen, "look light"));
    test.end(&home.0)?;
    Ok(checks)
}

fn folder(port: u16) -> Result<Checks> {
    let mut checks = Checks::new();
    let home = Profile::new()?;
    for (when, name) in [
        (When::NoPage, "folder without a page"),
        (When::Asleep, "folder while all sleep"),
    ] {
        let home = home.0.join(if when == When::NoPage { "a" } else { "b" });
        fs::create_dir_all(&home)?;
        let (mut test, _hand) = settings(port, &home, when, 5)?;
        let other = home.join("other");
        fs::create_dir_all(&other)?;
        // The window for choosing one belongs to Windows, so a test cannot use it.
        test.run(&[&format!("download-folder {}", other.display())])?;
        test.log.quiet(&test.dash, 500);
        test.tell("open HERE/get/chosen")?;
        test.wait("file 1 done")?;
        checks.push((name, files(&other)?, "chosen.bin"));
        test.end(&home)?;
    }
    Ok(checks)
}

fn deleting(port: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let mut test = Test::start(port, &home.0, &["memory"])?;
    test.run(&["settings", &format!("section {PRIVACY}")])?;
    leave_page(&mut test, 1, When::NoPage)?;
    test.tell("delete-data sites")?;
    let told = test
        .log
        .wait_long(&test.dash, "deleted Sites", 8)
        .unwrap_or("never".into());
    checks.push(("deleting without a page", told, "deleted Sites true"));
    let seen = title(&mut test, 3, "memory", "known")?;
    checks.push(("cookies after that", seen, "known false false"));
    test.run(&["settings"])?;
    leave_page(&mut test, 3, When::NoPage)?;
    // At once: the page has to wait until they are gone.
    test.tell("delete-data sites")?;
    let seen = title(&mut test, 4, "memory", "known")?;
    checks.push(("a page right behind it", seen, "known false false"));
    test.end(&home.0)?;
    Ok(checks)
}

fn blocker(port: u16) -> Result<Checks> {
    let zip = std::env::var("DASH_TEST_BLOCKER").context("set DASH_TEST_BLOCKER to the file")?;
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let mut test = Test::start(port, &home.0, &["untouched"])?;
    test.tell(&format!("blocker-file {zip}"))?;
    test.wait("blocking")?;
    test.tell("block off")?;
    test.wait("blocking Off")?;
    test.run(&["settings", "section 6"])?;
    leave_page(&mut test, 1, When::NoPage)?;
    test.tell("block on")?;
    let seen = title(&mut test, 3, "ads", "ads")?;
    checks.push(("blocking on without a page", seen, "ads 0, tracker 0"));
    test.run(&["settings"])?;
    leave_page(&mut test, 3, When::NoPage)?;
    test.tell("block off")?;
    let seen = title(&mut test, 4, "ads", "ads")?;
    checks.push(("blocking off without a page", seen, "ads 2, tracker 1"));
    test.end(&home.0)?;
    Ok(checks)
}

/// The engine cannot be made to refuse, so dash is told that it did.
fn refused(port: u16) -> Result<Checks> {
    const WORDS: &str = "Not in force";
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let mut test = Test::start(port, &home.0, &["untouched"])?;
    let hand = Hand::new(test.dash.running.id())?;
    test.run(&["companion off", "settings", &format!("section {PRIVACY}")])?;
    let there = |hand: &Hand| anyhow::Ok(hand.look(WORDS)?.is_some().to_string());
    checks.push(("a setting that is in force", there(&hand)?, "false"));
    test.run(&["test-refused passwords"])?;
    checks.push(("a setting that was refused", there(&hand)?, "true"));
    test.run(&["test-refused none"])?;
    checks.push(("and taken after all", there(&hand)?, "false"));
    test.end(&home.0)?;
    Ok(checks)
}

/// Settings are made in a normal window, and hold for the first page of a private one.
fn private_settings(port: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let (mut test, mut hand) = settings(port, &home.0, When::NoPage, 0)?;
    test.tell("private-window")?;
    test.wait("private window")?;
    let other = home.0.join("other");
    fs::create_dir_all(&other)?;
    test.run(&[&format!("download-folder {}", other.display())])?;
    // The private window lies above the normal one.
    test.tell("theme dark")?;
    test.log.quiet(&test.dash, 400);
    test.tell("private open HERE/look")?;
    let seen = test.wait(&format!("title {PRIVATE} look "))?;
    let seen = seen.rsplit(' ').next().unwrap_or_default().to_owned();
    checks.push(("first private page", seen, "dark"));
    test.log.quiet(&test.dash, 1500);
    println!("  later: {}", test.log.title(PRIVATE as usize));
    test.tell("private open HERE/get/chosen")?;
    let done = |line: &str| line.starts_with("file ") && line.contains(" done ");
    test.log.wait_until(&test.dash, "a file", LIMIT, done)?;
    checks.push(("first private download", files(&other)?, "chosen.bin"));
    test.tell("private quit")?;
    test.log.quiet(&test.dash, 1500);
    hand.press("Privacy")?;
    test.end(&home.0)?;
    Ok(checks)
}

// Camera and microphone

/// The engine asks for both in one question, or for one after the other.
fn allow(test: &mut Test, hand: &mut Hand) -> Result<()> {
    const YES: &str = "button:Allow once";
    hand.press(YES)?;
    test.log.quiet(&test.dash, 1200);
    if hand.look(YES)?.is_some() {
        hand.press(YES)?;
    }
    Ok(())
}

/// A call page in the background, with the memory limit reached.
fn camera(port: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let folder = home.0.join("downloads").display().to_string();
    let more = ["--fake-devices", "--downloads", &folder];
    let mut test = Test::start_with(port, &home.0, &more)?;
    let mut hand = Hand::new(test.dash.running.id())?;
    test.tell("open HERE/video-call")?;
    allow(&mut test, &mut hand)?;
    let goes_on = |line: &String| line == "title 2 call goes on";
    let end = Instant::now() + LIMIT;
    while !test.log.0.iter().any(goes_on) {
        ensure!(Instant::now() < end, "the call did not start");
        test.log.quiet(&test.dash, 200);
    }
    let tab = |hand: &Hand| {
        let tab = hand.look("tab:call")?.or(hand.look("tab:pressed")?);
        anyhow::Ok(tab.map_or("no such tab".into(), |tab| tab.name))
    };
    checks.push((
        "the tab says",
        tab(&hand)?,
        "call goes on, uses your camera and microphone",
    ));
    test.tell("open HERE/article")?;
    test.wait("loaded 3")?;
    checks.push((
        "and in the background",
        tab(&hand)?,
        "call goes on, uses your camera and microphone",
    ));
    test.tell("memory-limit 64")?;
    test.log.quiet(&test.dash, 14_000);
    // Long enough for several looks at what it uses.
    checks.push(("with the limit reached", test.log.depth(2), "awake"));
    checks.push((
        "it still says",
        tab(&hand)?,
        "call goes on, uses your camera and microphone",
    ));
    let mut press = |key: &str, wanted: &str| -> Result<String> {
        test.tell("select 2")?;
        test.log.quiet(&test.dash, 400);
        let start = test.log.0.len();
        test.tell("focus-page")?;
        test.tell(&format!("press {key}"))?;
        test.wait(&format!("title 2 pressed {key}"))?;
        test.tell("select 3")?;
        if !wanted.is_empty() {
            let there = |line: &String| line.starts_with("uses 2") && line == wanted;
            let end = Instant::now() + Duration::from_secs(12);
            while Instant::now() < end && !test.log.0[start..].iter().any(there) {
                test.log.quiet(&test.dash, 200);
            }
        } else {
            test.log.quiet(&test.dash, 6000);
        }
        tab(&hand)
    };
    checks.push((
        "the page goes on with a copy",
        press("l", "")?,
        "pressed l, uses your camera and microphone",
    ));
    checks.push((
        "the camera is off",
        press("c", "uses 2 microphone")?,
        "pressed c, uses your microphone",
    ));
    checks.push(("the microphone, too", press("m", "uses 2 ")?, "pressed m"));
    test.log.quiet(&test.dash, 3000);
    checks.push(("the call itself goes on", test.log.depth(2), "awake"));
    test.tell("select 2")?;
    test.log.quiet(&test.dash, 400);
    test.tell("focus-page")?;
    test.tell("press h")?;
    test.wait("title 2 pressed h")?;
    test.tell("select 3")?;
    // dash may have asked the page just before the call ended. It asks again a minute later,
    // and gives the page up to ten seconds for the answer.
    let ended = Instant::now();
    let slept = test.log.wait_long(&test.dash, "slept 2", 75);
    println!("  after {} s", ended.elapsed().as_secs());
    checks.push((
        "after the call it may sleep",
        slept.is_ok().to_string(),
        "true",
    ));
    test.end(&home.0)?;
    Ok(checks)
}

/// In a page of another site inside the page, dash cannot see when it ends.
fn framed(port: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let mut test = Test::start_with(port, &home.0, &["--fake-devices"])?;
    let mut hand = Hand::new(test.dash.running.id())?;
    test.tell("open HERE/framed-camera")?;
    allow(&mut test, &mut hand)?;
    test.tell("open HERE/article")?;
    test.wait("loaded 3")?;
    test.log.quiet(&test.dash, 14_000);
    let tab = hand.look("tab:framed")?;
    let tab = tab.map_or("no such tab".into(), |tab| tab.name);
    checks.push((
        "a camera in a frame",
        tab,
        "framed, uses your camera and microphone",
    ));
    test.tell("select 2")?;
    test.tell("go HERE/untouched")?;
    test.log.quiet(&test.dash, 1500);
    let uses = hand
        .things()?
        .into_iter()
        .any(|it| it.name.contains(", uses "));
    checks.push(("on another page", uses.to_string(), "false"));
    test.end(&home.0)?;
    Ok(checks)
}

// Measuring

fn figure(test: &mut Test) -> Result<u32> {
    test.tell("budget")?;
    let line = test.wait("budget")?;
    let used = line.split(' ').nth(1).unwrap_or_default();
    Ok(used.parse().unwrap_or_default())
}

fn complaints(test: &Test) -> usize {
    let log = test.dash.full_log();
    log.matches("measuring memory failed").count()
}

fn measuring(port: u16) -> Result<Checks> {
    measure(
        port,
        When::NoPage,
        [
            "memory without a page",
            "task manager without a page",
            "complaints without a page",
            "memory with a page again",
        ],
    )
}

fn measuring_asleep(port: u16) -> Result<Checks> {
    measure(
        port,
        When::Asleep,
        [
            "memory while all sleep",
            "task manager while all sleep",
            "complaints while all sleep",
            "memory after waking up",
        ],
    )
}

fn measure(port: u16, when: When, names: [&'static str; 4]) -> Result<Checks> {
    const NEW: &str = "Measuring";
    let home = Profile::new()?;
    let mut checks = Checks::new();
    // With a short time until a sleeping tab is unloaded as well.
    let mut test = Test::start(port, &home.0, &["untouched"])?;
    let mut hand = Hand::new(test.dash.running.id())?;
    test.run(&["companion off", "settings"])?;
    // Whoever opens it sees a figure, and not that one is on its way.
    let mut flashes = 0;
    for _ in 0..4 {
        test.run(&["section 0"])?;
        test.tell(&format!("section {MEMORY}"))?;
        let end = Instant::now() + Duration::from_millis(900);
        while Instant::now() < end {
            flashes += usize::from(hand.look(NEW)?.is_some());
        }
    }
    if when == When::NoPage {
        checks.push(("\"Measuring\" while opening", flashes.to_string(), "0"));
    }
    leave_page(&mut test, 1, when)?;
    if when == When::Asleep {
        // Unloaded, as after a quarter of an hour or for memory.
        test.tell("memory-limit 64")?;
        test.log
            .wait_long(&test.dash, "slept 1 unloaded", 90)
            .context("the page was never unloaded")?;
    }
    let before = complaints(&test);
    test.log.quiet(&test.dash, 9000);
    let used = figure(&mut test)?;
    println!("  {} MB with nothing open", used);
    checks.push((names[0], (used > 0).to_string(), "true"));
    let shown = hand.look(NEW)?.is_some();
    checks.push(("it says \"Measuring\"", shown.to_string(), "false"));
    test.run(&["tasks"])?;
    test.log.quiet(&test.dash, 4500);
    let own = hand.look("dash itself")?.is_some();
    let old = hand.look("Page engine")?.is_some();
    checks.push((names[1], format!("{own} {old}"), "true false"));
    checks.push((names[2], (complaints(&test) - before).to_string(), "0"));
    test.tell("open HERE/article")?;
    test.log.quiet(&test.dash, 2500);
    test.run(&["settings", &format!("section {MEMORY}")])?;
    test.log.quiet(&test.dash, 5000);
    let more = figure(&mut test)?;
    println!("  {more} MB with a page");
    checks.push((names[3], (more > used).to_string(), "true"));
    let _ = hand.press("Look");
    test.end(&home.0)?;
    Ok(checks)
}
