//! The one window of the installer and the uninstaller. Its buttons, ticks and fields are Windows'
//! own, so that the keyboard and screen readers know them. Only their looks are dash's.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    path::PathBuf,
    rc::Rc,
    sync::mpsc::{Receiver, Sender, channel},
};

use windows::{
    Win32::UI::{Input::KeyboardAndMouse::VK_RETURN, WindowsAndMessaging::WM_KEYDOWN},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{
                DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR,
                DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
            },
            Gdi::{
                BeginPaint, CreateSolidBrush, DT_CENTER, DT_END_ELLIPSIS, DT_SINGLELINE,
                DT_VCENTER, DT_WORDBREAK, DeleteObject, EndPaint, GetMonitorInfoW, HBRUSH, HDC,
                HFONT, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
                PAINTSTRUCT, SetBkColor, SetTextColor,
            },
        },
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree,
            },
            LibraryLoader::GetModuleHandleW,
            Variant::VARIANT,
        },
        UI::{
            Accessibility::{
                CAccPropServices, IAccPropServices, LiveSetting_Property_GUID, NotifyWinEvent,
                PROPID_ACC_DESCRIPTION, PROPID_ACC_NAME,
            },
            Controls::{
                BST_CHECKED, CDDS_PREPAINT, CDIS_DISABLED, CDIS_FOCUS, CDIS_HOT, CDIS_SELECTED,
                CDRF_SKIPDEFAULT, EM_SCROLLCARET, EM_SETSEL, NM_CUSTOMDRAW, NMCUSTOMDRAW,
                PBM_GETPOS, PBM_SETPOS, PBM_SETRANGE32,
            },
            HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow},
            Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus},
            Shell::{
                FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog,
                SIGDN_FILESYSPATH,
            },
            WindowsAndMessaging::{
                BM_GETCHECK, BM_SETCHECK, BN_CLICKED, BN_SETFOCUS, BS_AUTOCHECKBOX,
                BS_AUTORADIOBUTTON, BS_MULTILINE, BS_NOTIFY, BS_PUSHBUTTON, CREATESTRUCTW,
                CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CallWindowProcW, CreateWindowExW,
                DC_HASDEFID, DM_GETDEFID, DefWindowProcW, DestroyWindow, DispatchMessageW,
                EN_SETFOCUS, ES_AUTOHSCROLL, EVENT_OBJECT_LIVEREGIONCHANGED, GWLP_USERDATA,
                GWLP_WNDPROC, GetClientRect, GetCursorPos, GetDlgCtrlID, GetMessageW,
                GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, HMENU, ICON_BIG,
                ICON_SMALL, IDC_ARROW, IMAGE_ICON, IsDialogMessageW, IsWindow, IsWindowVisible,
                LR_DEFAULTCOLOR, LoadCursorW, LoadImageW, MSG, OBJID_CLIENT, PostMessageW,
                PostQuitMessage, RegisterClassW, SM_CXICON, SM_CXSMICON, SW_HIDE, SW_SHOW,
                SW_SHOWNA, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SendMessageW,
                SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow,
                TranslateMessage, UIS_SET, UISF_HIDEFOCUS, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP,
                WM_CHANGEUISTATE, WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC,
                WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_NCCREATE, WM_NOTIFY, WM_PAINT,
                WM_PRINTCLIENT, WM_QUERYUISTATE, WM_SETFOCUS, WM_SETFONT, WM_SETICON,
                WM_SETTINGCHANGE, WM_SYSCOLORCHANGE, WNDCLASSW, WNDPROC, WS_CAPTION, WS_CHILD,
                WS_CLIPCHILDREN, WS_EX_CONTROLPARENT, WS_GROUP, WS_MINIMIZEBOX, WS_SYSMENU,
                WS_TABSTOP,
            },
        },
    },
    core::{GUID, HSTRING, PCWSTR, Result, w},
};

use crate::{
    bo::{self, Bo},
    look::{self, Colors, Fonts, colorref, mix},
};

pub const CLASS: PCWSTR = w!("dash-setup");
/// The inside of the window at 100 %.
const WIDE: i32 = 480;
const HIGH: i32 = 384;
const SIDE: i32 = 40;
const MIDDLE: i32 = 280;

/// What the controls are called, also by the tests.
pub const TITLE: usize = 10;
pub const TEXT: usize = 11;
pub const FIRST: usize = 12;
pub const SECOND: usize = 13;
const LABEL: usize = 14;
pub const FOLDER: usize = 15;
pub const CHANGE: usize = 16;
pub const START_MENU: usize = 17;
pub const DESKTOP: usize = 18;
pub const PROGRESS: usize = 19;
pub const MAIN: usize = 20;
/// Escape presses it: Windows' own number for that.
pub const OTHER: usize = 2;

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub folder: String,
    /// An installed dash stays where it is.
    pub fixed: bool,
    pub start_menu: bool,
    pub desktop: bool,
}

/// What the window shows. One idea at a time.
#[derive(Clone)]
pub struct View {
    pub bo: &'static Bo,
    pub title: String,
    pub text: String,
    /// The one thing to do.
    pub main: Option<String>,
    pub is_danger: bool,
    pub other: Option<String>,
    /// In thousandths.
    pub progress: Option<u32>,
    /// Two answers, each with a second line, and which one is chosen.
    pub choice: Option<([String; 2], usize)>,
    pub options: Option<Options>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            bo: bo::SITS,
            title: String::new(),
            text: String::new(),
            main: None,
            is_danger: false,
            other: None,
            progress: None,
            choice: None,
            options: None,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Event<News> {
    Main,
    Other,
    /// The user wants to pick a folder.
    Change,
    Chosen(usize),
    Close,
    /// From the work in the background.
    News(News),
}

/// Sends what happens in the background to the window.
pub struct Reporter<News> {
    sender: Sender<News>,
    window: isize,
}

impl<News> Clone for Reporter<News> {
    fn clone(&self) -> Self {
        Self {
            sender: self.sender.clone(),
            window: self.window,
        }
    }
}

impl<News> Reporter<News> {
    pub fn send(&self, news: News) {
        let _ = self.sender.send(news);
        // SAFETY: Only a number is sent. The window may be gone, and then nothing happens.
        let _ = unsafe { PostMessageW(Some(HWND(self.window as _)), WM_APP, WPARAM(0), LPARAM(0)) };
    }
}

struct Inner {
    view: RefCell<View>,
    colors: Cell<Colors>,
    /// If it is not to follow Windows, for pictures.
    fixed: Option<(Colors, u32)>,
    dpi: Cell<u32>,
    fonts: Cell<Fonts>,
    /// The background, and that of fields.
    brushes: Cell<(HBRUSH, HBRUSH)>,
    /// The field with its border, Bo's feet and the size of Bo's pixels.
    drawn: Cell<(RECT, i32, i32)>,
    pressed: RefCell<VecDeque<usize>>,
    old_progress: Cell<isize>,
    /// What had the keyboard last.
    focus: Cell<usize>,
}

pub struct Window<News> {
    window: HWND,
    inner: Rc<Inner>,
    reporter: Reporter<News>,
    news: Receiver<News>,
    helper: Option<IAccPropServices>,
}

fn sized(value: i32, dpi: u32) -> i32 {
    (value * dpi as i32 + 48) / 96
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

impl Inner {
    fn px(&self, value: i32) -> i32 {
        sized(value, self.dpi.get())
    }

    fn follow_windows(&self) {
        let colors = self.fixed.map_or_else(look::colors, |it| it.0);
        self.colors.set(colors);
        // SAFETY: The old ones are deleted when no drawing is going on.
        unsafe {
            let new = (
                CreateSolidBrush(colorref(colors.chrome)),
                CreateSolidBrush(colorref(colors.raised)),
            );
            let old = self.brushes.replace(new);
            for brush in [old.0, old.1] {
                if !brush.is_invalid() {
                    let _ = DeleteObject(brush.into());
                }
            }
        }
    }
}

impl<News: 'static> Window<News> {
    /// `fixed` is for pictures: these colors, and this many dots an inch.
    pub fn new(title: &str, fixed: Option<(Colors, u32)>) -> Result<Self> {
        look::start();
        // SAFETY: Everything that Windows gets a pointer to outlives the call. `inner` lives as
        // long as the window, which is destroyed in `drop`.
        unsafe {
            // Preparing it twice is harmless.
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let module = GetModuleHandleW(None)?;
            let class = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(handle),
                hInstance: module.into(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: CLASS,
                ..Default::default()
            };
            // Fails if it is there already.
            RegisterClassW(&raw const class);
            let inner = Rc::new(Inner {
                view: RefCell::new(View::default()),
                colors: Cell::new(look::LIGHT),
                fixed,
                dpi: Cell::new(96),
                fonts: Cell::new(Fonts::new(96)),
                brushes: Cell::default(),
                drawn: Cell::default(),
                pressed: RefCell::default(),
                old_progress: Cell::new(0),
                focus: Cell::new(MAIN),
            });
            inner.follow_windows();
            let window = CreateWindowExW(
                WS_EX_CONTROLPARENT,
                CLASS,
                &HSTRING::from(title),
                STYLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                100,
                100,
                None,
                None,
                Some(module.into()),
                Some(Rc::as_ptr(&inner).cast()),
            )?;
            for (icon, size) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
                let size = windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(size);
                let first = PCWSTR(1 as _);
                if let Ok(loaded) = LoadImageW(
                    Some(module.into()),
                    first,
                    IMAGE_ICON,
                    size,
                    size,
                    LR_DEFAULTCOLOR,
                ) {
                    let (icon, loaded) = (WPARAM(icon as usize), LPARAM(loaded.0 as isize));
                    SendMessageW(window, WM_SETICON, Some(icon), Some(loaded));
                }
            }
            let (sender, news) = channel();
            let this = Self {
                window,
                inner,
                reporter: Reporter {
                    sender,
                    window: window.0 as isize,
                },
                news,
                helper: CoCreateInstance(&CAccPropServices, None, CLSCTX_INPROC_SERVER).ok(),
            };
            this.make_controls(module.into())?;
            let dpi = fixed.map_or_else(|| GetDpiForWindow(window), |it| it.1);
            resize(&this.inner, window, dpi);
            color_frame(&this.inner, window);
            this.center();
            Ok(this)
        }
    }

    fn make_controls(&self, module: windows::Win32::Foundation::HINSTANCE) -> Result<()> {
        let (text, button, edit) = (w!("STATIC"), w!("BUTTON"), w!("EDIT"));
        let center = 1; // SS_CENTER
        let no_prefix = 0x80; // SS_NOPREFIX
        let tab = WS_TABSTOP.0;
        // In the order in which Tab goes through them.
        let all: [(PCWSTR, &str, u32, usize); 12] = [
            (text, "", center | no_prefix, TITLE),
            (text, "", center | no_prefix, TEXT),
            (
                button,
                "",
                BS_AUTORADIOBUTTON as u32
                    | BS_NOTIFY as u32
                    | BS_MULTILINE as u32
                    | tab
                    | WS_GROUP.0,
                FIRST,
            ),
            (
                button,
                "",
                BS_AUTORADIOBUTTON as u32 | BS_NOTIFY as u32 | BS_MULTILINE as u32,
                SECOND,
            ),
            (text, "Folder", WS_GROUP.0, LABEL),
            (edit, "", ES_AUTOHSCROLL as u32 | tab, FOLDER),
            (
                button,
                "Change…",
                BS_PUSHBUTTON as u32 | BS_NOTIFY as u32 | tab,
                CHANGE,
            ),
            (
                button,
                "Show dash in the Start menu",
                BS_AUTOCHECKBOX as u32 | BS_NOTIFY as u32 | tab,
                START_MENU,
            ),
            (
                button,
                "Put an icon on the desktop",
                BS_AUTOCHECKBOX as u32 | BS_NOTIFY as u32 | tab,
                DESKTOP,
            ),
            (w!("msctls_progress32"), "", 0, PROGRESS),
            (
                button,
                "",
                BS_PUSHBUTTON as u32 | BS_NOTIFY as u32 | tab | WS_GROUP.0,
                MAIN,
            ),
            (
                button,
                "",
                BS_PUSHBUTTON as u32 | BS_NOTIFY as u32 | tab,
                OTHER,
            ),
        ];
        for (class, name, style, id) in all {
            // SAFETY: Names outlive the call; the parent destroys them.
            unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    class,
                    &HSTRING::from(name),
                    WINDOW_STYLE(style) | WS_CHILD,
                    0,
                    0,
                    10,
                    10,
                    Some(self.window),
                    Some(HMENU(id as _)),
                    Some(module),
                    None,
                )?;
            }
        }
        let bar = self.control(PROGRESS);
        // SAFETY: `inner` outlives the control. Its old handler does everything but the drawing.
        unsafe {
            SetWindowLongPtrW(bar, GWLP_USERDATA, Rc::as_ptr(&self.inner) as isize);
            let old = SetWindowLongPtrW(bar, GWLP_WNDPROC, handle_progress as *const () as isize);
            self.inner.old_progress.set(old);
            SendMessageW(bar, PBM_SETRANGE32, Some(WPARAM(0)), Some(LPARAM(1000)));
        }
        if let Some(helper) = &self.helper {
            // A new title is read out at once. 2: also if something else is being said.
            // SAFETY: The control belongs to this window.
            let _ = unsafe {
                helper.SetHwndProp(
                    self.control(TITLE),
                    OBJID_CLIENT.0 as u32,
                    0,
                    LiveSetting_Property_GUID,
                    &VARIANT::from(2_i32),
                )
            };
        }
        Ok(())
    }

    fn center(&self) {
        // SAFETY: Only asks and moves this window.
        unsafe {
            let mut at = POINT::default();
            let _ = GetCursorPos(&raw mut at);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let _ = GetMonitorInfoW(
                MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST),
                &raw mut info,
            );
            let work = info.rcWork;
            // On the screen first, because its scaling decides the size.
            for _ in 0..2 {
                let mut own = RECT::default();
                let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(
                    self.window,
                    &raw mut own,
                );
                let (wide, high) = (own.right - own.left, own.bottom - own.top);
                let x = work.left + (work.right - work.left - wide) / 2;
                let y = work.top + (work.bottom - work.top - high) / 2;
                let flags = SWP_NOZORDER | SWP_NOACTIVATE;
                let _ = SetWindowPos(self.window, None, x, y.max(work.top), wide, high, flags);
            }
        }
    }

    pub fn handle(&self) -> HWND {
        self.window
    }

    pub fn reporter(&self) -> Reporter<News> {
        self.reporter.clone()
    }

    fn control(&self, id: usize) -> HWND {
        control(self.window, id)
    }

    fn describe(&self, id: usize, what: GUID, text: &str) {
        let Some(helper) = &self.helper else { return };
        // SAFETY: The control belongs to this window.
        let _ = unsafe {
            helper.SetHwndPropStr(
                self.control(id),
                OBJID_CLIENT.0 as u32,
                0,
                what,
                &HSTRING::from(text),
            )
        };
    }

    pub fn show(&self, view: View) {
        let before = self.inner.view.replace(view.clone());
        let is_new = before.title != view.title;
        let set = |id: usize, text: &str| {
            if text_of(self.control(id)) != text {
                // SAFETY: A control of this window.
                let _ = unsafe { SetWindowTextW(self.control(id), &HSTRING::from(text)) };
            }
        };
        let check = |id: usize, on: bool| {
            // SAFETY: As above.
            unsafe {
                SendMessageW(self.control(id), BM_SETCHECK, Some(WPARAM(on.into())), None);
            }
        };
        set(TITLE, &view.title);
        set(TEXT, &view.text);
        set(MAIN, view.main.as_deref().unwrap_or_default());
        set(OTHER, view.other.as_deref().unwrap_or_default());
        if let Some(([first, second], chosen)) = &view.choice {
            set(FIRST, first);
            set(SECOND, second);
            check(FIRST, *chosen == 0);
            check(SECOND, *chosen == 1);
        }
        if let Some(options) = &view.options
            && before.options.as_ref() != Some(options)
        {
            set(FOLDER, &options.folder);
            check(START_MENU, options.start_menu);
            check(DESKTOP, options.desktop);
        }
        let bar = self.control(PROGRESS);
        // SAFETY: As above.
        unsafe {
            let fixed = view.options.as_ref().is_some_and(|it| it.fixed);
            for id in [FOLDER, CHANGE] {
                let _ = EnableWindow(self.control(id), !fixed);
            }
            let at = view.progress.unwrap_or_default() as usize;
            SendMessageW(bar, PBM_SETPOS, Some(WPARAM(at)), None);
            let _ = InvalidateRect(Some(bar), None, false);
        }
        if !is_new && before.text == view.text && before.is_danger == view.is_danger {
            return;
        }
        place(&self.inner, self.window);
        self.describe(MAIN, PROPID_ACC_DESCRIPTION, &view.text);
        self.describe(PROGRESS, PROPID_ACC_NAME, &view.title);
        // SAFETY: As above.
        unsafe {
            if is_new {
                // On a new step, the keyboard is at what comes next.
                self.focus_first();
                NotifyWinEvent(
                    EVENT_OBJECT_LIVEREGIONCHANGED,
                    self.control(TITLE),
                    OBJID_CLIENT.0,
                    0,
                );
            }
            let _ = InvalidateRect(Some(self.window), None, true);
        }
    }

    /// The keyboard goes where the user needs it next.
    fn focus_first(&self) {
        let view = self.inner.view.borrow().clone();
        let id = match () {
            _ if view.options.as_ref().is_some_and(|it| !it.fixed) => FOLDER,
            // Windows chooses the answer that gets the keyboard.
            _ if view.choice.as_ref().is_some_and(|it| it.1 == 1) => SECOND,
            _ if view.choice.is_some() => FIRST,
            _ if view.main.is_some() => MAIN,
            _ => OTHER,
        };
        self.inner.focus.set(id);
        // SAFETY: A control of this window.
        unsafe {
            // If the user is in another program, it gets the keyboard when they come back.
            if !GetFocus().is_invalid() {
                let _ = SetFocus(Some(self.control(id)));
            }
            if id == FOLDER {
                // The start of a long one is in view. Selecting all of it would show its end.
                for message in [EM_SETSEL, EM_SCROLLCARET] {
                    SendMessageW(self.control(id), message, Some(WPARAM(0)), Some(LPARAM(0)));
                }
            }
        }
    }

    /// What the user has filled in.
    pub fn options(&self) -> Options {
        let on = |id: usize| {
            // SAFETY: Only asks a control of this window.
            unsafe { SendMessageW(self.control(id), BM_GETCHECK, None, None) }.0
                == BST_CHECKED.0 as isize
        };
        let view = self.inner.view.borrow();
        let fixed = view.options.as_ref().is_some_and(|it| it.fixed);
        Options {
            folder: text_of(self.control(FOLDER)),
            fixed,
            start_menu: on(START_MENU),
            desktop: on(DESKTOP),
        }
    }

    pub fn set_folder(&self, folder: &str) {
        // SAFETY: A control of this window.
        let _ = unsafe { SetWindowTextW(self.control(FOLDER), &HSTRING::from(folder)) };
    }

    /// Windows' own window for picking a folder.
    pub fn pick_folder(&self) -> Option<PathBuf> {
        // SAFETY: Ordinary use on this thread, which is prepared for it. The text is copied, then
        // given back.
        unsafe {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let how = dialog.GetOptions().ok()?;
            dialog
                .SetOptions(how | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)
                .ok()?;
            dialog.SetTitle(w!("Where should dash go?")).ok()?;
            // Also ends with an error if the user picks nothing.
            dialog.Show(Some(self.window)).ok()?;
            let name = dialog
                .GetResult()
                .ok()?
                .GetDisplayName(SIGDN_FILESYSPATH)
                .ok()?;
            let folder = name.to_string().ok();
            CoTaskMemFree(Some(name.0.cast()));
            folder.map(PathBuf::from)
        }
    }

    /// `active` also brings it to the front and gives it the keyboard.
    pub fn open(&self, active: bool) {
        // SAFETY: Only this window.
        unsafe {
            // The focus is drawn only once a key is used.
            let hide = WPARAM((UISF_HIDEFOCUS << 16 | UIS_SET) as usize);
            SendMessageW(self.window, WM_CHANGEUISTATE, Some(hide), None);
            let _ = ShowWindow(self.window, if active { SW_SHOW } else { SW_SHOWNA });
            if active {
                let _ = SetForegroundWindow(self.window);
                self.focus_first();
            }
        }
    }

    /// Lets the user work until `on` says that it is over.
    pub fn run(&self, mut on: impl FnMut(&Self, Event<News>) -> bool) {
        let mut message = MSG::default();
        // SAFETY: The usual loop of a window. Events are handled here and not in the handler of
        // the window, because they may open other windows.
        while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0 > 0 {
            // Enter held down does not go through the steps by itself.
            let is_again = message.lParam.0 >> 30 & 1 == 1;
            if message.message == WM_KEYDOWN && message.wParam.0 == VK_RETURN.0.into() && is_again {
                continue;
            }
            // SAFETY: As above.
            unsafe {
                if !IsDialogMessageW(self.window, &raw const message).as_bool() {
                    let _ = TranslateMessage(&raw const message);
                    DispatchMessageW(&raw const message);
                }
            }
            loop {
                let pressed = self.inner.pressed.borrow_mut().pop_front();
                let event = match pressed {
                    Some(MAIN) => Event::Main,
                    Some(OTHER) => Event::Other,
                    Some(CHANGE) => Event::Change,
                    Some(FIRST) => Event::Chosen(0),
                    Some(SECOND) => Event::Chosen(1),
                    Some(CLOSE) => Event::Close,
                    Some(_) => continue,
                    None => match self.news.try_recv() {
                        Ok(news) => Event::News(news),
                        Err(_) => break,
                    },
                };
                if !on(self, event) {
                    return;
                }
            }
        }
    }
}

const STYLE: WINDOW_STYLE =
    WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_CLIPCHILDREN.0);
/// Not the number of a control.
const CLOSE: usize = 1000;

impl<News> Drop for Window<News> {
    fn drop(&mut self) {
        // SAFETY: Its handler does not run any more afterwards, so `inner` may go.
        unsafe {
            if IsWindow(Some(self.window)).as_bool() {
                let _ = DestroyWindow(self.window);
            }
            for brush in [self.inner.brushes.get().0, self.inner.brushes.get().1] {
                let _ = DeleteObject(brush.into());
            }
        }
        self.inner.fonts.get().delete();
    }
}

fn control(window: HWND, id: usize) -> HWND {
    // SAFETY: Only asks. A wrong number gives no window, on which nothing happens.
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(window), id as i32)
            .unwrap_or_default()
    }
}

fn text_of(window: HWND) -> String {
    // SAFETY: The buffer is as long as Windows has said, and one more for the end.
    unsafe {
        let mut text = vec![0; GetWindowTextLengthW(window) as usize + 1];
        let count = GetWindowTextW(window, &mut text) as usize;
        String::from_utf16_lossy(&text[..count])
    }
}

fn resize(inner: &Inner, window: HWND, dpi: u32) {
    inner.dpi.set(dpi);
    let old = inner.fonts.replace(Fonts::new(dpi));
    let mut size = rect(0, 0, inner.px(WIDE), inner.px(HIGH));
    // SAFETY: Only this window and its controls. The old letters go when no control has them.
    unsafe {
        let frame = AdjustWindowRectExForDpi(&raw mut size, STYLE, false, WS_EX_CONTROLPARENT, dpi);
        if frame.is_ok() {
            let (wide, high) = (size.right - size.left, size.bottom - size.top);
            let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
            let _ = SetWindowPos(window, None, 0, 0, wide, high, flags);
        }
        let fonts = inner.fonts.get();
        let of = |id: usize| match id {
            TITLE => fonts.title,
            MAIN => fonts.strong,
            _ => fonts.body,
        };
        for id in CONTROLS {
            let font = WPARAM(of(id).0 as usize);
            SendMessageW(control(window, id), WM_SETFONT, Some(font), Some(LPARAM(1)));
        }
    }
    old.delete();
    place(inner, window);
}

const CONTROLS: [usize; 12] = [
    TITLE, TEXT, FIRST, SECOND, LABEL, FOLDER, CHANGE, START_MENU, DESKTOP, PROGRESS, MAIN, OTHER,
];

/// Puts every control in its place, and hides those that are not needed.
fn place(inner: &Inner, window: HWND) {
    let view = inner.view.borrow().clone();
    let fonts = inner.fonts.get();
    let px = |value: i32| inner.px(value);
    let width = px(WIDE - SIDE * 2);
    let mut places: Vec<(usize, RECT)> = Vec::new();
    let mut y = px(36);
    let title = look::height_of(&view.title, fonts.title, width);
    places.push((TITLE, rect(px(SIDE), y, px(SIDE) + width, y + title)));
    y += title + px(8);
    if !view.text.is_empty() {
        let high = look::height_of(&view.text, fonts.body, width);
        places.push((TEXT, rect(px(SIDE), y, px(SIDE) + width, y + high)));
        y += high;
    }
    if view.choice.is_some() {
        y += px(12);
        for id in [FIRST, SECOND] {
            places.push((id, rect(px(SIDE), y, px(SIDE) + width, y + px(52))));
            y += px(56);
        }
    }
    let mut field = RECT::default();
    if view.options.is_some() {
        y += px(if view.text.is_empty() { 4 } else { 12 });
        places.push((LABEL, rect(px(SIDE), y, px(SIDE) + width, y + px(20))));
        y += px(24);
        let end = px(SIDE) + width - px(96);
        field = rect(px(SIDE), y, end, y + px(32));
        // The field itself stands in the middle of its border.
        let letters = look::height_of("Ag", fonts.body, width) + px(2);
        let top = y + (px(32) - letters) / 2;
        places.push((
            FOLDER,
            rect(px(SIDE + 10), top, end - px(10), top + letters),
        ));
        places.push((CHANGE, rect(end + px(8), y, px(SIDE) + width, y + px(32))));
        y += px(44);
        for id in [START_MENU, DESKTOP] {
            places.push((id, rect(px(SIDE), y, px(SIDE) + width, y + px(28))));
            y += px(30);
        }
    }
    let left = px((WIDE - MIDDLE) / 2);
    let main = px(268);
    let bar = px(286);
    if view.progress.is_some() {
        places.push((PROGRESS, rect(left, bar, left + px(MIDDLE), bar + px(8))));
    } else if view.main.is_some() {
        places.push((MAIN, rect(left, main, left + px(MIDDLE), main + px(44))));
    }
    if view.other.is_some() {
        let left = px((WIDE - 140) / 2);
        places.push((OTHER, rect(left, px(324), left + px(140), px(356))));
    }
    // Bo sits on the button or the bar, as large as there is room for.
    let floor = if view.progress.is_some() { bar } else { main };
    let room = floor - y - px(6);
    let large = (inner.dpi.get() as f32 / 32.).round() as i32;
    // The top rows of the picture are empty.
    let mut dots = (large / 2..=large).rev();
    let dot = dots.find(|dot| (bo::HEIGHT - 8) * dot <= room);
    inner.drawn.set((field, floor, dot.unwrap_or(0)));
    for id in CONTROLS {
        let place = places.iter().find(|it| it.0 == id);
        // SAFETY: Only controls of this window.
        unsafe {
            if let Some((_, it)) = place {
                let (wide, high) = (it.right - it.left, it.bottom - it.top);
                let flags = SWP_NOZORDER | SWP_NOACTIVATE;
                let _ = SetWindowPos(
                    control(window, id),
                    None,
                    it.left,
                    it.top,
                    wide,
                    high,
                    flags,
                );
                let _ = ShowWindow(control(window, id), SW_SHOWNA);
                let _ = InvalidateRect(Some(control(window, id)), None, true);
            } else {
                let _ = ShowWindow(control(window, id), SW_HIDE);
            }
        }
    }
}

/// The title bar has the color of the window. Windows 10 knows only light and dark.
fn color_frame(inner: &Inner, window: HWND) {
    let colors = inner.colors.get();
    let dark = u32::from(colors.is_dark);
    let set: [(DWMWINDOWATTRIBUTE, u32); 4] = [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, dark),
        (DWMWA_CAPTION_COLOR, look::swap(colors.chrome)),
        (DWMWA_TEXT_COLOR, look::swap(colors.text)),
        (DWMWA_BORDER_COLOR, look::swap(colors.border)),
    ];
    for (name, value) in set {
        // SAFETY: Four bytes, as said. An older Windows refuses what it does not know.
        let _ = unsafe { DwmSetWindowAttribute(window, name, (&raw const value).cast(), 4) };
    }
}

unsafe extern "system" fn handle(
    window: HWND,
    message: u32,
    wide: WPARAM,
    long: LPARAM,
) -> LRESULT {
    // SAFETY: Windows calls this with what belongs to each message. The pointer is set with the
    // first message and stays right as long as the window lives.
    unsafe {
        if message == WM_NCCREATE {
            let made = &*(long.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(window, GWLP_USERDATA, made.lpCreateParams as isize);
        }
        let inner = GetWindowLongPtrW(window, GWLP_USERDATA) as *const Inner;
        let Some(inner) = inner.as_ref() else {
            return DefWindowProcW(window, message, wide, long);
        };
        match message {
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(window, &raw mut paint);
                draw_window(inner, window, dc);
                let _ = EndPaint(window, &raw const paint);
                LRESULT(0)
            }
            WM_PRINTCLIENT => {
                draw_window(inner, window, HDC(wide.0 as _));
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT => {
                let (dc, colors) = (HDC(wide.0 as _), inner.colors.get());
                let id = GetDlgCtrlID(HWND(long.0 as _)) as usize;
                let (text, back, brush) = match id {
                    FOLDER => (colors.text, colors.raised, inner.brushes.get().1),
                    TITLE | LABEL => (colors.text, colors.chrome, inner.brushes.get().0),
                    _ => (colors.muted, colors.chrome, inner.brushes.get().0),
                };
                SetTextColor(dc, colorref(text));
                SetBkColor(dc, colorref(back));
                LRESULT(brush.0 as isize)
            }
            WM_NOTIFY => {
                let note = &*(long.0 as *const NMCUSTOMDRAW);
                if note.hdr.code == NM_CUSTOMDRAW && note.dwDrawStage == CDDS_PREPAINT {
                    draw_button(inner, note);
                    return LRESULT(CDRF_SKIPDEFAULT as isize);
                }
                LRESULT(0)
            }
            WM_COMMAND => {
                let (id, what) = (wide.0 & 0xffff, wide.0 >> 16);
                // Escape comes even if there is no such button.
                let there = IsWindowVisible(control(window, id)).as_bool();
                if what == BN_CLICKED as usize && there {
                    inner.pressed.borrow_mut().push_back(id);
                } else if what == BN_SETFOCUS as usize || what == EN_SETFOCUS as usize {
                    inner.focus.set(id);
                } else if id == OTHER && what == BN_CLICKED as usize {
                    inner.pressed.borrow_mut().push_back(CLOSE);
                }
                wake(window);
                LRESULT(0)
            }
            // Enter presses the button that has the focus, or else the main one.
            DM_GETDEFID => {
                let focus = GetDlgCtrlID(GetFocus()) as usize;
                let works = inner.view.borrow().progress.is_some();
                let id = if [OTHER, CHANGE].contains(&focus) && !works {
                    focus
                } else {
                    MAIN
                };
                LRESULT((DC_HASDEFID << 16) as isize | id as isize)
            }
            // Windows gives the keyboard to the window itself when the user comes back to it.
            WM_SETFOCUS => {
                let last = control(window, inner.focus.get());
                if IsWindowVisible(last).as_bool() {
                    let _ = SetFocus(Some(last));
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                inner.pressed.borrow_mut().push_back(CLOSE);
                wake(window);
                LRESULT(0)
            }
            WM_DPICHANGED if inner.fixed.is_none() => {
                // Not the size that Windows proposes, but the same shape at every scaling.
                resize(inner, window, (wide.0 & 0xffff) as u32);
                let _ = InvalidateRect(Some(window), None, true);
                LRESULT(0)
            }
            WM_SETTINGCHANGE | WM_SYSCOLORCHANGE => {
                inner.follow_windows();
                color_frame(inner, window);
                place(inner, window);
                let _ = InvalidateRect(Some(window), None, true);
                DefWindowProcW(window, message, wide, long)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(window, message, wide, long),
        }
    }
}

/// So that the loop looks at what was pressed, also if this came from outside of it.
fn wake(window: HWND) {
    // SAFETY: Only a number to this window.
    let _ = unsafe { PostMessageW(Some(window), WM_APP, WPARAM(0), LPARAM(0)) };
}

fn draw_window(inner: &Inner, window: HWND, dc: HDC) {
    let mut whole = RECT::default();
    // SAFETY: Only asks.
    let _ = unsafe { GetClientRect(window, &raw mut whole) };
    let (field, floor, dot) = inner.drawn.get();
    let colors = inner.colors.get();
    let view = inner.view.borrow();
    look::paint(dc, whole, |canvas| {
        canvas.fill(whole, colors.chrome);
        if dot > 0 {
            canvas.bo(view.bo, whole.right / 2, floor, dot);
        }
        if field.right > 0 {
            // SAFETY: Only asks.
            let has_focus = unsafe { GetFocus() } == control(window, FOLDER);
            let (edge, wide) = if has_focus {
                (colors.accent, inner.px(2))
            } else {
                (colors.edge, inner.px(1))
            };
            canvas.round(field, inner.px(8) as f32, colors.raised, None);
            canvas.round(field, inner.px(8) as f32, edge, Some(wide as f32));
        }
    });
}

fn draw_button(inner: &Inner, note: &NMCUSTOMDRAW) {
    let colors = inner.colors.get();
    let fonts = inner.fonts.get();
    let view = inner.view.borrow();
    let id = note.hdr.idFrom;
    let text = text_of(note.hdr.hwndFrom);
    let is = |state| note.uItemState.contains(state);
    let (hot, down) = (is(CDIS_HOT), is(CDIS_SELECTED));
    // SAFETY: Only asks the control.
    let (state, on) = unsafe {
        (
            SendMessageW(note.hdr.hwndFrom, WM_QUERYUISTATE, None, None).0 as u32,
            SendMessageW(note.hdr.hwndFrom, BM_GETCHECK, None, None).0 == BST_CHECKED.0 as isize,
        )
    };
    let ring = is(CDIS_FOCUS) && state & UISF_HIDEFOCUS == 0;
    let px = |value: i32| inner.px(value);
    let size = rect(
        0,
        0,
        note.rc.right - note.rc.left,
        note.rc.bottom - note.rc.top,
    );
    look::paint(note.hdc, note.rc, |canvas| {
        canvas.fill(size, colors.chrome);
        let (radius, thick) = (px(8) as f32, px(2) as f32);
        let centered = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS;
        let label = |canvas: &look::Canvas, font: HFONT, color: u32| {
            canvas.text(&text, size, font, color, centered);
        };
        match id {
            MAIN => {
                let (back, front) = if view.is_danger {
                    (colors.danger, colors.on_danger)
                } else {
                    (colors.accent, colors.on_accent)
                };
                let part = if down {
                    0.22
                } else if hot {
                    0.1
                } else {
                    0.
                };
                canvas.round(size, radius, mix(back, colors.chrome, part), None);
                if ring {
                    // Inside, where there is always room for it.
                    let gap = px(3);
                    let inside = rect(gap, gap, size.right - gap, size.bottom - gap);
                    canvas.round(inside, radius - gap as f32, front, Some(thick));
                }
                label(canvas, fonts.strong, front);
            }
            OTHER | CHANGE => {
                let back = match () {
                    _ if down => colors.selected,
                    _ if hot || id == CHANGE => colors.hover,
                    _ => colors.chrome,
                };
                canvas.round(size, radius, back, None);
                if ring {
                    canvas.round(size, radius, colors.accent, Some(thick));
                }
                let color = if is(CDIS_DISABLED) {
                    colors.muted
                } else {
                    colors.text
                };
                label(canvas, fonts.body, color);
            }
            _ => draw_tick(inner, canvas, id, size, &text, on, (hot, down, ring)),
        }
    });
}

/// A tick or one of two answers.
fn draw_tick(
    inner: &Inner,
    canvas: &look::Canvas,
    id: usize,
    size: RECT,
    text: &str,
    on: bool,
    (hot, down, ring): (bool, bool, bool),
) {
    let colors = inner.colors.get();
    let fonts = inner.fonts.get();
    let px = |value: i32| inner.px(value);
    let is_answer = [FIRST, SECOND].contains(&id);
    if is_answer {
        let back = match () {
            _ if down => colors.selected,
            _ if hot || on => colors.hover,
            _ => colors.chrome,
        };
        canvas.round(size, px(8) as f32, back, None);
    }
    if ring {
        canvas.round(size, px(8) as f32, colors.accent, Some(px(2) as f32));
    }
    let (left, box_size) = (if is_answer { px(14) } else { px(4) }, px(18));
    let top = if is_answer {
        px(8) + (px(20) - box_size) / 2
    } else {
        (size.bottom - box_size) / 2
    };
    let mark = rect(left, top, left + box_size, top + box_size);
    let radius = if is_answer {
        box_size as f32 / 2.
    } else {
        px(5) as f32
    };
    if on {
        canvas.round(mark, radius, colors.accent, None);
    } else {
        canvas.round(mark, radius, colors.raised, None);
        canvas.round(mark, radius, colors.edge, Some(px(1) as f32));
    }
    let (x, y) = (mark.left as f32, mark.top as f32);
    let dot = box_size as f32 / 18.;
    if on && is_answer {
        let gap = (6. * dot).round() as i32;
        let inside = rect(
            mark.left + gap,
            mark.top + gap,
            mark.right - gap,
            mark.bottom - gap,
        );
        canvas.round(inside, 3. * dot, colors.on_accent, None);
    } else if on {
        let points = [(4.8, 9.4), (7.8, 12.4), (13.2, 6.2)];
        let points = points.map(|(px, py)| (x + px * dot, y + py * dot));
        canvas.line(&points, 1.8 * dot, colors.on_accent);
    }
    let text_left = mark.right + px(10);
    if let Some((first, second)) = text.split_once('\n') {
        let line = rect(text_left, px(7), size.right - px(8), px(27));
        canvas.text(
            first,
            line,
            fonts.body,
            colors.text,
            DT_SINGLELINE | DT_VCENTER,
        );
        let line = rect(text_left, px(27), size.right - px(8), size.bottom);
        canvas.text(second, line, fonts.small, colors.muted, DT_WORDBREAK);
    } else {
        let line = rect(text_left, 0, size.right, size.bottom);
        canvas.text(
            text,
            line,
            fonts.body,
            colors.text,
            DT_SINGLELINE | DT_VCENTER,
        );
    }
}

unsafe extern "system" fn handle_progress(
    window: HWND,
    message: u32,
    wide: WPARAM,
    long: LPARAM,
) -> LRESULT {
    // SAFETY: As in `handle`. The old handler is the one that Windows gave to this control.
    unsafe {
        let inner = GetWindowLongPtrW(window, GWLP_USERDATA) as *const Inner;
        let Some(inner) = inner.as_ref() else {
            return DefWindowProcW(window, message, wide, long);
        };
        let draw = |dc: HDC| {
            let mut size = RECT::default();
            let _ = GetClientRect(window, &raw mut size);
            let at = SendMessageW(window, PBM_GETPOS, None, None).0 as i32;
            let colors = inner.colors.get();
            look::paint(dc, size, |canvas| {
                canvas.fill(size, colors.chrome);
                let radius = size.bottom as f32 / 2.;
                canvas.round(size, radius, colors.selected, None);
                let done = rect(0, 0, size.right * at / 1000, size.bottom);
                if done.right > 0 {
                    canvas.round(done, radius, colors.accent, None);
                }
            });
        };
        match message {
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                draw(BeginPaint(window, &raw mut paint));
                let _ = EndPaint(window, &raw const paint);
                LRESULT(0)
            }
            WM_PRINTCLIENT => {
                draw(HDC(wide.0 as _));
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            _ => {
                let old: WNDPROC = std::mem::transmute(inner.old_progress.get());
                CallWindowProcW(old, window, message, wide, long)
            }
        }
    }
}
