//! Six messages of Windows that GPUI leaves to Windows, and dash must not.
//!
//! **A lone Alt key** opens the menu of a window. dash has none to show, but Windows
//! would wait for a choice all the same. If a page has the keyboard, its whole engine
//! waits with it: no page answers until the next key or click.
//!
//! **The end of the session**: a page may hold text that would be lost. Windows wants an answer at once, but pages need a moment. So dash first says no
//! and gives a reason, which Windows shows, and then asks its pages. If nothing
//! would be lost, dash closes itself, and Windows goes on.
//!
//! **The PC is locked**: passwords that are open for a choice are forgotten.
//!
//! **The keyboard goes to the page**: the engine does not say so if it thinks that it had the
//! keyboard already, as after a search in the page.
//!
//! **The two keys for a video** arrive here also while another program is in front, because
//! dash asked Windows for them.
//!
//! **The buttons at the side of a mouse**, anywhere on dash and also where it can be dragged.

use std::cell::{Cell, RefCell};

use engine::HostWindow;
use futures::channel::mpsc::UnboundedSender;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        System::{
            RemoteDesktop::{
                NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
                WTSUnRegisterSessionNotification,
            },
            Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy},
        },
        UI::{
            Input::KeyboardAndMouse::{MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey},
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::{
                ENDSESSION_CRITICAL, ENDSESSION_LOGOFF, GetWindowRect, IsChild, SC_KEYMENU,
                SMTO_NORMAL, SendMessageTimeoutW, SendMessageW, WM_DPICHANGED, WM_HOTKEY,
                WM_KILLFOCUS, WM_NCDESTROY, WM_NCXBUTTONUP, WM_QUERYENDSESSION, WM_SYSCOMMAND,
                WM_WTSSESSION_CHANGE, WM_XBUTTONUP, WTS_SESSION_LOCK, XBUTTON2,
            },
        },
    },
    core::w,
};

/// Only dash uses numbers for its own additions to a window.
const ID: usize = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// Windows wants to end this window.
    Ends(HostWindow),
    /// A page in this window has the keyboard now.
    PageHasKeyboard(HostWindow),
    /// A button at the side of the mouse was let go: the one for forward, or the one for back.
    SideButton(HostWindow, bool),
    /// The first or the second of the keys that this window asked for.
    VideoKey(HostWindow, u32, usize),
    /// Whether Windows gives the keys to this window, or which one it cannot have.
    VideoKeys(HostWindow, u32, Option<u32>),
    /// The PC is locked. Every window hears it.
    Locked,
}

thread_local! {
    static LISTENER: RefCell<Option<UnboundedSender<Told>>> = const { RefCell::new(None) };
}

/// Where to report what Windows says. Call once.
pub fn report_to(sender: UnboundedSender<Told>) {
    LISTENER.set(Some(sender));
}

fn tell(told: Told) -> bool {
    LISTENER.with_borrow(|it| {
        it.as_ref()
            .is_some_and(|it| it.unbounded_send(told).is_ok())
    })
}

/// Watches the messages of one of dash's windows.
pub fn watch(window: HostWindow) {
    // SAFETY: A live window of this thread. The procedure removes itself with it.
    let watched = unsafe { SetWindowSubclass(HWND(window.0 as _), Some(procedure), ID, 0) };
    if !watched.as_bool() {
        tracing::warn!("dash will not notice some messages of Windows");
    }
    // SAFETY: The same window. It ends with `WM_NCDESTROY`.
    let asked =
        unsafe { WTSRegisterSessionNotification(HWND(window.0 as _), NOTIFY_FOR_THIS_SESSION) };
    if let Err(error) = asked {
        tracing::warn!(%error, "dash will not notice that the PC is locked");
    }
}

/// For tests: tells this window what Windows tells it when the PC is locked.
pub fn pc_locks(window: HostWindow) {
    // SAFETY: A window of this thread, and a message without pointers.
    unsafe {
        SendMessageW(
            HWND(window.0 as _),
            WM_WTSSESSION_CHANGE,
            Some(WPARAM(WTS_SESSION_LOCK as usize)),
            Some(LPARAM(0)),
        );
    }
}

/// dash does not stand in the way any more.
pub fn release(window: HostWindow) -> windows::core::Result<()> {
    // SAFETY: Fails cleanly if the window is gone or gave no reason.
    unsafe { ShutdownBlockReasonDestroy(HWND(window.0 as _)) }
}

/// For tests: asks this window what Windows asks before the user is signed out.
pub fn ask(window: HostWindow) -> bool {
    let sign_out = LPARAM(ENDSESSION_LOGOFF as i32 as isize);
    // SAFETY: A window of this thread, and a message without pointers.
    let answer = unsafe {
        SendMessageW(
            HWND(window.0 as _),
            WM_QUERYENDSESSION,
            Some(WPARAM(0)),
            Some(sign_out),
        )
    };
    answer.0 != 0
}

/// For tests: tells this window what Windows tells it when the scaling of its screen changes.
pub fn pretend_scale(window: HostWindow, percent: u16) {
    let window = HWND(window.0 as _);
    let mut place = RECT::default();
    let dpi = usize::from(percent) * 96 / 100;
    // SAFETY: A window of this thread. `place` outlives both calls.
    unsafe {
        if GetWindowRect(window, &mut place).is_ok() {
            SendMessageW(
                window,
                WM_DPICHANGED,
                Some(WPARAM(dpi | dpi << 16)),
                Some(LPARAM(&raw const place as isize)),
            );
        }
    }
}

/// For tests: does what the engine does when the user taps Alt in a page, and returns
/// whether dash lets go of it. Call from another thread, like the engine.
pub fn tap_alt(window: HostWindow) -> bool {
    // SAFETY: A message without pointers. It fails cleanly if the window is gone.
    let answer = unsafe {
        SendMessageTimeoutW(
            HWND(window.0 as _),
            WM_SYSCOMMAND,
            WPARAM(SC_KEYMENU as usize),
            LPARAM(0),
            SMTO_NORMAL,
            1500,
            None,
        )
    };
    answer.0 != 0
}

thread_local! {
    /// The window that has the two keys now, and which time that is.
    static KEYS: Cell<Option<(HostWindow, u32)>> = const { Cell::new(None) };
}

/// The numbers that these keys have in their window. The turn is in them, so that a press that
/// was on its way when they were given back does nothing later.
fn key_id(turn: u32, which: usize) -> i32 {
    (0x100 + (turn % 0x1000) * 2) as i32 + which as i32
}

/// Asks Windows for two keys, or gives them back. Both or none. Only this message comes of it:
/// nothing else that is typed can be seen. They also end with the window or with dash.
pub fn video_keys(window: HostWindow, turn: u32, keys: Option<[u32; 2]>) {
    let release = |window: HostWindow, turn| {
        for which in 0..2 {
            // SAFETY: Fails cleanly if the window or the key is gone.
            let _ = unsafe { UnregisterHotKey(Some(HWND(window.0 as _)), key_id(turn, which)) };
        }
    };
    if let Some((window, turn)) = KEYS.take() {
        release(window, turn);
    }
    let Some(keys) = keys else {
        return;
    };
    for (which, key) in keys.into_iter().enumerate() {
        // SAFETY: A window of this thread. Windows says no if another program has the key.
        let given = unsafe {
            RegisterHotKey(
                Some(HWND(window.0 as _)),
                key_id(turn, which),
                MOD_NOREPEAT,
                key,
            )
        };
        if given.is_err() {
            release(window, turn);
            tell(Told::VideoKeys(window, turn, Some(key)));
            return;
        }
    }
    KEYS.set(Some((window, turn)));
    tell(Told::VideoKeys(window, turn, None));
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match message {
        // The lowest four bits belong to Windows. Alt+Space, which has a letter, stays.
        WM_SYSCOMMAND if wparam.0 & 0xFFF0 == SC_KEYMENU as usize && lparam.0 == 0 => {
            return LRESULT(0);
        }
        // In an emergency Windows does not wait for anyone.
        WM_QUERYENDSESSION if lparam.0 as u32 & ENDSESSION_CRITICAL == 0 => {
            if tell(Told::Ends(HostWindow(window.0 as _))) {
                let reason = w!("dash is checking whether a page holds unsaved text.");
                // SAFETY: The window that is being asked, and a constant string.
                if unsafe { ShutdownBlockReasonCreate(window, reason) }.is_ok() {
                    return LRESULT(0);
                }
            }
        }
        // SAFETY: It only asks, and either window may be gone.
        WM_KILLFOCUS if unsafe { IsChild(window, HWND(wparam.0 as _)) }.as_bool() => {
            tell(Told::PageHasKeyboard(HostWindow(window.0 as _)));
        }
        WM_XBUTTONUP | WM_NCXBUTTONUP => {
            let forward = (wparam.0 >> 16) as u16 == XBUTTON2;
            tell(Told::SideButton(HostWindow(window.0 as _), forward));
        }
        WM_HOTKEY => {
            if let Some((host, turn)) = KEYS.get()
                && host.0 == window.0 as isize
                && let Some(which) = (0..2).find(|&it| key_id(turn, it) as usize == wparam.0)
            {
                tell(Told::VideoKey(host, turn, which));
                return LRESULT(0);
            }
        }
        WM_WTSSESSION_CHANGE if wparam.0 == WTS_SESSION_LOCK as usize => {
            tell(Told::Locked);
        }
        WM_NCDESTROY => {
            // SAFETY: As Windows asks: before the window is gone, on its thread.
            unsafe {
                let _ = WTSUnRegisterSessionNotification(window);
                let _ = RemoveWindowSubclass(window, Some(procedure), id);
            }
        }
        _ => {}
    }
    // SAFETY: Passes on exactly what arrived.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}
