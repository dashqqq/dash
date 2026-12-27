//! Downloads with dash beside those of WebView2, Chrome and Edge, with the same servers.
//!
//! A time runs from the first request at the server to the complete file on the disk. All have
//! a new profile each run, and take turns in who is first. With `DASH_PUBLIC`, five files that
//! companies offer for such tests come over the real internet. Then a time runs from the
//! command, which for Chrome and Edge includes the short program that hands it over.

#[path = "../../speed/tests/common/mod.rs"]
pub mod server;

use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};

use crate::{CHROME, Dash, EDGE, Profile, Running, keep::Log};
use server::{Habits, Site, content};

const MB: u64 = 1 << 20;
const LIMIT: Duration = Duration::from_secs(240);
const WHO: [&str; 4] = ["dash", "WebView2", "Chrome", "Edge"];

fn cases() -> [(&'static str, Habits); 6] {
    let usual = Habits::default();
    [
        (
            "fast server, 300 MB",
            Habits {
                size: 300 * MB,
                ..usual.clone()
            },
        ),
        (
            "2 MB/s for each connection, 40 MB",
            Habits {
                size: 40 * MB,
                each: Some(2 * MB),
                ..usual.clone()
            },
        ),
        (
            "8 MB/s for all together, 40 MB",
            Habits {
                size: 40 * MB,
                together: Some(8 * MB),
                ..usual.clone()
            },
        ),
        (
            "150 ms away, 60 MB",
            Habits {
                size: 60 * MB,
                delay: Duration::from_millis(150),
                ..usual.clone()
            },
        ),
        (
            "60 ms away, 2 % lost, 30 MB",
            Habits {
                size: 30 * MB,
                delay: Duration::from_millis(60),
                loss: 2.,
                ..usual.clone()
            },
        ),
        (
            "8 MB/s each, breaks every 15 MB, 40 MB",
            Habits {
                size: 40 * MB,
                each: Some(8 * MB),
                breaks: Some(15 * MB),
                ..usual
            },
        ),
    ]
}

#[derive(Clone, Copy)]
enum From<'a> {
    Site(&'a Site),
    Public(&'a str),
}

/// Something that can fetch one address after the other.
enum Loader {
    Dash(Box<Dash>, Log),
    Other(Running, &'static str),
}

pub fn run(runs: usize) -> Result<()> {
    if std::env::var("DASH_PUBLIC").is_ok() {
        return public(runs);
    }
    let cases = cases();
    let mut results = vec![[const { Vec::new() }; WHO.len()]; cases.len()];
    let mut faults = Vec::new();
    for run in 0..runs {
        for turn in 0..WHO.len() {
            let who = (run + turn) % WHO.len();
            let home = Profile::new()?;
            let folder = home.0.join("files");
            std::fs::create_dir(&folder)?;
            let Some(mut loader) = loader(WHO[who], &folder)? else {
                continue;
            };
            for (at, (name, habits)) in cases.iter().enumerate() {
                let site = Site::start(habits.clone());
                let fetched = fetch(&mut loader, From::Site(&site), &folder);
                match fetched.and_then(|(file, seconds)| {
                    is_right(&file, habits.size)?;
                    std::fs::remove_file(&file)?;
                    Ok(seconds)
                }) {
                    Ok(seconds) => {
                        println!("run {}, {}, {name}: {seconds:.2} s", run + 1, WHO[who]);
                        results[at][who].push(seconds);
                    }
                    Err(error) => {
                        println!("run {}, {}, {name}: FAILED {error:#}", run + 1, WHO[who]);
                        faults.push((who, name));
                    }
                }
                site.gone.store(true, Ordering::SeqCst);
            }
        }
    }
    table(&cases.each_ref().map(|(name, _)| *name), &results);
    ensure!(faults.iter().all(|(who, _)| *who > 0), "dash lost a file");
    // The one promise about speed.
    let median = |list: &[f64]| list[list.len() / 2];
    let (ours, theirs) = (&results[0][0], &results[0][1]);
    ensure!(!ours.is_empty() && !theirs.is_empty(), "no comparison");
    let more = median(ours) / median(theirs) - 1.;
    println!(
        "on the normal server, dash took {:+.1} % of WebView2's time",
        more * 100.
    );
    ensure!(more <= 0.05, "more than 5 % slower than WebView2");
    Ok(())
}

const PUBLIC: [(&str, &str); 5] = [
    ("OVH, France, 10 MB", "https://proof.ovh.net/files/10Mb.dat"),
    (
        "Cloudflare, near, 20 MB",
        "https://speed.cloudflare.com/__down?bytes=20000000",
    ),
    (
        "Vultr, Bangalore, 105 MB",
        "https://blr-in-ping.vultr.com/vultr.com.100MB.bin",
    ),
    (
        "Vultr, Frankfurt, 105 MB",
        "https://fra-de-ping.vultr.com/vultr.com.100MB.bin",
    ),
    (
        "Vultr, Sydney, 105 MB",
        "https://syd-au-ping.vultr.com/vultr.com.100MB.bin",
    ),
];

/// The same file has to be the same with all of them.
fn public(runs: usize) -> Result<()> {
    let mut results = vec![[const { Vec::new() }; WHO.len()]; PUBLIC.len()];
    let mut right: [Option<(u64, u64)>; PUBLIC.len()] = [None; PUBLIC.len()];
    let mut wrong = 0;
    for run in 0..runs {
        for turn in 0..WHO.len() {
            let who = (run + turn) % WHO.len();
            let home = Profile::new()?;
            let folder = home.0.join("files");
            std::fs::create_dir(&folder)?;
            let Some(mut loader) = loader(WHO[who], &folder)? else {
                continue;
            };
            for (at, (name, url)) in PUBLIC.iter().enumerate() {
                let said = format!("run {}, {}, {name}", run + 1, WHO[who]);
                match fetch(&mut loader, From::Public(url), &folder) {
                    Ok((file, seconds)) => {
                        let sum = sum(&file)?;
                        let same = *right[at].get_or_insert(sum) == sum;
                        wrong += usize::from(!same);
                        println!("{said}: {seconds:.2} s, {} bytes, same: {same}", sum.0);
                        results[at][who].push(seconds);
                    }
                    Err(error) => println!("{said}: FAILED {error:#}"),
                }
                clean(&folder);
                // The sites are not there for us alone.
                thread::sleep(Duration::from_secs(2));
            }
        }
    }
    table(&PUBLIC.map(|(name, _)| name), &results);
    ensure!(wrong == 0, "{wrong} files are not the same");
    Ok(())
}

/// The length and a sum over all bytes.
fn sum(file: &Path) -> Result<(u64, u64)> {
    use std::hash::Hasher;
    let (mut file, mut hash) = (File::open(file)?, std::hash::DefaultHasher::new());
    let (mut size, mut buffer) = (0, vec![0; 1 << 20]);
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            return Ok((size, hash.finish()));
        }
        hash.write(&buffer[..count]);
        size += count as u64;
    }
}

fn table(cases: &[&str], results: &[[Vec<f64>; WHO.len()]]) {
    print!("\n{:<36}", "seconds, median (min to max)");
    WHO.iter().for_each(|who| print!("{who:<24}"));
    println!();
    for (name, all) in cases.iter().zip(results) {
        print!("{name:<36}");
        for list in all {
            let mut list = list.clone();
            list.sort_by(f64::total_cmp);
            let text = match list.as_slice() {
                [] => "never finished".into(),
                [first, .., last] => {
                    format!("{:.2} ({first:.2} to {last:.2})", list[list.len() / 2])
                }
                [one] => format!("{one:.2}"),
            };
            print!("{text:<24}");
        }
        println!();
    }
}

fn loader(who: &'static str, folder: &Path) -> Result<Option<Loader>> {
    let path = match who {
        "dash" | "WebView2" => {
            let mut dash = Dash::start(&["--downloads", &folder.display().to_string()])?;
            let mut log = Log::default();
            log.wait(&dash, "window")?;
            log.quiet(&dash, 2500);
            if who == "WebView2" {
                dash.tell("plain-downloads")?;
            }
            return Ok(Some(Loader::Dash(Box::new(dash), log)));
        }
        "Chrome" => CHROME,
        _ => EDGE,
    };
    if !Path::new(path).exists() {
        println!("{who} is not installed");
        return Ok(None);
    }
    let profile = Profile::new()?;
    let usual = profile.0.join("Default");
    std::fs::create_dir(&usual)?;
    let choices = serde_json::json!({
        "download": {"default_directory": folder, "prompt_for_download": false}
    });
    std::fs::write(usual.join("Preferences"), choices.to_string())?;
    let child = browser(path, &profile.0, "about:blank")?;
    thread::sleep(Duration::from_secs(4));
    Ok(Some(Loader::Other(Running { child, profile }, path)))
}

fn browser(path: &str, profile: &Path, url: &str) -> Result<std::process::Child> {
    let child = Command::new(path)
        .arg(format!("--user-data-dir={}", profile.display()))
        .args([
            "--no-first-run",
            "--no-default-browser-check",
            "--mute-audio",
        ])
        .args(["--disable-sync", "--disable-features=msImplicitSignin"])
        .arg("--window-size=1000,700")
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(child)
}

/// Returns the file, and the seconds it took.
fn fetch(loader: &mut Loader, from: From, folder: &Path) -> Result<(PathBuf, f64)> {
    let told = Instant::now();
    let end = told + LIMIT;
    let url = match from {
        From::Site(site) => site.url(),
        From::Public(url) => url.to_owned(),
    };
    let took = || {
        let begin = match from {
            From::Site(site) => *site.begin.lock().unwrap(),
            From::Public(_) => Some(told),
        };
        let begin = begin.context("nothing was asked for")?;
        anyhow::Ok(begin.elapsed().as_secs_f64())
    };
    match loader {
        Loader::Dash(dash, log) => {
            log.0.clear();
            dash.tell(&format!("open {url}"))?;
            loop {
                log.quiet(dash, 10);
                let has = |what: &str| {
                    let word = |line: &String| line.split(' ').nth(2) == Some(what);
                    log.0
                        .iter()
                        .any(|line| line.starts_with("file ") && word(line))
                };
                if has("done") {
                    let seconds = took()?;
                    return Ok((only_file(folder)?, seconds));
                }
                if has("failed") {
                    clean(folder);
                    bail!("it gave up after {:.1} s", took()?);
                }
                if Instant::now() > end {
                    clean(folder);
                    bail!("not finished");
                }
            }
        }
        Loader::Other(running, path) => {
            // It gives the address to the one that runs, and ends.
            browser(path, &running.profile.0, &url)?.wait()?;
            loop {
                if let Ok(file) = only_file(folder)
                    && file
                        .extension()
                        .is_none_or(|it| it != "crdownload" && it != "tmp")
                {
                    return Ok((file, took()?));
                }
                if Instant::now() > end {
                    clean(folder);
                    bail!("not finished");
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

fn only_file(folder: &Path) -> Result<PathBuf> {
    let mut files = std::fs::read_dir(folder)?.flatten();
    let first = files.next().context("no file")?;
    ensure!(files.next().is_none(), "more than one file");
    Ok(first.path())
}

/// The folder is this test's own.
fn clean(folder: &Path) {
    for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let _ = std::fs::remove_file(file.path());
    }
}

fn is_right(file: &Path, size: u64) -> Result<()> {
    let mut file = File::open(file)?;
    ensure!(file.metadata()?.len() == size, "another size");
    let (mut at, mut buffer) = (0, vec![0; 4 << 20]);
    while at < size {
        let count = buffer.len().min((size - at) as usize);
        file.read_exact(&mut buffer[..count])?;
        ensure!(buffer[..count] == content(1, at, count), "other bytes");
        at += count as u64;
    }
    Ok(())
}
