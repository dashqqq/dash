//! Notices that another program fills a whole screen, such as a game.
//!
//! dash looks at windows only from outside: where they are, their style, and the name of
//! the program in Windows' own list. It never opens, hooks or reads the other program.

use std::mem::size_of;

use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::{
        Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        Gdi::{
            GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
        },
    },
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        Threading::GetCurrentProcessId,
    },
    UI::{
        Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState},
        WindowsAndMessaging::{
            GWL_EXSTYLE, GWL_STYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
            GetWindowThreadProcessId, IsIconic, IsWindowVisible, WS_CAPTION, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
        },
    },
};
use windows::core::Owned;

/// Parts of Windows that cover the whole screen now and then.
const WINDOWS_ITSELF: [&str; 9] = [
    "explorer.exe",
    "lockapp.exe",
    "logonui.exe",
    "searchhost.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "screenclippinghost.exe",
    "snippingtool.exe",
    "textinputhost.exe",
];

/// Remembers the game, so that a click on another screen does not end it.
#[derive(Default)]
pub struct Watch {
    found: Option<(HWND, u32, String)>,
}

impl Watch {
    /// The program that has a whole screen, such as "game.exe".
    pub fn look(&mut self) -> Option<String> {
        // SAFETY: Takes nothing and returns a handle that may be empty.
        let front = unsafe { GetForegroundWindow() };
        if let Some((window, pid, name)) = &self.found
            && owner(*window) == *pid
            && covers_its_screen(*window)
            && (front == *window || screen(front) != screen(*window))
        {
            return Some(name.clone());
        }
        self.found = None;
        let pid = owner(front);
        // SAFETY: Returns the number of this process.
        if pid == 0 || pid == unsafe { GetCurrentProcessId() } {
            return None;
        }
        if !covers_its_screen(front) && !has_exclusive_screen() {
            return None;
        }
        let name = name_of(pid)?;
        if is_windows_itself(&name) {
            return None;
        }
        self.found = Some((front, pid, name.clone()));
        Some(name)
    }
}

fn is_windows_itself(name: &str) -> bool {
    WINDOWS_ITSELF.contains(&name) || name.ends_with(".scr")
}

fn owner(window: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: Windows checks the handle. The out pointer is valid.
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

fn screen(window: HWND) -> HMONITOR {
    // SAFETY: Windows checks the handle, and answers for any.
    unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) }
}

/// Windows says that a program draws on the screen directly.
fn has_exclusive_screen() -> bool {
    // SAFETY: Takes nothing and returns a number.
    unsafe { SHQueryUserNotificationState() }
        .is_ok_and(|state| state == QUNS_RUNNING_D3D_FULL_SCREEN)
}

fn covers_its_screen(window: HWND) -> bool {
    let mut place = RECT::default();
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mut cloaked = 0u32;
    // SAFETY: Windows checks the handle. Each out pointer is valid, with its size.
    let (style, extended) = unsafe {
        if !IsWindowVisible(window).as_bool()
            || IsIconic(window).as_bool()
            || GetWindowRect(window, &mut place).is_err()
            || !GetMonitorInfoW(screen(window), &mut monitor).as_bool()
        {
            return false;
        }
        // Without an answer it stays 0, which is "not hidden".
        let _ = DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        );
        (
            GetWindowLongPtrW(window, GWL_STYLE) as u32,
            GetWindowLongPtrW(window, GWL_EXSTYLE) as u32,
        )
    };
    cloaked == 0 && is_whole_screen(place, monitor.rcMonitor, style, extended)
}

/// A maximized window can be as large, but it has a title bar.
fn is_whole_screen(place: RECT, screen: RECT, style: u32, extended: u32) -> bool {
    let overlay = WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0 | WS_EX_TRANSPARENT.0;
    place.left <= screen.left
        && place.top <= screen.top
        && place.right >= screen.right
        && place.bottom >= screen.bottom
        && style & WS_CAPTION.0 != WS_CAPTION.0
        && extended & overlay == 0
}

/// From the list of all processes. The program itself is not opened.
fn name_of(pid: u32) -> Option<String> {
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: `Owned` closes the handle. The structure states its size.
    unsafe {
        let list = Owned::new(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?);
        let mut more = Process32FirstW(*list, &mut entry);
        while more.is_ok() {
            if entry.th32ProcessID == pid {
                let name = entry.szExeFile;
                let end = name.iter().position(|&unit| unit == 0);
                let name = String::from_utf16_lossy(&name[..end.unwrap_or(name.len())]);
                return Some(name.to_lowercase());
            }
            more = Process32NextW(*list, &mut entry);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::{WS_OVERLAPPEDWINDOW, WS_POPUP};

    use super::*;

    #[test]
    fn only_a_window_without_a_title_bar_that_fills_the_screen_counts() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let screen = rect(1920, 0, 3840, 1080);
        let whole = |place, style: u32, extended| is_whole_screen(place, screen, style, extended);
        assert!(whole(screen, WS_POPUP.0, 0));
        // Some games are a little larger than the screen.
        assert!(whole(rect(1919, -1, 3841, 1081), WS_POPUP.0, 0));
        assert!(!whole(rect(1912, -8, 3848, 1088), WS_OVERLAPPEDWINDOW.0, 0));
        assert!(!whole(rect(1920, 0, 3840, 1040), WS_POPUP.0, 0));
        assert!(!whole(rect(0, 0, 1920, 1080), WS_POPUP.0, 0));
        assert!(!whole(screen, WS_POPUP.0, WS_EX_TRANSPARENT.0));
    }

    #[test]
    fn programs_have_names_and_windows_does_not_count() {
        let own = name_of(std::process::id()).unwrap();
        assert!(own.starts_with("dash") && own.ends_with(".exe"));
        assert!(!is_windows_itself(&own));
        assert!(is_windows_itself("explorer.exe") && is_windows_itself("bubbles.scr"));
        assert!(name_of(u32::MAX).is_none());
    }
}
