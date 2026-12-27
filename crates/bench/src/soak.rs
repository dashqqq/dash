//! Hours of opening, sleeping, waking and closing. What dash uses must level off.

use std::{
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};

use crate::{
    Dash, Profile,
    keep::Log,
    median,
    processes::{self, Held},
};

const PAGES: [&str; 6] = ["article", "typed", "look", "scroll", "links", "counter"];

struct Sample {
    minute: u64,
    hours: f64,
    tabs: f64,
    own: Held,
    engine: Held,
}

/// The slope of the straight line that fits best.
pub fn slope(points: &[(f64, f64)]) -> f64 {
    let count = points.len() as f64;
    let middle = |of: fn(&(f64, f64)) -> f64| points.iter().map(of).sum::<f64>() / count;
    let (x, y) = (middle(|it| it.0), middle(|it| it.1));
    let up: f64 = points.iter().map(|it| (it.0 - x) * (it.1 - y)).sum();
    let across: f64 = points.iter().map(|it| (it.0 - x).powi(2)).sum();
    up / across
}

type Kind = (&'static str, fn(&Held) -> u64);

fn print_growth(name: &str, samples: &[Sample]) {
    if samples.len() < 3 {
        return;
    }
    println!("\ngrowth over {name}, an hour / for 1000 tabs");
    let kinds: [Kind; 5] = [
        ("RAM, KB", |held| held.ram >> 10),
        ("reserved memory, KB", |held| held.committed >> 10),
        ("handles", |held| held.handles),
        ("GDI objects", |held| held.gdi),
        ("USER objects", |held| held.user),
    ];
    for (kind, of) in kinds {
        let line = |by: fn(&Sample) -> f64, whose: fn(&Sample) -> &Held| {
            let points = samples.iter().map(|it| (by(it), of(whose(it)) as f64));
            slope(&points.collect::<Vec<_>>())
        };
        let both = |whose: fn(&Sample) -> &Held| {
            let (hour, tabs) = (
                line(|it| it.hours, whose),
                line(|it| it.tabs / 1000., whose),
            );
            format!("{hour:+.1} / {tabs:+.1}")
        };
        let (dash, engine) = (both(|it| &it.own), both(|it| &it.engine));
        println!("  {kind:<22}dash {dash:<20}WebView2 {engine}");
    }
}

pub fn run(port: u16, minutes: u64) -> Result<()> {
    let first = format!("http://127.0.0.1:{port}/untouched");
    let mut dash = Dash::start_in(
        Profile::new()?,
        &[
            "--suspend-after",
            "2",
            "--unload-after",
            "5",
            "--tab",
            &first,
        ],
    )?;
    let root = dash.running.id();
    let mut log = Log::default();
    log.wait(&dash, "settled")?;
    let start = Instant::now();
    let limit = Duration::from_secs(minutes * 60);
    let mut next = 2;
    let (mut slept, mut unloaded, mut woke) = (0, 0, 0);
    let mut results: Vec<Sample> = Vec::new();
    println!("         dash                                   WebView2");
    println!(
        "minute   RAM KB  reserved  hndl  GDI USER       RAM KB  reserved  hndl  GDI USER  proc   tabs"
    );
    while start.elapsed() < limit {
        let tabs: Vec<usize> = (next..next + PAGES.len()).collect();
        next += PAGES.len();
        for page in PAGES {
            dash.tell(&format!("open http://127.0.0.1:{port}/{page}"))?;
            log.quiet(&dash, 300);
        }
        dash.tell("select 1")?;
        // Long enough for the time limits to close the pages.
        log.quiet(&dash, 9000);
        for tab in &tabs[..3] {
            dash.tell(&format!("select {tab}"))?;
            log.quiet(&dash, 700);
        }
        // dash's own pages are tabs too, with numbers that follow.
        let mut own_pages = Vec::new();
        for page in ["settings", "history"] {
            dash.tell(page)?;
            log.quiet(&dash, 300);
            dash.tell("describe")?;
            let line = log.wait(&dash, "is tab ")?;
            let number = line.split(' ').nth(2).context("unreadable")?;
            own_pages.push(number.parse::<usize>()?);
        }
        next = own_pages.iter().max().map_or(next, |last| last + 1);
        dash.tell("select 1")?;
        log.quiet(&dash, 3000);
        for tab in tabs.iter().chain(&own_pages) {
            dash.tell(&format!("close {tab}"))?;
        }
        log.quiet(&dash, 1000);
        let count = |what: &str| log.0.iter().filter(|line| line.contains(what)).count();
        slept += count(" suspended");
        unloaded += count(" unloaded");
        woke += log
            .0
            .iter()
            .filter(|line| line.starts_with("woke "))
            .count();
        let closing = Instant::now();
        loop {
            dash.tell("describe")?;
            let tabs = log.wait(&dash, "is tab ")?;
            if tabs.starts_with("is tab 1 of 1,") {
                break;
            }
            ensure!(
                closing.elapsed() < Duration::from_secs(20),
                "tabs were left: {tabs}, {:#?}",
                log.0
            );
            log.quiet(&dash, 250);
        }
        log.0.clear();

        let minute = start.elapsed().as_secs() / 60;
        if results.last().is_none_or(|last| minute > last.minute) {
            // The engine gives memory back slowly.
            thread::sleep(Duration::from_secs(5));
            let (own, engine) = processes::held(root)?;
            let show = |held: &Held| {
                format!(
                    "{:>8}{:>10}{:>6}{:>5}{:>5}",
                    held.ram >> 10,
                    held.committed >> 10,
                    held.handles,
                    held.gdi,
                    held.user
                )
            };
            let (dash, engines) = (show(&own), show(&engine));
            println!(
                "{minute:>6} {dash}     {engines}{:>6}{next:>7}",
                engine.processes
            );
            results.push(Sample {
                minute,
                hours: start.elapsed().as_secs_f64() / 3600.,
                tabs: next as f64,
                own,
                engine,
            });
        }
    }
    println!("slept {slept} times, unloaded {unloaded} times, woke {woke} times");
    ensure!(slept > 0 && unloaded > 0 && woke > 0, "tabs did not sleep");
    print_growth("the whole run", &results);
    print_growth("the second half", &results[results.len() / 2..]);
    let quarter = results.len() / 4;
    let part = |at: usize| {
        let part = &results[at * quarter..(at + 1) * quarter];
        (
            median(
                part.iter()
                    .map(|it| (it.own.ram + it.engine.ram) >> 20)
                    .collect(),
            ),
            median(
                part.iter()
                    .map(|it| it.own.handles + it.engine.handles)
                    .collect(),
            ),
            median(
                part.iter()
                    .map(|it| it.own.processes + it.engine.processes)
                    .collect(),
            ),
        )
    };
    if quarter > 0 {
        for at in 0..4 {
            let (ram, handles, processes) = part(at);
            println!(
                "quarter {}: median {ram} MB, {handles} handles, {processes} processes",
                at + 1
            );
        }
        let (half, end) = (part(2), part(3));
        let level = end.0 <= half.0 + half.0 / 20 && end.1 <= half.1 + half.1 / 20;
        println!("leveled off (last quarter at most 5% above the third): {level}");
        ensure!(level, "it keeps growing");
    }
    dash.tell("quit")?;
    dash.ended_within(Duration::from_secs(20))?;
    println!("dash closed normally");
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_slope_is_the_growth_for_each_step() {
        let points = [(0., 5.), (1., 9.), (2., 9.), (3., 13.)];
        assert!((super::slope(&points) - 2.4).abs() < 1e-9);
    }
}
