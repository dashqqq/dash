//! Stops dash by force at bad moments. Only the dash that a test started is stopped,
//! through its handle.

use std::{
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, ensure};

use crate::{
    Dash, Profile,
    downloads::{self, end_and_keep},
    keep::Log,
    leave::{Checks, print},
};

pub fn run(port: u16, rounds: usize) -> Result<()> {
    let checks = thread::scope(|scope| {
        let saving = scope.spawn(move || saving(port, rounds));
        let loading = scope.spawn(move || {
            let mut checks = Checks::new();
            for _ in 0..rounds.div_ceil(4) {
                checks.extend(downloads::crash(port)?);
            }
            anyhow::Ok(checks)
        });
        let mut checks = Checks::new();
        for test in [saving, loading] {
            match test.join().map_err(|_| anyhow!("a test panicked"))? {
                Ok(results) => checks.extend(results),
                Err(error) => checks.push(("a whole test", format!("{error:?}"), "an end")),
            }
        }
        checks.extend(upgrading(rounds)?);
        anyhow::Ok(checks)
    })?;
    print(checks)
}

/// Different in each round, without a source of chance.
fn moment(round: usize, longest: u64) -> Duration {
    Duration::from_millis(round as u64 * 7919 % longest)
}

fn restart(data: &Path) -> Result<(Dash, Log)> {
    let mut dash = Dash::start_in(Profile(data.to_owned()), &[])?;
    let mut log = Log::default();
    log.wait(&dash, "window")?;
    log.quiet(&dash, 500);
    // After several crashes dash first asks whether to open the tabs again.
    dash.tell("describe")?;
    if log.wait(&dash, "is tab ")?.contains("notice true") {
        dash.tell("button Restore tabs")?;
        log.quiet(&dash, 500);
    }
    Ok((dash, log))
}

fn tabs(dash: &mut Dash, log: &mut Log) -> Result<usize> {
    dash.tell("describe")?;
    let line = log.wait(dash, "is tab ")?;
    let count = line.split([' ', ',']).nth(4).context("unreadable")?;
    Ok(count.parse()?)
}

/// Tabs open and close, titles and addresses change, settings are switched: then stop.
fn saving(port: u16, rounds: usize) -> Result<Checks> {
    let home = Profile::new()?;
    let data = home.0.join("data");
    fs::create_dir(&data)?;
    let mut lost = 0;
    for round in 1..=rounds {
        let (mut dash, mut log) = restart(&data)?;
        // One tab from each earlier round.
        let there = tabs(&mut dash, &mut log)?;
        if there < round - 1 {
            println!("round {round}: only {there} tabs came back");
            lost += 1;
        }
        dash.tell(&format!("open http://127.0.0.1:{port}/plain?keep{round}"))?;
        // dash saves within a second of the last change.
        log.quiet(&dash, 2500);
        for step in 0..6 {
            dash.tell(&format!(
                "open http://127.0.0.1:{port}/plain?{round}-{step}"
            ))?;
            dash.tell("layout")?;
        }
        log.quiet(&dash, moment(round, 1700).as_millis() as u64);
        dash.running.child.kill()?;
        end_and_keep(dash, &home.0)?;
    }
    let (mut dash, mut log) = restart(&data)?;
    // The saved tabs load when they are selected. Their numbers begin at 1 again.
    let count = tabs(&mut dash, &mut log)?;
    let mut found = vec![0; rounds + 1];
    for tab in 1..=count + 1 {
        dash.tell(&format!("select {tab}"))?;
        dash.tell("describe")?;
        let line = log.wait(&dash, "is tab ")?;
        let round = line
            .rsplit_once("?keep")
            .and_then(|(_, round)| round.parse().ok());
        if let Some(round) = round
            && line.starts_with(&format!("is tab {tab} "))
            && let Some(found) = found.get_mut::<usize>(round)
        {
            *found += 1;
        }
    }
    let missing: Vec<_> = (1..=rounds).filter(|&round| found[round] == 0).collect();
    println!("{rounds} forced stops while saving; {count} tabs at the end");
    dash.tell("quit")?;
    dash.ended_within(Duration::from_secs(20))?;
    end_and_keep(dash, &home.0)?;
    Ok(vec![
        ("starts with fewer tabs", lost.to_string(), "0"),
        ("tabs missing at the end", format!("{missing:?}"), "[]"),
        ("damaged data", damaged(&data)?.to_string(), "false"),
    ])
}

fn damaged(data: &Path) -> Result<bool> {
    let mut files = fs::read_dir(data)?.flatten();
    Ok(files.any(|file| file.file_name().to_string_lossy().contains("damaged")))
}

/// Copies of old profiles, each stopped during the first start with this version.
/// `DASH_OLD_PROFILES` holds one folder for each data format.
fn upgrading(rounds: usize) -> Result<Checks> {
    let Some(old) = std::env::var_os("DASH_OLD_PROFILES") else {
        println!("upgrades: not tested, DASH_OLD_PROFILES is not set");
        return Ok(Checks::new());
    };
    let mut checks = Checks::new();
    let mut failed = Vec::new();
    let mut during = 0;
    for profile in fs::read_dir(&old)? {
        let profile = profile?;
        let name = profile.file_name().to_string_lossy().into_owned();
        let wanted: usize = name
            .rsplit('-')
            .next()
            .and_then(|count| count.parse().ok())
            .context("a folder is named for example v2-5, for five tabs")?;
        for round in 0..=rounds {
            let home = Profile::new()?;
            let data = home.0.join("data");
            copy(&profile.path(), &data)?;
            if round > 0 {
                // The first round is not disturbed.
                let mut dash = Dash::start_in(Profile(data.clone()), &[])?;
                let start = Instant::now();
                let wait = 15 + moment(round, 260).as_millis() as u64;
                thread::sleep(Duration::from_millis(wait));
                dash.running.child.kill()?;
                let backup = fs::read_dir(&data)?.flatten().any(|file| {
                    let name = file.file_name().to_string_lossy().into_owned();
                    name.contains("backup") || name.ends_with("-wal")
                });
                during += usize::from(backup && start.elapsed().as_millis() < 300);
                end_and_keep(dash, &home.0)?;
            }
            let (mut dash, mut log) = restart(&data)?;
            let there = tabs(&mut dash, &mut log)?;
            if there < wanted || damaged(&data)? {
                failed.push(format!("{name} round {round}: {there} of {wanted} tabs"));
            }
            dash.tell("quit")?;
            log.quiet(&dash, 500);
            let _ = dash.tell("close-anyway on");
            dash.ended_within(Duration::from_secs(20))?;
            end_and_keep(dash, &home.0)?;
        }
        println!("{name}: 1 normal upgrade and {rounds} with a forced stop");
    }
    println!("{during} of the stops came after the upgrade had begun to write");
    ensure!(during > 0, "no stop hit the upgrade");
    checks.push(("upgrades that lost something", format!("{failed:?}"), "[]"));
    Ok(checks)
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}
