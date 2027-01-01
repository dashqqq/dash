//! A hand on the mouse, without the mouse: presses arrive in dash's windows the way Windows
//! delivers real ones. Windows first asks what is under the pointer, then whether the window
//! wants to become the active one, tells both windows about that, and only then sends the
//! press. The release comes later, to whatever is there by then.
//!
//! What to press is found by the name that a screen reader would say.

use std::{
    sync::{Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
    Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
    Graphics::Gdi::{
        BITMAPINFO, BITMAPINFOHEADER, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, ScreenToClient,
        SelectObject,
    },
    Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow},
    System::{
        Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx},
        SystemInformation::GetTickCount,
        Threading::{AttachThreadInput, GetCurrentThreadId},
    },
    UI::{
        Accessibility::{
            CUIAutomation, IUIAutomation, TreeScope_Subtree, UIA_BoundingRectanglePropertyId,
            UIA_ButtonControlTypeId, UIA_CONTROLTYPE_ID, UIA_ControlTypePropertyId,
            UIA_HyperlinkControlTypeId, UIA_ListItemControlTypeId, UIA_MenuItemControlTypeId,
            UIA_NamePropertyId, UIA_TabItemControlTypeId, UIA_ToggleToggleStatePropertyId,
        },
        Controls::WM_MOUSELEAVE,
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
        Input::KeyboardAndMouse::{
            GetKeyboardState, GetLastInputInfo, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE,
            KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, LASTINPUTINFO, MAPVK_VK_TO_VSC_EX,
            MOD_NOREPEAT, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
            MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL,
            MOUSEINPUT, MapVirtualKeyW, RegisterHotKey, SendInput, SetKeyboardState, VIRTUAL_KEY,
            VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_MENU, VK_PAUSE, VK_SHIFT,
        },
        WindowsAndMessaging::{
            CreateWindowExW, DispatchMessageW, EnumChildWindows, FindWindowExW, GA_ROOT,
            GUITHREADINFO, GW_OWNER, GetAncestor, GetClassNameW, GetCursorPos, GetForegroundWindow,
            GetGUIThreadInfo, GetMessageW, GetParent, GetSystemMetrics, GetWindow, GetWindowRect,
            GetWindowTextW, GetWindowThreadProcessId, HTCAPTION, HTCLIENT, HTCLOSE, HTMAXBUTTON,
            HTMINBUTTON, HTTRANSPARENT, HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, IsZoomed,
            MA_ACTIVATE, MA_ACTIVATEANDEAT, MA_NOACTIVATEANDEAT, MSG, PM_REMOVE, PeekMessageW,
            PostMessageW, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
            SendMessageW, SetForegroundWindow, SetWindowPos, ShowWindowAsync, WINDOW_STYLE,
            WM_ACTIVATE, WM_CLOSE, WM_COMMAND, WM_HOTKEY, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN,
            WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
            WM_MOUSEWHEEL, WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSEMOVE,
            WM_NCXBUTTONDOWN, WM_NCXBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETTEXT,
            WM_SYSKEYDOWN, WM_SYSKEYUP, WM_XBUTTONDOWN, WM_XBUTTONUP, WS_EX_TOOLWINDOW,
            WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE, WindowFromPoint,
        },
    },
};

use crate::place::windows_of;

/// Without it a window of this class takes no presses.
const SS_NOTIFY: u32 = 0x100;

/// A small window that stands for another program.
pub struct Other {
    /// Keys that this window got while it had the keyboard.
    keys: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    window: isize,
    place: (i32, i32),
}

impl Other {
    pub fn new(x: i32, y: i32) -> Result<Self> {
        let (sender, answer) = std::sync::mpsc::channel();
        let keys = std::sync::Arc::<std::sync::atomic::AtomicUsize>::default();
        let count = keys.clone();
        thread::spawn(move || {
            // SAFETY: A plain window of Windows' own class. It belongs to this thread, which looks
            // after its messages until the test ends.
            unsafe {
                let style = WS_POPUP | WS_VISIBLE | WINDOW_STYLE(SS_NOTIFY);
                let window = CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                    windows::core::w!("STATIC"),
                    windows::core::w!("dash test"),
                    style,
                    x,
                    y,
                    60,
                    60,
                    None,
                    None,
                    None,
                    None,
                );
                let _ = sender.send(window.map(|it| it.0 as isize));
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).as_bool() {
                    if message.message == WM_KEYDOWN {
                        count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                    DispatchMessageW(&message);
                }
            }
        });
        let window = answer.recv()??;
        Ok(Self {
            keys,
            window,
            place: (x + 30, y + 30),
        })
    }
}

/// A window of this test in front, and one real key that Windows gives to the test instead of to
/// that window, as dash would get it.
pub struct KeyInFront {
    other: Other,
    /// `None` if dash itself has the key.
    came: Option<std::sync::mpsc::Receiver<()>>,
    pointer: (i32, i32),
}

impl KeyInFront {
    pub fn new() -> Result<Self> {
        Self::begin(Some(hold(&[VK_PAUSE.0])?))
    }

    /// The keys belong to dash, or to nobody.
    pub fn without_key() -> Result<Self> {
        Self::begin(None)
    }

    /// How many keys the window in front got itself.
    pub fn got(&self) -> usize {
        self.other.keys.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn begin(came: Option<std::sync::mpsc::Receiver<()>>) -> Result<Self> {
        let other = Other::new(40, 40)?;
        let (x, y) = other.place;
        mouse(x, y, MOUSEEVENTF_MOVE)?;
        thread::sleep(Duration::from_millis(60));
        mouse(x, y, MOUSEEVENTF_LEFTDOWN)?;
        thread::sleep(Duration::from_millis(30));
        mouse(x, y, MOUSEEVENTF_LEFTUP)?;
        thread::sleep(Duration::from_millis(300));
        // A window of this kind takes no press by itself.
        // SAFETY: A window of this test.
        let _ = unsafe { SetForegroundWindow(HWND(other.window as _)) };
        thread::sleep(Duration::from_millis(300));
        let it = Self {
            other,
            came,
            pointer: pointer()?,
        };
        it.nothing_changed()?;
        Ok(it)
    }

    /// The window is still in front, and the pointer where it was.
    pub fn nothing_changed(&self) -> Result<()> {
        ensure!(pointer()? == self.pointer, "the pointer has moved");
        // SAFETY: It only asks.
        let front = unsafe { GetForegroundWindow() };
        ensure!(
            front.0 as isize == self.other.window,
            "another window is in front"
        );
        Ok(())
    }

    /// Presses the real key, and waits until Windows has given it to this test.
    pub fn press(&self) -> Result<()> {
        while self.came.as_ref().is_some_and(|it| it.try_recv().is_ok()) {}
        self.type_key(VK_PAUSE.0)?;
        let Some(came) = &self.came else {
            return Ok(());
        };
        came.recv_timeout(Duration::from_secs(2))
            .context("the key went somewhere else")
    }

    /// A real key, down and up.
    pub fn type_key(&self, key: u16) -> Result<()> {
        self.nothing_changed()?;
        for flags in [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP] {
            let ki = KEYBDINPUT {
                wVk: VIRTUAL_KEY(key),
                dwFlags: flags,
                ..Default::default()
            };
            let event = INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 { ki },
            };
            // SAFETY: One whole event with its size.
            let sent = unsafe { SendInput(&[event], size_of::<INPUT>() as i32) };
            ensure!(sent == 1, "Windows did not take the key");
            thread::sleep(Duration::from_millis(20));
        }
        // SAFETY: It only asks.
        std::fs::write(own_mark(), unsafe { GetTickCount() }.to_string())?;
        Ok(())
    }
}

/// This program has these keys until it ends or the answer is dropped, as another program might.
pub fn hold(keys: &[u16]) -> Result<std::sync::mpsc::Receiver<()>> {
    let (sender, came) = std::sync::mpsc::channel();
    let (ready, is_ready) = std::sync::mpsc::channel();
    let keys = keys.to_vec();
    thread::spawn(move || {
        // SAFETY: The keys belong to this thread, and Windows frees them when the thread ends.
        unsafe {
            let mut got = true;
            for (at, key) in keys.iter().enumerate() {
                got &= RegisterHotKey(None, at as i32, MOD_NOREPEAT, u32::from(*key)).is_ok();
            }
            if ready.send(got).is_err() || !got {
                return;
            }
            let mut message = MSG::default();
            loop {
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    if message.message == WM_HOTKEY && sender.send(()).is_err() {
                        return;
                    }
                }
                if STOP_HOLDING.swap(false, std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
    });
    ensure!(is_ready.recv()?, "another program has one of these keys");
    Ok(came)
}

static STOP_HOLDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The last `hold` ends.
pub fn let_go() {
    STOP_HOLDING.store(true, std::sync::atomic::Ordering::Relaxed);
    thread::sleep(Duration::from_millis(80));
}

/// Where a test notes when it moved the mouse last, so that the next test does not take it for the
/// user's hand.
fn own_mark() -> std::path::PathBuf {
    std::env::temp_dir().join("dash-test-mouse.txt")
}

/// Fails unless keyboard and mouse have rested for five minutes, except for a test's own presses.
pub fn nobody_is_here() -> Result<()> {
    // With a place for its windows dash is quiet: it never takes the keyboard, so nothing here
    // would be as for a user.
    ensure!(
        std::env::var_os("DASH_TEST_PLACE").is_none(),
        "real keys need a dash without DASH_TEST_PLACE"
    );
    let mut last = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: Both only ask, and the structure has its size.
    let rested = unsafe {
        GetLastInputInfo(&mut last).ok()?;
        GetTickCount().wrapping_sub(last.dwTime) / 1000
    };
    let own = std::fs::read_to_string(own_mark()).unwrap_or_default();
    let own = own
        .trim()
        .parse::<u32>()
        .is_ok_and(|own| own.abs_diff(last.dwTime) < 50);
    println!("nobody has used this PC for {rested} s, or that was a test: {own}");
    ensure!(
        own || rested >= 300,
        "somebody uses this PC, so the mouse stays theirs"
    );
    Ok(())
}

fn pointer() -> Result<(i32, i32)> {
    let mut at = POINT::default();
    // SAFETY: It only asks.
    unsafe { GetCursorPos(&mut at)? };
    Ok((at.x, at.y))
}

/// One event of the real mouse.
fn mouse(x: i32, y: i32, what: MOUSE_EVENT_FLAGS) -> Result<()> {
    // SAFETY: These only ask.
    let [left, top, wide, high] = unsafe {
        [
            SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN,
            SM_CXVIRTUALSCREEN,
            SM_CYVIRTUALSCREEN,
        ]
        .map(|it| GetSystemMetrics(it))
    };
    // The middle of the dot, in parts of 65,536 of all screens together.
    let part = |at: i32, all: i32| ((i64::from(at) * 65536 + 32768) / i64::from(all)) as i32;
    let (dx, dy, flags) = if what == MOUSEEVENTF_MOVE {
        let flags = what | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
        (part(x - left, wide), part(y - top, high), flags)
    } else {
        (0, 0, what)
    };
    let mi = MOUSEINPUT {
        dx,
        dy,
        dwFlags: flags,
        mouseData: if what == MOUSEEVENTF_WHEEL {
            -120_i32 as u32
        } else {
            0
        },
        ..Default::default()
    };
    let event = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi },
    };
    // SAFETY: One whole event with its size.
    let sent = unsafe { SendInput(&[event], size_of::<INPUT>() as i32) };
    ensure!(sent == 1, "Windows did not take the mouse event");
    // SAFETY: It only asks.
    if [MOUSEEVENTF_LEFTUP, MOUSEEVENTF_WHEEL].contains(&what) {
        // SAFETY: It only reads a clock.
        std::fs::write(own_mark(), unsafe { GetTickCount() }.to_string())?;
    }
    Ok(())
}

/// Longer than dash's lists take to fade out, as with a calm press.
const HOLD: Duration = Duration::from_millis(230);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

impl Button {
    /// Down, up, and what a move says while it is held.
    fn messages(self) -> (u32, u32, usize) {
        match self {
            Self::Left => (WM_LBUTTONDOWN, WM_LBUTTONUP, 1),
            Self::Right => (WM_RBUTTONDOWN, WM_RBUTTONUP, 2),
            Self::Middle => (WM_MBUTTONDOWN, WM_MBUTTONUP, 16),
        }
    }
}

/// Where the press ended up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Landed {
    /// In dash itself or in a page.
    Inside,
    /// Windows takes it as the title bar: it would move the window.
    TitleBar,
    /// One of the window's own three buttons.
    WindowButton,
}

pub struct Thing {
    kind: UIA_CONTROLTYPE_ID,
    pub name: String,
    /// Only a switch has one.
    pub on: Option<bool>,
    /// Left, top, right, bottom, on the screen.
    pub place: [i32; 4],
}

impl Thing {
    pub fn middle(&self) -> (i32, i32) {
        let [left, top, right, bottom] = self.place;
        ((left + right) / 2, (top + bottom) / 2)
    }
}

/// What tests say that a user does with the mouse.
pub const VERBS: [&str; 15] = [
    "click",
    "right-click",
    "wheel",
    "hover",
    "jump",
    "lift",
    "let-go",
    "choose",
    "button",
    "press-on",
    "devices",
    "close-anyway",
    "links-of",
    "links-tick",
    "links-get",
];

pub struct Hand {
    process: u32,
    automation: IUIAutomation,
    /// The window that Windows would call the active one.
    active: HWND,
}

fn both(low: i32, high: i32) -> isize {
    isize::try_from((low & 0xffff) | (high << 16)).unwrap_or_default()
}

fn send(window: HWND, message: u32, wparam: usize, lparam: isize) -> isize {
    // SAFETY: These messages hold numbers only, and go to windows of a dash that the test
    // has started.
    unsafe { SendMessageW(window, message, Some(WPARAM(wparam)), Some(LPARAM(lparam))) }.0
}

fn post(window: HWND, message: u32, wparam: usize, lparam: isize) -> Result<()> {
    // SAFETY: As in `send`.
    unsafe { PostMessageW(Some(window), message, WPARAM(wparam), LPARAM(lparam)) }?;
    Ok(())
}

fn inside(window: HWND, x: i32, y: i32) -> isize {
    let mut point = POINT { x, y };
    // SAFETY: It only calculates.
    let _ = unsafe { ScreenToClient(window, &mut point) };
    both(point.x, point.y)
}

/// There is one mouse. Some tests have several dashes at the same place, and the one that is
/// pressed must stay on top until the button is up.
fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Hand {
    pub fn new(process: u32) -> Result<Self> {
        // SAFETY: Both may be called again on a thread, and then change nothing.
        let automation = unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?
        };
        let windows = windows_of(&[process]);
        let active = windows.first().context("dash has no window")?.0;
        send(active, WM_ACTIVATE, 1, 0);
        Ok(Self {
            process,
            automation,
            active,
        })
    }

    pub fn process(&self) -> u32 {
        self.process
    }

    pub fn main(&self) -> Result<HWND> {
        let windows = windows_of(&[self.process]);
        Ok(windows.first().context("dash has no window")?.0)
    }

    /// Lays a window of dash above its others, as a click on it would.
    pub fn raise(&self, window: HWND) -> Result<()> {
        // SAFETY: Moves only this window of the dash that the test started.
        unsafe {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            // Windows lets only the program in front use HWND_TOP.
            SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, flags)?;
            SetWindowPos(window, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags)?;
        }
        thread::sleep(Duration::from_millis(200));
        Ok(())
    }

    /// Everything in dash's windows that has a name.
    pub fn things(&self) -> Result<Vec<Thing>> {
        self.things_of(&[self.process])
    }

    /// The menu of a page belongs to the engine. Its rows, from top to bottom.
    pub fn page_menu(&self) -> Result<Vec<Thing>> {
        let all = crate::processes::tree(self.process)?;
        let all = all.into_iter().map(|(process, _)| process);
        let others: Vec<_> = all.filter(|&it| it != self.process).collect();
        let mut rows = self.things_of(&others)?;
        rows.retain(|it| it.kind == UIA_MenuItemControlTypeId);
        Ok(rows)
    }

    /// Closes the developer tools of a page. Returns whether they were there.
    pub fn close_devtools(&self) -> Result<bool> {
        let all = crate::processes::tree(self.process)?;
        let all: Vec<_> = all.into_iter().map(|(process, _)| process).collect();
        let mut windows = windows_of(&all).into_iter().map(|(window, _)| window);
        let tools = windows.find(|window| {
            let mut name = [0; 64];
            // SAFETY: It only reads into the buffer that it gets.
            let length = unsafe { GetWindowTextW(*window, &mut name) };
            String::from_utf16_lossy(&name[..length as usize]).starts_with("DevTools")
        });
        if let Some(tools) = tools {
            post(tools, WM_CLOSE, 0, 0)?;
            thread::sleep(Duration::from_millis(600));
        }
        Ok(tools.is_some())
    }

    /// Whether the engine shows something of this name, such as its preview of a print.
    pub fn engine_shows(&self, name: &str) -> Result<bool> {
        let all = crate::processes::tree(self.process)?;
        let all: Vec<_> = all.into_iter().map(|(process, _)| process).collect();
        let things = self.things_of(&all)?;
        Ok(things.iter().any(|it| it.name.contains(name)))
    }

    /// What the engine shows, by name.
    pub fn engine_names(&self) -> Result<Vec<String>> {
        let all = crate::processes::tree(self.process)?;
        let all = all.into_iter().map(|(process, _)| process);
        let others: Vec<_> = all.filter(|&it| it != self.process).collect();
        Ok(self
            .things_of(&others)?
            .into_iter()
            .map(|it| it.name)
            .collect())
    }

    /// Whether the engine shows its own list of downloads. dash has a button of the same name.
    pub fn engine_list(&self) -> Result<bool> {
        let all = crate::processes::tree(self.process)?;
        let all = all.into_iter().map(|(process, _)| process);
        let others: Vec<_> = all.filter(|&it| it != self.process).collect();
        let things = self.things_of(&others)?;
        Ok(things.iter().any(|it| it.name.starts_with("Downloads")))
    }

    /// Presses a row of it.
    pub fn press_page_row(&mut self, name: &str) -> Result<()> {
        let rows = self.page_menu()?;
        let row = rows.iter().find(|it| it.name.starts_with(name));
        let names = || rows.iter().map(|it| it.name.as_str()).collect::<Vec<_>>();
        let (x, y) = row
            .with_context(|| format!("no \"{name}\", only {:?}", names()))?
            .middle();
        // SAFETY: It only asks.
        let window = unsafe { WindowFromPoint(POINT { x, y }) };
        for message in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP] {
            let held = usize::from(message == WM_LBUTTONDOWN);
            post(window, message, held, inside(window, x, y))?;
            thread::sleep(Duration::from_millis(80));
        }
        Ok(())
    }

    /// The two buttons at the side of a mouse.
    pub fn side_button(&mut self, x: i32, y: i32, forward: bool) -> Result<()> {
        let _turn = turn();
        self.go_to(x, y)?;
        thread::sleep(Duration::from_millis(50));
        let (window, hit) = self.under(x, y)?;
        self.activate(window, hit, WM_XBUTTONDOWN);
        if hit != HTCLIENT as i32 {
            let which = if forward { 2 } else { 1 };
            let told = (which << 16) | hit as usize;
            post(window, WM_NCXBUTTONDOWN, told, both(x, y))?;
            thread::sleep(Duration::from_millis(90));
            return post(window, WM_NCXBUTTONUP, told, both(x, y));
        }
        let which = if forward { 2 } else { 1 };
        let held = if forward { 0x40 } else { 0x20 };
        let place = inside(window, x, y);
        post(window, WM_XBUTTONDOWN, (which << 16) | held, place)?;
        thread::sleep(Duration::from_millis(90));
        post(window, WM_XBUTTONUP, which << 16, place)?;
        thread::sleep(Duration::from_millis(60));
        Ok(())
    }

    fn things_of(&self, processes: &[u32]) -> Result<Vec<Thing>> {
        let mut things = Vec::new();
        for (window, _) in windows_of(processes) {
            // SAFETY: Plain calls of COM. A window that has gone gives an error.
            let found = unsafe {
                let cache = self.automation.CreateCacheRequest()?;
                cache.AddProperty(UIA_NamePropertyId)?;
                cache.AddProperty(UIA_BoundingRectanglePropertyId)?;
                cache.AddProperty(UIA_ControlTypePropertyId)?;
                cache.AddProperty(UIA_ToggleToggleStatePropertyId)?;
                let all = self.automation.CreateTrueCondition()?;
                self.automation
                    .ElementFromHandle(window)
                    .and_then(|it| it.FindAllBuildCache(TreeScope_Subtree, &all, &cache))
            };
            let Ok(found) = found else { continue };
            // SAFETY: As above.
            for index in 0..unsafe { found.Length() }? {
                // SAFETY: As above.
                let (name, place, kind, switch) = unsafe {
                    let it = found.GetElement(index)?;
                    (
                        it.CachedName().unwrap_or_default().to_string(),
                        it.CachedBoundingRectangle().unwrap_or_default(),
                        it.CachedControlType().unwrap_or_default(),
                        it.GetCachedPropertyValueEx(UIA_ToggleToggleStatePropertyId, true),
                    )
                };
                if !name.is_empty() && place.right > place.left && place.bottom > place.top {
                    let place = [place.left, place.top, place.right, place.bottom];
                    let on = switch.ok().and_then(|it| i32::try_from(&it).ok());
                    let on = on.map(|it| it == 1);
                    things.push(Thing {
                        kind,
                        name,
                        on,
                        place,
                    });
                }
            }
        }
        Ok(things)
    }

    /// The first thing whose name starts like this. "tab:", "row:" or "button:" before it says
    /// what it must be, because a page can have words of the same name.
    pub fn look(&self, name: &str) -> Result<Option<Thing>> {
        // One look in about 400 comes while the window is drawn, and a row is missing in it.
        if let Some(it) = self.look_once(name)? {
            return Ok(Some(it));
        }
        thread::sleep(Duration::from_millis(60));
        self.look_once(name)
    }

    fn look_once(&self, name: &str) -> Result<Option<Thing>> {
        let kinds = [
            ("tab:", UIA_TabItemControlTypeId),
            ("row:", UIA_MenuItemControlTypeId),
            ("button:", UIA_ButtonControlTypeId),
            ("list:", UIA_ListItemControlTypeId),
            ("link:", UIA_HyperlinkControlTypeId),
        ];
        let kind = kinds.iter().find(|(start, _)| name.starts_with(start));
        let name = kind.map_or(name, |(start, _)| &name[start.len()..]);
        let mut things = self.things()?;
        things.retain(|it| {
            kind.is_none_or(|&(_, kind)| it.kind == kind) && it.name.starts_with(name)
        });
        // "No" before "Not now".
        let exact = things.iter().position(|it| it.name == name);
        Ok(things.into_iter().nth(exact.unwrap_or(0)))
    }

    /// Waits until it is there and has come to rest.
    pub fn find(&self, name: &str) -> Result<Thing> {
        // Many belong to a page, and with several tests at once a page takes its time. How fast
        // dash answers is measured elsewhere.
        let end = Instant::now() + Duration::from_secs(15);
        let mut last = None;
        while Instant::now() < end {
            if let Some(it) = self.look(name)? {
                if last == Some(it.place) {
                    return Ok(it);
                }
                last = Some(it.place);
            }
            thread::sleep(Duration::from_millis(60));
        }
        let short = |it: Thing| it.name.chars().take(30).collect::<String>();
        let names: Vec<_> = self.things()?.into_iter().map(short).collect();
        bail!("there is no \"{name}\" to press, only {names:?}")
    }

    /// As Windows says it. Nothing else on the PC hears of it.
    pub fn set_active(&self, active: bool) -> Result<()> {
        let window = self.main()?;
        // SAFETY: The message holds a number only, and goes to a dash that a test has started.
        unsafe {
            SendMessageW(
                window,
                WM_ACTIVATE,
                Some(WPARAM(active.into())),
                Some(LPARAM(0)),
            )
        };
        Ok(())
    }

    pub fn press(&mut self, name: &str) -> Result<Landed> {
        self.press_with(name, Button::Left)
    }

    pub fn press_with(&mut self, name: &str, button: Button) -> Result<Landed> {
        let (x, y) = self.find(name)?.middle();
        self.press_at(x, y, button)
            .with_context(|| format!("pressing \"{name}\""))
    }

    /// A page's window belongs to the engine, but lies in one of dash.
    fn is_ours(&self, window: HWND) -> bool {
        // SAFETY: These only ask.
        unsafe {
            [window, GetAncestor(window, GA_ROOT)].iter().any(|&it| {
                let mut owner = 0;
                GetWindowThreadProcessId(it, Some(&mut owner));
                owner == self.process
            })
        }
    }

    /// The window that gets the mouse there, and what Windows takes the place for.
    fn under(&self, x: i32, y: i32) -> Result<(HWND, i32)> {
        // SAFETY: These only ask.
        let mut window = unsafe { WindowFromPoint(POINT { x, y }) };
        for _ in 0..20 {
            if self.is_ours(window) {
                break;
            }
            // Some tests run several dashes at once. This one comes to the top, but does not
            // become the active window.
            let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
            // SAFETY: It is a window of a dash that the test has started. The other only asks.
            window = unsafe {
                // Windows lets only the program in front use HWND_TOP.
                let main = self.main()?;
                SetWindowPos(main, Some(HWND_TOPMOST), 0, 0, 0, 0, flags)?;
                SetWindowPos(main, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags)?;
                thread::sleep(Duration::from_millis(15));
                WindowFromPoint(POINT { x, y })
            };
        }
        loop {
            ensure!(
                self.is_ours(window),
                "\"{}\" lies over dash at {x} {y}, which is at {:?}",
                crate::place::title(window),
                crate::place::seen(self.main()?)
            );
            let hit = send(window, WM_NCHITTEST, 0, both(x, y)) as i32;
            if hit != HTTRANSPARENT {
                return Ok((window, hit));
            }
            // SAFETY: As above.
            window = unsafe { GetParent(window) }.context("nothing takes the mouse there")?;
        }
    }

    /// What Windows does before every press.
    fn activate(&mut self, window: HWND, hit: i32, message: u32) -> bool {
        // SAFETY: It only asks.
        let root = unsafe { GetAncestor(window, GA_ROOT) };
        let answer = send(
            window,
            WM_MOUSEACTIVATE,
            root.0 as usize,
            both(hit, message as i32),
        ) as u32;
        let takes = answer == MA_ACTIVATE || answer == MA_ACTIVATEANDEAT;
        if takes && root != self.active {
            let before = std::mem::replace(&mut self.active, root);
            send(before, WM_ACTIVATE, 0, root.0 as isize);
            // By a click.
            send(root, WM_ACTIVATE, 2, before.0 as isize);
        }
        answer != MA_ACTIVATEANDEAT && answer != MA_NOACTIVATEANDEAT
    }

    fn holder(&self, or: HWND) -> HWND {
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: It only asks, and the structure has its size.
        unsafe {
            let thread = GetWindowThreadProcessId(or, None);
            let _ = GetGUIThreadInfo(thread, &mut info);
        }
        if info.hwndCapture.is_invalid() {
            or
        } else {
            info.hwndCapture
        }
    }

    pub fn point(&self, x: i32, y: i32) -> Result<()> {
        let _turn = turn();
        self.go_to(x, y)
    }

    fn go_to(&self, x: i32, y: i32) -> Result<()> {
        let (window, hit) = self.under(x, y)?;
        if hit == HTCLIENT as i32 {
            post(window, WM_MOUSEMOVE, 0, inside(window, x, y))
        } else {
            post(window, WM_NCMOUSEMOVE, hit as usize, both(x, y))
        }
    }

    /// The pointer goes to the page in one step, as with a quick hand: the last that dash heard
    /// of it was a place in its own area. Windows then says that it has left. The 1 is for dash,
    /// which ignores what Windows itself says about a pointer that is not there.
    pub fn jump_to(&self, x: i32, y: i32) -> Result<()> {
        let _turn = turn();
        let (window, _) = self.under(x, y)?;
        let main = self.main()?;
        ensure!(window != main, "that is dash's own area");
        post(main, WM_MOUSELEAVE, 1, 0)?;
        post(window, WM_MOUSEMOVE, 0, inside(window, x, y))
    }

    /// The color that dash's window has there now.
    pub fn color(&self, x: i32, y: i32) -> Result<u32> {
        Ok(self.colors(x, y, 1)?[0])
    }

    /// This many colors beside each other.
    pub fn colors(&self, x: i32, y: i32, count: usize) -> Result<Vec<u32>> {
        let ([left, top, ..], wide, dots) = self.picture()?;
        let at = (y - top) * wide + x - left;
        let row = dots.get(at as usize..at as usize + count);
        Ok(row.context("outside")?.to_vec())
    }

    /// Where the window is, how wide it is, and all its colors.
    pub fn picture(&self) -> Result<([i32; 4], i32, Vec<u32>)> {
        let place = windows_of(&[self.process]).first().context("no window")?.1;
        let (wide, mut dots) = Self::picture_of(self.main()?, place)?;
        for dot in &mut dots {
            *dot &= 0xff_ffff;
        }
        Ok((place, wide, dots))
    }

    /// The window with everything that lies over it, such as the companion and an open menu.
    pub fn whole_picture(&self) -> Result<(i32, Vec<u32>)> {
        let all = windows_of(&[self.process]);
        let (place, wide, mut dots) = self.picture()?;
        for (window, over) in all.iter().skip(1) {
            let Ok((row, more)) = Self::picture_of(*window, *over) else {
                continue;
            };
            for (at, dot) in more.iter().enumerate() {
                let (x, y) = (at as i32 % row, at as i32 / row);
                let (x, y) = (x + over[0] - place[0], y + over[1] - place[1]);
                let clear = 255 - (dot >> 24);
                if x < 0 || x >= wide || y < 0 || clear == 255 {
                    continue;
                }
                let Some(under) = dots.get_mut((y * wide + x) as usize) else {
                    continue;
                };
                let part = |shift: u32| {
                    let mixed = (*dot >> shift & 255) + (*under >> shift & 255) * clear / 255;
                    mixed.min(255) << shift
                };
                *under = part(0) | part(8) | part(16);
            }
        }
        // Without the frame for the mouse, which nobody sees.
        const FRAME: i32 = 8;
        let high = dots.len() as i32 / wide;
        let seen = |at: i32| {
            let (x, y) = (at % wide, at / wide);
            x >= FRAME && x < wide - FRAME && y < high - FRAME
        };
        let inner = dots.iter().zip(0..).filter(|(_, at)| seen(*at));
        Ok((wide - 2 * FRAME, inner.map(|(dot, _)| *dot).collect()))
    }

    /// With how much of each point can be seen through, in the highest byte.
    fn picture_of(main: HWND, place: [i32; 4]) -> Result<(i32, Vec<u32>)> {
        let [left, top, right, bottom] = place;
        let (wide, high) = (right - left, bottom - top);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: wide,
                biHeight: -high,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut dots = vec![0_u32; (wide * high) as usize];
        // SAFETY: The picture has room for the whole window, and all handles go again here.
        unsafe {
            let screen = GetDC(None);
            let to = CreateCompatibleDC(Some(screen));
            let picture = CreateCompatibleBitmap(screen, wide, high);
            let before = SelectObject(to, picture.into());
            // 2 is PW_RENDERFULLCONTENT.
            let drawn = PrintWindow(main, to, PRINT_WINDOW_FLAGS(2)).as_bool();
            SelectObject(to, before);
            let start = Some(dots.as_mut_ptr().cast());
            GetDIBits(
                to,
                picture,
                0,
                high as u32,
                start,
                &mut info,
                DIB_RGB_COLORS,
            );
            let _ = DeleteObject(picture.into());
            let _ = DeleteDC(to);
            ReleaseDC(None, screen);
            ensure!(drawn, "Windows gives no picture of dash");
        }
        Ok((wide, dots))
    }

    pub fn press_at(&mut self, x: i32, y: i32, button: Button) -> Result<Landed> {
        let _turn = turn();
        self.go_to(x, y)?;
        thread::sleep(Duration::from_millis(50));
        let (window, hit) = self.under(x, y)?;
        let (down, up, held) = button.messages();
        if [HTMINBUTTON, HTMAXBUTTON, HTCLOSE].contains(&(hit as u32)) {
            self.activate(window, hit, WM_NCLBUTTONDOWN);
            post(window, WM_NCLBUTTONDOWN, hit as usize, both(x, y))?;
            thread::sleep(Duration::from_millis(60));
            post(window, WM_NCLBUTTONUP, hit as usize, both(x, y))?;
            return Ok(Landed::WindowButton);
        }
        if hit != HTCLIENT as i32 {
            // Not sent: Windows would begin to move the window with the real pointer.
            ensure!(hit == HTCAPTION as i32, "Windows says {hit} is at {x} {y}");
            return Ok(Landed::TitleBar);
        }
        if self.activate(window, hit, down) {
            post(window, down, held, inside(window, x, y))?;
        }
        thread::sleep(HOLD);
        let window = self.holder(window);
        // SAFETY: It only asks.
        let window = match unsafe { GetAncestor(window, GA_ROOT) } {
            root if root.is_invalid() => self.under(x, y)?.0,
            _ => window,
        };
        // The window from before may be hidden by now, but not if it holds the mouse.
        let window = if self.holder(window) == window && !visible(window) {
            self.under(x, y)?.0
        } else {
            window
        };
        post(window, up, 0, inside(window, x, y))?;
        thread::sleep(Duration::from_millis(60));
        Ok(Landed::Inside)
    }

    /// Down and up arrive together, as when a finger taps a touchpad, this many times.
    pub fn tap(&mut self, x: i32, y: i32, button: Button, times: usize) -> Result<Landed> {
        self.point(x, y)?;
        thread::sleep(Duration::from_millis(50));
        self.arrive(x, y, button, times)
    }

    /// The same, but the pointer also arrives only now.
    pub fn arrive(&mut self, x: i32, y: i32, button: Button, times: usize) -> Result<Landed> {
        let _turn = turn();
        self.go_to(x, y)?;
        let (window, hit) = self.under(x, y)?;
        if hit != HTCLIENT as i32 {
            return Ok(Landed::TitleBar);
        }
        let (down, up, held) = button.messages();
        let place = inside(window, x, y);
        for time in 0..times {
            if time > 0 {
                thread::sleep(Duration::from_millis(90));
            }
            if self.activate(window, hit, down) {
                post(window, down, held, place)?;
            }
            post(window, up, 0, place)?;
        }
        thread::sleep(Duration::from_millis(60));
        Ok(Landed::Inside)
    }

    /// A press on a button of the window that lasts so many microseconds. Windows asks what is
    /// under the pointer once for the press and once more for the release.
    pub fn flick(&mut self, x: i32, y: i32, wait: u64) -> Result<()> {
        let _turn = turn();
        self.go_to(x, y)?;
        thread::sleep(Duration::from_millis(50));
        let (window, hit) = self.under(x, y)?;
        self.activate(window, hit, WM_NCLBUTTONDOWN);
        post(window, WM_NCLBUTTONDOWN, hit as usize, both(x, y))?;
        let end = std::time::Instant::now() + Duration::from_micros(wait);
        while std::time::Instant::now() < end {
            std::hint::spin_loop();
        }
        match send(window, WM_NCHITTEST, 0, both(x, y)) as u32 {
            HTCLIENT => post(window, WM_LBUTTONUP, 0, inside(window, x, y)),
            hit => post(window, WM_NCLBUTTONUP, hit as usize, both(x, y)),
        }
    }

    /// As `arrive`, for a button of the window.
    pub fn arrive_button(&mut self, x: i32, y: i32) -> Result<()> {
        let _turn = turn();
        self.go_to(x, y)?;
        let (window, hit) = self.under(x, y)?;
        self.activate(window, hit, WM_NCLBUTTONDOWN);
        post(window, WM_NCLBUTTONDOWN, hit as usize, both(x, y))?;
        match send(window, WM_NCHITTEST, 0, both(x, y)) as u32 {
            HTCLIENT => post(window, WM_LBUTTONUP, 0, inside(window, x, y)),
            hit => post(window, WM_NCLBUTTONUP, hit as usize, both(x, y)),
        }
    }

    /// The mouse of this PC itself, as Windows gives it to every program. Only while nobody uses
    /// the PC: `nobody_is_here` first. It never presses on a window that is not the test's, and
    /// gives up when somebody else has moved the mouse since `last`.
    pub fn real_press(&self, x: i32, y: i32, last: &mut Option<(i32, i32)>) -> Result<()> {
        let _turn = turn();
        if let Some(before) = *last {
            ensure!(
                pointer()? == before,
                "somebody moved the mouse, so this stops"
            );
        }
        self.under(x, y)?;
        if std::env::var_os("DASH_TEST_AT_ONCE").is_some() {
            // As a program does it that works the mouse for somebody.
            mouse(x, y, MOUSEEVENTF_MOVE)?;
            mouse(x, y, MOUSEEVENTF_LEFTDOWN)?;
            mouse(x, y, MOUSEEVENTF_LEFTUP)?;
            *last = Some(pointer()?);
            return Ok(());
        }
        mouse(x, y, MOUSEEVENTF_MOVE)?;
        thread::sleep(Duration::from_millis(40));
        *last = Some(pointer()?);
        let (window, _) = self.under(x, y)?;
        ensure!(self.is_ours(window), "that is not the test's window");
        mouse(x, y, MOUSEEVENTF_LEFTDOWN)?;
        thread::sleep(Duration::from_millis(30));
        mouse(x, y, MOUSEEVENTF_LEFTUP)
    }

    /// The real wheel, three steps down.
    /// The real pointer goes here, in small steps, and rests. Presses nothing.
    pub fn real_rest(&self, x: i32, y: i32, last: &mut Option<(i32, i32)>) -> Result<()> {
        if let Some(before) = *last {
            ensure!(
                pointer()? == before,
                "somebody moved the mouse, so this stops"
            );
        }
        let (from_x, from_y) = pointer()?;
        for step in 1..=12 {
            let at = |from: i32, to: i32| from + (to - from) * step / 12;
            mouse(at(from_x, x), at(from_y, y), MOUSEEVENTF_MOVE)?;
            thread::sleep(Duration::from_millis(16));
        }
        *last = Some(pointer()?);
        // SAFETY: It only asks.
        std::fs::write(own_mark(), unsafe { GetTickCount() }.to_string())?;
        Ok(())
    }

    /// The windows of other programs that can be seen over this dash, such as what Windows opens
    /// beside "Maximize".
    pub fn strangers(&self) -> Result<Vec<(isize, String)>> {
        let main = self.main()?;
        // `EnumWindows` leaves out what Windows itself opens at "Maximize". This does not. A
        // window that closes meanwhile ends the walk, so it has an end in any case.
        let mut all: Vec<HWND> = Vec::new();
        // SAFETY: It only asks, for the window behind the last one.
        while let Ok(next) = unsafe { FindWindowExW(None, all.last().copied(), None, None) } {
            all.push(next);
            ensure!(all.len() < 20_000, "the list of windows has no end");
        }
        ensure!(all.contains(&main), "the list of windows ended before dash");
        let place = |window: HWND| {
            let mut place = RECT::default();
            // SAFETY: `place` is a valid out pointer.
            unsafe { GetWindowRect(window, &mut place) }
                .ok()
                .map(|()| place)
        };
        let ours = place(main).context("dash has no place")?;
        // They come from the front to the back, and only those before dash can cover it.
        let before = all.into_iter().take_while(|&it| it != main);
        let found = before.filter(|&it| {
            let mut cloaked = 0u32;
            // SAFETY: `cloaked` is as large as said.
            let _ =
                unsafe { DwmGetWindowAttribute(it, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4) };
            let lies_over = place(it).is_some_and(|it| {
                it.left < ours.right
                    && it.right > ours.left
                    && it.top < ours.bottom
                    && it.bottom > ours.top
            });
            visible(it) && cloaked == 0 && lies_over && !self.is_ours(it)
        });
        Ok(found.map(|it| (it.0 as isize, class_of(it))).collect())
    }

    pub fn real_wheel(&self, x: i32, y: i32, last: &mut Option<(i32, i32)>) -> Result<()> {
        if let Some(before) = *last {
            ensure!(
                pointer()? == before,
                "somebody moved the mouse, so this stops"
            );
        }
        self.under(x, y)?;
        mouse(x, y, MOUSEEVENTF_MOVE)?;
        *last = Some(pointer()?);
        for _ in 0..3 {
            thread::sleep(Duration::from_millis(60));
            mouse(x, y, MOUSEEVENTF_WHEEL)?;
        }
        Ok(())
    }

    /// The real mouse goes to another program: a small window of this test.
    pub fn real_press_on(&self, other: &Other, last: &mut Option<(i32, i32)>) -> Result<()> {
        let (x, y) = other.place;
        if let Some(before) = *last {
            ensure!(
                pointer()? == before,
                "somebody moved the mouse, so this stops"
            );
        }
        mouse(x, y, MOUSEEVENTF_MOVE)?;
        thread::sleep(Duration::from_millis(40));
        *last = Some(pointer()?);
        // SAFETY: It only asks.
        let there = unsafe { WindowFromPoint(POINT { x, y }) };
        ensure!(
            there.0 as isize == other.window,
            "something lies over the small window"
        );
        mouse(x, y, MOUSEEVENTF_LEFTDOWN)?;
        thread::sleep(Duration::from_millis(30));
        mouse(x, y, MOUSEEVENTF_LEFTUP)
    }

    /// What Windows sends for the first or second key of a video, without the key.
    pub fn video_key(&self, turn: usize, which: usize) -> Result<()> {
        let id = 0x100 + (turn % 0x1000) * 2 + which;
        post(self.main()?, WM_HOTKEY, id, 0)
    }

    /// As with Alt+F4.
    pub fn close(&self) -> Result<()> {
        post(self.main()?, WM_CLOSE, 0, 0)
    }

    /// Whether Windows says that dash's main window is the one in front.
    pub fn is_in_front(&self) -> Result<bool> {
        // SAFETY: It only asks.
        Ok(unsafe { GetForegroundWindow() } == self.main()?)
    }

    /// Presses as fast as somebody who selects a word (2) or a paragraph (3).
    pub fn real_presses(
        &self,
        (x, y): (i32, i32),
        times: usize,
        last: &mut Option<(i32, i32)>,
    ) -> Result<()> {
        self.real_press(x, y, last)?;
        for _ in 1..times {
            thread::sleep(Duration::from_millis(70));
            mouse(x, y, MOUSEEVENTF_LEFTDOWN)?;
            thread::sleep(Duration::from_millis(30));
            mouse(x, y, MOUSEEVENTF_LEFTUP)?;
        }
        Ok(())
    }

    /// Where Windows sends real keys now: the window in front, and what has the keyboard in it.
    pub fn real_front(&self) -> Result<String> {
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: These only ask, and the structure has its size.
        let (front, focus) = unsafe {
            let front = GetForegroundWindow();
            let thread = GetWindowThreadProcessId(front, None);
            GetGUIThreadInfo(thread, &mut info)?;
            (front, info.hwndFocus)
        };
        // SAFETY: It only asks.
        let above = unsafe { GetAncestor(focus, GA_ROOT) };
        Ok(format!(
            "in front {} \"{}\"{}, keys go to {} in \"{}\"",
            class_of(front),
            crate::place::title(front),
            if self.is_ours(front) { " of dash" } else { "" },
            class_of(focus),
            crate::place::title(above),
        ))
    }

    /// Real keys, as Windows gives them to every program: all in one go, so that none stays down.
    /// Only while nobody uses the PC, and only while a window of this dash or of its engine is in
    /// front.
    pub fn real_keys(&self, held: &[u16], key: u16) -> Result<()> {
        let mut owner = 0;
        // SAFETY: These only ask.
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut owner)) };
        let ours = crate::processes::tree(self.process)?;
        ensure!(
            ours.iter().any(|(process, _)| *process == owner),
            "a window that is not the test's is in front"
        );
        let down = held.iter().chain([&key]).map(|it| (*it, false));
        let up = [&key].into_iter().chain(held.iter().rev());
        let events: Vec<_> = down
            .chain(up.map(|it| (*it, true)))
            .map(|(key, is_up)| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(key),
                        dwFlags: if is_up {
                            KEYEVENTF_KEYUP
                        } else {
                            KEYBD_EVENT_FLAGS(0)
                        },
                        ..Default::default()
                    },
                },
            })
            .collect();
        // SAFETY: Whole events with their size.
        let sent = unsafe { SendInput(&events, size_of::<INPUT>() as i32) };
        ensure!(
            sent as usize == events.len(),
            "Windows did not take the keys"
        );
        thread::sleep(Duration::from_millis(30));
        // SAFETY: It only reads a clock.
        std::fs::write(own_mark(), unsafe { GetTickCount() }.to_string())?;
        Ok(())
    }

    /// As if the user had gone to another program.
    pub fn leave_window(&mut self) {
        let before = std::mem::take(&mut self.active);
        send(before, WM_ACTIVATE, 0, 0);
    }

    pub fn shape(&self) -> Result<String> {
        let main = self.main()?;
        // SAFETY: These only ask.
        let (small, large) = unsafe { (IsIconic(main), IsZoomed(main)) };
        Ok(match (small.as_bool(), large.as_bool()) {
            (true, _) => "small",
            (_, true) => "large",
            _ => "normal",
        }
        .into())
    }

    pub fn show_normal(&self) -> Result<()> {
        // SAFETY: It is a window of a dash that the test has started.
        let _ = unsafe { ShowWindowAsync(self.main()?, SW_SHOWNOACTIVATE) };
        Ok(())
    }

    pub fn tap_on(&mut self, name: &str) -> Result<Landed> {
        let (x, y) = self.find(name)?.middle();
        self.tap(x, y, Button::Left, 1)
    }

    /// Presses here, goes there in small steps, and lets go.
    pub fn drag(&mut self, from: (i32, i32), to: (i32, i32)) -> Result<Landed> {
        let landed = self.lift(from, to)?;
        if landed == Landed::Inside {
            self.let_go(to.0, to.1)?;
        }
        Ok(landed)
    }

    fn lift(&mut self, from: (i32, i32), to: (i32, i32)) -> Result<Landed> {
        let _turn = turn();
        let (x, y) = from;
        self.go_to(x, y)?;
        thread::sleep(Duration::from_millis(50));
        let (window, hit) = self.under(x, y)?;
        if hit != HTCLIENT as i32 {
            return Ok(Landed::TitleBar);
        }
        self.activate(window, hit, WM_LBUTTONDOWN);
        post(window, WM_LBUTTONDOWN, 1, inside(window, x, y))?;
        thread::sleep(Duration::from_millis(80));
        const STEPS: i32 = 25;
        for step in 1..=STEPS {
            let at = |from: i32, to: i32| from + (to - from) * step / STEPS;
            let place = inside(window, at(x, to.0), at(y, to.1));
            post(self.holder(window), WM_MOUSEMOVE, 1, place)?;
            thread::sleep(Duration::from_millis(16));
        }
        thread::sleep(Duration::from_millis(80));
        Ok(Landed::Inside)
    }

    fn let_go(&self, x: i32, y: i32) -> Result<()> {
        let window = self.holder(self.main()?);
        post(window, WM_LBUTTONUP, 0, inside(window, x, y))?;
        thread::sleep(Duration::from_millis(60));
        Ok(())
    }

    /// One of `VERBS`, with places in dash's window.
    pub fn act(&mut self, verb: &str, rest: &str) -> Result<()> {
        let name = match (verb, rest) {
            ("choose", _) => Some(format!("row:{rest}")),
            ("button", _) => Some(format!("button:{rest}")),
            ("press-on", _) => Some(rest.to_owned()),
            ("devices", "once") => Some("button:Allow once".into()),
            ("devices", "on") => Some("button:Always allow".into()),
            ("devices", "off") => Some("button:Block".into()),
            ("devices", _) => Some("button:Not now".into()),
            ("close-anyway", "on") => Some("button:Close anyway".into()),
            ("close-anyway", _) => Some("button:Cancel".into()),
            ("links-of", "files") => Some("Show: All files".into()),
            ("links-of", _) => Some(format!("Show: {rest}")),
            ("links-tick", _) => Some("button:Tick all".into()),
            ("links-get", _) => Some("button:Download ".into()),
            _ => None,
        };
        if let Some(name) = name {
            let landed = self.press(&name)?;
            ensure!(landed == Landed::Inside, "Windows takes it as {landed:?}");
            return Ok(());
        }
        let numbers = rest
            .split(' ')
            .map(|it| anyhow::Ok(it.parse::<f32>()?.round() as i32));
        let numbers = numbers.collect::<Result<Vec<_>>>()?;
        let [x, y, more @ ..] = &numbers[..] else {
            bail!("no place");
        };
        let (x, y) = self.on_screen(*x, *y)?;
        match (verb, more) {
            ("hover", []) => self.point(x, y),
            ("jump", []) => self.jump_to(x, y),
            ("click", []) => self.press_at(x, y, Button::Left).map(drop),
            ("right-click", []) => self.press_at(x, y, Button::Right).map(drop),
            // A notch of a wheel is 120, and moves by 100 pixels.
            ("wheel", [by]) => {
                for _ in 0..(by.abs() + 50) / 100 {
                    self.wheel(x, y, 120 * by.signum())?;
                    thread::sleep(Duration::from_millis(30));
                }
                Ok(())
            }
            ("lift", [to_x, to_y]) => {
                let to = self.on_screen(*to_x, *to_y)?;
                self.lift((x, y), to).map(drop)
            }
            ("let-go", []) => self.let_go(x, y),
            _ => bail!("not understood"),
        }
    }

    /// A place in dash's window, on the screen.
    pub fn on_screen(&self, x: i32, y: i32) -> Result<(i32, i32)> {
        let mut at = POINT { x, y };
        // SAFETY: `at` is a valid point.
        unsafe { ClientToScreen(self.main()?, &mut at) }.ok()?;
        Ok((at.x, at.y))
    }

    /// With Ctrl. Down is negative. Real wheels send 120 for each notch.
    pub fn zoom_wheel(&self, x: i32, y: i32, amount: i32) -> Result<()> {
        let _turn = turn();
        self.go_to(x, y)?;
        let (window, _) = self.under(x, y)?;
        with_ctrl(window, || {
            let keys = both(8, amount) as usize;
            post(window, WM_MOUSEWHEEL, keys, both(x, y))?;
            thread::sleep(Duration::from_millis(80));
            Ok(())
        })
    }

    pub fn wheel(&self, x: i32, y: i32, amount: i32) -> Result<()> {
        let _turn = turn();
        self.go_to(x, y)?;
        let (window, _) = self.under(x, y)?;
        post(window, WM_MOUSEWHEEL, both(0, amount) as usize, both(x, y))
    }

    /// A click with these keys held down.
    pub fn click_with(&mut self, held: &[u16], x: i32, y: i32, button: Button) -> Result<()> {
        self.go_to(x, y)?;
        let (window, _) = self.under(x, y)?;
        with_keys(window, held, || self.press_at(x, y, button).map(|_| ()))
    }

    /// Writes this place into the dialog of Windows that asks where to save, and presses "Save".
    /// Returns whether there was one.
    pub fn save_as(&self, place: &std::path::Path) -> Result<bool> {
        unsafe extern "system" fn each(window: HWND, list: LPARAM) -> windows::core::BOOL {
            // SAFETY: `list` is the vector below, which outlives the call.
            unsafe { &mut *(list.0 as *mut Vec<HWND>) }.push(window);
            true.into()
        }
        let Some(dialog) = self.dialog()? else {
            return Ok(false);
        };
        let mut parts: Vec<HWND> = Vec::new();
        // SAFETY: `each` is called only before this returns.
        let _ =
            unsafe { EnumChildWindows(Some(dialog), Some(each), LPARAM(&raw mut parts as isize)) };
        let field = parts
            .into_iter()
            .find(|it| class_of(*it) == "Edit" && visible(*it))
            .context("the dialog has no field for a name")?;
        let name: Vec<u16> = place.to_string_lossy().encode_utf16().chain([0]).collect();
        // SAFETY: Windows copies the text to the other program. It outlives the call.
        unsafe {
            SendMessageW(
                field,
                WM_SETTEXT,
                None,
                Some(LPARAM(name.as_ptr() as isize)),
            )
        };
        thread::sleep(Duration::from_millis(200));
        // 1 is the button that saves, in every such dialog.
        post(dialog, WM_COMMAND, 1, 0)?;
        thread::sleep(Duration::from_millis(300));
        Ok(true)
    }

    fn dialog(&self) -> Result<Option<HWND>> {
        Ok(self.dialogs()?.into_iter().next())
    }

    fn dialogs(&self) -> Result<Vec<HWND>> {
        let all = crate::processes::tree(self.process)?;
        let mut all: Vec<_> = all.into_iter().map(|(process, _)| process).collect();
        all.push(self.process);
        let windows = windows_of(&all).into_iter().map(|(window, _)| window);
        Ok(windows
            .filter(|window| class_of(*window) == "#32770")
            .collect())
    }

    /// Presses "Yes" in the question that a dialog of Windows asks. Returns whether it asked.
    pub fn agree_dialog(&self) -> Result<bool> {
        // TDM_CLICK_BUTTON and IDYES.
        const CLICK: u32 = 0x0466;
        for _ in 0..20 {
            // The question belongs to the dialog itself.
            let question = self.dialogs()?.into_iter().find(|it| {
                // SAFETY: It only asks.
                let owner = unsafe { GetWindow(*it, GW_OWNER) }.unwrap_or_default();
                !owner.is_invalid() && class_of(owner) == "#32770"
            });
            if let Some(question) = question {
                post(question, CLICK, 6, 0)?;
                thread::sleep(Duration::from_millis(300));
                return Ok(true);
            }
            thread::sleep(Duration::from_millis(100));
        }
        Ok(false)
    }

    /// Closes a dialog of Windows, as its Cancel does. Returns whether there was one.
    pub fn cancel_dialog(&self) -> Result<bool> {
        let dialog = self.dialog()?;
        if let Some(dialog) = dialog {
            post(dialog, WM_CLOSE, 0, 0)?;
            thread::sleep(Duration::from_millis(300));
        }
        Ok(dialog.is_some())
    }

    pub fn ctrl_key(&self, key: u16) -> Result<()> {
        with_ctrl(self.keyboard()?, || self.key(key))
    }

    /// With Ctrl, Shift or Alt held down.
    pub fn chord(&self, held: &[u16], key: u16) -> Result<()> {
        let window = self.keyboard()?;
        with_keys(window, held, || {
            // Windows tells of a key with Alt in another way, with a sign for Alt in it.
            if held != [VK_MENU.0] {
                return self.key(key);
            }
            post(
                window,
                WM_SYSKEYDOWN,
                key.into(),
                0x2000_0001 | place_of(key),
            )?;
            thread::sleep(Duration::from_millis(40));
            let up = 0xE000_0001_u32 as i32 as isize | place_of(key);
            post(window, WM_SYSKEYUP, key.into(), up)?;
            thread::sleep(Duration::from_millis(40));
            Ok(())
        })
    }

    /// The window that has the keyboard now, in dash or in the engine.
    pub fn keyboard_is_in_page(&self) -> Result<bool> {
        Ok(class_of(self.keyboard()?).starts_with("Chrome_"))
    }

    pub fn keyboard(&self) -> Result<HWND> {
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: It only asks, and the structure has its size.
        unsafe {
            let thread = GetWindowThreadProcessId(self.main()?, None);
            GetGUIThreadInfo(thread, &mut info)?;
        }
        ensure!(!info.hwndFocus.is_invalid(), "nothing has the keyboard");
        Ok(info.hwndFocus)
    }

    /// The window of dash that is active, by its title.
    pub fn active_title(&self) -> Result<String> {
        let window = self.keyboard()?;
        // SAFETY: It only asks.
        Ok(crate::place::title(unsafe { GetAncestor(window, GA_ROOT) }))
    }

    /// Whether a window of the engine that lies above dash has the keyboard.
    pub fn keyboard_is_in_list(&self) -> Result<bool> {
        let window = self.keyboard()?;
        // SAFETY: It only asks.
        let root = unsafe { GetAncestor(window, GA_ROOT) };
        Ok(class_of(root).starts_with("Chrome_"))
    }

    /// What each window of the engine says about the keyboard: its class, and what has it there.
    pub fn engine_keyboards(&self) -> Result<Vec<String>> {
        let all = crate::processes::tree(self.process)?;
        let all: Vec<_> = all.into_iter().map(|(process, _)| process).collect();
        let mut said = Vec::new();
        for (window, ..) in windows_of(&all) {
            let mut info = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            // SAFETY: These only ask, and the structure has its size.
            let thread = unsafe { GetWindowThreadProcessId(window, None) };
            // SAFETY: As above.
            let known = unsafe { GetGUIThreadInfo(thread, &mut info) }.is_ok();
            said.push(format!(
                "{window:?} {} \"{}\" thread {thread}: {known}, active {:?}, focus {:?} {}",
                class_of(window),
                crate::place::title(window),
                info.hwndActive,
                info.hwndFocus,
                class_of(info.hwndFocus),
            ));
        }
        Ok(said)
    }

    /// What Windows believes to be under this place of dash.
    pub fn kind_of_place(&self, x: i32, y: i32) -> Result<i32> {
        Ok(send(self.main()?, WM_NCHITTEST, 0, both(x, y)) as i32)
    }

    /// A key without Ctrl, Shift or Alt, to whatever has the keyboard.
    pub fn key(&self, key: u16) -> Result<()> {
        let window = self.keyboard()?;
        post(window, WM_KEYDOWN, key.into(), 1 | place_of(key))?;
        thread::sleep(Duration::from_millis(40));
        post(
            window,
            WM_KEYUP,
            key.into(),
            0xC000_0001_u32 as i32 as isize | place_of(key),
        )?;
        thread::sleep(Duration::from_millis(40));
        Ok(())
    }
}

pub fn class_of(window: HWND) -> String {
    let mut name = [0; 64];
    // SAFETY: It only reads into the buffer that it gets.
    let length = unsafe { GetClassNameW(window, &mut name) };
    String::from_utf16_lossy(&name[..length as usize])
}

/// Where the key is on the keyboard, as Windows says it with every press.
fn place_of(key: u16) -> isize {
    // SAFETY: It only looks into the layout of the keyboard.
    let code = unsafe { MapVirtualKeyW(key.into(), MAPVK_VK_TO_VSC_EX) };
    let extended = isize::from(code & 0xE000 != 0) << 24;
    (code as isize & 0xFF) << 16 | extended
}

/// While this runs, Ctrl is down for the threads of this window, and for nobody else.
fn with_ctrl(window: HWND, run: impl FnOnce() -> Result<()>) -> Result<()> {
    with_keys(window, &[VK_CONTROL.0], run)
}

/// The same for any of Ctrl, Shift and Alt.
fn with_keys(window: HWND, held: &[u16], run: impl FnOnce() -> Result<()>) -> Result<()> {
    let left = |key: &u16| match *key {
        key if key == VK_CONTROL.0 => VK_LCONTROL.0,
        key if key == VK_SHIFT.0 => VK_LSHIFT.0,
        _ => VK_LMENU.0,
    };
    let all: Vec<u16> = held.iter().flat_map(|key| [*key, left(key)]).collect();
    // SAFETY: Both threads exist, and the state has the 256 bytes that Windows asks for. The
    // threads are taken apart again below.
    unsafe {
        let (mine, other) = (GetCurrentThreadId(), GetWindowThreadProcessId(window, None));
        ensure!(
            AttachThreadInput(mine, other, true).as_bool(),
            "Windows does not share the keys of dash"
        );
        let mut keys = [0_u8; 256];
        let done = GetKeyboardState(&mut keys)
            .and_then(|()| {
                for &key in &all {
                    keys[usize::from(key)] = 0x80;
                }
                SetKeyboardState(&keys)
            })
            .map_err(Into::into)
            .and_then(|()| run());
        for &key in &all {
            keys[usize::from(key)] = 0;
        }
        let up = SetKeyboardState(&keys);
        let _ = AttachThreadInput(mine, other, false);
        done?;
        Ok(up?)
    }
}

fn visible(window: HWND) -> bool {
    // SAFETY: It only asks.
    unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(window) }.as_bool()
}
