//! The companions: whether they react to the user and to dash, and what they cost.

use std::{thread, time::Duration};

use anyhow::{Context, Result, anyhow, ensure};

use crate::{Dash, Profile, idle, keep::Log, processes};

const ALL: [&str; 4] = ["cat", "red-panda", "rhino", "owl"];
/// How long each is measured, in seconds. At rest it lives in bursts, so that takes longer.
const TIMES: [u64; 3] = [15, 45, 10];
/// In points of the whole processor, as in the task manager.
const RESTING: f64 = 0.1;
const ACTIVE: f64 = 1.5;
const MEMORY_MB: f64 = 15.;

pub fn seen(dash: &mut Dash, log: &mut Log) -> Result<(i32, i32, String)> {
    dash.tell("companion where")?;
    let line = log.wait(dash, "companion")?;
    let words: Vec<&str> = line.split(' ').collect();
    let [_, "at", x, y, doing] = words[..] else {
        anyhow::bail!("no companion: {line}");
    };
    Ok((x.parse()?, y.parse()?, doing.to_owned()))
}

/// Asks until it does this.
pub fn until(dash: &mut Dash, log: &mut Log, wanted: &str) -> Result<(i32, i32)> {
    let mut last = String::new();
    for _ in 0..80 {
        let (.., doing) = seen(dash, log)?;
        if doing == wanted {
            // The place is that of the last frame, which may be one behind.
            log.quiet(dash, 50);
            let (x, y, _) = seen(dash, log)?;
            return Ok((x, y));
        }
        last = doing;
        log.quiet(dash, 100);
    }
    anyhow::bail!("expected \"{wanted}\", but it is \"{last}\"")
}

pub fn run(runs: usize, port: u16) -> Result<()> {
    let only_cost = std::env::var_os("DASH_COMPANIONS").is_some();
    for kind in ALL.into_iter().filter(|_| !only_cost) {
        reacts(kind, port).with_context(|| kind.to_owned())?;
        println!(
            "{kind}: pointer, stroke, fright, lift, click, heavy tab, download, sound, offline passed"
        );
    }
    println!("\nCPU in points of the whole processor, median of {runs} rounds");
    // Side by side. Only the time of each one's own processes counts.
    thread::scope(|scope| {
        let layouts = ["sidebar", "strip"];
        let tests = layouts.map(|layout| scope.spawn(move || cost(layout, runs, port)));
        let mut failed = Vec::new();
        for test in tests {
            let result = test.join().map_err(|_| anyhow!("a test panicked"))?;
            failed.extend(result.err().map(|error| format!("{error:#}")));
        }
        ensure!(failed.is_empty(), "{}", failed.join("; "));
        Ok(())
    })
}

fn reacts(kind: &str, port: u16) -> Result<()> {
    let page = |name: &str| format!("http://127.0.0.1:{port}/{name}");
    let (one, two) = (page("untouched"), page("plain"));
    let profile = Profile::new()?;
    let folder = profile.0.join("downloads");
    std::fs::create_dir(&folder)?;
    let folder = folder.display().to_string();
    let mut dash = Dash::start_in(
        profile,
        &["--downloads", &folder, "--tab", &one, "--tab", &two],
    )?;
    let mut log = Log::default();
    log.wait(&dash, "settled")?;
    for step in ["test-pointer on", "test-focus on", "test-hours day here"] {
        dash.tell(step)?;
    }
    if kind == "owl" {
        dash.tell("test-hours night here")?;
    }
    dash.tell(&format!("companion {kind}"))?;
    let (x, y) = until(&mut dash, &mut log, "resting")?;

    dash.tell(&format!("hover {} {y}", x + 60))?;
    log.quiet(&dash, 60);
    // Over the page, and from there straight back onto it. That is no fast hand.
    dash.tell("jump 600 400")?;
    log.quiet(&dash, 60);
    dash.tell(&format!("hover {} {y}", x + 5))?;
    until(&mut dash, &mut log, "perks-up")?;
    until(&mut dash, &mut log, "resting")?;
    for step in 0..24 {
        dash.tell(&format!("hover {} {y}", x + step % 4 * 5 - 8))?;
        log.quiet(&dash, 40);
    }
    until(&mut dash, &mut log, "enjoys-it")?;
    dash.tell(&format!("hover {} {y}", x + 90))?;
    until(&mut dash, &mut log, "resting")?;
    // Both in one go: that is fast.
    dash.tell(&format!("hover {} {y}", x + 91))?;
    dash.tell(&format!("hover {} {y}", x - 40))?;
    dash.tell(&format!("hover {} {y}", x + 91))?;
    until(&mut dash, &mut log, "is-startled")?;
    until(&mut dash, &mut log, "resting")?;

    dash.tell(&format!("lift {x} {y} {} {}", x + 70, y - 200))?;
    let (held_x, held_y) = until(&mut dash, &mut log, "held")?;
    ensure!(held_x > x + 40 && held_y < y - 100, "it was not lifted");
    dash.tell(&format!("let-go {held_x} {held_y}"))?;
    let (x, down) = until(&mut dash, &mut log, "resting")?;
    ensure!((down - y).abs() <= 1, "it did not land on the ground");
    dash.tell(&format!("click {x} {y}"))?;
    until(&mut dash, &mut log, "says-hello")?;
    until(&mut dash, &mut log, "resting")?;

    // Any page is heavy now. The answer is yes, and then no.
    dash.tell("test-care 1")?;
    let (x, y) = until(&mut dash, &mut log, "at-the-heavy-tab")?;
    ensure!(y < down - 200, "it did not go to the tab");
    dash.tell(&format!("click {x} {y}"))?;
    log.quiet(&dash, 400);
    dash.tell("choose Put it to sleep")?;
    log.wait(&dash, "slept 2")?;
    until(&mut dash, &mut log, "napping")?;
    dash.tell("select 2")?;
    log.wait(&dash, "woke 2")?;
    log.quiet(&dash, 1500);
    dash.tell("test-care 1")?;
    let (x, y) = until(&mut dash, &mut log, "at-the-heavy-tab")?;
    dash.tell(&format!("click {x} {y}"))?;
    log.quiet(&dash, 400);
    dash.tell("choose No")?;
    until(&mut dash, &mut log, "resting")?;
    dash.tell("select 1")?;
    log.quiet(&dash, 500);
    dash.tell("test-care 1")?;
    log.quiet(&dash, 3000);
    let (.., doing) = seen(&mut dash, &mut log)?;
    ensure!(doing != "at-the-heavy-tab", "it did not remember the no");

    dash.tell(&format!("open {}", page("get/notes.txt")))?;
    until(&mut dash, &mut log, "cheers")?;
    until(&mut dash, &mut log, "resting")?;
    dash.tell(&format!("open {}", page("audio")))?;
    log.wait(&dash, "loaded 4 true")?;
    log.quiet(&dash, 600);
    dash.tell("type hello")?;
    until(&mut dash, &mut log, "listens")?;
    dash.tell("close 4")?;
    until(&mut dash, &mut log, "resting")?;
    dash.tell("select 1")?;
    dash.tell("test-offline on")?;
    dash.tell("keys f5")?;
    until(&mut dash, &mut log, "offline")?;
    dash.tell("test-offline off")?;
    dash.tell("keys f5")?;
    until(&mut dash, &mut log, "resting")?;

    // Nobody sees it, so it does nothing.
    dash.tell("test-focus off")?;
    dash.tell("stroll")?;
    log.quiet(&dash, 300);
    let before = seen(&mut dash, &mut log)?;
    log.quiet(&dash, 2500);
    ensure!(before == seen(&mut dash, &mut log)?, "it moved unseen");
    dash.tell("quit")?;
    dash.ended_within(Duration::from_secs(15))?;
    Ok(())
}

/// One dash is measured with it off, resting and walking in turn, so that nothing else
/// differs.
fn cost(layout: &str, rounds: usize, port: u16) -> Result<()> {
    let page = format!("http://127.0.0.1:{port}/plain");
    let mut args = vec!["--suspend-after", "2", "--unload-after", "100000"];
    for _ in 0..3 {
        args.extend(["--tab", page.as_str()]);
    }
    let mut dash = Dash::start(&args)?;
    dash.tell("test-focus on")?;
    dash.tell("test-hours day here")?;
    if layout == "strip" {
        dash.tell("layout")?;
    }
    dash.tell("companion off")?;
    // Until the tabs sleep and the nap beside them is over.
    thread::sleep(Duration::from_secs(20));
    let root = dash.running.id();
    // It moves only in the window that is used, and there the screen sets the pace.
    crate::hand::Hand::new(root)?.set_active(true)?;
    let memory =
        || -> Result<f64> { Ok(processes::measure_tree(root)?.root_working_set as f64 / 1048576.) };
    let before = memory()?;
    // All are measured, also after one that costs too much.
    let mut failed = Vec::new();
    for kind in ALL {
        // For trying something out.
        if std::env::var("DASH_COMPANIONS").is_ok_and(|only| only != kind) {
            continue;
        }
        // The owl sleeps by day, and must not be measured asleep.
        let hours = if kind == "owl" { "night" } else { "day" };
        dash.tell(&format!("test-hours {hours} here"))?;
        let mut results = [Vec::new(), Vec::new(), Vec::new()];
        for _ in 0..rounds {
            for (at, (result, seconds)) in results.iter_mut().zip(TIMES).enumerate() {
                dash.tell(&if at == 0 {
                    "companion off".into()
                } else {
                    format!("companion {kind}")
                })?;
                thread::sleep(Duration::from_secs(4));
                let split = idle::sample_while(root, || {
                    for second in 0..seconds {
                        if at == 2 && second % 2 == 0 {
                            dash.tell("stroll")?;
                        }
                        thread::sleep(Duration::from_secs(1));
                    }
                    Ok(())
                })?;
                let what = ["off", "resting", "walking"][at];
                println!("  {kind}, {layout}, {what}: {}", idle::describe(&split));
                result.push(split.values().sum::<f64>());
            }
        }
        let [off, resting, walking] = results.map(middle);
        println!("{kind}, {layout}: off {off:.2}, resting {resting:.2}, walking {walking:.2}");
        if resting - off > RESTING {
            failed.push(format!("{kind} costs too much at rest"));
        }
        if walking - off > ACTIVE {
            failed.push(format!("{kind} costs too much walking"));
        }
    }
    for look in ["glass", "ink", "dusk", "monsoon", "arcade", "dash"] {
        dash.tell(&format!("look {look}"))?;
        for kind in ALL {
            dash.tell(&format!("companion {kind}"))?;
            thread::sleep(Duration::from_millis(300));
        }
    }
    dash.tell("companion off")?;
    thread::sleep(Duration::from_secs(5));
    let more = memory()? - before;
    println!("{layout}: after every companion in every theme, dash itself has {more:.1} MB more");
    ensure!(more < MEMORY_MB, "too much memory");
    ensure!(failed.is_empty(), "{layout}: {}", failed.join(", "));
    Ok(())
}

pub fn middle(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}
