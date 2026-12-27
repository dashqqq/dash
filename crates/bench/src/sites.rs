//! What sleeping frees on real websites, and how long waking takes.

use std::{
    collections::BTreeMap,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};

use crate::{
    Dash, Profile, downloads::end_and_keep, print_header, print_usage, settled_usage, spread,
};

/// Signed out, and none of them needs an account to load.
pub const SITES: [&str; 10] = [
    "https://www.youtube.com",
    "https://github.com",
    "https://web.whatsapp.com",
    "https://mail.google.com",
    "https://docs.google.com/document",
    "https://en.wikipedia.org/wiki/Web_browser",
    "https://www.reddit.com",
    "https://www.bbc.com/news",
    "https://stackoverflow.com/questions",
    "https://developer.mozilla.org/en-US/",
];

/// Tabs must have loaded and settled by then, so that they can be measured awake.
const SUSPEND_AFTER: u64 = 45;

/// `blocking` first turns the ad blocker on in the same profile.
pub fn memory(runs: usize, blocking: bool) -> Result<()> {
    let mut loaded = Vec::new();
    let mut suspended = Vec::new();
    let mut unloaded = Vec::new();
    let mut settled = Vec::new();
    for run in 1..=runs {
        let suspend_after = SUSPEND_AFTER.to_string();
        let mut args = vec![
            "--suspend-after",
            &suspend_after,
            "--unload-after",
            "100000",
        ];
        args.extend(SITES.iter().flat_map(|site| ["--tab", site]));
        let home = Profile::new()?;
        let data = home.0.join("data");
        std::fs::create_dir(&data)?;
        if blocking {
            turn_on_blocking(Profile(data.clone()), &home.0)?;
        }
        let started = Instant::now();
        let mut dash = Dash::start_in(Profile(data), &args)?;
        let root = dash.running.id();
        let mut depth: BTreeMap<u64, String> = BTreeMap::new();
        let mut checks: BTreeMap<u64, String> = BTreeMap::new();

        let wait = Duration::from_secs(SUSPEND_AFTER - 12).saturating_sub(started.elapsed());
        thread::sleep(wait);
        loaded.push(settled_usage(root, Duration::from_secs(1))?);
        let end = Instant::now() + Duration::from_secs(35);
        watch(&dash, end, "suspended", &mut depth, &mut checks);
        let asleep = depth.len();
        suspended.push(settled_usage(root, Duration::from_secs(12))?);

        for tab in 2..=SITES.len() {
            dash.tell(&format!("sleep {tab}"))?;
        }
        let end = Instant::now() + Duration::from_secs(10);
        watch(&dash, end, "unloaded", &mut depth, &mut checks);
        let closed = depth.values().filter(|depth| *depth == "unloaded").count();
        unloaded.push(settled_usage(root, Duration::from_secs(8))?);
        // The engine gives memory back over about half a minute.
        settled.push(settled_usage(root, Duration::from_secs(28))?);
        // Notices a crash that came after the last tab was unloaded.
        while dash.next(Instant::now()).is_ok() {}
        println!("run {run}: {asleep} suspended, then {closed} of 9 unloaded");
        for (tab, check) in &checks {
            if depth.get(tab).is_none_or(|depth| depth != "unloaded") {
                println!("  kept: {} {check}", SITES[*tab as usize - 1]);
            }
        }
    }
    println!();
    print_header();
    print_usage("all loaded", &loaded);
    print_usage("1 active, 9 suspended", &suspended);
    print_usage("9 unloaded, after 10 s", &unloaded);
    print_usage("9 unloaded, after 40 s", &settled);
    Ok(())
}

fn turn_on_blocking(data: Profile, home: &Path) -> Result<()> {
    let zip = std::env::var("DASH_TEST_BLOCKER").context("set DASH_TEST_BLOCKER to the file")?;
    let mut dash = Dash::start_in(data, &[])?;
    dash.wait_for("window")?;
    dash.tell(&format!("blocker-file {zip}"))?;
    dash.wait_for("blocking On")?;
    dash.tell("quit")?;
    dash.ended_within(Duration::from_secs(20))?;
    end_and_keep(dash, home)
}

/// Follows dash's reports until nine tabs reached `wanted`, or the time is up.
fn watch(
    dash: &Dash,
    end: Instant,
    wanted: &str,
    depth: &mut BTreeMap<u64, String>,
    checks: &mut BTreeMap<u64, String>,
) {
    while depth.values().filter(|depth| *depth == wanted).count() < SITES.len() - 1 {
        let Ok((_, line)) = dash.next(end) else {
            return;
        };
        let mut words = line.splitn(3, ' ');
        let (Some(what), Some(tab), Some(rest)) = (words.next(), words.next(), words.next()) else {
            continue;
        };
        let Ok(tab) = tab.parse() else { continue };
        match what {
            "slept" => depth.insert(tab, rest.to_owned()),
            "checked" => checks.insert(tab, rest.to_owned()),
            _ => None,
        };
    }
}

/// Milliseconds from the click to the first new frame of the page.
pub fn wake(runs: usize, port: u16) -> Result<()> {
    let plain = format!("http://127.0.0.1:{port}/article");
    let page = format!("http://localhost:{port}/wake");
    let mut times = [Vec::new(), Vec::new(), Vec::new()];
    for (unload_after, times) in ["100000", "2"].into_iter().zip(times.iter_mut()) {
        let mut dash = Dash::start(&[
            "--suspend-after",
            "1",
            "--unload-after",
            unload_after,
            "--tab",
            &plain,
            "--tab",
            &page,
        ])?;
        let depth = if unload_after == "2" {
            "unloaded"
        } else {
            "suspended"
        };
        for _ in 0..runs {
            dash.wait_for(&format!("slept 2 {depth}"))?;
            thread::sleep(Duration::from_secs(1));
            let start = Instant::now();
            dash.tell("select 2")?;
            dash.wait_for("title 2 painted")?;
            times.push(start.elapsed().as_millis() as u64);
            dash.tell("select 1")?;
        }
    }
    // Real sites depend on the network and the server.
    let real = "https://en.wikipedia.org/wiki/Rust_(programming_language)";
    let mut dash = Dash::start(&[
        "--suspend-after",
        "1",
        "--unload-after",
        "2",
        "--tab",
        &plain,
        "--tab",
        real,
    ])?;
    for _ in 0..runs {
        dash.wait_for("slept 2 unloaded")?;
        let start = Instant::now();
        dash.tell("select 2")?;
        dash.wait_for("ready 2").context("the site did not load")?;
        times[2].push(start.elapsed().as_millis() as u64);
        dash.tell("select 1")?;
    }
    let [suspended, unloaded, real] = times;
    println!("milliseconds from click, median (min to max)");
    println!("suspended page painted           {}", spread(suspended));
    println!("unloaded local page painted      {}", spread(unloaded));
    println!("unloaded Wikipedia page readable {}", spread(real));
    Ok(())
}
