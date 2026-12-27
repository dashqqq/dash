//! Puts pages back where they belong.
//!
//! A page is several windows inside each other. The engine makes the one that it draws in at the
//! corner of the screen, puts it into the page, and moves it to the page's corner. In about one of
//! fifty starts on a busy PC the last step does not happen. Then the page is drawn beside its
//! place, the user sees an empty one, and nothing that the engine does later corrects it: a new
//! size keeps the wrong corner. So dash compares both corners whenever a page was made, shown,
//! resized, moved, woken or loaded. There is no timer.

use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT},
        UI::WindowsAndMessaging::{
            EnumChildWindows, GA_PARENT, GetAncestor, GetClassNameW, GetWindowRect,
            SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
        },
    },
    core::BOOL,
};

/// The window that the engine draws in. It always fills the one around it.
const DRAWN: &str = "Intermediate D3D Window";

/// Looks at all pages in the window of this one, because a page in the background can be wrong
/// as well, and nobody would notice before it is shown.
pub fn correct(controller: &ICoreWebView2Controller) {
    let mut host = HWND::default();
    // SAFETY: The controller is alive, on its own thread, and `host` is a valid out pointer.
    if unsafe { controller.ParentWindow(&mut host) }.is_err() || host.is_invalid() {
        return;
    }
    correct_in(host);
}

/// Returns how many were not in their place.
fn correct_in(host: HWND) -> usize {
    let mut count = 0;
    for window in inside(host).into_iter().filter(|&it| is_drawn_in(it)) {
        let Some((x, y)) = beside(window) else {
            continue;
        };
        count += 1;
        tracing::info!(x, y, "a page was drawn beside its place");
        let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
        // SAFETY: It only moves this window to the corner of the page around it. It belongs to
        // the engine, so dash does not wait for it. If it is gone, the call fails cleanly.
        if let Err(error) = unsafe { SetWindowPos(window, None, 0, 0, 0, 0, flags) } {
            tracing::warn!(%error, "a page could not be put back in its place");
        }
    }
    count
}

/// How far a window is from the corner of the one around it, if it is not there.
fn beside(window: HWND) -> Option<(i32, i32)> {
    let (mut own, mut around) = (RECT::default(), RECT::default());
    // SAFETY: These only read, and fail cleanly if a window is gone.
    unsafe {
        GetWindowRect(window, &mut own).ok()?;
        GetWindowRect(GetAncestor(window, GA_PARENT), &mut around).ok()?;
    }
    let distance = (own.left - around.left, own.top - around.top);
    (distance != (0, 0)).then_some(distance)
}

fn is_drawn_in(window: HWND) -> bool {
    let mut name = [0; 32];
    // SAFETY: The buffer outlives the call, which says how much it has written.
    let count = unsafe { GetClassNameW(window, &mut name) };
    name[..count.max(0) as usize]
        .iter()
        .copied()
        .eq(DRAWN.encode_utf16())
}

fn inside(host: HWND) -> Vec<HWND> {
    unsafe extern "system" fn each(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, which outlives the call.
        unsafe { &mut *(list.0 as *mut Vec<HWND>) }.push(window);
        true.into()
    }
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: `each` is called only before this returns.
    let _ = unsafe { EnumChildWindows(Some(host), Some(each), LPARAM(&raw mut all as isize)) };
    all
}
