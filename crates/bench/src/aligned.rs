//! Checks that every page is drawn where it belongs. A page is several windows inside each
//! other, and the engine sometimes leaves the one that it draws in beside the others. Then the
//! user sees an empty page, or a part of it, whatever the size of the window.

use std::{
    sync::{
        Barrier,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, ensure};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT},
        UI::{
            HiDpi::{
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
                SetProcessDpiAwarenessContext,
            },
            WindowsAndMessaging::{
                EnumChildWindows, GA_PARENT, GetAncestor, GetClassNameW, GetWindowRect,
                IsWindowVisible, SW_SHOWMAXIMIZED, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE,
                SWP_NOZORDER, SetWindowPos,
            },
        },
    },
    core::BOOL,
};

use crate::{
    Dash, Profile,
    keep::Log,
    leave::{Checks, print},
    place::{put, seen, show, windows_of},
};

/// Where the engine left it in the first case that was seen.
const BESIDE: (i32, i32) = (-292, -98);
const DRAWN: &str = "Intermediate D3D Window";
/// What dash writes to its log when it corrects one.
const BESIDE_LOG: &str = "a page was drawn beside its place";
/// An outer window of a page, directly in a window of dash.
const PAGE: &str = "Chrome_WidgetWin_0";

fn rect(window: HWND) -> RECT {
    let mut rect = RECT::default();
    // SAFETY: It only reads. A window that is gone leaves the zeros.
    let _ = unsafe { GetWindowRect(window, &mut rect) };
    rect
}

fn class(window: HWND) -> String {
    let mut text = [0; 64];
    // SAFETY: The buffer outlives the call, which says how much it has written.
    let count = unsafe { GetClassNameW(window, &mut text) };
    String::from_utf16_lossy(&text[..count.max(0) as usize])
}

fn inside(window: HWND) -> Vec<HWND> {
    unsafe extern "system" fn each(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, which outlives the call.
        unsafe { &mut *(list.0 as *mut Vec<HWND>) }.push(window);
        true.into()
    }
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: `each` is called only before this returns.
    let _ = unsafe { EnumChildWindows(Some(window), Some(each), LPARAM(&raw mut all as isize)) };
    all
}

/// All pages in a window of dash, also those of tabs in the background.
fn pages(window: HWND) -> Vec<HWND> {
    let mut all = inside(window);
    // SAFETY: It only reads.
    all.retain(|&it| class(it) == PAGE && unsafe { GetAncestor(it, GA_PARENT) } == window);
    all
}

fn is_shown(window: HWND) -> bool {
    // SAFETY: It only reads.
    unsafe { IsWindowVisible(window) }.as_bool()
}

/// Where the page belongs in a window, without any bar above it: left, top, and the space
/// that stays free at the right and below.
fn belongs(window: HWND, sidebar: bool) -> [i32; 4] {
    let area = seen(window);
    // SAFETY: It only reads.
    let scale = unsafe { GetDpiForWindow(window) } as f32 / 96.;
    let at = |value: f32| (value * scale).round() as i32;
    let [left, top, free] = match sidebar && (area[2] - area[0]) as f32 / scale >= 680. {
        true => [232., 42., 10.],
        false => [0., 80., 0.],
    };
    [
        area[0] + at(left),
        area[1] + at(top),
        area[2] - at(free),
        area[3] - at(free),
    ]
}

/// Everything that is not in its place, in words. `sidebar` is none where only the windows
/// inside a page are compared with it.
fn astray(window: HWND, sidebar: Option<bool>) -> (usize, Vec<String>) {
    let all = pages(window);
    let mut wrong = Vec::new();
    for &page in &all {
        let outer = rect(page);
        if let Some(sidebar) = sidebar.filter(|_| is_shown(page)) {
            let is = [outer.left, outer.top, outer.right, outer.bottom];
            let should = belongs(window, sidebar);
            // Half a pixel goes one way or the other.
            if is.iter().zip(should).any(|(a, b)| (a - b).abs() > 1) {
                wrong.push(format!("a page is at {is:?} instead of {should:?}"));
            }
        }
        for inner in inside(page) {
            let it = rect(inner);
            let (x, y) = (it.left - outer.left, it.top - outer.top);
            // One that has just been closed has no size.
            if (x, y) != (0, 0) && it.right > it.left {
                let seen = if is_shown(page) { "shown" } else { "hidden" };
                wrong.push(format!(
                    "{} of a {seen} page is off by {x},{y}",
                    class(inner)
                ));
            }
        }
    }
    (all.len(), wrong)
}

/// Waits a moment for what is still on its way. A page that is wrong by itself stays wrong.
fn settled(window: HWND, sidebar: Option<bool>, least: usize) -> String {
    let end = Instant::now() + Duration::from_millis(2500);
    loop {
        let (count, wrong) = astray(window, sidebar);
        if count >= least && wrong.is_empty() {
            return "in place".into();
        }
        if Instant::now() > end {
            return format!("{count} pages, {wrong:?}");
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// Does to all pages in a window what the engine did by accident.
fn push(window: HWND) -> Result<usize> {
    let mut count = 0;
    for page in pages(window) {
        for inner in inside(page) {
            if class(inner) == DRAWN {
                let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
                // SAFETY: It only moves a window of a program that this test has started.
                unsafe { SetWindowPos(inner, None, BESIDE.0, BESIDE.1, 0, 0, flags)? };
                count += 1;
            }
        }
    }
    Ok(count)
}

fn pause(milliseconds: u64) {
    thread::sleep(Duration::from_millis(milliseconds));
}

fn aware() {
    // SAFETY: Called before this program has any window.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

pub fn run(port: u16) -> Result<()> {
    aware();
    let checks = thread::scope(|scope| {
        let parts = [
            scope.spawn(move || put_back(port)),
            scope.spawn(move || sleeps(port)),
            scope.spawn(move || other_windows(port)),
        ];
        let mut checks = Checks::new();
        for part in parts {
            checks.extend(part.join().map_err(|_| anyhow!("a test panicked"))??);
        }
        anyhow::Ok(checks)
    })?;
    print(checks)
}

fn open(port: u16, args: &[&str]) -> Result<(Dash, HWND, Log)> {
    let page = format!("http://127.0.0.1:{port}/plain");
    let mut all = vec!["--tab", &page, "--tab", &page, "--tab", &page];
    all.extend(args);
    let dash = Dash::start(&all)?;
    let mut log = Log::default();
    log.wait(&dash, "window")?;
    log.wait(&dash, "loaded 3")?;
    pause(700);
    let window = windows_of(&[dash.running.id()]);
    let window = window.first().context("dash has no window")?.0;
    Ok((dash, window, log))
}

/// Everything that dash hears about has to put the page right.
fn put_back(port: u16) -> Result<Checks> {
    let mut checks = Checks::new();
    let (mut dash, window, mut log) = open(port, &[])?;
    let mut sidebar = true;
    checks.push((
        "after the start",
        settled(window, Some(true), 3),
        "in place",
    ));
    for what in [
        "another tab is shown",
        "the window is larger",
        "the window is smaller",
        "the tabs go above the page",
        "the window is moved",
        "it is moved to the next screen",
        "a new page is loaded",
        "the window is maximized",
        "and as before",
        "a narrow window",
        "the tabs go beside the page",
        "Find opens and closes",
        "full screen and back",
        "a new tab",
    ] {
        ensure!(push(window)? >= 3, "{what}: no page to push away");
        ensure!(!astray(window, None).1.is_empty(), "{what}: not pushed");
        match what {
            "another tab is shown" => dash.tell("select 2")?,
            "the window is larger" => put(window, [40, 40, 1240, 940])?,
            "the window is smaller" => put(window, [40, 40, 1040, 740])?,
            "the tabs go above the page" | "the tabs go beside the page" => {
                dash.tell("layout")?;
                sidebar = !sidebar;
            }
            "the window is moved" => put(window, [90, 70, 1090, 770])?,
            "it is moved to the next screen" => put(window, [-1040, 60, -40, 760])?,
            "a new page is loaded" => {
                log.0.clear();
                dash.tell(&format!("go http://127.0.0.1:{port}/article"))?;
                log.wait(&dash, "loaded")?;
            }
            "the window is maximized" => show(window, SW_SHOWMAXIMIZED),
            "and as before" => show(window, SW_SHOWNOACTIVATE),
            "a narrow window" => {
                put(window, [60, 60, 600, 960])?;
                let narrow = settled(window, Some(sidebar), 3);
                checks.push(("while it is narrow", narrow, "in place"));
                push(window)?;
                put(window, [60, 60, 1160, 860])?;
            }
            "Find opens and closes" => {
                dash.tell("keys ctrl-f")?;
                pause(400);
                dash.tell("keys escape")?;
            }
            "full screen and back" => {
                dash.tell("fullscreen")?;
                pause(1200);
                dash.tell("fullscreen")?;
                pause(900);
            }
            _ => dash.tell(&format!("open http://127.0.0.1:{port}/plain"))?,
        }
        checks.push((what, settled(window, Some(sidebar), 3), "in place"));
    }
    Ok(checks)
}

fn sleeps(port: u16) -> Result<Checks> {
    let mut checks = Checks::new();
    let args = ["--suspend-after", "2", "--unload-after", "600"];
    let (mut dash, window, mut log) = open(port, &args)?;
    dash.tell("select 1")?;
    // Either can be the first.
    log.wait(&dash, "slept")?;
    log.wait(&dash, "slept")?;
    checks.push(("asleep", settled(window, Some(true), 3), "in place"));
    ensure!(push(window)? >= 3, "no page to push away");
    dash.tell("select 2")?;
    checks.push(("woken", settled(window, Some(true), 3), "in place"));
    drop(dash);

    let args = ["--suspend-after", "1", "--unload-after", "3"];
    let (mut dash, window, mut log) = open(port, &args)?;
    dash.tell("select 1")?;
    for tab in [2, 3] {
        let unloaded = format!("slept {tab} unloaded");
        if !log.0.contains(&unloaded) {
            log.wait(&dash, &unloaded)?;
        }
    }
    checks.push(("unloaded", settled(window, Some(true), 1), "in place"));
    push(window)?;
    log.0.clear();
    dash.tell("select 2")?;
    log.wait(&dash, "loaded 2")?;
    checks.push(("loaded again", settled(window, Some(true), 2), "in place"));
    Ok(checks)
}

/// A page that a page opened, and a private window. `bench agent` looks at the one of an agent.
fn other_windows(port: u16) -> Result<Checks> {
    let mut checks = Checks::new();
    let (mut dash, window, mut log) = open(port, &[])?;
    log.0.clear();
    // It opens a page when somebody types.
    dash.tell(&format!("go http://127.0.0.1:{port}/opener"))?;
    log.wait(&dash, "loaded 1")?;
    dash.tell("focus-page")?;
    pause(400);
    dash.tell("type x")?;
    log.wait(&dash, "loaded 4")?;
    checks.push((
        "a page that a page opened",
        settled(window, Some(true), 4),
        "in place",
    ));
    ensure!(push(window)? >= 4, "no page to push away");
    dash.tell("select 1")?;
    checks.push((
        "and back to the first",
        settled(window, Some(true), 4),
        "in place",
    ));
    dash.tell("private-window")?;
    pause(2500);
    dash.tell(&format!("private open http://127.0.0.1:{port}/plain"))?;
    pause(2500);
    let private = windows_of(&[dash.running.id()]);
    let private = private.iter().map(|(it, _)| *it);
    let private: Vec<_> = private
        .filter(|&it| it != window && !pages(it).is_empty())
        .collect();
    let private = *private.first().context("no private window with a page")?;
    checks.push((
        "private window",
        settled(private, Some(true), 1),
        "in place",
    ));
    ensure!(push(private)? >= 1, "no private page to push away");
    put(private, [80, 90, 1080, 800])?;
    checks.push((
        "private, moved",
        settled(private, Some(true), 1),
        "in place",
    ));

    Ok(checks)
}

/// For `bench agent`: the page of an agent, which belongs to a program of its own.
pub fn of_agent(process: u32) -> Result<Checks> {
    aware();
    let mut checks = Checks::new();
    let all = windows_of(&[process]);
    let window = all.iter().find(|(it, _)| !pages(*it).is_empty());
    let window = window.context("the agent has no page")?.0;
    checks.push((
        "the page of the agent",
        settled(window, None, 1),
        "in place",
    ));
    // The engine may still be making the window that it draws in.
    let end = Instant::now() + Duration::from_secs(5);
    while push(window)? == 0 {
        let inner: Vec<_> = inside(window).into_iter().map(class).collect();
        ensure!(Instant::now() < end, "no page to push away, only {inner:?}");
        pause(50);
    }
    put(window, [70, 60, 1070, 860])?;
    checks.push(("and after moving", settled(window, None, 1), "in place"));
    Ok(checks)
}

#[derive(Default)]
struct Seen {
    starts: AtomicUsize,
    restored: AtomicUsize,
    looked: AtomicUsize,
    bad: AtomicUsize,
    /// How often dash itself found a page beside its place, by its log.
    put_right: AtomicUsize,
}

/// The profile of one place in the row, and whether its tabs are beside the page.
struct Lane {
    number: usize,
    profile: Option<Profile>,
    sidebar: bool,
}

impl Lane {
    fn start(&mut self, port: u16, seen: &Seen) -> Result<()> {
        let page = format!("http://127.0.0.1:{port}/plain");
        let tabs = [
            "--tab", &page, "--tab", &page, "--tab", &page, "--tab", &page,
        ];
        let kept = self.profile.take();
        let is_restored = kept.is_some();
        let (profile, args) = match kept {
            Some(profile) => (profile, &[][..]),
            None => (Profile::new()?, &tabs[..]),
        };
        let mut dash = Dash::start_in(profile, args)?;
        let before = dash.full_log().matches(BESIDE_LOG).count();
        let mut log = Log::default();
        log.wait(&dash, "window")?;
        log.wait(&dash, "loaded")?;
        let window = windows_of(&[dash.running.id()]);
        let window = window.first().context("dash has no window")?.0;
        // At once in some, after a while in others. In all cases that were seen by chance, the
        // tabs moved some seconds after the start.
        pause([3000, 900, 0][self.number / 4]);
        let mut said = Vec::new();
        for step in ["select 2", "layout", "select 3", "select 4", "select 1"] {
            dash.tell(step)?;
            self.sidebar ^= step == "layout";
            pause(350);
            seen.looked.fetch_add(1, Ordering::Relaxed);
            let it = settled(window, Some(self.sidebar), 1);
            if it != "in place" {
                said.push(format!("{step}: {it}"));
            }
        }
        seen.starts.fetch_add(1, Ordering::Relaxed);
        seen.restored
            .fetch_add(is_restored.into(), Ordering::Relaxed);
        if !said.is_empty() {
            seen.bad.fetch_add(1, Ordering::Relaxed);
            println!("place {}: {}", self.number, said.join("; "));
        }
        let folder = dash.running.profile.0.clone();
        let nothing = Profile(folder.join("none"));
        let profile = std::mem::replace(&mut dash.running.profile, nothing);
        dash.tell("quit")?;
        dash.ended_within(Duration::from_secs(20))?;
        dash.running.profile.0 = folder;
        let after = dash.full_log().matches(BESIDE_LOG).count();
        dash.running.profile.0 = profile.0.join("none");
        seen.put_right.fetch_add(after - before, Ordering::Relaxed);
        // Every second one keeps its tabs for the next start.
        if self.number.is_multiple_of(2) {
            self.profile = Some(profile);
        } else {
            self.sidebar = true;
        }
        Ok(())
    }
}

/// Starts dash again and again, twelve at the same moment, because the engine makes its mistake
/// when the PC is busy. Half of the starts have the tabs from last time, the others a new
/// profile. The unfixed dash had 2 bad ones in 108.
pub fn starts(port: u16, runs: usize) -> Result<()> {
    const LANES: usize = 12;
    aware();
    let seen = Seen::default();
    let together = Barrier::new(LANES);
    let started = Instant::now();
    thread::scope(|scope| {
        let lanes: Vec<_> = (0..LANES)
            .map(|number| {
                let (together, seen) = (&together, &seen);
                scope.spawn(move || {
                    let mut lane = Lane {
                        number,
                        profile: None,
                        sidebar: true,
                    };
                    let mut result = Ok(());
                    for _ in 0..runs.div_ceil(LANES) {
                        // The others wait for this one, also after an error.
                        together.wait();
                        if result.is_ok() {
                            result = lane.start(port, seen);
                        }
                    }
                    result
                })
            })
            .collect();
        for lane in lanes {
            lane.join().map_err(|_| anyhow!("a test panicked"))??;
        }
        anyhow::Ok(())
    })?;
    let bad = seen.bad.into_inner();
    println!(
        "{} starts, {} of them with tabs from before; looked {} times, {bad} starts with a page \
         beside its place, {} put right by dash, {:.0} s",
        seen.starts.into_inner(),
        seen.restored.into_inner(),
        seen.looked.into_inner(),
        seen.put_right.into_inner(),
        started.elapsed().as_secs_f64()
    );
    ensure!(bad == 0, "{bad} starts with a page beside its place");
    println!("all checks passed");
    Ok(())
}
