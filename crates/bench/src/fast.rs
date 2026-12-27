//! Checks downloads that dash itself fetches: when it takes over from the engine, what stays
//! after a pause, a crash or a change on the site, and that nobody else's file is touched.

use std::{
    sync::{Arc, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, ensure};

use crate::{
    Dash,
    downloads::{Place, drop_and_keep},
    keep::Log,
    leave::{Checks, print},
    processes,
    speed::server::{Habits, Site, content},
};

const MB: u64 = 1 << 20;
const SIZE: u64 = 24 * MB;
const LIMIT: Duration = Duration::from_secs(40);

pub fn run() -> Result<()> {
    let checks = thread::scope(|scope| {
        let tests = [
            ("whole", whole as fn() -> Result<Checks>),
            ("left alone", left_alone),
            ("signed in", signed_in),
            ("pausing", pausing),
            ("stopped", stopped),
            ("closed", closed),
            ("closed while paused", closed_paused),
            ("power cut", power_cut),
            ("changed", changed),
            ("cancelled", cancelled),
            ("private", private),
            ("paced", paced),
            ("a new link", new_link),
            ("a call first", neighbour),
            ("a held file", held),
            ("memory", memory),
        ];
        let mut checks = Checks::new();
        // Four at a time, or they would only measure each other.
        // For trying something out.
        let only = std::env::var("DASH_FAST").ok();
        let tests: Vec<_> = tests
            .into_iter()
            .filter(|it| only.as_deref().is_none_or(|only| only == it.0))
            .collect();
        for some in tests.chunks(4) {
            let running: Vec<_> = some.iter().map(|it| (it.0, scope.spawn(it.1))).collect();
            for (name, test) in running {
                match test.join().map_err(|_| anyhow!("a test panicked"))? {
                    Ok(some) => checks.extend(some),
                    Err(error) => {
                        println!("{name}: {error:#}");
                        checks.push((name, "stopped with an error".into(), "an end"));
                    }
                }
            }
        }
        anyhow::Ok(checks)
    })?;
    print(checks)
}

/// A server that is slow enough for something to happen meanwhile.
fn site(change: impl FnOnce(&mut Habits)) -> Arc<Site> {
    let mut habits = Habits {
        size: SIZE,
        each: Some(3 * MB),
        ..Habits::default()
    };
    change(&mut habits);
    Site::start(habits)
}

fn begin(place: &Place, url: &str) -> Result<(Dash, Log)> {
    let (mut dash, mut log) = place.start(crate::site::serve()?, &[])?;
    log.wait(&dash, "settled")?;
    dash.tell(&format!("open {url}"))?;
    log.wait(&dash, "file 1 running")?;
    Ok((dash, log))
}

/// The names in the folder, and whether the file holds this version.
fn files(place: &Place, version: u64) -> Result<String> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&place.folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        files.push(if name.ends_with(".unfinished") {
            "part".into()
        } else {
            let bytes = std::fs::read(entry.path())?;
            let whole = bytes == content(version, 0, bytes.len()) && !bytes.is_empty();
            let kind = if whole { "whole" } else { "WRONG" };
            format!("{name} {kind} {}", bytes.len() as u64 / MB)
        });
    }
    files.sort();
    Ok(files.join(", "))
}

fn notes(place: &Place) -> usize {
    let notes = std::fs::read_dir(place.profile.0.join("data").join("downloads"));
    notes.map_or(0, |notes| notes.count())
}

fn done(dash: &Dash, log: &mut Log) -> Result<()> {
    let end = Instant::now() + LIMIT;
    while !log.0.iter().any(|line| line.starts_with("file 1 done")) {
        ensure!(
            Instant::now() < end,
            "not finished: {:#?}\n{}",
            log.0,
            dash.own_log()
        );
        log.quiet(dash, 50);
    }
    Ok(())
}

fn quit(mut dash: Dash, place: &Place) -> Result<()> {
    dash.tell("quit")?;
    dash.ended_within(LIMIT)?;
    drop_and_keep(dash, place)?;
    Ok(())
}

/// How much more than the file the site had to send.
fn effort(site: &Site) -> f64 {
    site.sent.load(Ordering::SeqCst) as f64 / SIZE as f64
}

fn whole() -> Result<Checks> {
    let (place, site) = (Place::new()?, site(|_| {}));
    // A file of the user's with the same name.
    std::fs::write(
        place.folder.join("file.bin"),
        content(9, 0, 5 * MB as usize),
    )?;
    let (dash, mut log) = begin(&place, &site.url())?;
    let start = Instant::now();
    done(&dash, &mut log)?;
    let seconds = start.elapsed().as_secs_f64();
    println!("24 MB at 3 MB/s for each connection: {seconds:.1} s");
    log.quiet(&dash, 500);
    let mark = place.folder.join("file (1).bin:Zone.Identifier");
    let mark = std::fs::read_to_string(mark).unwrap_or_default();
    let mine = std::fs::read(place.folder.join("file.bin"))? == content(9, 0, 5 * MB as usize);
    std::fs::remove_file(place.folder.join("file.bin"))?;
    let files = files(&place, 1)?;
    let left = notes(&place);
    drop(dash);
    Ok(vec![
        (
            "faster than one connection",
            (seconds < 7.).to_string(),
            "true",
        ),
        ("the whole file, once", files, "file (1).bin whole 24"),
        ("the user's own file", mine.to_string(), "true"),
        (
            "marked as from the internet",
            mark.contains("ZoneId=3").to_string(),
            "true",
        ),
        ("no notes left", left.to_string(), "0"),
    ])
}

/// What dash must not fetch itself, or cannot do faster.
fn left_alone() -> Result<Checks> {
    let mut checks = Checks::new();
    for (name, habits, file, whole) in [
        (
            "without pieces",
            Habits {
                ranges: false,
                ..Habits::default()
            },
            "file.bin",
            "file.bin whole 12",
        ),
        (
            "without a version",
            Habits {
                mark: "",
                ..Habits::default()
            },
            "file.bin",
            "file.bin whole 12",
        ),
        (
            "a small file",
            Habits {
                size: 5 * MB,
                ..Habits::default()
            },
            "file.bin",
            "file.bin whole 5",
        ),
    ] {
        let place = Place::new()?;
        let habits = Habits {
            each: Some(4 * MB),
            size: habits.size.min(12 * MB),
            ..habits
        };
        let site = Site::start(habits);
        let url = site.url().replace("file.bin", file);
        let (dash, mut log) = begin(&place, &url)?;
        done(&dash, &mut log)?;
        log.quiet(&dash, 700);
        checks.push((
            name,
            format!("{}, {} notes", files(&place, 1)?, notes(&place)),
            if whole.ends_with("12") {
                "file.bin whole 12, 0 notes"
            } else {
                "file.bin whole 5, 0 notes"
            },
        ));
        drop(dash);
    }
    // A program stays with the engine, which asks the user about it.
    let (place, site) = (Place::new()?, site(|_| {}));
    let (dash, mut log) = begin(&place, &site.url().replace("file.bin", "setup.exe"))?;
    log.quiet(&dash, 2500);
    checks.push((
        "requests for a program",
        site.requests.load(Ordering::SeqCst).to_string(),
        "1",
    ));
    drop(dash);
    Ok(checks)
}

fn signed_in() -> Result<Checks> {
    let (place, site) = (Place::new()?, site(|_| {}));
    let (mut dash, mut log) = place.start(crate::site::serve()?, &[])?;
    log.wait(&dash, "settled")?;
    dash.tell(&format!("open {}", site.url().replace("file.bin", "page")))?;
    done(&dash, &mut log)?;
    let heard = site
        .heard
        .lock()
        .map_err(|_| anyhow!("no headers"))?
        .clone();
    let cookie = heard.get("cookie").cloned().unwrap_or_default();
    // Nothing that dash keeps may hold it.
    let secret = b"login=yes";
    let mut found = Vec::new();
    for folder in ["data", "data/downloads", "data/logs"] {
        for file in std::fs::read_dir(place.profile.0.join(folder))
            .into_iter()
            .flatten()
            .flatten()
        {
            let bytes = std::fs::read(file.path()).unwrap_or_default();
            if memchr::memmem::find(&bytes, secret).is_some() {
                found.push(file.file_name());
            }
        }
    }
    drop(dash);
    Ok(vec![
        ("the site's own cookie", cookie, "login=yes"),
        ("dash's own files with it", format!("{found:?}"), "[]"),
    ])
}

fn pausing() -> Result<Checks> {
    let (place, site) = (Place::new()?, site(|_| {}));
    let (mut dash, mut log) = begin(&place, &site.url())?;
    let mut checks = Checks::new();
    // At once, while WebView2 may still have it. What that takes in the pause is its own affair,
    // and it stops when its memory for it is full.
    dash.tell("download pause 1")?;
    log.wait(&dash, "file 1 paused")?;
    dash.tell("download resume 1")?;
    log.wait(&dash, "file 1 running")?;
    let end = Instant::now() + LIMIT;
    // Until WebView2's own file is gone. The part of a try that the pause has ended can stay for
    // some seconds beside the new one.
    while files(&place, 1)?.split(", ").any(|file| file != "part") {
        ensure!(
            Instant::now() < end,
            "dash does not take over: {}, sent {} KB, {:?}",
            files(&place, 1)?,
            site.sent.load(Ordering::SeqCst) / 1024,
            log.0
        );
        log.quiet(&dash, 50);
    }
    for round in 0..3 {
        log.quiet(&dash, 900);
        dash.tell("download pause 1")?;
        log.wait(&dash, "file 1 paused")?;
        log.quiet(&dash, 400);
        let before = site.sent.load(Ordering::SeqCst);
        let mut sent = Vec::new();
        for _ in 0..8 {
            log.quiet(&dash, 100);
            sent.push((site.sent.load(Ordering::SeqCst) - before) / 1024);
        }
        let more = site.sent.load(Ordering::SeqCst) - before;
        ensure!(
            more < MB,
            "it went on in pause {round}: {more} bytes, in KB after each 0.1 s: {sent:?}, {:?}",
            log.0
        );
        dash.tell("download resume 1")?;
        log.wait(&dash, "file 1 running")?;
    }
    // Off and on again at once.
    for what in ["pause", "resume", "pause", "resume"] {
        dash.tell(&format!("download {what} 1"))?;
    }
    done(&dash, &mut log)?;
    let effort = effort(&site);
    println!("after six pauses the site had sent {effort:.2} times the file");
    checks.push(("whole after pauses", files(&place, 1)?, "file.bin whole 24"));
    checks.push(("little was sent twice", (effort < 1.6).to_string(), "true"));
    drop(dash);
    Ok(checks)
}

/// dash is stopped by force, and continues after the next start.
fn stopped() -> Result<Checks> {
    let (place, site) = (Place::new()?, site(|_| {}));
    let (mut dash, mut log) = begin(&place, &site.url())?;
    log.quiet(&dash, 3300);
    dash.running.child.kill()?;
    drop_and_keep(dash, &place)?;
    go_on(
        &place,
        &site,
        "after a forced stop",
        "sent after a forced stop",
    )
}

/// The user closes the window. dash can go on with this one, so it does not warn.
fn closed() -> Result<Checks> {
    let (place, site) = (Place::new()?, site(|_| {}));
    let (mut dash, mut log) = begin(&place, &site.url())?;
    log.quiet(&dash, 3300);
    dash.tell("quit")?;
    let ended = dash.ended_within(Duration::from_secs(10)).is_ok();
    log.quiet(&dash, 100);
    let asked = log.0.iter().any(|it| it.starts_with("window asks"));
    drop_and_keep(dash, &place)?;
    let mut checks = go_on(&place, &site, "after closing", "sent after closing")?;
    checks.push((
        "closing without a warning",
        format!("ended {ended}, asked {asked}"),
        "ended true, asked false",
    ));
    Ok(checks)
}

/// What the user had paused waits until the user wants it.
fn closed_paused() -> Result<Checks> {
    let (place, site) = (Place::new()?, site(|_| {}));
    let (mut dash, mut log) = begin(&place, &site.url())?;
    log.quiet(&dash, 3300);
    dash.tell("download pause 1")?;
    log.wait(&dash, "file 1 paused")?;
    log.quiet(&dash, 1000);
    dash.tell("quit")?;
    dash.ended_within(Duration::from_secs(10))?;
    drop_and_keep(dash, &place)?;
    let before = effort(&site);
    let (mut dash, mut log) = place.start(crate::site::serve()?, &[])?;
    log.wait(&dash, "settled")?;
    log.quiet(&dash, 4000);
    let sent = effort(&site) - before;
    dash.tell("download retry 1")?;
    done(&dash, &mut log)?;
    let result = format!("sent {sent:.1}; {}", files(&place, 1)?);
    quit(dash, &place)?;
    Ok(vec![(
        "paused, closed and wanted again",
        result,
        "sent 0.0; file.bin whole 24",
    )])
}

fn power_cut() -> Result<Checks> {
    let (place, site) = (Place::new()?, site(|_| {}));
    let (dash, mut log) = begin(&place, &site.url())?;
    let group = processes::Group::of(&dash.running.child)?;
    log.quiet(&dash, 3300);
    group.stop()?;
    drop_and_keep(dash, &place)?;
    go_on(
        &place,
        &site,
        "after everything ended at once",
        "sent after that",
    )
}

fn go_on(place: &Place, site: &Site, name: &'static str, sent: &'static str) -> Result<Checks> {
    let left = files(place, 1)?;
    let before = effort(site);
    let (dash, mut log) = place.start(crate::site::serve()?, &[])?;
    log.wait(&dash, "settled")?;
    // Nobody has to ask for it.
    done(&dash, &mut log)?;
    let after = effort(site) - before;
    println!("{name}: {before:.2} of the file before, {after:.2} after");
    let result = format!("{left}; {}; {} notes", files(place, 1)?, notes(place));
    quit(dash, place)?;
    Ok(vec![
        (name, result, "part; file.bin whole 24; 0 notes"),
        (sent, (after < 0.85).to_string(), "true"),
    ])
}

/// The site has a new version while the download waits.
fn changed() -> Result<Checks> {
    let (place, site) = (Place::new()?, site(|_| {}));
    let (mut dash, mut log) = begin(&place, &site.url())?;
    // The first notes are written after two seconds. Before that there is nothing to keep.
    log.quiet(&dash, 3300);
    dash.running.child.kill()?;
    drop_and_keep(dash, &place)?;
    site.version.store(2, Ordering::SeqCst);
    (dash, log) = place.start(crate::site::serve()?, &[])?;
    let asked = log.wait(&dash, "file 1 paused").is_ok();
    // The part is still there until the user has decided.
    log.quiet(&dash, 500);
    let left = files(&place, 2)?;
    let left = left.contains("part");
    dash.tell("download resume 1")?;
    done(&dash, &mut log)?;
    log.quiet(&dash, 500);
    let result = files(&place, 2)?;
    quit(dash, &place)?;
    Ok(vec![
        (
            "a new version is asked about",
            format!("{asked} {left}"),
            "true true",
        ),
        ("the new version, alone", result, "file.bin whole 24"),
    ])
}

/// In the background, downloads leave most of the line free.
fn paced() -> Result<Checks> {
    let (place, site) = (
        Place::new()?,
        site(|habits| {
            habits.size = 100 * MB;
            habits.each = Some(8 * MB);
        }),
    );
    let (mut dash, mut log) = place.start(crate::site::serve()?, &[])?;
    log.wait(&dash, "settled")?;
    dash.tell("download-pace")?;
    dash.tell("download-pace")?;
    dash.tell(&format!("open {}", site.url()))?;
    log.wait(&dash, "file 1 running")?;
    // Windows takes up to 16 MB for a connection before the server notices anything.
    log.quiet(&dash, 5000);
    let before = site.sent.load(Ordering::SeqCst);
    log.quiet(&dash, 4000);
    let slow = (site.sent.load(Ordering::SeqCst) - before) as f64 / 4. / MB as f64;
    // Full speed again, while it runs.
    dash.tell("download-pace")?;
    done(&dash, &mut log)?;
    println!("in the background: {slow:.2} MB a second");
    drop(dash);
    Ok(vec![
        ("slow in the background", (slow < 1.6).to_string(), "true"),
        (
            "whole at two speeds",
            files(&place, 1)?,
            "file.bin whole 100",
        ),
    ])
}

/// What dash itself needs more while it fetches a large file as fast as it comes.
fn memory() -> Result<Checks> {
    let (place, site) = (
        Place::new()?,
        site(|habits| {
            habits.size = 1500 * MB;
            habits.together = Some(150 * MB);
        }),
    );
    let (mut dash, mut log) = place.start(crate::site::serve()?, &[])?;
    log.wait(&dash, "settled")?;
    log.quiet(&dash, 3000);
    let own = |dash: &Dash| crate::processes::measure_tree(dash.running.child.id());
    let before = own(&dash)?;
    dash.tell(&format!("open {}", site.url()))?;
    log.wait(&dash, "file 1 running")?;
    let (mut most, mut held) = (0, 0);
    while !log.0.iter().any(|it| it.starts_with("file 1 done")) {
        log.quiet(&dash, 250);
        let now = own(&dash)?;
        most = most.max(now.root_working_set);
        held = held.max(now.working_set);
    }
    let more = |now: u64, before: u64| now.saturating_sub(before) as f64 / 1e6;
    let own = more(most, before.root_working_set);
    println!(
        "fetching 1500 MB takes {own:.1} MB more in dash, {:.1} MB with the page engine",
        more(held, before.working_set)
    );
    drop(dash);
    Ok(vec![("under 20 MB more", (own < 20.).to_string(), "true")])
}

/// Something else has hold of the part for a moment. It may take longer or fail, but what is
/// called complete has to be right.
fn held() -> Result<Checks> {
    let (mut said, mut whole) = (0, 0);
    for round in 0..4 {
        let (place, site) = (Place::new()?, site(|_| {}));
        let (mut dash, mut log) = begin(&place, &site.url())?;
        log.quiet(&dash, 900 + round * 700);
        let part = std::fs::read_dir(&place.folder)?
            .flatten()
            .map(|it| it.path())
            .find(|it| it.to_string_lossy().ends_with(".unfinished"))
            .context("no part to hold")?;
        let hold = crate::downloads::Hold::on(&part)?;
        log.quiet(&dash, 400 + round * 600);
        drop(hold);
        let end = Instant::now() + LIMIT;
        while Instant::now() < end {
            let last = log.0.iter().rfind(|it| it.starts_with("file 1 "));
            let last = last.cloned().unwrap_or_default();
            if last.contains(" failed") {
                println!("held in round {round}: failed, and is fetched again");
                dash.tell("download retry 1")?;
                log.wait(&dash, "file 1 running")?;
            }
            if last.contains(" done") {
                said += 1;
                whole += usize::from(files(&place, 1)? == "file.bin whole 24");
                break;
            }
            log.quiet(&dash, 100);
        }
        quit(dash, &place)?;
    }
    println!("held while written: {said} of 4 complete, {whole} of them right");
    Ok(vec![(
        "right after being held",
        format!("{said} {whole}"),
        "4 4",
    )])
}

/// A call in another tab gets most of the line, and gives it back.
fn neighbour() -> Result<Checks> {
    let (place, site) = (
        Place::new()?,
        site(|habits| {
            habits.size = 400 * MB;
            habits.together = Some(12 * MB);
        }),
    );
    let pages = crate::site::serve()?;
    let (mut dash, mut log) = place.start(pages, &[])?;
    log.wait(&dash, "settled")?;
    dash.tell(&format!("open {}", site.url()))?;
    log.wait(&dash, "file 1 running")?;
    log.quiet(&dash, 4000);
    let speed = |log: &mut Log, dash: &Dash| {
        let before = site.sent.load(Ordering::SeqCst);
        log.quiet(dash, 4000);
        (site.sent.load(Ordering::SeqCst) - before) as f64 / 4. / MB as f64
    };
    let alone = speed(&mut log, &dash);
    dash.tell(&format!("open http://127.0.0.1:{pages}/camera"))?;
    for _ in 0..20 {
        // The page may be allowed already, and not say so yet.
        let _ = dash.tell("devices on");
        log.quiet(&dash, 500);
        if log.0.iter().any(|it| it.ends_with(" camera on")) {
            break;
        }
    }
    let on = log.0.iter().find(|it| it.ends_with(" camera on"));
    let tab = on
        .and_then(|it| it.split(' ').nth(1))
        .context("no camera")?;
    let tab = tab.to_owned();
    // dash looks every two seconds, and Windows still has some of it.
    log.quiet(&dash, 6000);
    let beside = speed(&mut log, &dash);
    dash.tell(&format!("close {tab}"))?;
    log.quiet(&dash, 5000);
    let after = speed(&mut log, &dash);
    println!("alone {alone:.1} MB a second, beside a call {beside:.1}, after it {after:.1}");
    drop(dash);
    Ok(vec![
        (
            "a call gets the line",
            (beside < alone * 0.4).to_string(),
            "true",
        ),
        (
            "and gives it back",
            (after > alone * 0.7).to_string(),
            "true",
        ),
    ])
}

/// The link has run out when dash comes back. Its page has a new one.
fn new_link() -> Result<Checks> {
    let (place, site) = (Place::new()?, site(|_| {}));
    let page = site.url().replace("file.bin", "page");
    let (mut dash, mut log) = place.start(crate::site::serve()?, &[])?;
    log.wait(&dash, "settled")?;
    dash.tell(&format!("open {page}"))?;
    log.wait(&dash, "file 1 running")?;
    log.quiet(&dash, 3300);
    dash.running.child.kill()?;
    drop_and_keep(dash, &place)?;
    site.habit(|habits| habits.refuses = Some("403 Forbidden"));
    let before = effort(&site);
    // The page itself comes back with the other tabs, and begins a download too. Not here.
    let (mut dash, mut log) = place.start(crate::site::serve()?, &[])?;
    let failed = log.wait(&dash, "file 1 failed").is_ok();
    let left = files(&place, 1)?;
    site.habit(|habits| habits.refuses = None);
    dash.tell("download page 1")?;
    log.wait(&dash, "file 1 running")?;
    done(&dash, &mut log)?;
    let after = effort(&site) - before;
    println!("with a new link: {before:.2} of the file before, {after:.2} after");
    let result = format!("{failed} {left}; {}", files(&place, 1)?);
    quit(dash, &place)?;
    Ok(vec![
        (
            "a new link goes on from the part",
            result,
            "true part; file.bin whole 24",
        ),
        ("sent with the new link", (after < 0.85).to_string(), "true"),
    ])
}

fn cancelled() -> Result<Checks> {
    let (place, site) = (Place::new()?, site(|_| {}));
    let (mut dash, mut log) = begin(&place, &site.url())?;
    log.quiet(&dash, 2000);
    dash.tell("download cancel 1")?;
    log.wait(&dash, "file 1 cancelled")?;
    log.quiet(&dash, 1500);
    let left = format!("{:?}, {} notes", files(&place, 1)?, notes(&place));
    drop(dash);
    Ok(vec![("after cancelling", left, "\"\", 0 notes")])
}

fn private() -> Result<Checks> {
    let (place, site) = (Place::new()?, site(|_| {}));
    let (mut dash, mut log) = place.start(crate::site::serve()?, &[])?;
    log.wait(&dash, "settled")?;
    dash.tell("private-window")?;
    log.wait(&dash, "private window")?;
    dash.tell(&format!("private open {}", site.url()))?;
    done(&dash, &mut log)?;
    log.quiet(&dash, 500);
    let mark = place.folder.join("file.bin:Zone.Identifier");
    let mark = std::fs::read_to_string(mark).unwrap_or_default();
    let tells = mark.contains(&site.port.to_string());
    let result = format!("{}, {} notes", files(&place, 1)?, notes(&place));
    quit(dash, &place)?;
    let port = site.port.to_string();
    let database = std::fs::read(place.profile.0.join("data").join("dash.db"))?;
    let known = memchr::memmem::find(&database, port.as_bytes()).is_some();
    Ok(vec![
        ("private download", result, "file.bin whole 24, 0 notes"),
        (
            "its address in the mark or the list",
            format!("{tells} {known}"),
            "false false",
        ),
    ])
}
