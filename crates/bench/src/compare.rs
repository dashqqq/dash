//! dash, Chrome and Edge with the same ten and twenty websites.

use std::{
    io::{Read, Write},
    net::TcpStream,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};

use crate::{
    CHROME, Dash, EDGE, Profile, Running, print_header, print_usage, processes::Usage,
    settled_usage, sites::SITES,
};

const MORE: [&str; 10] = [
    "https://www.wikipedia.org",
    "https://news.ycombinator.com",
    "https://www.theguardian.com/international",
    "https://www.nasa.gov",
    "https://www.rust-lang.org",
    "https://www.openstreetmap.org",
    "https://archive.org",
    "https://www.imdb.com",
    "https://learn.microsoft.com/en-us/windows/",
    "https://duckduckgo.com",
];
/// All pages have loaded by then.
const LOADED: Duration = Duration::from_secs(75);
/// dash has then closed the pages of its background tabs for a minute.
const LATER: Duration = Duration::from_secs(190);

pub fn run(runs: usize) -> Result<()> {
    let sites: Vec<&str> = SITES.into_iter().chain(MORE).collect();
    for count in [10, 20] {
        let sites = &sites[..count];
        let mut results: [Vec<(Usage, f64)>; 7] = Default::default();
        for run in 1..=runs {
            let [loaded, asleep, unloaded, ..] = &mut results;
            dash(run, sites, [loaded, asleep, unloaded])?;
            let [_, _, _, chrome, chrome_later, edge, edge_later] = &mut results;
            other(run, "Chrome", CHROME, sites, [chrome, chrome_later])?;
            other(run, "Edge", EDGE, sites, [edge, edge_later])?;
        }
        println!("\n{count} tabs");
        print_header();
        let names = [
            "dash, all loaded",
            "dash, others paused",
            "dash, others closed",
            "Chrome, all loaded",
            "Chrome, 2 minutes later",
            "Edge, all loaded",
            "Edge, 2 minutes later",
        ];
        for (name, results) in names.iter().zip(&results) {
            if results.is_empty() {
                println!("{name:<26}  no valid run");
            } else {
                print_usage(&format!("{name} ({})", results.len()), results);
            }
        }
        println!();
    }
    println!(
        "In brackets: valid runs. dash closes pages after 15 minutes by itself; here a test\n\
         command did it. Chrome and Edge can free tabs as well, but later than this test ran."
    );
    Ok(())
}

fn until(start: Instant, time: Duration) {
    thread::sleep(time.saturating_sub(start.elapsed()));
}

fn dash(run: usize, sites: &[&str], results: [&mut Vec<(Usage, f64)>; 3]) -> Result<()> {
    let mut args = vec!["--suspend-after", "90", "--unload-after", "100000"];
    args.extend(sites.iter().flat_map(|site| ["--tab", site]));
    let start = Instant::now();
    let mut dash = Dash::start(&args)?;
    let root = dash.running.id();
    until(start, LOADED);
    let loaded = settled_usage(root, Duration::ZERO)?;
    until(start, Duration::from_secs(112));
    let asleep = settled_usage(root, Duration::ZERO)?;
    for tab in 2..=sites.len() {
        dash.tell(&format!("sleep {tab}"))?;
    }
    until(start, LATER);
    let unloaded = settled_usage(root, Duration::ZERO)?;
    let (mut arrived, mut suspended, mut closed) = (0, 0, 0);
    while let Ok((_, line)) = dash.next(Instant::now()) {
        arrived += usize::from(line.starts_with("loaded "));
        suspended += usize::from(line.starts_with("slept ") && line.ends_with("suspended"));
        closed += usize::from(line.starts_with("slept ") && line.ends_with("unloaded"));
    }
    println!(
        "run {run}, dash: {arrived} loads of {} tabs, {suspended} paused, {closed} closed",
        sites.len()
    );
    // Some sites load twice. Fewer than all means that the numbers are too low.
    if arrived < sites.len() {
        println!("  not valid: not all pages loaded");
        return Ok(());
    }
    for (results, usage) in results.into_iter().zip([loaded, asleep, unloaded]) {
        results.push(usage);
    }
    Ok(())
}

fn other(
    run: usize,
    name: &str,
    path: &str,
    sites: &[&str],
    results: [&mut Vec<(Usage, f64)>; 2],
) -> Result<()> {
    if !Path::new(path).exists() {
        println!("run {run}, {name}: not installed");
        return Ok(());
    }
    let profile = Profile::new()?;
    let start = Instant::now();
    let child = Command::new(path)
        .arg(format!("--user-data-dir={}", profile.0.display()))
        .args([
            "--no-first-run",
            "--no-default-browser-check",
            "--mute-audio",
        ])
        // Edge would sign in with the account of Windows.
        .args(["--disable-sync", "--disable-features=msImplicitSignin"])
        // Only to count the pages at the end.
        .args(["--window-size=1200,800", "--remote-debugging-port=0"])
        .args(sites)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let browser = Running { child, profile };
    until(start, LOADED);
    let loaded = settled_usage(browser.id(), Duration::ZERO)?;
    until(start, LATER);
    let later = settled_usage(browser.id(), Duration::ZERO)?;
    let pages = pages(&browser.profile.0).unwrap_or_default();
    println!(
        "run {run}, {name}: {pages} pages of {} open, {} processes",
        sites.len(),
        loaded.0.processes
    );
    if pages < sites.len() {
        println!("  not valid: not all pages were there");
        return Ok(());
    }
    for (results, usage) in results.into_iter().zip([loaded, later]) {
        results.push(usage);
    }
    Ok(())
}

/// Pages of the web that have loaded far enough to have a title.
fn pages(profile: &Path) -> Result<usize> {
    let file = std::fs::read_to_string(profile.join("DevToolsActivePort"))?;
    let port = file.lines().next().context("no port")?;
    let mut stream = TcpStream::connect(format!("127.0.0.1:{port}"))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    write!(
        stream,
        "GET /json/list HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )?;
    let mut answer = Vec::new();
    // It may keep the connection open.
    let _ = stream.read_to_end(&mut answer);
    let answer = String::from_utf8_lossy(&answer);
    let pages = answer.split("\"description\"").skip(1).filter(|part| {
        part.contains("\"type\": \"page\"")
            && part.contains("\"url\": \"http")
            && !part.contains("\"title\": \"\"")
    });
    Ok(pages.count())
}
