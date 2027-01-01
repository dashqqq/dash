//! Checks how dash reads the colors of a video, and what that costs.

use std::{
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};

use crate::{
    Dash,
    companions::middle,
    idle,
    keep::Log,
    leave::{Checks, print},
    processes,
};

pub fn check(port: u16) -> Result<()> {
    let here = format!("http://127.0.0.1:{port}");
    let mut dash = Dash::start(&["--tab", &format!("{here}/video")])?;
    dash.tell("test-focus off")?;
    let mut log = Log::default();
    log.wait(&dash, "settled")?;
    let mut checks = Checks::new();

    // Nothing happens while dash is in the background.
    let quiet = readings(&dash, 4);
    checks.push(("without focus: colors read", quiet.len().to_string(), "0"));

    dash.tell("test-focus on")?;
    let start = Instant::now();
    let read = readings(&dash, 12);
    checks.push((
        "with focus: colors arrive",
        (read.len() >= 3).to_string(),
        "true",
    ));
    let twice_a_second = read.len() as f64 <= start.elapsed().as_secs_f64() * 2.;
    checks.push(("at most twice a second", twice_a_second.to_string(), "true"));
    let right = read.last().is_some_and(|line| {
        let parts: Vec<i32> = line
            .split(|c: char| !c.is_ascii_digit())
            .filter_map(|part| part.parse().ok())
            .collect();
        // "video", the tab, then left, top and right. The clip is red at the left
        // and blue at the right.
        parts.len() == 10 && parts[1] > parts[3] + 60 && parts[9] > parts[7] + 60
    });
    checks.push(("left is red and right is blue", right.to_string(), "true"));

    // One look is enough when colors may not change over time.
    dash.tell("glow off")?;
    dash.tell("test-still on")?;
    // A reading that was on its way when the light went off does not count.
    readings(&dash, 1);
    dash.tell("glow on")?;
    let still = readings(&dash, 4);
    checks.push(("animations off: colors read", still.len().to_string(), "1"));
    dash.tell("test-still off")?;

    // After all these readings, the page tries what only a click allows.
    dash.tell(&format!("open {here}/plain"))?;
    dash.tell("select 1")?;
    let (_, title) = dash.wait_up_to("title 1 clicked", Duration::from_secs(20))?;
    checks.push((
        "page: was clicked, may open a window, sees dash",
        title[8..].to_owned(),
        "clicked false opens false sees undefined",
    ));

    // Hidden, then asleep.
    dash.tell("select 2")?;
    thread::sleep(Duration::from_secs(1));
    while dash.next(Instant::now()).is_ok() {}
    checks.push((
        "hidden tab: colors read",
        readings(&dash, 4).len().to_string(),
        "0",
    ));
    dash.tell("sleep 1")?;
    dash.wait_for("slept 1")?;
    let mut woke = false;
    let mut read = 0;
    let end = Instant::now() + Duration::from_secs(5);
    while let Ok((_, line)) = dash.next(end) {
        woke |= line.starts_with("woke 1");
        read += usize::from(line.starts_with("video"));
    }
    checks.push((
        "sleeping tab: colors read, woke",
        format!("{read} {woke}"),
        "0 false",
    ));

    // The window stays as it is while the user does not watch one of these.
    for (kind, what) in [
        (
            "shorts",
            "a short that plays under the pointer: colors read",
        ),
        ("link", "a large preview that is a link: colors read"),
        ("named", "a player for previews: colors read"),
        ("ad", "an ad in the player: colors read"),
        ("tiny", "a tiny video: colors read"),
        ("decoration", "a silent video as decoration: colors read"),
        ("brief", "a video that is stopped at once: colors read"),
    ] {
        dash.tell(&format!("open {here}/unwatched/{kind}"))?;
        let count = readings(&dash, 5).len();
        checks.push((what, count.to_string(), "0"));
    }

    // A video that this page may not look into.
    dash.tell(&format!("open {here}/foreign-video"))?;
    let tries = readings(&dash, 7);
    checks.push(("another site's video: tries", tries.len().to_string(), "1"));
    let empty = tries.iter().all(|line| line.ends_with("None"));
    checks.push(("another site's video: no colors", empty.to_string(), "true"));
    print(checks)
}

fn readings(dash: &Dash, seconds: u64) -> Vec<String> {
    let end = Instant::now() + Duration::from_secs(seconds);
    let mut found = Vec::new();
    while let Ok((_, line)) = dash.next(end) {
        if line.starts_with("video") {
            found.push(line);
        }
    }
    found
}

/// How many frames the video has shown so far.
/// How many pictures the video of the first tab has shown, as far as it has said so by now.
pub fn frames(dash: &Dash) -> u64 {
    let mut count = 0;
    while let Ok((_, line)) = dash.next(Instant::now()) {
        if let Some(shown) = line.strip_prefix("title 1 frames ") {
            count = shown.parse().unwrap_or(count);
        }
    }
    count
}

const SAMPLE: u64 = 8;

/// The same playing video with the glow off and on in turn. The video alone
/// varies more than the glow costs, so this takes many pairs, and says how
/// certain the difference is.
pub fn cost(pairs: usize, port: u16) -> Result<()> {
    for layout in ["sidebar", "strip"] {
        let url = format!("http://127.0.0.1:{port}/video?frames");
        let mut dash = Dash::start(&["--tab", &url])?;
        dash.tell("companion off")?;
        dash.tell("test-focus on")?;
        if layout == "strip" {
            dash.tell("layout")?;
        }
        thread::sleep(Duration::from_secs(12));
        let root = dash.running.id();
        let mut cpu = [Vec::new(), Vec::new()];
        let mut memory = [Vec::new(), Vec::new()];
        let mut fewest = u64::MAX;
        for pair in 0..pairs {
            // Off first, then on first, so that a slow drift cancels out.
            for index in [pair % 2, 1 - pair % 2] {
                dash.tell(["glow off", "glow on"][index])?;
                thread::sleep(Duration::from_secs(2));
                let before = frames(&dash);
                let split = idle::sample(root, Duration::from_secs(SAMPLE))?;
                fewest = fewest.min(frames(&dash).saturating_sub(before) / SAMPLE);
                cpu[index].push(split.values().sum::<f64>());
                let used = processes::measure_tree(root)?.root_working_set;
                memory[index].push(used as f64 / 1048576.);
            }
        }
        ensure!(
            fewest >= 15,
            "the video showed only {fewest} frames a second"
        );
        let differences: Vec<f64> = cpu[0]
            .iter()
            .zip(&cpu[1])
            .map(|(off, on)| on - off)
            .collect();
        let mean = |values: &[f64]| values.iter().sum::<f64>() / values.len() as f64;
        let average = mean(&differences);
        let squares: Vec<f64> = differences.iter().map(|d| (d - average).powi(2)).collect();
        let error = (mean(&squares) / (pairs.max(2) - 1) as f64).sqrt();
        println!(
            "{layout}: CPU % off {:.2}, on {:.2}, difference {average:+.2} ± {error:.2} \
             ({pairs} pairs, at least {fewest} frames/s)",
            mean(&cpu[0]),
            mean(&cpu[1]),
        );
        let [off, on] = memory.map(middle);
        println!("  dash's own RAM in MB: off {off:.1}, on {on:.1}");
    }
    Ok(())
}
