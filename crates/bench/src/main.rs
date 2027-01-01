//! Repeatable measurements of dash, Chrome and Edge.
//!
//! Each run uses a new profile. dash is asked to quit. The only process this tool
//! ever stops is one it started and still holds a handle to.

mod again;
mod agent;
mod aligned;
mod attacks;
mod bar;
mod blocking;
mod care;
mod certificate;
mod choices;
mod companions;
mod compare;
mod door;
mod downloads;
mod everyday;
mod fast;
mod feel;
mod film;
mod film_hour;
mod films;
mod glow;
mod guard;
mod hand;
mod hostile;
mod idle;
mod install;
mod keep;
mod kills;
mod leaks;
mod leave;
mod motion;
mod moving;
mod parts;
mod passing;
mod permissions;
mod pictures;
mod place;
mod presses;
mod private;
mod processes;
mod shots;
mod site;
mod sites;
mod soak;
mod speed;
mod suggest;
mod tabs;
mod theme_cost;
mod tools;
mod trust;
mod typing;
mod updates;
mod upgrade;
mod vault;
mod window;

use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use hand::Hand;
use processes::Usage;

const LOAD_LIMIT: Duration = Duration::from_secs(30);
const CHROME: &str = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
const EDGE: &str = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe";

const HELP: &str = "\
usage: bench <what> [--runs N] [--settle SECONDS] [--minutes N]

  states     dash with two tabs, for each background tab state
  browsers   dash, Chrome and Edge with the same two awake tabs
  startup    time from process start to window and to first page
  requests   delay added by inspecting every request
  sleep      check that a page stops, keeps its state, and continues
  keep       check that sleeping loses no text, sound, call or download
  permissions  check the questions of sites, and remembered answers
  choices    check settings, middle clicks, problem pages, keyboard and shutdown
  tabs       check that the selected tab is always seen, with 25 of them
  care       check the memory limit, and making room for games
  hostile    check pages that try to harm dash
  attacks    false addresses, bad file names, lying servers, damaged profiles
  agent      check the window for an agent: hidden orders, fake questions, ways out
  private    check that private windows leave nothing on the disk
  trust      private downloads that are cut off, settings without a page, measuring
  blocking   check the ad blocker, from the file named in DASH_TEST_BLOCKER
  leave      check closing warnings, pinned and linked tabs, and low memory
  typing     check which edits keep a page loaded
  window     check that closing the window asks pages first
  closings   the same many times, one window at a time, with stalls (--runs 100)
  downloads  check the queue, pausing, and downloads after a restart or crash
  tools      why a site does not load, and pages as Markdown
  moving     bookmarks, history and tabs from made-up browsers, and undo
  vault      passwords from an export file: who gets them, and what is on the disk
  bar        the address bar claims something only beside the address of the page
  presses    every button, menu row and tab, pressed as Windows does it
  door       a second start brings the window forward, and what must not get in that way
  install    the installer: install, update, remove (needs DASH_TEST_SETUP, DASH_TEST_OLD_SETUP and DASH_TEST_VERSION)
  parts      what happens to the file of a download that a power cut stopped
  updates    new versions from a pretended GitHub: good, broken, forged and old ones
  shots      pictures of the welcome, both sidebars and an update; needs DASH_TEST_PICTURES
  upgrade    the new setup over the public beta.1 with real data; needs four variables, see upgrade.rs
  passing    which pages on the way to another one stay in the history
  motion     how even animations are, and letters typed during them
  feel       how long sections and the wheel move, and a mouse of 1,000 Hz
  pictures   how many pictures a second dash draws, in a window that is active or not
  repaint    painting only what has changed leaves nothing old on the screen
  suggest    time until the address bar suggests from 50,000 pages
  sites      memory of ten real websites: loaded, suspended and unloaded
  sites-blocking  the same with the ad blocker on; needs DASH_TEST_BLOCKER
  glow       check how the colors of a video are read
  glow-cost  CPU and memory of the light around a video
  idle       CPU use with nine suspended and nine unloaded websites
  companions how they react, and what they cost at rest and walking (--runs 3)
  speed      Smart Speed beside WebView2, Chrome and Edge, with six servers (--runs 5)
  again      the last seconds of a video once more; DASH_AGAIN_FROM: a film of YouTube
  steer      the keys that show it again while another program is in front
  films      saving videos: streams, protected ones, breaks, pauses, crashes
  everyday   folders by kind, files that are there already, checksums, links of a page
  fast       downloads that dash fetches itself: taking over, stops, crashes, changes
  place      the window comes back where it was, and nothing opens on another screen
  aligned    every page is drawn where it belongs: moved, resized, asleep, other windows
  aligned-starts  the same after many starts, ten at a time (--runs 200)
  wake       time to wake a suspended and an unloaded page
  kills      stop dash by force while it saves, downloads and upgrades
  leaks      each feature many times, and what still grows (--runs 500)
  soak       open, sleep, wake and close tabs for hours (--minutes 120)
  theme-cost CPU and memory of a new tab in some themes, and of the gallery (--runs 3)
  film-hour  a video in front of ten tabs: memory, CPU, pictures (--minutes 60)
  compare    memory of dash, Chrome and Edge with 10 and 20 websites

Build dash first: cargo build --release -p app";

struct Settings {
    runs: usize,
    settle: Duration,
    minutes: u64,
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let what = args.next().unwrap_or_default();
    if what.is_empty() && std::env::current_exe()?.ends_with("dash.exe") {
        return upgrade::pretend_broken();
    }
    if what == "guard" {
        return guard::run(&args.collect::<Vec<_>>());
    }
    if what == "--after-dash" {
        return updates::pretend_setup(&std::env::args().skip(1).collect::<Vec<_>>());
    }
    let mut settings = Settings {
        runs: 5,
        settle: Duration::from_secs(8),
        minutes: 120,
    };
    while let Some(arg) = args.next() {
        let value = args.next().context("missing value")?.parse::<u64>()?;
        match arg.as_str() {
            "--runs" => settings.runs = value.max(1) as usize,
            "--minutes" => settings.minutes = value,
            "--settle" => settings.settle = Duration::from_secs(value),
            _ => bail!("unknown option {arg}\n\n{HELP}"),
        }
    }
    let (free, total) = processes::system_memory()?;
    println!(
        "free RAM {:.1} of {:.1} GB, {} runs, settle {} s\n",
        gigabytes(free),
        gigabytes(total),
        settings.runs,
        settings.settle.as_secs()
    );
    let port = site::serve()?;
    match what.as_str() {
        "states" => states(&settings, port),
        "browsers" => browsers(&settings, port),
        "startup" => startup(&settings, port),
        "requests" => requests(&settings, port),
        "sleep" => sleep(port),
        "keep" => keep::run(port),
        "permissions" => permissions::run(port),
        "choices" => choices::run(port),
        "tabs" => tabs::run(port),
        "care" => care::run(port),
        "tools" => tools::run(port),
        "moving" => moving::run(port),
        "vault" => vault::run(port),
        "bar" => bar::run(port),
        "door" => door::run(port),
        "install" => install::run(port),
        "presses" => presses::run(port),
        "hostile" => hostile::run(port),
        "agent" => agent::run(),
        "attacks" => attacks::run(port),
        "private" => private::run(port),
        "trust" => trust::run(port),
        "blocking" => blocking::run(port),
        "leave" => leave::run(port),
        "typing" => typing::run(port),
        "window" => window::run(port),
        "closings" => window::one_by_one(port, settings.runs),
        "downloads" => downloads::run(port),
        "parts" => parts::run(port),
        "passing" => passing::run(port),
        "updates" => updates::run(port),
        "upgrade" => upgrade::run(),
        "shots" => shots::run(port),
        "suggest" => suggest::run(settings.runs, port),
        "motion" => motion::run(settings.runs, port),
        "feel" => feel::run(settings.runs, port),
        "pictures" => pictures::run(port),
        "repaint" => pictures::repaint(port),
        "sites" => sites::memory(settings.runs, false),
        "sites-blocking" => sites::memory(settings.runs, true),
        "companions" => companions::run(settings.runs, port),
        "place" => place::run(port),
        "aligned" => aligned::run(port),
        "aligned-starts" => aligned::starts(port, settings.runs),
        "speed" => speed::run(settings.runs),
        "everyday" => everyday::run(),
        "fast" => fast::run(),
        "films" => films::run(),
        "again" => again::run(port),
        "steer" => again::steer(port),
        "glow" => glow::check(port),
        "glow-cost" => glow::cost(settings.runs, port),
        "idle" => idle::run(settings.runs),
        "leaks" => leaks::run(port, settings.runs),
        "soak" => soak::run(port, settings.minutes),
        "film-hour" => film_hour::run(port, settings.minutes),
        "theme-cost" => theme_cost::run(port, settings.runs),
        "kills" => kills::run(port, settings.runs),
        "compare" => compare::run(settings.runs),
        "wake" => sites::wake(settings.runs, port),
        _ => bail!("{HELP}"),
    }
}

fn articles(port: u16) -> [String; 2] {
    ["127.0.0.1", "localhost"].map(|host| format!("http://{host}:{port}/article"))
}

// Measurements

fn states(settings: &Settings, port: u16) -> Result<()> {
    let tabs = articles(port);
    let cases: [(&str, Option<&str>); 6] = [
        ("no tabs (interface only)", None),
        ("awake", Some("awake")),
        ("hidden", Some("hidden")),
        ("hidden, Low", Some("hidden-low")),
        ("suspended", Some("suspended")),
        ("destroyed", Some("destroyed")),
    ];
    let mut results = vec![Vec::new(); cases.len()];
    // One run of each case in turn, so that drift affects all of them equally.
    for _ in 0..settings.runs {
        for ((_, state), results) in cases.iter().zip(&mut results) {
            let mut args = Vec::new();
            if let Some(state) = state {
                args.extend(["--background", state]);
                args.extend(tabs.iter().flat_map(|tab| ["--tab", tab.as_str()]));
            }
            let dash = Dash::start(&args)?;
            dash.wait_for(if state.is_some() { "settled" } else { "window" })?;
            results.push(settled_usage(dash.running.id(), settings.settle)?);
        }
    }
    print_header();
    for ((name, _), results) in cases.iter().zip(results) {
        print_usage(name, &results);
    }
    Ok(())
}

fn browsers(settings: &Settings, port: u16) -> Result<()> {
    let tabs = articles(port);
    let others: Vec<(&str, &str)> = [("Chrome", CHROME), ("Edge", EDGE)]
        .into_iter()
        .filter(|(_, path)| Path::new(path).exists())
        .collect();
    let mut results = vec![Vec::new(); others.len() + 1];
    for _ in 0..settings.runs {
        let mut args = vec!["--background", "awake"];
        args.extend(tabs.iter().flat_map(|tab| ["--tab", tab.as_str()]));
        let dash = Dash::start(&args)?;
        dash.wait_for("settled")?;
        results[0].push(settled_usage(dash.running.id(), settings.settle)?);
        drop(dash);

        for ((_, path), results) in others.iter().zip(&mut results[1..]) {
            let profile = Profile::new()?;
            let browser = Command::new(path)
                .arg(format!("--user-data-dir={}", profile.0.display()))
                .args(["--no-first-run", "--no-default-browser-check"])
                .args(["--window-size=1200,800"])
                .args(&tabs)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            let browser = Running {
                child: browser,
                profile,
            };
            // They give no "loaded" signal. The pages are local and take under 2 s.
            thread::sleep(Duration::from_secs(4));
            results.push(settled_usage(browser.id(), settings.settle)?);
        }
    }
    print_header();
    print_usage("dash", &results[0]);
    for ((name, _), results) in others.iter().zip(&results[1..]) {
        print_usage(name, results);
    }
    println!("\nBackground tabs in Chrome and Edge are hidden; dash's are kept visible.");
    Ok(())
}

fn startup(settings: &Settings, port: u16) -> Result<()> {
    let page = format!("http://127.0.0.1:{port}/plain");
    let (mut window, mut loaded) = (Vec::new(), Vec::new());
    for _ in 0..settings.runs {
        let dash = Dash::start(&["--tab", &page])?;
        window.push(dash.wait_for("window")?.0);
        loaded.push(dash.wait_for("loaded 1")?.0);
    }
    println!("milliseconds from process start, median (min to max)");
    println!("window open     {}", spread(window));
    println!("page loaded     {}", spread(loaded));
    println!("\nNew profile each run. The disk cache is warm after the first run.");
    Ok(())
}

fn requests(settings: &Settings, port: u16) -> Result<()> {
    let page = format!("http://127.0.0.1:{port}/requests");
    let mut results = [Vec::new(), Vec::new()];
    for _ in 0..settings.runs {
        for (probe, results) in [false, true].into_iter().zip(&mut results) {
            let mut args = vec!["--tab", page.as_str()];
            if probe {
                args.push("--probe-requests");
            }
            let dash = Dash::start(&args)?;
            let (_, line) = dash.wait_for("title 1 us-per-request ")?;
            let value = line.rsplit(' ').next().unwrap_or_default();
            results.push(value.parse::<u64>().context("page reported no time")?);
        }
    }
    let [plain, probed] = results;
    let count = site::REQUEST_COUNT;
    println!("microseconds per request, {count} in turn, median (min to max)");
    println!("not inspected   {}", spread(plain));
    println!("inspected       {}", spread(probed));
    Ok(())
}

fn sleep(port: u16) -> Result<()> {
    let first = format!("http://127.0.0.1:{port}/plain");
    let counter = format!("http://localhost:{port}/counter");
    let dash = Dash::start(&[
        "--background",
        "suspend-resume",
        "--tab",
        &first,
        "--tab",
        &counter,
    ])?;
    let count = |line: &str| line.strip_prefix("title 2 count ")?.parse::<u64>().ok();
    let end = Instant::now() + LOAD_LIMIT;
    let mut before = 0;
    let slept_at = loop {
        let (age, line) = dash.next(end).context("dash never suspended the page")?;
        if let Some(count) = count(&line) {
            before = count;
        } else if let Some(accepted) = line.strip_prefix("suspended 2 ") {
            ensure!(accepted == "true", "the engine refused to suspend");
            break age;
        }
    };
    let (woke_at, line) = dash.wait_for("title 2 count ")?;
    let after = count(&line).context("unreadable count")?;
    let silence = woke_at - slept_at;
    println!("silent for {silence} ms; counter {before} -> {after}");
    ensure!(before > 0, "the page never ran before sleeping");
    ensure!(silence > 4000, "the page kept running while suspended");
    ensure!(after == before + 1, "the page lost its state");
    println!("ok: the page stopped, kept its state, and continued");
    Ok(())
}

fn settled_usage(root: u32, settle: Duration) -> Result<(Usage, f64)> {
    thread::sleep(settle);
    let before = processes::measure_tree(root)?;
    let start = Instant::now();
    thread::sleep(Duration::from_secs(2));
    let after = processes::measure_tree(root)?;
    let cpu = after.cpu_100ns.saturating_sub(before.cpu_100ns) as f64 / 1e7;
    let cores = thread::available_parallelism()?.get() as f64;
    let percent = 100.0 * cpu / start.elapsed().as_secs_f64() / cores;
    Ok((after, percent))
}

// Processes

/// A new, empty profile folder that is deleted afterwards.
struct Profile(PathBuf);

impl Profile {
    fn new() -> Result<Self> {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        // The clock can stand still between two threads, and between two programs.
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "dash-bench-{unique}-{}-{number}",
            std::process::id()
        ));
        std::fs::create_dir(&folder)?;
        Ok(Self(folder))
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        // Browser processes can hold files briefly after they stop.
        for _ in 0..20 {
            if !self.0.exists() || std::fs::remove_dir_all(&self.0).is_ok() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
        eprintln!("could not delete {}", self.0.display());
    }
}

/// Fields drop in order, so the profile is deleted after the processes stop.
struct Running {
    child: Child,
    profile: Profile,
}

impl Running {
    fn id(&self) -> u32 {
        self.child.id()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let started = processes::tree(self.id()).unwrap_or_default();
        // dash understands this. Other browsers were started without an input.
        if let Some(mut input) = self.child.stdin.take() {
            let _ = writeln!(input, "quit");
            let end = Instant::now() + Duration::from_secs(10);
            // Test pages may hold text, so dash can ask first.
            thread::sleep(Duration::from_millis(500));
            let _ = writeln!(input, "close-anyway on");
            while Instant::now() < end && matches!(self.child.try_wait(), Ok(None)) {
                thread::sleep(Duration::from_millis(50));
            }
        }
        // Stops exactly the process this tool created: the handle cannot point to
        // another one, even if its id is reused. Its helpers then end by themselves.
        let _ = self.child.kill();
        let _ = self.child.wait();
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let left = processes::still_running(&started).unwrap_or_default();
            if left.is_empty() {
                return;
            }
            if Instant::now() > end {
                eprintln!("still running, and left alone: {left:?}");
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Allows `--control` in a profile that this tool has filled, see `for_tests.rs` of dash.
fn for_tests(profile: &Path) -> Result<()> {
    ensure!(
        profile.starts_with(std::env::temp_dir()),
        "not a profile of this tool"
    );
    std::fs::write(profile.join("for-tests"), "")?;
    Ok(())
}

/// dash may be the active window, if the test runs on a desktop of its own.
static KEYBOARD: AtomicBool = AtomicBool::new(false);

struct Dash {
    /// Presses and moves like the user's own, once a test needs that.
    hand: Option<Hand>,
    running: Running,
    lines: Receiver<(u64, String)>,
}

impl Dash {
    fn start(args: &[&str]) -> Result<Self> {
        Self::start_in(Profile::new()?, args)
    }

    fn start_in(profile: Profile, args: &[&str]) -> Result<Self> {
        // An older build, to see that a test fails with it.
        let program = match std::env::var_os("DASH_TEST_PROGRAM") {
            Some(program) => PathBuf::from(program),
            None => std::env::current_exe()?.with_file_name("dash.exe"),
        };
        Self::start_other(&program, profile, args)
    }

    fn start_other(program: &Path, profile: Profile, args: &[&str]) -> Result<Self> {
        ensure!(
            program.exists(),
            "{} is missing\n\n{HELP}",
            program.display()
        );
        for_tests(&profile.0)?;
        // Someone may be working on this PC: "--at" puts every window where they are not.
        let place = std::env::var("DASH_TEST_PLACE").ok();
        let at = place.iter().flat_map(|place| ["--at", place]);
        let mut command = Command::new(program);
        command
            .args(at)
            .args(KEYBOARD.load(Ordering::Relaxed).then_some("--keyboard"))
            .args(args)
            .args(["--status", "--control", "--mute"])
            .arg("--profile")
            .arg(&profile.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut child = guard::start(&mut command)?;
        let output = child.stdout.take().context("no output")?;
        let (sender, lines) = mpsc::channel();
        // Windows can be set so that no program comes to the front while another one has the
        // keyboard. Then the window gets the message that it would get, and nobody loses it.
        let own = std::env::var_os("DASH_TEST_ACTIVE").map(|_| child.id());
        thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                let mut parts = line.splitn(3, ' ').skip(1);
                let age = parts.next().and_then(|age| age.parse().ok());
                if let Some(own) = own.filter(|_| line.ends_with(" window")) {
                    place::activate(own);
                }
                if let (Some(age), Some(message)) = (age, parts.next())
                    && sender.send((age, message.to_owned())).is_err()
                {
                    break;
                }
            }
        });
        let running = Running { child, profile };
        Ok(Self {
            hand: None,
            running,
            lines,
        })
    }

    /// Seconds until dash has ended by itself.
    fn ended_within(&mut self, limit: Duration) -> Result<f64> {
        let start = Instant::now();
        while start.elapsed() < limit {
            if let Some(status) = self.running.child.try_wait()? {
                ensure!(status.success(), "dash ended with {status}");
                return Ok(start.elapsed().as_secs_f64());
            }
            thread::sleep(Duration::from_millis(20));
        }
        bail!("dash is still open after {} s", limit.as_secs())
    }

    /// The end of dash's log, to explain a failure.
    fn own_log(&self) -> String {
        let text = self.full_log();
        let lines: Vec<&str> = text.lines().collect();
        lines[lines.len().saturating_sub(40)..].join("\n")
    }

    fn full_log(&self) -> String {
        let folder = self.running.profile.0.join("logs");
        let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
        files
            .filter_map(|file| std::fs::read_to_string(file.path()).ok())
            .collect()
    }

    /// Sends one test command. What a user does with the mouse goes to dash's windows the way
    /// Windows delivers it, never to the inside of dash.
    fn tell(&mut self, command: &str) -> Result<()> {
        let (verb, rest) = command.split_once(' ').unwrap_or((command, ""));
        if hand::VERBS.contains(&verb) {
            let hand = match &mut self.hand {
                Some(hand) => hand,
                none => none.insert(Hand::new(self.running.id())?),
            };
            return hand.act(verb, rest).with_context(|| command.to_owned());
        }
        let input = self.running.child.stdin.as_mut().context("no input")?;
        writeln!(input, "{command}")?;
        Ok(())
    }

    /// Stops the whole measurement if the page engine crashed, because numbers
    /// without an engine look wonderful.
    fn next(&self, end: Instant) -> Result<(u64, String), RecvTimeoutError> {
        let line = self
            .lines
            .recv_timeout(end.saturating_duration_since(Instant::now()))?;
        assert!(
            !line.1.starts_with("failed"),
            "dash {} after {} ms",
            line.1,
            line.0
        );
        Ok(line)
    }

    /// Returns the first message that starts with `prefix`, and its time.
    fn wait_for(&self, prefix: &str) -> Result<(u64, String)> {
        self.wait_up_to(prefix, LOAD_LIMIT)
    }

    fn wait_up_to(&self, prefix: &str, limit: Duration) -> Result<(u64, String)> {
        let end = Instant::now() + limit;
        loop {
            let (age, message) = self
                .next(end)
                .with_context(|| format!("dash did not report \"{prefix}\""))?;
            if message.starts_with(prefix) {
                return Ok((age, message));
            }
        }
    }
}

// Output

fn print_header() {
    println!("median MB (min to max)");
    println!(
        "{:<26}{:>22}{:>22}{:>8}{:>10}{:>7}",
        "", "in RAM", "committed", "root", "processes", "CPU %"
    );
}

fn print_usage(name: &str, results: &[(Usage, f64)]) {
    let values = |get: fn(&Usage) -> u64| results.iter().map(|(usage, _)| get(usage)).collect();
    let mut cpu: Vec<f64> = results.iter().map(|(_, cpu)| *cpu).collect();
    cpu.sort_by(f64::total_cmp);
    println!(
        "{name:<26}{:>22}{:>22}{:>8}{:>10}{:>7.2}",
        spread(values(|usage| usage.working_set >> 20)),
        spread(values(|usage| usage.committed >> 20)),
        median(values(|usage| usage.root_working_set >> 20)),
        median(values(|usage| usage.processes as u64)),
        cpu[cpu.len() / 2],
    );
}

fn median(mut values: Vec<u64>) -> u64 {
    values.sort();
    values[values.len() / 2]
}

fn spread(values: Vec<u64>) -> String {
    let low = values.iter().min().copied().unwrap_or_default();
    let high = values.iter().max().copied().unwrap_or_default();
    format!("{} ({low} to {high})", median(values))
}

fn gigabytes(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1 << 30)
}
