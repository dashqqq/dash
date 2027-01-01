//! Checks moving in, with browsers that were made up for this. The real ones on this PC are
//! never looked at: under `--control`, dash finds only what `--browsers-from` names.

use std::{fs, os::windows::fs::OpenOptionsExt, path::Path};

use anyhow::{Context, Result};

use crate::{
    Profile,
    choices::Test,
    leave::{Checks, print},
};

#[path = "../../movein/tests/made_up/mod.rs"]
mod made_up;

/// As many as dash brings at most. The address bar is measured with the same number.
const PAGES: usize = 50_000;

fn sizes(folder: &Path) -> Result<Vec<(String, u64, std::time::SystemTime)>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let about = entry.metadata()?;
        if about.is_dir() {
            found.extend(sizes(&entry.path())?);
        } else {
            let name = entry.path().display().to_string();
            found.push((name, about.len(), about.modified()?));
        }
    }
    found.sort();
    Ok(found)
}

/// Holds the newest list of open tabs, as Chrome, Edge and Opera do while they run.
pub fn like_running(user_data: &Path) -> Result<fs::File> {
    let lists = fs::read_dir(user_data.join("Default/Sessions"))?.flatten();
    let newest = lists.map(|it| it.path()).filter(|it| {
        let name = it.file_name().unwrap_or_default().to_string_lossy();
        name.starts_with("Session_")
    });
    let newest = newest.max().context("no list of tabs")?;
    let mut how = fs::OpenOptions::new();
    Ok(how.read(true).share_mode(0).open(newest)?)
}

/// A made-up Chrome and Firefox with these many pages. They count as open until this is dropped.
pub fn some_browsers(place: &Path, pages: usize) -> Result<impl Sized> {
    let user_data = place.join("Local/Google/Chrome/User Data");
    let chrome = made_up::chromium(&user_data, pages);
    let firefox = made_up::firefox(&place.join("Roaming"));
    Ok((chrome, firefox, like_running(&user_data)?))
}

pub fn run(port: u16) -> Result<()> {
    let home = Profile::new()?;
    let others = Profile::new()?;
    let user_data = others.0.join("Local/Google/Chrome/User Data");
    // Both stay open, like browsers that are running.
    let _chrome = made_up::chromium(&user_data, PAGES);
    let _firefox = made_up::firefox(&others.0.join("Roaming"));
    let before = sizes(&others.0)?;
    let from = others.0.display().to_string();
    let mut checks = Checks::new();

    // Without the folder there is nothing, whatever is on this PC.
    let mut test = Test::start(port, &home.0, &["untouched"])?;
    test.tell("moving look")?;
    checks.push((
        "a test without a folder",
        test.wait("moving ")?,
        "moving found ",
    ));
    test.end(&home.0)?;

    let mut test = Test::start_with(port, &home.0, &["--browsers-from", &from])?;
    test.run(&["settings"])?;
    test.tell("press-on Moving in")?;
    checks.push((
        "browsers and profiles",
        test.wait("moving ")?,
        "moving found Chrome, Home | Chrome, Work | Firefox, default-release",
    ));
    let tabs = test.tabs()?;
    // While Chrome runs, nobody else may read its open tabs.
    let lock = like_running(&user_data)?;
    test.tell("button Look at Chrome, Home")?;
    checks.push((
        "Chrome is still open",
        test.log.wait_long(&test.dash, "moving ", 60)?,
        "moving offered 3 bookmarks in 3 folders | 50,000 pages since January 2024 | \
         Search with Startpage | Locked, because Chrome is still open",
    ));
    test.tell("button Try again")?;
    checks.push((
        "still open the second time",
        test.log.wait_long(&test.dash, "moving ", 60)?,
        "moving offered 3 bookmarks in 3 folders | 50,000 pages since January 2024 | \
         Search with Startpage | Locked, because Chrome is still open",
    ));
    test.tell("button Bring the rest without open tabs")?;
    checks.push((
        "the rest came, and it says what did not",
        test.log.wait_long(&test.dash, "moving ", 120)?,
        "moving done Bookmarks: 3 in \"From Chrome\" | History: 50,000 pages | \
         Search: Startpage, as in Chrome | Open tabs: Did not come: Chrome was still open",
    ));
    checks.push(("no tabs yet", (test.tabs()? - tabs).to_string(), "0"));
    test.tell("button Undo")?;
    test.log.wait_long(&test.dash, "moving undone", 60)?;
    test.log.quiet(&test.dash, 300);
    test.tell("button Look at Chrome, Home")?;
    test.log.wait_long(&test.dash, "moving ", 60)?;
    drop(lock);
    test.tell("button Try again")?;
    checks.push((
        "what there is",
        test.log.wait_long(&test.dash, "moving ", 60)?,
        "moving offered 3 bookmarks in 3 folders | 50,000 pages since January 2024 | \
         Search with Startpage | 2 tabs, asleep until you open them",
    ));
    let started = std::time::Instant::now();
    test.tell("button Bring over")?;
    checks.push((
        "what came",
        test.log.wait_long(&test.dash, "moving ", 120)?,
        "moving done Bookmarks: 3 in \"From Chrome\" | History: 50,000 pages | \
         Search: Startpage, as in Chrome | Open tabs: 2 tabs",
    ));
    println!(
        "50,000 pages, 100,000 visits: {:.1} s",
        started.elapsed().as_secs_f64()
    );
    checks.push(("new tabs", (test.tabs()? - tabs).to_string(), "2"));
    test.tell("button Undo")?;
    checks.push((
        "undone",
        test.log.wait_long(&test.dash, "moving ", 60)?,
        "moving undone true",
    ));
    checks.push(("tabs after it", (test.tabs()? - tabs).to_string(), "0"));

    // Undoing also works after a restart.
    test.log.quiet(&test.dash, 500);
    test.tell("button Look at Firefox")?;
    checks.push((
        "Firefox",
        test.wait("moving ")?,
        "moving offered 1 bookmark in 2 folders | 1 page since December 2023 | \
         Search with DuckDuckGo | 1 tab, asleep until you open them",
    ));
    test.tell("button Bring over")?;
    test.wait("moving ")?;
    test.end(&home.0)?;
    // The settings are still open there, and the list must come without another press.
    let mut test = Test::start_with(port, &home.0, &["--browsers-from", &from])?;
    // It often comes while dash is still starting, so it may be there already.
    let there = test.log.0.iter().find(|it| it.starts_with("moving "));
    let list = match there.cloned() {
        Some(list) => list,
        None => test.wait("moving ")?,
    };
    checks.push((
        "the list is there after a restart",
        list,
        "moving found Chrome, Home | Chrome, Work | Firefox, default-release",
    ));
    checks.push((
        "the tab after a restart",
        (test.tabs()? - tabs).to_string(),
        "1",
    ));
    test.run(&["settings"])?;
    test.tell("button Undo")?;
    checks.push(("undone later", test.wait("moving ")?, "moving undone true"));
    checks.push(("that tab", (test.tabs()? - tabs).to_string(), "0"));
    test.end(&home.0)?;

    let data = home.0.join("data");
    let after = sizes(&others.0)?;
    checks.push((
        "the other browsers changed",
        (before != after).to_string(),
        "false",
    ));
    let left = fs::read_dir(&data)?.flatten();
    let left = left.filter(|it| it.file_name().to_string_lossy().starts_with("moving-"));
    checks.push(("copies left behind", left.count().to_string(), "0"));
    let logs = fs::read_dir(data.join("logs"))?.flatten();
    let logs: String = logs
        .map(|it| fs::read_to_string(it.path()))
        .collect::<Result<_, _>>()
        .context("the logs")?;
    checks.push((
        "addresses in the log",
        logs.contains("old1.example").to_string(),
        "false",
    ));
    print(checks)
}
