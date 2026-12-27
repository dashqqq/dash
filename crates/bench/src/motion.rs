//! How even dash's animations are, and how soon a typed letter is seen during them.

use std::time::Duration;

use anyhow::{Context, Result, ensure};

use crate::{Dash, keep::Log};

const WORST: f64 = 50.;
const KEY: f64 = 50.;

/// What moves in one round: tabs, menus, the marker of the settings, pages, themes.
const ROUND: [&str; 18] = [
    "settings",
    "section 1",
    "section 2",
    "section 0",
    "new-tab",
    "menu",
    "keys down down down",
    "keys escape",
    "history",
    "bookmarks",
    "tasks",
    "look monsoon",
    "layout",
    "downloads",
    "keys escape",
    "layout",
    "look dash",
    "new-tab",
];

pub fn run(runs: usize, port: u16) -> Result<()> {
    let page = format!("http://127.0.0.1:{port}/untouched");
    let mut dash = Dash::start(&["--tab", &page])?;
    let mut log = Log::default();
    log.wait(&dash, "settled")?;
    log.quiet(&dash, 2000);
    // Every refresh of the screen where dash is. The clock reads a frame a little early or
    // late. It was on time if it came nearer to that refresh than to the next one.
    let frame = 1000. / crate::place::speed_of_screen(dash.running.id())?;
    let on_time = frame * 1.5;
    println!("the screen shows a picture every {frame:.2} ms");

    let mut frames = Vec::new();
    for pace in [400, 90, 40].iter().cycle().take(runs.max(1) * 3) {
        dash.tell("watch-motion on")?;
        for step in ROUND {
            dash.tell(step)?;
            log.quiet(&dash, *pace);
        }
        log.quiet(&dash, 400);
        dash.tell("watch-motion off")?;
        let line = log.wait(&dash, "frames")?;
        for time in line.split_whitespace().skip(1) {
            frames.push(time.parse::<f64>().context("no time")?);
        }
    }

    let mut keys = Vec::new();
    for (index, step) in ROUND.iter().cycle().take(runs.max(1) * 36).enumerate() {
        dash.tell(step)?;
        // In the middle of what that started.
        log.quiet(&dash, 30 + index as u64 * 7 % 60);
        dash.tell(&format!("time-key abc{index}"))?;
        let line = log.wait(&dash, "key")?;
        let time = line.split(' ').nth(1).context("no time")?;
        keys.push(time.parse::<f64>()?);
        log.quiet(&dash, 60);
    }
    dash.tell("quit")?;
    dash.ended_within(Duration::from_secs(15))?;

    for times in [&mut frames, &mut keys] {
        times.sort_by(f64::total_cmp);
        ensure!(times.len() > 20, "only {} measured", times.len());
    }
    let at = |times: &[f64], part: f64| times[((times.len() - 1) as f64 * part) as usize];
    let within = |limit: f64| {
        let good = frames.iter().filter(|&&time| time <= limit).count();
        good as f64 / frames.len() as f64 * 100.
    };
    let (median, slowest) = (at(&frames, 0.5), at(&frames, 1.));
    println!(
        "{} frames while something moved: median {median:.2} ms, 95% {:.2} ms, 99% {:.2} ms, \
         slowest {slowest:.2} ms",
        frames.len(),
        at(&frames, 0.95),
        at(&frames, 0.99),
    );
    println!(
        "at the right refresh of the screen: {:.1} %. By the clock within {frame:.1} ms: {:.1} %",
        within(on_time),
        within(frame),
    );
    println!(
        "{} letters typed during motion: on screen after median {:.1} ms, slowest {:.1} ms",
        keys.len(),
        at(&keys, 0.5),
        at(&keys, 1.),
    );
    ensure!(slowest <= WORST, "a frame took {slowest:.1} ms");
    ensure!(
        at(&keys, 1.) <= KEY,
        "a letter took {:.1} ms",
        at(&keys, 1.)
    );
    ensure!(within(on_time) >= 95., "too few frames were on time");
    Ok(())
}
