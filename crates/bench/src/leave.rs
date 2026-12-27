//! Checks "Leave this page?", and the tabs that dash must not unload.

use std::{thread, time::Duration};

use anyhow::{Result, anyhow, ensure};

use crate::{Dash, keep::Log};

pub fn run(port: u16) -> Result<()> {
    // Two separate windows with separate profiles, to save time.
    let (rules, memory) = thread::scope(|scope| {
        let memory = scope.spawn(|| low_memory(port));
        let rules = warnings_and_rules(port);
        (rules, memory.join())
    });
    let mut checks = rules?;
    checks.extend(memory.map_err(|_| anyhow!("the low memory test panicked"))??);

    print(checks)
}

pub fn print(checks: Checks) -> Result<()> {
    let mut failures = 0;
    for (name, seen, wanted) in checks {
        if seen == wanted {
            println!("ok   {name}: {seen}");
        } else {
            failures += 1;
            println!("FAIL {name}: {seen}, expected {wanted}");
        }
    }
    ensure!(failures == 0, "{failures} checks failed");
    println!("all checks passed");
    Ok(())
}

/// What was checked, what happened, and what should have.
pub type Checks = Vec<(&'static str, String, &'static str)>;

fn warnings_and_rules(port: u16) -> Result<Checks> {
    let pages = [
        "127.0.0.1/untouched",
        "127.0.0.1/guarded",
        "127.0.0.1/guarded",
        "127.0.0.1/guarded",
        "127.0.0.1/plain",
        "localhost/plain",
        "127.0.0.1/opener",
        "127.0.0.1/article",
    ];
    let urls = pages.map(|page| {
        let (host, path) = page.split_once('/').unwrap_or_default();
        format!("http://{host}:{port}/{path}")
    });
    let mut args = vec!["--suspend-after", "12", "--unload-after", "16"];
    args.extend(urls.iter().flat_map(|url| ["--tab", url]));
    let mut dash = Dash::start(&args)?;
    let mut log = Log::default();
    log.wait(&dash, "settled")?;
    dash.tell("pin 5 on")?;
    dash.tell("never-sleep 6 on")?;
    for tab in [2, 3, 4, 7] {
        dash.tell(&format!("select {tab}"))?;
        log.quiet(&dash, 600);
        dash.tell("type hello")?;
        log.quiet(&dash, 400);
    }

    let mut checks = Checks::new();
    // Each is asked twice: the first time the user stays, then leaves.
    for (tab, state, name) in [
        (2, "select 2", "selected tab: ask, stay, ask, leave"),
        (3, "select 1", "hidden tab: ask, stay, ask, leave"),
        (4, "sleep 4", "suspended tab: ask, stay, ask, leave"),
    ] {
        dash.tell(state)?;
        if tab == 4 {
            log.wait(&dash, "slept 4 suspended")?;
        }
        log.quiet(&dash, 500);
        let start = log.0.len();
        for (answer, result) in [("off", "stays"), ("on", "closes")] {
            dash.tell(&format!("close {tab}"))?;
            log.wait(&dash, &format!("asks {tab}"))?;
            log.quiet(&dash, 300);
            dash.tell(&format!("leave {answer}"))?;
            log.wait(&dash, &format!("{result} {tab}"))?;
            log.quiet(&dash, 300);
        }
        let seen = log.0[start..].iter().filter_map(|line| {
            let (word, id) = line.split_once(' ')?;
            let wanted = ["asks", "stays", "closes"].contains(&word);
            (wanted && id == tab.to_string()).then_some(word)
        });
        let seen = seen.collect::<Vec<_>>().join(" ");
        checks.push((name, seen, "asks stays asks closes"));
    }

    dash.tell("select 1")?;
    log.quiet(&dash, 24_000);
    checks.push(("pinned tab", log.depth(5), "awake"));
    checks.push(("tab of a site that never sleeps", log.depth(6), "awake"));
    checks.push(("tab that opened a linked tab", log.depth(7), "suspended"));
    checks.push(("linked tab", log.depth(9), "suspended"));
    checks.push(("ordinary tab", log.depth(8), "unloaded"));

    let start = log.0.len();
    dash.tell("sleep 5")?;
    log.wait(&dash, "slept 5 unloaded")?;
    checks.push(("pinned tab after Sleep now", log.depth(5), "unloaded"));
    dash.tell("close 9")?;
    log.wait(&dash, "closes 9")?;
    let asked = log.0[start..].iter().any(|line| line == "asks 9");
    checks.push(("closing an untouched tab asks", asked.to_string(), "false"));
    Ok(checks)
}

/// With the usual timers of 5 and 15 minutes, so only low memory can do this.
fn low_memory(port: u16) -> Result<Checks> {
    let urls = ["untouched", "plain", "typed", "article", "call"]
        .map(|page| format!("http://127.0.0.1:{port}/{page}"));
    let args: Vec<&str> = urls.iter().flat_map(|url| ["--tab", url]).collect();
    let mut dash = Dash::start(&args)?;
    let mut log = Log::default();
    log.wait(&dash, "settled")?;
    // Tab 4 is left before tab 2, so it must go first. dash looks every 2 seconds,
    // so they must be left further apart than that.
    for command in ["select 3", "type hello", "select 4", "select 2", "select 1"] {
        dash.tell(command)?;
        log.quiet(&dash, 2500);
    }
    let start = log.0.len();
    dash.tell("low-memory on")?;
    log.quiet(&dash, Duration::from_secs(42).as_millis() as u64);
    let unloaded: Vec<&str> = log.0[start..]
        .iter()
        .filter_map(|line| line.strip_prefix("slept ")?.strip_suffix(" unloaded"))
        .collect();
    Ok(vec![
        ("low memory: unloaded in order", unloaded.join(" "), "4 2"),
        ("low memory: typed text", log.depth(3), "suspended"),
        ("low memory: call", log.depth(5), "awake"),
    ])
}
