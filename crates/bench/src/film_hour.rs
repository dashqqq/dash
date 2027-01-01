//! A long video in front and ten tabs in the background. dash must not grow, stutter or wake up.

use std::{
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};

use crate::{Dash, Profile, glow::frames, idle, keep::Log, median, processes};

const BACKGROUND: [&str; 5] = ["article", "look", "scroll", "links", "story"];

struct Minute {
    own: u64,
    engine: u64,
    handles: u64,
    cpu: f64,
    /// Pictures of the video in a second.
    pictures: f64,
}

pub fn run(port: u16, minutes: u64) -> Result<()> {
    let video = format!("http://127.0.0.1:{port}/video?frames");
    let mut dash = Dash::start_in(Profile::new()?, &["--tab", &video])?;
    let root = dash.running.id();
    let mut log = Log::default();
    log.wait(&dash, "settled")?;
    for page in BACKGROUND.iter().chain(&BACKGROUND) {
        dash.tell(&format!("open http://127.0.0.1:{port}/{page}"))?;
        log.quiet(&dash, 400);
    }
    dash.tell("select 1")?;
    dash.tell("test-focus on")?;
    // The first seconds are for starting, not for playing.
    log.quiet(&dash, 15_000);
    // The page says its number of pictures once a second.
    thread::sleep(Duration::from_secs(3));
    println!("minute   dash MB  WebView2 MB  handles  CPU %  pictures/s");
    let mut all: Vec<Minute> = Vec::new();
    let start = Instant::now();
    while all.len() < minutes as usize {
        let (began, before) = (Instant::now(), frames(&dash));
        let cpu = idle::sample(root, Duration::from_secs(50))?;
        let shown = frames(&dash).saturating_sub(before) as f64;
        let pictures = shown / began.elapsed().as_secs_f64();
        let (own, engine) = processes::held(root)?;
        let minute = Minute {
            own: own.ram,
            engine: engine.ram,
            handles: own.handles + engine.handles,
            cpu: cpu.values().sum(),
            pictures,
        };
        println!(
            "{:>6} {:>9.1} {:>12.1} {:>8} {:>6.2} {:>11.1}",
            all.len() + 1,
            minute.own as f64 / 1048576.,
            minute.engine as f64 / 1048576.,
            minute.handles,
            minute.cpu,
            minute.pictures
        );
        all.push(minute);
        let next = Duration::from_secs(60 * all.len() as u64);
        thread::sleep(next.saturating_sub(start.elapsed()));
    }
    let quarter = all.len() / 4;
    ensure!(quarter > 0, "at least four minutes");
    let mut parts = Vec::new();
    for part in all.chunks(quarter).take(4) {
        let of = |of: fn(&Minute) -> u64| median(part.iter().map(of).collect());
        let (ram, handles) = (of(|it| it.own + it.engine) >> 20, of(|it| it.handles));
        let own = of(|it| it.own) >> 20;
        let cpu = part.iter().map(|it| it.cpu).sum::<f64>() / part.len() as f64;
        println!(
            "quarter {}: median {ram} MB, {own} of them dash, {handles} handles, CPU {cpu:.2} %",
            parts.len() + 1
        );
        parts.push((ram, handles));
    }
    let slowest = all.iter().map(|it| it.pictures).fold(f64::MAX, f64::min);
    let usual = median(all.iter().map(|it| (it.pictures * 10.) as u64).collect()) as f64 / 10.;
    println!("pictures a second: usually {usual:.1}, in the slowest minute {slowest:.1}");
    let (third, last) = (parts[2], parts[3]);
    let level = last.0 <= third.0 + third.0 / 20 && last.1 <= third.1 + third.1 / 20;
    println!("leveled off (last quarter at most 5% above the third): {level}");
    dash.tell("quit")?;
    dash.ended_within(Duration::from_secs(20))?;
    println!("dash closed normally");
    ensure!(level, "it keeps growing");
    ensure!(
        usual > 0. && slowest >= usual * 0.9,
        "the video slowed down"
    );
    Ok(())
}
