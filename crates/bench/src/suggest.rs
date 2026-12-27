//! Time from typing in the address bar until matches from a large history are on
//! screen.

use std::time::Duration;

use anyhow::{Context, Result, ensure};

use crate::{Dash, keep::Log};

const PAGES: u32 = 50_000;
/// The most that anyone should wait.
const TARGET: f64 = 50.;

/// One letter matches nearly everything, and the last ones nothing.
const TYPED: [&str; 14] = [
    "s",
    "si",
    "site",
    "page",
    "page 4",
    "page 49",
    "example",
    "e x a m",
    "49999",
    "a",
    "ab",
    "https",
    "zzz",
    "nothing like this",
];

pub fn run(runs: usize, port: u16) -> Result<()> {
    let page = format!("http://127.0.0.1:{port}/untouched");
    let mut dash = Dash::start(&["--tab", &page])?;
    let mut log = Log::default();
    log.wait(&dash, "settled")?;
    dash.tell(&format!("fill-history {PAGES}"))?;
    // The first answer comes only after all of that is stored.
    dash.tell("address warm")?;
    log.wait(&dash, "suggested")?;
    log.quiet(&dash, 1000);

    let (mut times, mut searches) = (Vec::new(), Vec::new());
    for _ in 0..runs {
        for typed in TYPED {
            dash.tell(&format!("address {typed}"))?;
            let line = log.wait(&dash, "suggested")?;
            let mut words = line.split(' ').skip(1);
            let mut time = || anyhow::Ok(words.next().context("no time")?.parse::<f64>()?);
            times.push((time()?, typed));
            searches.push(time()?);
            log.quiet(&dash, 120);
        }
    }
    // Every letter asks again, and only the last answer counts.
    for length in 1..="example page 4".len() {
        dash.tell(&format!("address {}", &"example page 4"[..length]))?;
        std::thread::sleep(Duration::from_millis(30));
    }
    log.quiet(&dash, 500);

    times.sort_by(|a, b| a.0.total_cmp(&b.0));
    let at = |part: f64| times[((times.len() - 1) as f64 * part) as usize].0;
    let (slowest, typed) = times[times.len() - 1];
    println!("history of {PAGES} pages, {} searches", times.len());
    searches.sort_by(f64::total_cmp);
    let search = searches[searches.len() / 2];
    println!("typing to answer: median {search:.1} ms");
    println!(
        "typing to screen: median {:.1} ms, 95% {:.1} ms",
        at(0.5),
        at(0.95)
    );
    println!("slowest {slowest:.1} ms, for \"{typed}\"");
    ensure!(slowest <= TARGET, "slower than {TARGET} ms");
    dash.tell("quit")?;
    dash.ended_within(Duration::from_secs(15))?;
    Ok(())
}
