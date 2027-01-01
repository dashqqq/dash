//! How long dash moves after a press or a turn of the wheel, and whether a mouse that reports
//! a thousand places a second slows it down. Needs a quiet PC and a screen that is on.

use std::{
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};

use crate::{
    Profile,
    choices::Test,
    hand::{Button, Hand},
    idle, place,
};

/// Longest change of a section.
const SECTION: f64 = 120.;
const FLOOD: Duration = Duration::from_secs(3);

/// On the screen.
type Spot = (i32, i32);

struct Feel {
    test: Test,
    hand: Hand,
    frame: f64,
}

impl Feel {
    /// The times between the frames that dash draws because of `act`, in ms.
    fn frames(&mut self, act: impl FnOnce(&mut Hand) -> Result<()>) -> Result<Vec<f64>> {
        self.test.tell("watch-motion on")?;
        act(&mut self.hand)?;
        thread::sleep(Duration::from_millis(350));
        self.test.tell("watch-motion off")?;
        let line = self.test.wait("frames")?;
        let times = line.split_whitespace().skip(1);
        times.map(|it| it.parse().context("no time")).collect()
    }

    fn report(&self, what: &str, runs: &mut [Vec<f64>]) -> f64 {
        let mut whole: Vec<f64> = runs.iter().map(|it| it.iter().sum()).collect();
        whole.sort_by(f64::total_cmp);
        let mut all: Vec<f64> = runs.concat();
        all.sort_by(f64::total_cmp);
        let on_time = all.iter().filter(|&&it| it <= self.frame * 1.5).count();
        let slowest = whole.last().copied().unwrap_or_default();
        println!(
            "{what}: moves for {:.0} ms (slowest {slowest:.0}), {} frames, {:.1} % on time, \
             slowest frame {:.1} ms",
            whole.get(whole.len() / 2).copied().unwrap_or_default(),
            all.len(),
            on_time as f64 * 100. / all.len().max(1) as f64,
            all.last().copied().unwrap_or_default(),
        );
        slowest
    }
}

/// Up and down the list of sections, a thousand places a second.
fn flood(feel: &mut Feel, process: u32, page: &str, (from, to): (Spot, Spot)) -> Result<()> {
    let ((left, top), (_, low)) = (from, to);
    let mut sent = 0;
    let mut flood = Vec::new();
    let split = idle::sample_while(process, || {
        flood.push(feel.frames(|hand| {
            let start = Instant::now();
            while start.elapsed() < FLOOD {
                // Windows sleeps too long for this, so it waits awake.
                while start.elapsed() < Duration::from_millis(sent) {
                    std::hint::spin_loop();
                }
                sent += 1;
                let step = sent as i32 % 200;
                let part = if step < 100 { step } else { 200 - step };
                hand.point(left, top + (low - top) * part / 100)?;
            }
            Ok(())
        })?);
        Ok(())
    })?;
    println!(
        "{page}: {sent} places in {} s, {}",
        FLOOD.as_secs(),
        idle::describe(&split)
    );
    feel.report("a 1,000 Hz mouse over the sections", &mut flood);
    Ok(())
}

pub fn run(runs: usize, port: u16) -> Result<()> {
    let home = Profile::new()?;
    let test = Test::start(port, &home.0, &["untouched"])?;
    let process = test.dash.running.id();
    let frame = 1000. / place::speed_of_screen(process)?;
    println!("the screen shows a picture every {frame:.2} ms");
    let hand = Hand::new(process)?;
    let mut feel = Feel { test, hand, frame };
    feel.test
        .run(&["test-pointer on", "companion off", "settings"])?;
    thread::sleep(Duration::from_secs(1));

    let sections = ["Start and updates", "Privacy", "Memory and games", "Look"];
    let mut places = Vec::new();
    for name in sections {
        places.push(feel.hand.find(name)?.middle());
    }
    let mut times = Vec::new();
    for _ in 0..runs {
        for &(x, y) in &places {
            times.push(feel.frames(|hand| hand.press_at(x, y, Button::Left).map(drop))?);
        }
    }
    for (at, name) in sections.iter().enumerate() {
        let whole = times.iter().skip(at).step_by(sections.len());
        let whole: Vec<String> = whole
            .map(|it| format!("{:.0}", it.iter().sum::<f64>()))
            .collect();
        println!("    {name}: {} ms", whole.join(", "));
    }
    let section = feel.report("another section", &mut times);

    // The page of the last section, "Look", is longer than its place.
    let (x, y) = feel.hand.find("Light or dark: Light")?.middle();
    let mut times = Vec::new();
    for turn in 0..runs * 4 {
        let by = if turn % 2 == 0 { -120 } else { 120 };
        times.push(feel.frames(|hand| hand.wheel(x, y, by))?);
    }
    feel.report("a notch of the wheel", &mut times);

    // On the page with the pictures of the themes, and on one without.
    flood(&mut feel, process, "Look", (places[0], places[1]))?;
    let (x, y) = places[1];
    feel.hand.press_at(x, y, Button::Left)?;
    thread::sleep(Duration::from_millis(500));
    flood(&mut feel, process, "Privacy", (places[0], places[1]))?;
    let asked = Instant::now();
    feel.test.is("screen")?;
    println!("dash answers {} ms after it", asked.elapsed().as_millis());

    feel.test.end(&home.0)?;
    ensure!(section <= SECTION, "a section took {section:.0} ms");
    Ok(())
}
