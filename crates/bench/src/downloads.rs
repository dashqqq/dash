//! Checks the download queue, pausing, and what a restart or a crash leaves.

use std::{
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, ensure};

use crate::{
    Dash, Profile,
    keep::Log,
    leave::{Checks, print},
    processes, site,
};

const LIMIT: Duration = Duration::from_secs(20);

pub fn run(port: u16) -> Result<()> {
    let checks = thread::scope(|scope| {
        let all: [fn(u16) -> Result<Checks>; 6] =
            [queue, pausing, restart, crash, power_cut, locked];
        // For work on the last one.
        let some = match std::env::var("DASH_ROUNDS") {
            Ok(_) => &all[5..],
            Err(_) => &all[..],
        };
        let tests: Vec<_> = some
            .iter()
            .copied()
            .map(|test| scope.spawn(move || test(port)))
            .collect();
        let mut checks = Checks::new();
        for test in tests {
            checks.extend(test.join().map_err(|_| anyhow!("a test panicked"))??);
        }
        anyhow::Ok(checks)
    })?;
    print(checks)
}

/// A profile that outlives dash, for starting it again.
pub struct Place {
    pub profile: Profile,
    pub folder: PathBuf,
}

impl Place {
    pub fn new() -> Result<Self> {
        let profile = Profile::new()?;
        let folder = profile.0.join("downloads");
        std::fs::create_dir(&folder)?;
        Ok(Self { profile, folder })
    }

    pub fn start(&self, port: u16, files: &[&str]) -> Result<(Dash, Log)> {
        // The empty page keeps the window open when the others close.
        let mut urls = vec![format!("http://127.0.0.1:{port}/untouched")];
        urls.extend(
            files
                .iter()
                .map(|file| format!("http://127.0.0.1:{port}/get/{file}")),
        );
        let folder = self.folder.display().to_string();
        let mut args = vec!["--fake-devices", "--downloads", &folder];
        args.extend(urls.iter().flat_map(|url| ["--tab", url]));
        let data = Profile(self.profile.0.join("data"));
        std::fs::create_dir_all(&data.0)?;
        let dash = Dash::start_in(data, &args)?;
        Ok((dash, Log::default()))
    }

    /// What the folder holds, for example "a.bin whole".
    pub fn files(&self) -> Result<String> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(&self.folder)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let content = std::fs::read(entry.path())?;
            let whole = name
                .strip_suffix(".bin")
                .map(|name| name.strip_suffix(" (1)").unwrap_or(name))
                .is_some_and(|name| content == site::file(name));
            files.push(if whole {
                format!("{name} whole")
            } else {
                format!("{name} {} bytes", content.len())
            });
        }
        files.sort();
        Ok(files.join(", "))
    }
}

/// How often each row was in this phase, by its last report.
fn count(log: &Log, phase: &str) -> usize {
    let mut rows = std::collections::BTreeMap::new();
    for line in &log.0 {
        let mut words = line.split(' ');
        if words.next() == Some("file") {
            rows.insert(words.next(), words.next());
        }
    }
    rows.values().filter(|&&last| last == Some(phase)).count()
}

pub fn wait_done(dash: &Dash, log: &mut Log, files: usize) -> Result<()> {
    let end = Instant::now() + LIMIT;
    while count(log, "done") < files {
        ensure!(
            Instant::now() < end,
            "not finished: {:#?}\n{}",
            log.0,
            dash.own_log()
        );
        log.quiet(dash, 100);
    }
    Ok(())
}

/// Five at once with room for three.
fn queue(port: u16) -> Result<Checks> {
    let place = Place::new()?;
    let (mut dash, mut log) = place.start(port, &["a"])?;
    log.wait(&dash, "settled")?;
    for file in ["b", "c", "d", "e"] {
        dash.tell(&format!("open http://127.0.0.1:{port}/get/{file}"))?;
    }
    let end = Instant::now() + LIMIT;
    while log
        .0
        .iter()
        .filter(|line| line.starts_with("download "))
        .count()
        < 5
    {
        ensure!(Instant::now() < end, "not started: {:#?}", log.0);
        log.quiet(&dash, 20);
    }
    // The last one is announced a moment before its row.
    log.quiet(&dash, 200);
    let shape = format!(
        "{} running, {} waiting",
        count(&log, "running"),
        count(&log, "waiting")
    );
    let mut checks = Checks::new();
    checks.push(("queue of five", shape, "3 running, 2 waiting"));
    wait_done(&dash, &mut log, 5)?;
    let all = "a.bin whole, b.bin whole, c.bin whole, d.bin whole, e.bin whole";
    checks.push(("files after the queue", place.files()?, all));
    dash.tell("quit")?;
    dash.ended_within(LIMIT)?;
    Ok(checks)
}

fn pausing(port: u16) -> Result<Checks> {
    let place = Place::new()?;
    let (mut dash, mut log) = place.start(port, &["a"])?;
    log.wait(&dash, "file 1 running")?;
    log.quiet(&dash, 900);
    dash.tell("download pause 1")?;
    log.wait(&dash, "file 1 paused")?;
    // Long enough that a file that is not paused would be complete.
    log.quiet(&dash, 6000);
    let mut checks = Checks::new();
    checks.push(("done while paused", count(&log, "done").to_string(), "0"));
    let part = place.files()?;
    println!("on disk while paused: {part}");
    dash.tell("download resume 1")?;
    wait_done(&dash, &mut log, 1)?;
    checks.push(("paused and resumed file", place.files()?, "a.bin whole"));

    // Cancelled, and then fetched again in the same row.
    dash.tell(&format!("open http://127.0.0.1:{port}/get/b"))?;
    log.wait(&dash, "file 2 running")?;
    log.quiet(&dash, 700);
    dash.tell("download cancel 2")?;
    log.wait(&dash, "file 2 cancelled")?;
    log.quiet(&dash, 500);
    checks.push(("files after cancelling", place.files()?, "a.bin whole"));
    dash.tell("download retry 2")?;
    log.wait(&dash, "file 2 starting")?;
    wait_done(&dash, &mut log, 2)?;
    checks.push((
        "cancelled and retried",
        place.files()?,
        "a.bin whole, b.bin whole",
    ));
    dash.tell("quit")?;
    dash.ended_within(LIMIT)?;
    Ok(checks)
}

/// Closing dash asks first. Afterwards the file must be fetched again.
fn restart(port: u16) -> Result<Checks> {
    let place = Place::new()?;
    // One after the other: files are numbered as they start.
    let (mut dash, mut log) = place.start(port, &["a"])?;
    log.wait(&dash, "file 1 running")?;
    dash.tell(&format!("open http://127.0.0.1:{port}/get/b"))?;
    log.wait(&dash, "file 2 running")?;
    log.quiet(&dash, 500);
    dash.tell("download pause 1")?;
    log.wait(&dash, "file 1 paused")?;
    dash.tell("downloads")?;
    log.quiet(&dash, 300);
    dash.tell("quit")?;
    let asked = log.wait(&dash, "window asks for")?;
    let mut checks = Checks::new();
    dash.tell("describe")?;
    let state = log.wait(&dash, "is tab")?;
    let covered = state.contains("menu true").to_string();
    checks.push(("a list covers the question", covered, "false"));
    checks.push(("closing with downloads", asked, "window asks for 0"));
    dash.tell("notice")?;
    checks.push((
        "it names the first",
        log.wait(&dash, "notice ")?,
        "notice “a.bin” and 1 other download are not finished and would be lost.",
    ));
    dash.tell("close-anyway off")?;
    // Selected tabs load again after a restart, and this one is no download.
    dash.tell("select 1")?;
    log.quiet(&dash, 500);
    dash.tell("quit")?;
    log.wait(&dash, "window asks for")?;
    dash.tell("close-anyway on")?;
    dash.ended_within(LIMIT)?;
    let left = drop_and_keep(dash, &place)?;
    checks.push(("left on disk after closing", left, ""));
    checks.push((
        "fetched after a restart",
        again(&place, port)?,
        "a.bin whole",
    ));
    Ok(checks)
}

/// Only the dash that this test started is stopped, through its handle.
pub fn crash(port: u16) -> Result<Checks> {
    let place = Place::new()?;
    let (mut dash, mut log) = place.start(port, &["a"])?;
    log.wait(&dash, "file 1 running")?;
    log.quiet(&dash, 1200);
    dash.running.child.kill()?;
    let left = drop_and_keep(dash, &place)?;
    println!("on disk after a crash: {left}");
    let fetched = again(&place, port)?;
    println!("on disk after fetching it again: {fetched}");
    let whole = fetched.split(", ").any(|file| file == "a.bin whole");
    Ok(vec![("fetched after a crash", whole.to_string(), "true")])
}

/// The PC loses its power: dash and the engine end in the same moment, so the engine
/// cannot tidy up.
fn power_cut(port: u16) -> Result<Checks> {
    let place = Place::new()?;
    let (mut dash, mut log) = place.start(port, &["p"])?;
    let group = processes::Group::of(&dash.running.child)?;
    log.wait(&dash, "file 1 running")?;
    log.quiet(&dash, 1200);
    dash.tell("describe")?;
    log.quiet(&dash, 100);
    group.stop()?;
    let left = drop_and_keep(dash, &place)?;
    println!("on disk after a power cut: {left}");
    let (mut dash, mut log) = place.start(port, &[])?;
    log.wait(&dash, "settled")?;
    log.quiet(&dash, 3000);
    let named = place.files()?;
    println!("  after the next start: {named}");
    dash.tell("quit")?;
    dash.ended_within(LIMIT)?;
    drop_and_keep(dash, &place)?;
    let fetched = again(&place, port)?;
    println!("  after fetching it again: {fetched}");
    let starts = site::STARTS.lock().unwrap_or_else(|lock| lock.into_inner());
    let starts: Vec<_> = starts.iter().filter(|(name, _)| name == "p").collect();
    println!("  asked the site from byte: {starts:?}");
    // Without the part, there was no power cut to speak of. It stays: dash deletes nothing.
    let fetched = fetched == format!("p.bin whole, {named}");
    let named = named.starts_with("p.bin.unfinished ") && !named.contains(',');
    Ok(vec![
        ("a part is named as one", named.to_string(), "true"),
        ("fetched after a power cut", fetched.to_string(), "true"),
    ])
}

pub fn drop_and_keep(dash: Dash, place: &Place) -> Result<String> {
    end_and_keep(dash, &place.profile.0)?;
    place.files()
}

/// Waits until all processes have ended, but keeps the data for a second start.
pub fn end_and_keep(dash: Dash, home: &std::path::Path) -> Result<()> {
    let started = processes::tree(dash.running.id())?;
    let (data, kept) = (home.join("data"), home.join("kept"));
    let end = Instant::now() + LIMIT;
    while !processes::still_running(&started)?.is_empty() {
        if Instant::now() > end {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    // The engine holds its files a little longer.
    while std::fs::rename(&data, &kept).is_err() {
        ensure!(Instant::now() < end, "the profile stays in use");
        thread::sleep(Duration::from_millis(100));
    }
    drop(dash);
    std::fs::rename(&kept, &data).context("the profile did not come back")
}

/// Something else has hold of the file for a moment, such as a virus scanner. Then WebView2
/// stops, dash goes on by itself, and in the end every byte must be right.
fn locked(port: u16) -> Result<Checks> {
    let rounds = std::env::var("DASH_ROUNDS").ok();
    let rounds: usize = rounds.and_then(|it| it.parse().ok()).unwrap_or(4);
    let place = Place::new()?;
    let (mut dash, mut log) = place.start(port, &[])?;
    log.wait(&dash, "settled")?;
    let (mut whole, mut said, mut held) = (0, 0, 0);
    for round in 1..=rounds {
        let name = format!("locked{round}");
        dash.tell(&format!("open http://127.0.0.1:{port}/get/{name}"))?;
        log.wait(&dash, &format!("file {round} running"))?;
        log.quiet(&dash, 200 + (round * 370 % 1700) as u64);
        let part = place.folder.join(format!("{name}.bin"));
        if part.exists() {
            let hold = Hold::on(&part)?;
            log.quiet(&dash, 300 + (round * 290 % 1500) as u64);
            drop(hold);
            held += 1;
        }
        let end = Instant::now() + LIMIT;
        loop {
            let last = log.0.iter().rev();
            let last = last
                .clone()
                .find(|it| it.starts_with(&format!("file {round} ")));
            let last = last.cloned().unwrap_or_default();
            let is_right = std::fs::read(place.folder.join(format!("{name}.bin")))
                .is_ok_and(|it| it == site::file(&name));
            if last.contains(" done") {
                whole += usize::from(is_right);
                said += 1;
                break;
            }
            if last.contains(" failed") {
                break;
            }
            ensure!(
                Instant::now() < end,
                "round {round}: {last}; {}; {:?}; {:?}\n{}",
                place.files()?,
                site::STARTS
                    .lock()
                    .map(|it| it
                        .iter()
                        .filter(|it| it.0 == name)
                        .cloned()
                        .collect::<Vec<_>>())
                    .unwrap_or_default(),
                &log.0[log.0.len().saturating_sub(9)..],
                dash.own_log()
            );
            log.quiet(&dash, 100);
        }
    }
    let own = dash.full_log();
    let count = |text: &str| own.lines().filter(|it| it.contains(text)).count();
    println!(
        "{rounds} downloads, {held} held: {} interrupted, {} went on by themselves, \
         {said} called complete, {whole} of them right",
        count("a download was interrupted"),
        count("goes on by itself")
    );
    for line in own
        .lines()
        .filter(|it| it.contains("interrupted") || it.contains("by itself"))
        .take(6)
    {
        println!("   {line}");
    }
    let mut checks = Checks::new();
    checks.push((
        "called complete but damaged",
        (said - whole).to_string(),
        "0",
    ));
    let names = own.contains("locked1") || own.contains("/get/") || own.contains("/file/");
    checks.push(("names or addresses in the log", names.to_string(), "false"));
    dash.tell("quit")?;
    dash.ended_within(LIMIT)?;
    Ok(checks)
}

/// Nobody else can write to this file, as far as it is not written yet.
pub struct Hold {
    _file: std::fs::File,
}

impl Hold {
    pub fn on(path: &std::path::Path) -> Result<Self> {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        let mut options = std::fs::OpenOptions::new();
        let file = options.read(true).share_mode(7).open(path)?;
        // SAFETY: A live handle. The structure is only read.
        unsafe {
            windows::Win32::Storage::FileSystem::LockFileEx(
                windows::Win32::Foundation::HANDLE(file.as_raw_handle()),
                windows::Win32::Storage::FileSystem::LOCKFILE_EXCLUSIVE_LOCK,
                None,
                1 << 30,
                0,
                &mut windows::Win32::System::IO::OVERLAPPED::default(),
            )?;
        }
        Ok(Self { _file: file })
    }
}

fn again(place: &Place, port: u16) -> Result<String> {
    let (mut dash, mut log) = place.start(port, &[])?;
    log.wait(&dash, "settled")?;
    dash.tell("download retry 1")?;
    log.wait(&dash, "file 1 starting")?;
    wait_done(&dash, &mut log, 1)?;
    let files = place.files()?;
    dash.tell("quit")?;
    dash.ended_within(LIMIT)?;
    Ok(files)
}
