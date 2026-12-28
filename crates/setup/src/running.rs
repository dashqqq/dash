//! Finds the dash that is open, whichever file it was started from, and asks it to close as the
//! user would: with the X of its windows. dash then asks about pages, calls and downloads itself.
//! Nothing is ever ended by force.

use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{ERROR_MORE_DATA, HWND, LPARAM, WPARAM},
        System::RestartManager::{
            CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources,
            RmStartSession,
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GW_OWNER, GetClassNameW, GetWindow, GetWindowThreadProcessId, IsIconic,
            IsWindowVisible, PostMessageW, SW_RESTORE, SetForegroundWindow, ShowWindow, WM_CLOSE,
        },
    },
    core::{BOOL, HSTRING, PCWSTR, PWSTR},
};

use crate::PROGRAM;

/// The class of dash's own windows. Its menus and hints are of the same class, but have an owner.
const CLASS: &str = "Zed::Window";
/// A window that closes without a question is gone by then.
const QUIET: Duration = Duration::from_millis(1500);
const LOOK_EVERY: Duration = Duration::from_millis(200);

/// What only an open dash holds: its program, and the lock in its data. The portable dash uses the
/// same data from another folder.
fn signs(folder: &Path, data: Option<&Path>) -> Vec<PathBuf> {
    let mut signs = vec![folder.join(PROGRAM)];
    if let Some(data) = data {
        signs.push(data.join("lock"));
        // The window for an agent.
        signs.push(data.with_file_name("agent").join("lock"));
    }
    signs.retain(|it| it.is_file());
    signs
}

/// The processes that have one of these files open. Windows knows it exactly.
fn holders(files: &[PathBuf]) -> Vec<u32> {
    if files.is_empty() {
        return Vec::new();
    }
    let names: Vec<_> = files.iter().map(|it| HSTRING::from(it.as_path())).collect();
    let names: Vec<_> = names.iter().map(|it| PCWSTR(it.as_ptr())).collect();
    let mut session = 0;
    let mut key = [0_u16; CCH_RM_SESSION_KEY as usize + 1];
    // SAFETY: The strings and buffers outlive the calls and have the stated lengths. The session
    // only asks: nothing is ever shut down through it.
    unsafe {
        if RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr())).is_err() {
            return Vec::new();
        }
        let mut found = vec![RM_PROCESS_INFO::default(); 8];
        let mut known = 0;
        if RmRegisterResources(session, Some(&names), None, None).is_ok() {
            // Another one may start between two looks.
            for _ in 0..5 {
                let (mut needed, mut reasons) = (0, 0);
                known = found.len() as u32;
                let list = Some(found.as_mut_ptr());
                let done = RmGetList(session, &mut needed, &mut known, list, &mut reasons);
                if done != ERROR_MORE_DATA {
                    if done.is_err() {
                        known = 0;
                    }
                    break;
                }
                known = 0;
                found.resize(needed as usize + 4, RM_PROCESS_INFO::default());
            }
        }
        let _ = RmEndSession(session);
        let found = found.iter().take(known as usize);
        found.map(|it| it.Process.dwProcessId).collect()
    }
}

pub fn is_open(folder: &Path, data: Option<&Path>) -> bool {
    !holders(&signs(folder, data)).is_empty()
}

fn windows_of(processes: &[u32]) -> Vec<HWND> {
    unsafe extern "system" fn each(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, which outlives the call.
        unsafe { &mut *(list.0 as *mut Vec<HWND>) }.push(window);
        true.into()
    }
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: `each` is called only before this returns.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut all as isize)) };
    let is_dash = |window: &HWND| {
        let (mut process, mut class) = (0, [0_u16; 32]);
        // SAFETY: These only read, and fail cleanly if the window is gone.
        unsafe {
            GetWindowThreadProcessId(*window, Some(&mut process));
            let length = GetClassNameW(*window, &mut class).max(0) as usize;
            processes.contains(&process)
                && IsWindowVisible(*window).as_bool()
                && String::from_utf16_lossy(&class[..length]) == CLASS
                && GetWindow(*window, GW_OWNER)
                    .unwrap_or_default()
                    .is_invalid()
        }
    };
    all.retain(is_dash);
    all
}

/// Whether dash is gone in the end. `stop` ends the waiting, and leaves dash as it is. `again` is
/// for a user who has answered "stay" and thought better of it.
pub fn ask_to_close(
    folder: &Path,
    data: Option<&Path>,
    stop: &AtomicBool,
    again: &AtomicBool,
) -> bool {
    let mut asked = None;
    let mut shown = false;
    loop {
        // Its program first: the engine still writes for a moment after the last window.
        let open = holders(&signs(folder, data));
        if open.is_empty() {
            return true;
        }
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        if again.swap(false, Ordering::Relaxed) {
            asked = None;
        }
        match asked {
            None => {
                for window in windows_of(&open) {
                    // SAFETY: What the X of the window sends. Windows allows it between programs
                    // of the same user.
                    let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                }
                asked = Some(Instant::now());
                shown = false;
            }
            // It has a question, and the user has to see it.
            Some(at) if !shown && at.elapsed() > QUIET => {
                shown = true;
                if let Some(&window) = windows_of(&open).first() {
                    // SAFETY: Only brings the window to the front, as a click in the taskbar would.
                    unsafe {
                        if IsIconic(window).as_bool() {
                            let _ = ShowWindow(window, SW_RESTORE);
                        }
                        let _ = SetForegroundWindow(window);
                    }
                }
            }
            Some(_) => {}
        }
        thread::sleep(LOOK_EVERY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_holds_a_file_is_found() {
        let file = std::env::temp_dir().join(format!("dash-holder-{}", std::process::id()));
        std::fs::write(&file, "x").unwrap();
        let files = [file.clone()];
        assert!(holders(&files).is_empty());
        let held = std::fs::File::open(&file).unwrap();
        assert_eq!(holders(&files), [std::process::id()]);
        drop(held);
        assert!(holders(&files).is_empty());
        std::fs::remove_file(file).unwrap();
        assert!(holders(&[]).is_empty());
    }
}
