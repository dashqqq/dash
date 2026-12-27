//! Checks that private windows are separate, and leave nothing on the disk.

use std::{
    collections::BTreeSet,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};

use crate::{
    Dash, Profile,
    keep::Log,
    leave::{Checks, print},
};

/// The first tab of the first private window, and of the second.
const FIRST: u64 = (1 << 40) + 1;
const SECOND: u64 = (2 << 40) + 1;

pub fn run(port: u16) -> Result<()> {
    let unique = std::process::id();
    let (normal, private) = (format!("normark{unique}"), format!("primark{unique}"));
    let profile = Profile::new()?;
    let place = profile.0.clone();
    let downloads = Profile::new()?;
    let folder = downloads.0.display().to_string();
    let page = |mark: &str| format!("http://127.0.0.1:{port}/marks?{mark}");
    let mut dash = Dash::start_in(profile, &["--downloads", &folder, "--tab", &page(&normal)])?;
    let mut log = Log::default();
    let mut checks = Checks::new();
    let mut scan = Scan::default();
    let title = |log: &mut Log, dash: &Dash, tab: u64, mark: &str| -> Result<String> {
        let line = log.wait(dash, &format!("title {tab} {mark}"))?;
        let found = line.split_once("found ").map_or("", |(_, found)| found);
        Ok(found
            .replace(&normal, "NORMAL")
            .replace(&private, "PRIVATE"))
    };
    let first = title(&mut log, &dash, 1, &normal)?;
    checks.push(("normal page finds", first, "nothing"));
    log.quiet(&dash, 1000);

    dash.tell("private-window")?;
    log.wait(&dash, "private window")?;
    dash.tell(&format!("private open {}", page(&private)))?;
    // The blank tab stays, so this is the second one.
    let seen = title(&mut log, &dash, FIRST + 1, &private)?;
    checks.push(("private page finds", seen, "nothing"));
    dash.tell(&format!("private type {private}"))?;
    dash.tell(&format!("private address {private}"))?;
    scan.look(&place, &normal, &private)?;

    // A file is kept where the user wanted it, and nothing else remembers it.
    dash.tell(&format!(
        "private open http://127.0.0.1:{port}/get/{private}"
    ))?;
    log.wait(&dash, "download")?;
    let end = Instant::now() + Duration::from_secs(20);
    let file = downloads.0.join(format!("{private}.bin"));
    while !log.0.iter().any(|line| line.contains(" done ")) {
        ensure!(Instant::now() < end, "the download did not end");
        log.quiet(&dash, 200);
        scan.look(&place, &normal, &private)?;
    }
    checks.push((
        "private download arrived",
        file.exists().to_string(),
        "true",
    ));

    dash.tell(&format!("open {}", page("again")))?;
    let seen = title(&mut log, &dash, 2, "again")?;
    checks.push(("next normal page finds", seen, "mark=NORMAL NORMAL 1"));

    // Private windows share one memory until the last of them closes.
    dash.tell("private-window")?;
    log.wait(&dash, "private window")?;
    dash.tell("private quit")?;
    log.quiet(&dash, 1500);
    dash.tell("private quit")?;
    let asked = log.wait(&dash, "window asks for")?;
    checks.push(("typed text in a private window", asked, "window asks for 1"));
    dash.tell("private close-anyway on")?;
    log.quiet(&dash, 3000);
    scan.look(&place, &normal, &private)?;

    dash.tell("private-window")?;
    log.wait(&dash, "private window")?;
    dash.tell(&format!("private open {}", page("later")))?;
    let seen = title(&mut log, &dash, SECOND + (1 << 40) + 1, "later")?;
    checks.push(("private page after all were closed finds", seen, "nothing"));

    // The normal window takes the private one with it.
    dash.tell("select 1")?;
    dash.tell("quit")?;
    dash.ended_within(Duration::from_secs(15))?;
    thread::sleep(Duration::from_secs(1));
    scan.look(&place, &normal, &private)?;
    drop(dash);
    let list = |files: &BTreeSet<String>| match files.is_empty() {
        true => "no file".to_owned(),
        false => files.iter().cloned().collect::<Vec<_>>().join(", "),
    };
    println!("{} looks at {} files", scan.looks, scan.files);
    println!("never readable: {}", list(&scan.never_read()));
    println!("normal mark in: {}", list(&scan.normal));
    checks.push((
        "private mark in the profile",
        list(&scan.private),
        "no file",
    ));
    // Otherwise the test could not find anything.
    let finds = scan.normal.len() >= 3 && scan.normal.contains("dash.db");
    checks.push(("the normal mark is found", finds.to_string(), "true"));
    print(checks)
}

/// Searches every file of the profile.
#[derive(Default)]
pub struct Scan {
    looks: usize,
    files: usize,
    pub normal: BTreeSet<String>,
    pub private: BTreeSet<String>,
    read: BTreeSet<String>,
    locked: BTreeSet<String>,
}

impl Scan {
    fn never_read(&self) -> BTreeSet<String> {
        self.locked.difference(&self.read).cloned().collect()
    }

    pub fn look(&mut self, profile: &Path, normal: &str, private: &str) -> Result<()> {
        self.looks += 1;
        self.files = 0;
        let mut folders = vec![profile.to_owned()];
        while let Some(folder) = folders.pop() {
            let Ok(entries) = std::fs::read_dir(&folder) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                self.files += 1;
                let name = path.strip_prefix(profile)?.display().to_string();
                let Ok(content) = std::fs::read(&path) else {
                    self.locked.insert(name);
                    continue;
                };
                self.read.insert(name.clone());
                if holds(&content, normal) {
                    self.normal.insert(name.clone());
                }
                if holds(&content, private) {
                    self.private.insert(name);
                }
            }
        }
        Ok(())
    }
}

/// As plain text or in the two-byte letters of Windows.
pub fn holds(content: &[u8], mark: &str) -> bool {
    let wide: Vec<u8> = mark.encode_utf16().flat_map(u16::to_le_bytes).collect();
    [mark.as_bytes(), &wide]
        .iter()
        .any(|mark| memchr::memmem::find(content, mark).is_some())
}
