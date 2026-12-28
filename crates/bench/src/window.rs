//! Checks that closing the window respects "Leave this page?" in every tab.

use std::{
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, anyhow, ensure};

use crate::{
    Dash, Profile,
    keep::Log,
    leave::{Checks, print},
};

const LIMIT: Duration = Duration::from_secs(15);

pub fn run(port: u16) -> Result<()> {
    let checks = thread::scope(|scope| {
        let tests = [asking, hanging, quiet, busy].map(|test| scope.spawn(move || test(port)));
        let mut checks = Checks::new();
        for test in tests {
            checks.extend(test.join().map_err(|_| anyhow!("a test panicked"))??);
        }
        anyhow::Ok(checks)
    })?;
    print(checks)
}

type Case = fn(u16) -> Result<Checks>;

/// The same cases many times, never two windows at once. An answer that arrives, but
/// late, counts as a stall.
pub fn one_by_one(port: u16, runs: usize) -> Result<()> {
    // Name, test, and the seconds that every answer may take. dash waits 5 seconds for
    // a hung page before it asks.
    let cases: [(&str, Case, f64); 5] = [
        ("nothing to ask", quiet, 4.),
        ("questions, cancel, close", asking, 4.),
        ("hung pages", hanging, 8.),
        ("busy window, new page, typing", busy, 4.),
        ("lone Alt in a page", alt, 4.),
    ];
    let mut results: [(usize, usize, usize, f64, String); 5] = Default::default();
    for run in 1..=runs {
        for ((name, case, limit), result) in cases.iter().zip(&mut results) {
            SLOWEST.with_borrow_mut(Vec::clear);
            let start = Instant::now();
            let failed = match case(port) {
                Ok(checks) => checks
                    .iter()
                    .filter(|(_, seen, wanted)| seen != wanted)
                    .map(|(what, seen, _)| format!("{what}: {seen}"))
                    .collect(),
                Err(error) => vec![format!("{error:?}")],
            };
            result.0 += 1;
            if !failed.is_empty() {
                result.1 += 1;
                println!("run {run}, {name}: FAILED {failed:#?}");
            }
            SLOWEST.with_borrow(|answers| {
                for (what, seconds) in answers {
                    if seconds > limit {
                        result.2 += 1;
                        println!("run {run}, {name}: STALL {what} took {seconds:.1} s");
                    }
                    if *seconds > result.3 {
                        (result.3, result.4) = (*seconds, what.clone());
                    }
                }
            });
            if run == 1 {
                println!("{name}: {:.0} s a run", start.elapsed().as_secs_f64());
            }
        }
        if run % 10 == 0 {
            println!("{run} runs done");
        }
    }
    let mut bad = 0;
    println!(
        "\n{:<31}{:>5}{:>8}{:>8}  slowest answer",
        "", "runs", "failed", "stalls"
    );
    for ((name, ..), (runs, failed, stalls, slowest, what)) in cases.iter().zip(&results) {
        println!("{name:<31}{runs:>5}{failed:>8}{stalls:>8}  {slowest:.1} s, {what}");
        bad += failed + stalls;
    }
    ensure!(bad == 0, "{bad} failures or stalls");
    Ok(())
}

thread_local! {
    /// How long dash took for each answer in this case.
    static SLOWEST: std::cell::RefCell<Vec<(String, f64)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Waits for the end of dash and notes the answers.
fn end(mut dash: Dash, log: Log) -> Result<f64> {
    let seconds = dash.ended_within(LIMIT)?;
    SLOWEST.with_borrow_mut(|all| {
        all.extend(log.1);
        all.push(("the end of dash".into(), seconds));
    });
    Ok(seconds)
}

/// Windows opens a menu that nobody sees when Alt is pressed alone. If dash lets it,
/// every page stops answering.
fn alt(port: u16) -> Result<Checks> {
    let mut checks = Checks::new();
    let (mut dash, mut log) = start(port, &["untouched", "guarded"])?;
    type_in(&mut dash, &mut log, 2)?;
    for _ in 0..2 {
        dash.tell("test-alt")?;
        checks.push(("Alt", log.wait(&dash, "alt over")?, "alt over true"));
        dash.tell("quit")?;
        let asked = log.wait(&dash, "window asks for")?;
        checks.push(("asks after Alt", asked, "window asks for 1"));
        dash.tell("close-anyway off")?;
        log.quiet(&dash, 500);
    }
    dash.tell(&format!("open http://127.0.0.1:{port}/plain"))?;
    let loaded = log.wait(&dash, "loaded 3")?;
    checks.push(("a new page after Alt", loaded, "loaded 3 true"));
    dash.tell("quit")?;
    log.wait(&dash, "window asks for")?;
    dash.tell("close-anyway on")?;
    end(dash, log)?;
    Ok(checks)
}

fn start(port: u16, pages: &[&str]) -> Result<(Dash, Log)> {
    let urls: Vec<String> = pages
        .iter()
        .map(|page| format!("http://127.0.0.1:{port}/{page}"))
        .collect();
    let args: Vec<&str> = urls.iter().flat_map(|url| ["--tab", url]).collect();
    let dash = Dash::start_in(Profile::new()?, &args)?;
    let mut log = Log::default();
    log.wait(&dash, "settled")?;
    Ok((dash, log))
}

fn type_in(dash: &mut Dash, log: &mut Log, tab: usize) -> Result<()> {
    dash.tell(&format!("select {tab}"))?;
    log.quiet(dash, 700);
    dash.tell("type hello")?;
    log.quiet(dash, 400);
    Ok(())
}

fn asking(port: u16) -> Result<Checks> {
    let pages = [
        "untouched",
        "guarded",
        "guarded",
        "framed",
        "typed",
        "guarded",
    ];
    let (mut dash, mut log) = start(port, &pages)?;
    for tab in 2..=5 {
        type_in(&mut dash, &mut log, tab)?;
    }
    dash.tell("select 1")?;
    // Tab 6 is untouched, so it has nothing to ask. Tab 3 stays awake.
    for tab in [2, 4, 5] {
        dash.tell(&format!("sleep-anyway {tab}"))?;
        log.wait(&dash, &format!("slept {tab} suspended"))?;
    }
    log.quiet(&dash, 500);

    let mut checks = Checks::new();
    dash.tell("quit")?;
    let asked = log.wait(&dash, "window asks for")?;
    checks.push((
        "tabs that ask: suspended, awake, in a frame",
        asked,
        "window asks for 3",
    ));
    // Both keys mean "Cancel", and Enter does not depend on where the user was.
    for (key, what) in [("enter", "after Enter"), ("escape", "after Escape")] {
        dash.tell(&format!("keys {key}"))?;
        log.quiet(&dash, 1500);
        let open = dash.running.child.try_wait()?.is_none();
        checks.push((what, open.to_string(), "true"));
        dash.tell("quit")?;
        let asked = log.wait(&dash, "window asks for")?;
        checks.push(("asks anew", asked, "window asks for 3"));
    }
    dash.tell("close-anyway off")?;
    log.quiet(&dash, 3000);
    let open = dash.running.child.try_wait()?.is_none();
    checks.push(("window open after Cancel", open.to_string(), "true"));
    let since = Instant::now();
    while log.depth(4) != "suspended" && since.elapsed() < Duration::from_secs(20) {
        log.quiet(&dash, 100);
    }
    println!(
        "asleep again after Cancel: 3 s and {} ms",
        since.elapsed().as_millis()
    );
    checks.push(("suspended tab after Cancel", log.depth(4), "suspended"));
    dash.tell("select 5")?;
    let text = log.wait(&dash, "title 5 text")?;
    checks.push(("text after Cancel", text, "title 5 text hello"));
    let closed = log.0.iter().any(|line| line.starts_with("closes"));
    checks.push(("a tab was closed", closed.to_string(), "false"));

    dash.tell("quit")?;
    let asked = log.wait(&dash, "window asks for")?;
    checks.push(("asked again", asked, "window asks for 3"));
    dash.tell("close-anyway on")?;
    let seconds = end(dash, log)?;
    println!("closed {seconds:.1} s after \"Close anyway\"");
    checks.push(("Close anyway", "closed".into(), "closed"));
    Ok(checks)
}

/// Returns once the page of tab 2 has stopped answering.
fn hang(dash: &mut Dash, log: &mut Log) -> Result<()> {
    dash.tell("select 2")?;
    log.quiet(dash, 700);
    dash.tell("type hello")?;
    log.wait(dash, "title 2 hanging")?;
    log.quiet(dash, 700);
    Ok(())
}

/// A page that never answers, next to one that has a question.
fn hanging(port: u16) -> Result<Checks> {
    let mut checks = Checks::new();
    let (mut dash, mut log) = start(port, &["untouched", "hang", "guarded"])?;
    type_in(&mut dash, &mut log, 3)?;
    hang(&mut dash, &mut log)?;
    dash.tell("quit")?;
    let asked = log.wait(&dash, "window asks for")?;
    checks.push(("next to a hung page", asked, "window asks for 2"));
    dash.tell("close-anyway on")?;
    end(dash, log)?;

    let (mut dash, mut log) = start(port, &["untouched", "hang"])?;
    hang(&mut dash, &mut log)?;
    dash.tell("quit")?;
    // Silence does not mean that nothing would be lost.
    let asked = log.wait(&dash, "window asks for")?;
    checks.push(("only a hung page", asked, "window asks for 1"));
    dash.tell("close-anyway on")?;
    end(dash, log)?;
    Ok(checks)
}

/// Windows can run dash's tasks in the middle of a window update, which GPUI then
/// refuses. That must not cut dash off from its pages.
fn busy(port: u16) -> Result<Checks> {
    let (mut dash, mut log) = start(port, &["untouched", "typed", "guarded"])?;
    let address = format!("http://127.0.0.1:{port}/plain");
    // Pages report while nothing can be updated: loading, titles, checks, timers.
    for _ in 0..3 {
        dash.tell(&format!("open {address}"))?;
        dash.tell("select 2")?;
        dash.tell("test-busy 700")?;
        log.quiet(&dash, 900);
    }
    // Longer than the time between two looks at the tabs, so that one falls into it.
    dash.tell("test-busy 2500")?;
    log.quiet(&dash, 2800);
    type_in(&mut dash, &mut log, 3)?;
    dash.tell("test-busy 700")?;
    dash.tell("sleep-anyway 2")?;
    let mut checks = Checks::new();
    let slept = log.wait(&dash, "slept 2")?;
    checks.push(("busy: a tab still sleeps", slept, "slept 2 suspended"));
    dash.tell(&format!("open {address}"))?;
    let loaded = log.wait(&dash, "loaded 7")?;
    checks.push(("busy: a new page still loads", loaded, "loaded 7 true"));
    dash.tell("quit")?;
    dash.tell("test-busy 700")?;
    let asked = log.wait(&dash, "window asks for")?;
    checks.push(("busy: closing still asks", asked, "window asks for 1"));
    dash.tell("close-anyway on")?;
    end(dash, log)?;
    Ok(checks)
}

fn quiet(port: u16) -> Result<Checks> {
    let (mut dash, log) = start(port, &["untouched", "plain", "article", "typed"])?;
    dash.tell("quit")?;
    let seconds = end(dash, log)?;
    println!("nothing to ask: closed in {seconds:.1} s");
    Ok(vec![("nothing to ask", (seconds < 3.).to_string(), "true")])
}
