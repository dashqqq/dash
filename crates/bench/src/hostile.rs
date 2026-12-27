//! Checks that a page which means harm gets nothing from dash, and cannot stop it.

use std::{fs, thread, time::Instant};

use anyhow::{Result, anyhow};

use crate::{
    Profile,
    choices::Test,
    leave::{Checks, print},
};

pub fn run(port: u16) -> Result<()> {
    let checks = thread::scope(|scope| {
        let tests = [windows, flood, downloads, haste].map(|test| scope.spawn(move || test(port)));
        let mut checks = Checks::new();
        for test in tests {
            match test.join().map_err(|_| anyhow!("a test panicked"))? {
                Ok(results) => checks.extend(results),
                Err(error) => checks.push(("a whole test", format!("{error:?}"), "an end")),
            }
        }
        anyhow::Ok(checks)
    })?;
    print(checks)
}

/// What a page finds, and which addresses it can make dash open.
fn windows(port: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let mut test = Test::start(port, &home.0, &["bridge"])?;
    checks.push(("ways to talk to dash", test.log.title(1), "bridge none"));
    test.tell("open HERE/windows")?;
    test.wait("loaded 2")?;
    test.log.quiet(&test.dash, 1500);
    checks.push((
        "windows without a click",
        test.is("notice")?,
        "notice false",
    ));
    test.tell("open HERE/good-window")?;
    let end = Instant::now() + std::time::Duration::from_secs(10);
    while test.is("notice")? != "notice true" && Instant::now() < end {
        test.log.quiet(&test.dash, 200);
    }
    checks.push(("a normal one", test.is("notice")?, "notice true"));
    test.tell("button Open it")?;
    test.wait("loaded 4")?;
    checks.push(("which is allowed", test.is("tab")?, "tab 4 of 4"));

    // Even dash itself opens no such thing.
    test.run(&[
        "open file:///C:/Windows/win.ini",
        "open edge://version",
        "open javascript:document.write(1)",
        "open data:text/html,<title>data</title>",
    ])?;
    checks.push(("other addresses", test.is("tab")?, "tab 4 of 4"));
    test.close()?;
    Ok(checks)
}

/// Thousands of new titles, addresses, questions and windows.
fn flood(port: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let mut test = Test::start(port, &home.0, &["plain"])?;
    test.tell("open HERE/flood")?;
    test.wait("title 2 flood")?;
    let mut slowest = 0;
    for _ in 0..12 {
        test.log.quiet(&test.dash, 400);
        let start = Instant::now();
        test.is("tab")?;
        slowest = slowest.max(start.elapsed().as_millis());
    }
    let quick = if slowest < 1000 {
        "in time"
    } else {
        "too late"
    };
    println!("     slowest answer during the flood: {slowest} ms");
    checks.push(("dash answers", quick.into(), "in time"));
    let start = Instant::now();
    test.tell("select 1")?;
    test.is("tab 1 of 2")?;
    test.tell("close 2")?;
    test.log.quiet(&test.dash, 1500);
    checks.push(("the tab closes", test.is("tab")?, "tab 1 of 1"));
    println!("     left after {} ms", start.elapsed().as_millis());
    let data = home.0.join("data");
    test.end(&home.0)?;
    let size: u64 = fs::read_dir(data)?
        .flatten()
        .filter(|file| file.file_name().to_string_lossy().starts_with("dash.db"))
        .filter_map(|file| Some(file.metadata().ok()?.len()))
        .sum();
    println!("     dash's own data afterwards: {} KB", size / 1024);
    let small = if size < 20 << 20 { "small" } else { "large" };
    checks.push(("what dash kept", small.into(), "small"));
    Ok(checks)
}

/// Names that lead out of the folder, and the mark that warns Windows.
fn downloads(port: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let mut test = Test::start(port, &home.0, &["escape"])?;
    test.tell("press a")?;
    test.wait("file 1 done")?;
    let files: Vec<_> = fs::read_dir(home.0.join("downloads"))?.flatten().collect();
    let names: Vec<_> = files
        .iter()
        .map(|file| file.file_name().to_string_lossy().into_owned())
        .collect();
    checks.push(("a file stays in its folder", names.len().to_string(), "1"));
    let clean = names.iter().all(|name| name.is_ascii());
    checks.push(("its name hides nothing", clean.to_string(), "true"));
    let mark = files.first().map(|file| {
        let mut path = file.path().into_os_string();
        path.push(":Zone.Identifier");
        fs::read_to_string(path).is_ok_and(|text| text.contains("ZoneId="))
    });
    println!("     file: {names:?}, marked: {mark:?}");
    checks.push(("marked as from the web", format!("{mark:?}"), "Some(true)"));
    test.close()?;
    Ok(checks)
}

/// Tabs that are closed before the engine has made them.
fn haste(port: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let mut test = Test::start(port, &home.0, &["plain"])?;
    for tab in 2..62 {
        test.tell("open HERE/plain?x")?;
        thread::sleep(std::time::Duration::from_millis(tab % 6 * 15));
        test.tell(&format!("close {tab}"))?;
    }
    let start = Instant::now();
    while test.is("tab")? != "tab 1 of 1" && start.elapsed().as_secs() < 30 {
        test.log.quiet(&test.dash, 200);
    }
    println!(
        "     60 tabs were gone after {} ms",
        start.elapsed().as_millis()
    );
    checks.push(("60 tabs closed at once", test.is("tab")?, "tab 1 of 1"));
    test.tell("open HERE/plain?last")?;
    checks.push((
        "the next one works",
        test.wait("loaded 62")?,
        "loaded 62 true",
    ));
    test.close()?;
    Ok(checks)
}
