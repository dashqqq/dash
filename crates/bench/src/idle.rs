//! CPU use while nothing happens, with sleeping tabs. The samples are long,
//! because short ones hit or miss work that happens every few seconds.

use std::{
    collections::{BTreeMap, HashMap},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};

use crate::{Dash, processes, sites::SITES};

/// Seconds that pages get to load and calm down before they are suspended.
const SUSPEND_AFTER: &str = "25";
const LOAD: Duration = Duration::from_secs(30);
/// The engine tidies up for about this long after pages sleep.
const SETTLE: Duration = Duration::from_secs(40);
const SAMPLE: Duration = Duration::from_secs(20);

/// Percent of the whole computer, for each kind of process.
type Split = BTreeMap<&'static str, f64>;

pub fn run(runs: usize) -> Result<()> {
    let mut suspended = Vec::new();
    let mut unloaded = Vec::new();
    for run in 1..=runs {
        let mut args = vec!["--suspend-after", SUSPEND_AFTER, "--unload-after", "100000"];
        args.extend(SITES.iter().flat_map(|site| ["--tab", site]));
        let mut dash = Dash::start(&args)?;
        // As in daily use: dash has the focus, and the companion sits there.
        dash.tell("test-focus on")?;
        dash.tell("glow off")?;
        let mut depths = HashMap::new();
        thread::sleep(LOAD);
        for (depth, results) in [("suspended", &mut suspended), ("unloaded", &mut unloaded)] {
            if depth == "unloaded" {
                for tab in 2..=SITES.len() {
                    dash.tell(&format!("sleep {tab}"))?;
                }
            }
            thread::sleep(SETTLE);
            while let Ok((_, line)) = dash.next(Instant::now()) {
                if let Some((tab, now)) =
                    line.strip_prefix("slept ").and_then(|l| l.split_once(' '))
                {
                    depths.insert(tab.to_owned(), now.to_owned());
                }
            }
            let slept = depths.values().filter(|now| *now == depth).count();
            let split = sample(dash.running.id(), SAMPLE)?;
            println!("run {run}: {slept} of 9 {depth}, {}", describe(&split));
            results.push(split.values().sum::<f64>());
        }
    }
    println!("\nidle CPU %, median (min to max)");
    for (name, mut results) in [("9 suspended", suspended), ("9 unloaded", unloaded)] {
        results.sort_by(f64::total_cmp);
        let (low, high) = (results[0], results[results.len() - 1]);
        println!(
            "{name:<14}{:.2} ({low:.2} to {high:.2})",
            results[results.len() / 2]
        );
    }
    Ok(())
}

pub fn sample(root: u32, time: Duration) -> Result<Split> {
    sample_while(root, || {
        thread::sleep(time);
        Ok(())
    })
}

/// Measures for as long as `work` takes.
pub fn sample_while(root: u32, work: impl FnOnce() -> Result<()>) -> Result<Split> {
    let before: HashMap<_, _> = processes::cpu_times(root)?.into_iter().collect();
    let start = Instant::now();
    work()?;
    let after = processes::cpu_times(root)?;
    let share = 1e7 * start.elapsed().as_secs_f64() * thread::available_parallelism()?.get() as f64;
    ensure!(!after.is_empty(), "dash ended during the measurement");
    let mut split = Split::new();
    for (process, cpu) in after {
        let used = cpu - before.get(&process).copied().unwrap_or_default();
        let kind = processes::kind(process.0, root);
        *split.entry(kind).or_default() += 100. * used as f64 / share;
    }
    Ok(split)
}

pub fn describe(split: &Split) -> String {
    let total: f64 = split.values().sum();
    let parts = split
        .iter()
        .map(|(kind, cpu)| format!("{kind} {cpu:.2}"))
        .collect::<Vec<_>>();
    format!("{total:.2} % ({})", parts.join(", "))
}
