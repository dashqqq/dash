//! Checks the memory limit and the care for games. Each part has its own dash.

use std::{thread, time::Duration};

use anyhow::{Context, Result, anyhow, ensure};

use crate::{
    Dash, Profile, companions,
    keep::Log,
    leave::{Checks, print},
};

pub fn run(port: u16) -> Result<()> {
    let checks = thread::scope(|scope| {
        let parts = [limit, game].map(|part| scope.spawn(move || part(port)));
        let mut checks = Checks::new();
        for part in parts {
            checks.extend(part.join().map_err(|_| anyhow!("a test panicked"))??);
        }
        anyhow::Ok(checks)
    })?;
    print(checks)
}

/// What dash uses, its limit, and the tabs in the way.
fn budget(dash: &mut Dash, log: &mut Log) -> Result<(u32, u32, String)> {
    for _ in 0..60 {
        dash.tell("budget")?;
        let line = log.wait(dash, "budget")?;
        let mut words = line.split(' ').skip(1);
        let (used, limit) = (words.next(), words.next());
        // Nothing is known for a while after a page was closed.
        if let (Some(Ok(used)), Some(limit)) = (used.map(str::parse), limit) {
            let held = words.collect::<Vec<_>>().join(" ");
            return Ok((used, limit.parse().unwrap_or_default(), held));
        }
        log.quiet(dash, 1000);
    }
    Err(anyhow!("dash never measured its memory"))
}

fn start(dash: &mut Dash, log: &mut Log) -> Result<()> {
    log.wait(dash, "settled")?;
    // Text in tab 3, sound in tab 4. Then 2 is the one not used for longest.
    for step in ["select 3", "type hello", "select 4", "type hello"] {
        dash.tell(step)?;
        log.quiet(dash, 600);
    }
    for tab in [2, 5, 6, 1] {
        dash.tell(&format!("select {tab}"))?;
        log.quiet(dash, 2500);
    }
    Ok(())
}

fn urls(port: u16) -> [String; 6] {
    ["untouched", "plain", "typed", "audio", "article", "counter"]
        .map(|page| format!("http://127.0.0.1:{port}/{page}"))
}

/// With the usual timers of 5 and 15 minutes, so only the limit can do this.
fn limit(port: u16) -> Result<Checks> {
    let urls = urls(port);
    let args: Vec<_> = urls.iter().flat_map(|url| ["--tab", url]).collect();
    let mut dash = Dash::start(&args)?;
    let mut log = Log::default();
    dash.tell("memory-limit none")?;
    start(&mut dash, &mut log)?;
    let mut checks = Checks::new();
    log.quiet(&dash, 32_000);
    let before = log.0.iter().any(|line| line.starts_with("slept"));
    checks.push(("a tab slept without a limit", before.to_string(), "false"));

    // A little less than now: one or two pages are enough.
    dash.tell("memory-limit 8192")?;
    let (used, ..) = budget(&mut dash, &mut log)?;
    let start = log.0.len();
    dash.tell(&format!("memory-limit {}", used - 5))?;
    log.wait(&dash, "slept 2 unloaded")?;
    log.quiet(&dash, 10_000);
    let first = log.0[start..]
        .iter()
        .filter(|line| line.ends_with("unloaded"));
    checks.push((
        "unloaded at first",
        first.cloned().collect::<Vec<_>>().join(", "),
        "slept 2 unloaded",
    ));

    // One that dash cannot reach.
    dash.tell("memory-limit 64")?;
    log.wait_long(&dash, "slept 5 unloaded", 90)?;
    log.wait_long(&dash, "slept 6 unloaded", 90)?;
    let mut order = log.0.iter().filter(|line| line.ends_with("unloaded"));
    let order = order.by_ref().cloned().collect::<Vec<_>>().join(", ");
    checks.push((
        "order: the longest unused first",
        order,
        "slept 2 unloaded, slept 5 unloaded, slept 6 unloaded",
    ));
    log.quiet(&dash, 32_000);
    checks.push(("tab with text", log.depth(3), "suspended"));
    checks.push(("tab with sound", log.depth(4), "awake"));
    let (_, limit, held) = budget(&mut dash, &mut log)?;
    ensure!(limit == 64, "the limit is {limit}");
    checks.push(("why it stays above", held, "3:Unsaved 4:Awake(Audio)"));
    dash.tell("select 3")?;
    log.wait(&dash, "woke 3")?;
    Ok(checks)
}

/// Only pretended: the test may not take over the screen.
fn game(port: u16) -> Result<Checks> {
    let profile = Profile::new()?;
    let folder = profile.0.join("downloads");
    std::fs::create_dir(&folder)?;
    let folder = folder.to_str().context("odd folder")?.to_owned();
    let urls = urls(port);
    let mut args = vec!["--downloads", &folder];
    args.extend(urls.iter().flat_map(|url| ["--tab", url]));
    let mut dash = Dash::start_in(profile, &args)?;
    let mut log = Log::default();
    start(&mut dash, &mut log)?;
    let mut checks = Checks::new();
    let games = |log: &Log| {
        let lines = log.0.iter().filter(|line| line.starts_with("game "));
        lines.cloned().collect::<Vec<_>>().join(", ")
    };

    dash.tell("test-focus on")?;
    dash.tell("not-game film.exe on")?;
    dash.tell("test-game film.exe")?;
    log.quiet(&dash, 7000);
    checks.push(("a program that is no game", games(&log), ""));
    dash.tell("games off")?;
    dash.tell("test-game game.exe")?;
    log.quiet(&dash, 7000);
    checks.push(("a game while this is switched off", games(&log), ""));

    dash.tell("games on")?;
    log.wait(&dash, "game on")?;
    // Three go at the same time, in any order.
    for tab in [2, 5, 6] {
        if log.depth(tab) == "unloaded" {
            continue;
        }
        log.wait(&dash, &format!("slept {tab} unloaded"))?;
    }
    log.quiet(&dash, 4000);
    checks.push(("tab with text during the game", log.depth(3), "suspended"));
    checks.push(("tab with sound during the game", log.depth(4), "awake"));
    let stopped = log.0.iter().any(|line| line == "audio 4 stopped");
    checks.push(("sound stopped", stopped.to_string(), "false"));
    // It naps beside a tab that fell asleep. Afterwards it hears the sound.
    log.quiet(&dash, 32_000);
    let (x, y, _) = companions::seen(&mut dash, &mut log)?;
    let hover = |dash: &mut Dash| {
        dash.tell(&format!("hover {} {y}", x + 90))?;
        thread::sleep(Duration::from_millis(80));
        dash.tell(&format!("hover {} {y}", x + 5))
    };
    hover(&mut dash)?;
    let mut perked = false;
    for _ in 0..10 {
        log.quiet(&dash, 100);
        perked |= companions::seen(&mut dash, &mut log)?.2 == "perks-up";
    }
    checks.push(("the companion reacts", perked.to_string(), "false"));

    dash.tell("test-game off")?;
    log.wait(&dash, "game off")?;
    hover(&mut dash)?;
    companions::until(&mut dash, &mut log, "perks-up")
        .context("the companion does not react after the game")?;
    dash.tell("select 2")?;
    log.wait(&dash, "woke 2")?;
    // No page objects to being closed, so there is no question.
    dash.tell("quit")?;
    dash.ended_within(Duration::from_secs(15))?;
    Ok(checks)
}
