//! Checks that the window comes back where it was, and that every window of dash stays on the
//! main screen. The windows are moved like Windows itself does it, without mouse or keyboard.

use std::{thread, time::Duration};

use anyhow::{Context, Result, anyhow, ensure};
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
    Graphics::Gdi::{
        ClientToScreen, DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW,
        MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MONITORINFOEXW,
        MonitorFromPoint, MonitorFromWindow,
    },
    UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
        WindowsAndMessaging::{
            EnumWindows, GetClientRect, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId,
            IsWindowVisible, IsZoomed, PostMessageW, SW_SHOWMAXIMIZED, SW_SHOWMINNOACTIVE,
            SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, ShowWindow, WM_ACTIVATE,
            WM_CLOSE,
        },
    },
};
use windows::core::{BOOL, PCWSTR};

use crate::{
    Dash, Profile,
    keep::Log,
    leave::{Checks, print},
    processes,
};

type Edges = [i32; 4];

/// Is there until the last dash that uses it has ended.
struct Kept(Profile);

pub fn run(port: u16) -> Result<()> {
    // SAFETY: Called once, before this program has any window. Without it, Windows would
    // report other numbers on a screen with large text.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let checks = thread::scope(|scope| {
        let other = scope.spawn(move || stays(port));
        let mut checks = comes_back()?;
        checks.extend(other.join().map_err(|_| anyhow!("a test panicked"))??);
        anyhow::Ok(checks)
    })?;
    print(checks)
}

/// As if Windows had made the window of this process the active one.
pub fn activate(process: u32) {
    tell_active(process, true);
}

/// Or as if another program had come to the front.
pub fn deactivate(process: u32) {
    tell_active(process, false);
}

fn tell_active(process: u32, active: bool) {
    for (window, _) in windows_of(&[process]).into_iter().take(1) {
        // SAFETY: A plain message to a window of a program that the bench tool has started.
        let sent =
            unsafe { PostMessageW(Some(window), WM_ACTIVATE, WPARAM(active.into()), LPARAM(0)) };
        if let Err(error) = sent {
            eprintln!("the window was not told whether it is active: {error}");
        }
    }
}

/// How often a second the screen shows a picture that has most of this program's window.
pub fn speed_of_screen(process: u32) -> Result<f64> {
    let windows = windows_of(&[process]);
    let (window, _) = windows.first().context("dash has no window")?;
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: It only asks. Both structures say how large they are and outlive the calls.
    let known = unsafe {
        let screen = MonitorFromWindow(*window, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(screen, (&raw mut info).cast()).as_bool()
            && EnumDisplaySettingsW(
                PCWSTR(info.szDevice.as_ptr()),
                ENUM_CURRENT_SETTINGS,
                &mut mode,
            )
            .as_bool()
    };
    ensure!(
        known && mode.dmDisplayFrequency > 1,
        "the screen is unknown"
    );
    Ok(mode.dmDisplayFrequency.into())
}

/// All visible windows of these processes, largest first, with their edges.
pub fn windows_of(processes: &[u32]) -> Vec<(HWND, Edges)> {
    unsafe extern "system" fn each(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, which outlives the call.
        unsafe { &mut *(list.0 as *mut Vec<HWND>) }.push(window);
        true.into()
    }
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: `each` is called only before this returns.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut all as isize)) };
    let mut all: Vec<_> = all
        .into_iter()
        .filter_map(|window| {
            let (mut owner, mut rect) = (0, RECT::default());
            // SAFETY: The calls only read, and fail cleanly if the window is gone.
            let visible = unsafe {
                GetWindowThreadProcessId(window, Some(&mut owner));
                IsWindowVisible(window).as_bool() && GetWindowRect(window, &mut rect).is_ok()
            };
            let edges = [rect.left, rect.top, rect.right, rect.bottom];
            let area = (rect.right - rect.left) * (rect.bottom - rect.top);
            (visible && area > 0 && processes.contains(&owner)).then_some((window, edges))
        })
        .collect();
    all.sort_by_key(|(_, it)| -i64::from(it[2] - it[0]) * i64::from(it[3] - it[1]));
    all
}

fn main_window(dash: &Dash) -> Result<HWND> {
    let all = windows_of(&[dash.running.id()]);
    Ok(all.first().context("dash has no window")?.0)
}

/// What can be seen of it, without the border for the mouse.
pub fn seen(window: HWND) -> Edges {
    let (mut rect, mut corner) = (RECT::default(), POINT::default());
    // SAFETY: Both only read.
    unsafe {
        let _ = GetClientRect(window, &mut rect);
        let _ = ClientToScreen(window, &mut corner);
    }
    [
        corner.x,
        corner.y,
        corner.x + rect.right,
        corner.y + rect.bottom,
    ]
}

pub fn title(window: HWND) -> String {
    let mut text = [0; 64];
    // SAFETY: The buffer outlives the call, which says how much it has written.
    let count = unsafe { GetWindowTextW(window, &mut text) };
    String::from_utf16_lossy(&text[..count.max(0) as usize])
}

fn free() -> Result<Edges> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: The main screen is always at 0, 0, and the structure has its size.
    let known = unsafe {
        let main = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        GetMonitorInfoW(main, &mut info).as_bool()
    };
    ensure!(known, "Windows does not know the main screen");
    let it = info.rcWork;
    Ok([it.left, it.top, it.right, it.bottom])
}

fn inside(edges: Edges, free: Edges) -> bool {
    edges[0] >= free[0] && edges[1] >= free[1] && edges[2] <= free[2] && edges[3] <= free[3]
}

pub fn put(window: HWND, [left, top, right, bottom]: Edges) -> Result<()> {
    // SAFETY: It only moves a window that this test has started.
    unsafe {
        let flags = SWP_NOACTIVATE | SWP_NOZORDER;
        SetWindowPos(window, None, left, top, right - left, bottom - top, flags)?;
    }
    settle();
    Ok(())
}

pub fn show(window: HWND, how: windows::Win32::UI::WindowsAndMessaging::SHOW_WINDOW_CMD) {
    // SAFETY: The window belongs to a dash that this test has started.
    let _ = unsafe { ShowWindow(window, how) };
    settle();
}

fn settle() {
    thread::sleep(Duration::from_millis(900));
}

fn open(profile: &Kept, screens: &str) -> Result<(Dash, HWND)> {
    let folder = profile.0.0.join("data");
    std::fs::create_dir_all(&folder)?;
    let mut dash = Dash::start_in(Profile(folder.clone()), &["--remember", screens])?;
    // The folder must outlive this dash.
    let nothing = Profile(folder.join("none"));
    std::mem::forget(std::mem::replace(&mut dash.running.profile, nothing));
    Log::default().wait(&dash, "window")?;
    settle();
    let window = main_window(&dash)?;
    Ok((dash, window))
}

fn close(mut dash: Dash) -> Result<()> {
    dash.tell("quit")?;
    dash.ended_within(Duration::from_secs(15))?;
    Ok(())
}

fn comes_back() -> Result<Checks> {
    let mut checks = Checks::new();
    let mut check = |what, seen: String, wanted: String| checks.push((what, seen, wanted.leak()));
    let text = |edges: Edges| format!("{edges:?}");
    let profile = Kept(Profile::new()?);
    let free = free()?;

    let (dash, window) = open(&profile, "1")?;
    let first = seen(window);
    check(
        "first start: all of it in view",
        inside(first, free).to_string(),
        "true".into(),
    );
    let size = [first[2] - first[0], first[3] - first[1]];
    let wish = [1200.min(free[2] - free[0]), 800.min(free[3] - free[1])];
    check(
        "first start: size",
        format!("{size:?}"),
        format!("{wish:?}"),
    );
    put(window, [150, 90, 1090, 790])?;
    let here = seen(window);
    close(dash)?;

    for _ in 0..3 {
        let (dash, window) = open(&profile, "1")?;
        check(
            "moved: the same place after a restart",
            text(seen(window)),
            text(here),
        );
        close(dash)?;
    }

    let (dash, window) = open(&profile, "1")?;
    show(window, SW_SHOWMAXIMIZED);
    close(dash)?;
    let (dash, window) = open(&profile, "1")?;
    // SAFETY: It only reads.
    let large = unsafe { IsZoomed(window) }.as_bool();
    check(
        "maximized: comes back maximized",
        large.to_string(),
        "true".into(),
    );
    check(
        "maximized: on the main screen",
        text(seen(window)),
        text(free),
    );
    show(window, SW_SHOWNOACTIVATE);
    check(
        "maximized: then as large as before",
        text(seen(window)),
        text(here),
    );
    // Hidden in the taskbar, it is nowhere.
    show(window, SW_SHOWMINNOACTIVE);
    close(dash)?;

    let (mut dash, window) = open(&profile, "1")?;
    check(
        "minimized: comes back in its old place",
        text(seen(window)),
        text(here),
    );
    dash.tell("fullscreen")?;
    settle();
    let full = seen(window);
    close(dash)?;
    let (dash, window) = open(&profile, "1")?;
    check(
        "full screen: was seen",
        (full != here).to_string(),
        "true".into(),
    );
    check(
        "full screen: comes back as a window",
        text(seen(window)),
        text(here),
    );
    // Mostly below the lower edge.
    put(window, [700, free[3] - 60, 1500, free[3] + 540])?;
    close(dash)?;
    let (dash, window) = open(&profile, "1")?;
    check(
        "hung over the edge: in view",
        inside(seen(window), free).to_string(),
        "true".into(),
    );
    put(window, [150, 90, 1090, 790])?;
    close(dash)?;

    // The screen from last time does not exist any more.
    let (dash, window) = open(&profile, "2")?;
    let now = seen(window);
    check(
        "screen gone: in view on the main one",
        inside(now, free).to_string(),
        "true".into(),
    );
    let size = |it: Edges| format!("{} x {}", it[2] - it[0], it[3] - it[1]);
    check("screen gone: as large as before", size(now), size(here));
    close(dash)?;
    Ok(checks)
}

/// Every kind of window that dash has.
/// On a PC with a second screen: a private window opens on the one where dash is.
pub fn private_beside() -> Result<Checks> {
    let mut checks = Checks::new();
    let profile = Kept(Profile::new()?);
    let (mut dash, window) = open(&profile, "2")?;
    let [left, ..] = free()?;
    let own = dash.running.id();
    for (what, place) in [
        ("on the other screen", [left - 1040, 200, left - 40, 900]),
        ("on the main screen", [left + 60, 100, left + 1060, 800]),
    ] {
        put(window, place)?;
        dash.tell("private-window")?;
        thread::sleep(Duration::from_millis(1500));
        let other = windows_of(&[own]).into_iter().find(|(it, _)| *it != window);
        let middle = other.map(|(_, edges)| (edges[0] + edges[2]) / 2 < left);
        let wanted = place[0] < left;
        let seen = middle.map_or("no window".into(), |it| (it == wanted).to_string());
        checks.push((what, seen, "true"));
        dash.tell("private quit")?;
        settle();
    }
    close(dash)?;
    Ok(checks)
}

fn stays(port: u16) -> Result<Checks> {
    let profile = Kept(Profile::new()?);
    let mut checks = Checks::new();
    let page = format!("http://127.0.0.1:{port}/article");
    let (mut dash, window) = open(&profile, "1")?;
    // An upright screen is narrower.
    let edge = free()?[2].min(1148);
    put(window, [32, 60, edge, 868])?;
    let switch = format!("click {} 148", edge - 112);
    dash.tell(&format!("open {page}"))?;
    thread::sleep(Duration::from_secs(2));
    // The invisible border may reach over the edge.
    let [left, top, right, bottom] = free()?;
    let reach = [left - 8, top - 8, right + 8, bottom + 8];
    for (what, before, commands) in [
        ("main menu", "", "keys alt-f"),
        ("menu of a tab", "keys escape", "tab-menu 1"),
        ("address suggestions", "keys escape", "address a"),
        ("settings", "keys escape", "settings"),
        ("history", "", "history"),
        ("downloads", "", "downloads"),
        ("bookmarks", "", "bookmarks"),
        ("task manager", "", "tasks"),
        ("private window", "", "private-window"),
        // Its switch first, like a user.
        ("switch for agents", "settings", "section 8"),
        ("advice before it", "", &switch),
        ("agent window", "click 530 434", "agent"),
    ] {
        for command in [before, commands] {
            if !command.is_empty() {
                dash.tell(command)?;
                thread::sleep(Duration::from_millis(500));
            }
        }
        thread::sleep(Duration::from_millis(if what == "agent window" {
            4000
        } else {
            900
        }));
        // The agent window is a program of its own, and so are the pages.
        let family = processes::tree(dash.running.id())?;
        let family: Vec<_> = family.into_iter().map(|(id, _)| id).collect();
        let all = windows_of(&family);
        let least = match what {
            "main menu" | "menu of a tab" | "address suggestions" | "private window" => 2,
            "agent window" => 3,
            _ => 1,
        };
        if all.len() < least {
            checks.push((what, format!("{} windows", all.len()), "more"));
        }
        let astray = all.iter().filter(|(_, it)| !inside(*it, reach));
        let astray: Vec<_> = astray.map(|(_, edges)| *edges).collect();
        println!(
            "{what}: {} windows, {} beside the main screen",
            all.len(),
            astray.len()
        );
        checks.push((what, format!("{astray:?}"), "[]"));
    }
    // The agent window is a program that lives on without dash.
    let own = dash.running.id();
    for (id, _) in processes::tree(own)? {
        for (window, _) in windows_of(&[id]) {
            if id != own && title(window).starts_with("dash, agent") {
                // SAFETY: It asks a window that this test has opened to close.
                unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0))? };
            }
        }
    }
    // The place of the normal window is all that is remembered.
    dash.tell("private quit")?;
    settle();
    let here = seen(window);
    close(dash)?;
    let (dash, window) = open(&profile, "1")?;
    let same = seen(window) == here;
    checks.push((
        "private and agent windows saved nothing",
        same.to_string(),
        "true",
    ));
    close(dash)?;
    Ok(checks)
}
