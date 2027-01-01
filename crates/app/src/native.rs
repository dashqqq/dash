//! Small Win32 wrappers for things GPUI does not offer on Windows.

use std::{
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use crate::place::{Edges, Screen};
use engine::{HostWindow, ViewRect};
use ui::{Solid, SystemColors, SystemLook};
use windows::{
    Wdk::System::SystemServices::RtlGetVersion,
    Win32::{
        Foundation::{E_INVALIDARG, FILETIME, HANDLE, HWND, LPARAM, POINT, RECT},
        Graphics::{
            Dwm::{
                DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_CAPTION_COLOR,
                DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
                DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
            },
            Gdi::{
                COLOR_HIGHLIGHT, COLOR_WINDOW, COLOR_WINDOWTEXT, ClientToScreen, DISPLAY_DEVICEW,
                EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, GetSysColor, HDC,
                HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW, MonitorFromWindow,
                SYS_COLOR_INDEX,
            },
        },
        System::{
            Com::{
                COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree,
                CoUninitialize,
            },
            LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories},
            Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
            StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_NAME},
            SystemInformation::{
                GetLocalTime, GetSystemTimePreciseAsFileTime, GetTickCount, GlobalMemoryStatusEx,
                MEMORYSTATUSEX, OSVERSIONINFOW,
            },
            Threading::{
                GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, GetProcessTimes,
            },
        },
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            HiDpi::{GetDpiForMonitor, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{GetActiveWindow, GetLastInputInfo, LASTINPUTINFO, SetFocus},
            Shell::{
                FOLDERID_Downloads, FOLDERID_LocalAppData, ILCreateFromPathW, ILFree,
                KF_FLAG_DEFAULT, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SHGetKnownFolderPath,
                SHOpenFolderAndSelectItems, ShellExecuteExW,
            },
            WindowsAndMessaging::{
                DispatchMessageW, EDD_GET_DEVICE_INTERFACE_NAME, FLASHW_TIMERNOFG, FLASHW_TRAY,
                FLASHWINFO, FlashWindowEx, GWL_EXSTYLE, GWLP_HWNDPARENT, GetClientRect,
                GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HWND_NOTOPMOST,
                HWND_TOP, IsIconic, IsZoomed, MB_ICONWARNING, MB_OK, MONITORINFOF_PRIMARY, MSG,
                MessageBoxW, PM_REMOVE, PeekMessageW, SM_CXPADDEDBORDER, SM_CYSIZEFRAME,
                SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SW_HIDE, SW_RESTORE,
                SW_SHOWNOACTIVATE, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
                SWP_SHOWWINDOW, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetForegroundWindow,
                SetWindowLongPtrW, SetWindowPos, ShowWindow, SystemParametersInfoW,
                TranslateMessage, WS_EX_NOACTIVATE,
            },
        },
    },
    core::{BOOL, HSTRING, PCWSTR, Result, w},
};

fn hwnd(window: HostWindow) -> HWND {
    HWND(window.0 as _)
}

/// Moves keyboard input from the page back to dash's own window.
pub fn focus(window: HostWindow) -> Result<()> {
    if QUIET.load(Ordering::Relaxed) {
        return Ok(());
    }
    // SAFETY: SetFocus accepts any handle and fails cleanly if it is stale.
    unsafe { SetFocus(Some(hwnd(window))) }.map(|_| ())
}

/// Whether the user is in another window of dash, such as a private one.
pub fn is_elsewhere_in_dash(window: HostWindow) -> bool {
    let mut owner = 0;
    // SAFETY: These only ask, and accept a window that is gone.
    unsafe {
        let active = GetActiveWindow();
        GetWindowThreadProcessId(active, Some(&mut owner));
        active != hwnd(window) && owner == GetCurrentProcessId()
    }
}

/// Makes a GPUI popup belong to `owner`: above it, but not above other apps, and
/// never taking focus. GPUI 0.3 creates popups always-on-top and without an owner.
pub fn adopt_popup(popup: HostWindow, owner: HostWindow) -> Result<()> {
    let popup = hwnd(popup);
    // SAFETY: Both windows belong to this thread. These calls change only window
    // styles and ownership, and fail cleanly if a handle is stale.
    unsafe {
        SetWindowLongPtrW(popup, GWLP_HWNDPARENT, owner.0);
        let style = GetWindowLongPtrW(popup, GWL_EXSTYLE);
        SetWindowLongPtrW(popup, GWL_EXSTYLE, style | WS_EX_NOACTIVATE.0 as isize);
        SetWindowPos(
            popup,
            Some(HWND_NOTOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
    }
}

/// Shows `popup` so that its visible content fills `rect`, which is relative to
/// the owner's client area. GPUI popups keep an invisible frame, so the window
/// itself must be slightly larger.
pub fn place_popup(popup: HostWindow, owner: HostWindow, rect: ViewRect) -> Result<()> {
    let mut origin = POINT {
        x: rect.left,
        y: rect.top,
    };
    let (mut outer, mut inner, mut content) = (RECT::default(), RECT::default(), POINT::default());
    // SAFETY: All pointers are valid, and both windows belong to this thread.
    unsafe {
        ClientToScreen(hwnd(owner), &mut origin).ok()?;
        GetWindowRect(hwnd(popup), &mut outer)?;
        GetClientRect(hwnd(popup), &mut inner)?;
        ClientToScreen(hwnd(popup), &mut content).ok()?;
        let frame_width = (outer.right - outer.left) - inner.right;
        let frame_height = (outer.bottom - outer.top) - inner.bottom;
        SetWindowPos(
            hwnd(popup),
            Some(HWND_TOP),
            origin.x - (content.x - outer.left),
            origin.y - (content.y - outer.top),
            rect.right - rect.left + frame_width,
            rect.bottom - rect.top + frame_height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
    }
}

/// All screens of this PC.
pub fn screens() -> Vec<Screen> {
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, which outlives the call, and nobody else has it.
        unsafe { &mut *(list.0 as *mut Vec<HMONITOR>) }.push(monitor);
        true.into()
    }
    let mut monitors: Vec<HMONITOR> = Vec::new();
    let list = LPARAM(&raw mut monitors as isize);
    // SAFETY: `each` is called only before this returns.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), list) };
    monitors.into_iter().filter_map(screen).collect()
}

fn screen(monitor: HMONITOR) -> Option<Screen> {
    let edges = |it: RECT| [it.left, it.top, it.right, it.bottom];
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let mut device = DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    let (mut dpi, mut same) = (96, 96);
    // SAFETY: Each structure has its size set and outlives its call. A monitor that is gone
    // makes the first one fail.
    unsafe {
        if !GetMonitorInfoW(monitor, (&raw mut info).cast()).as_bool() {
            return None;
        }
        // The name of the device belongs to the monitor and its socket. The short one is only
        // a number that Windows gives out again.
        let name = PCWSTR(info.szDevice.as_ptr());
        let _ = EnumDisplayDevicesW(name, 0, &mut device, EDD_GET_DEVICE_INTERFACE_NAME);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
    }
    let text = |letters: &[u16]| {
        let end = letters
            .iter()
            .position(|it| *it == 0)
            .unwrap_or(letters.len());
        String::from_utf16_lossy(&letters[..end])
    };
    let name = Some(text(&device.DeviceID)).filter(|name| !name.is_empty());
    Some(Screen {
        id: monitor.0 as u64,
        name: name.unwrap_or_else(|| text(&info.szDevice)),
        whole: edges(info.monitorInfo.rcMonitor),
        free: edges(info.monitorInfo.rcWork),
        scale: dpi as f32 / 96.,
        main: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
    })
}

/// Half of the border that Windows gives a window at its bottom, in pixels.
pub fn border_above(scale: f32) -> i32 {
    let dpi = (scale * 96.).round() as u32;
    // SAFETY: These only read numbers.
    let border = unsafe {
        GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    };
    border / 2
}

/// The visible edges of a window, its screen, and whether it is maximized. `None` while it is
/// minimized.
pub fn spot(window: HostWindow) -> Option<(Edges, u64, bool)> {
    let window = hwnd(window);
    let (mut inside, mut corner) = (RECT::default(), POINT::default());
    // SAFETY: The structures outlive the calls, which fail cleanly if the window is gone.
    unsafe {
        if IsIconic(window).as_bool() {
            return None;
        }
        GetClientRect(window, &mut inside).ok()?;
        ClientToScreen(window, &mut corner).ok().ok()?;
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        let edges = [
            corner.x,
            corner.y,
            corner.x + inside.right,
            corner.y + inside.bottom,
        ];
        Some((edges, monitor.0 as u64, IsZoomed(window).as_bool()))
    }
}

pub fn hide(window: HostWindow) {
    // SAFETY: ShowWindow accepts any handle. The result is the previous state.
    let _ = unsafe { ShowWindow(hwnd(window), SW_HIDE) };
}

/// Runs a call into the Windows shell on its own thread. It can take seconds, for
/// example while antivirus software looks at the file.
pub fn in_background(call: impl FnOnce() -> Result<()> + Send + 'static) {
    let run = move || {
        // SAFETY: This thread is new, and COM is closed again if it was opened.
        let com =
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        // The path stays out of the log.
        if let Err(error) = call() {
            tracing::warn!(%error, "Windows could not open a file");
        }
        if com.is_ok() {
            // SAFETY: Matches the successful call above, on the same thread.
            unsafe { CoUninitialize() };
        }
    };
    if let Err(error) = std::thread::Builder::new().name("shell".into()).spawn(run) {
        tracing::warn!(%error, "no thread for opening a file");
    }
}

/// Opens a file as a double click in Explorer does, with the same checks by
/// Windows.
pub fn open_file(path: &Path) -> Result<()> {
    let file = HSTRING::from(path);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // This thread ends right after the call.
        fMask: SEE_MASK_NOASYNC,
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: The structure is complete, and the path outlives the call.
    unsafe { ShellExecuteExW(&mut info) }
}

/// Gives an address such as `mailto:` to its program. Only after the user has said yes.
pub fn open_program(url: &str) -> Result<()> {
    // Whatever way it took to here, Windows must not take it for a file or a command.
    if engine::program_scheme(url).is_none() {
        return Err(E_INVALIDARG.into());
    }
    open_file(Path::new(url))
}

/// Opens the folder in Explorer with the file selected.
pub fn show_in_folder(path: &Path) -> Result<()> {
    let file = HSTRING::from(path);
    // SAFETY: The path outlives the calls. The list belongs to this function,
    // which frees it once.
    unsafe {
        let item = ILCreateFromPathW(&file);
        if item.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        let shown = SHOpenFolderAndSelectItems(item, None, 0);
        ILFree(Some(item));
        shown
    }
}

/// Delivers window messages for a while, as some native calls do while they wait.
/// Only for tests: it lets tasks run in the middle of a GPUI update.
pub fn pump(time: Duration) {
    let end = Instant::now() + time;
    let mut message = MSG::default();
    while Instant::now() < end {
        // SAFETY: `message` is a valid out pointer, and is dispatched on the thread
        // that received it.
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            // SAFETY: As above.
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Program parts that are loaded later come from Windows' folder, unless their full
/// path is given. The linker flag in `build.rs` covers the ones loaded at the start.
pub fn load_only_from_windows() {
    // SAFETY: Runs first in `main`. It only changes where Windows looks.
    if let Err(error) = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) } {
        // There is no log yet, and dash works without this.
        eprintln!("{error}");
    }
}

/// Tells the user why dash cannot start. Only for use before the interface runs.
pub fn show_startup_error(message: &str) {
    // SAFETY: Both strings outlive the call, which returns when it is closed.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(message),
            w!("dash"),
            MB_OK | MB_ICONWARNING,
        )
    };
}

/// The Windows setting "Animation effects", turned off.
pub fn reduced_motion() -> bool {
    let mut animations = BOOL(1);
    // SAFETY: This action writes one BOOL to the given pointer.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut animations).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_ok() && !animations.as_bool()
}

/// On the clock of the PC, from 0 to 23.
pub fn hour() -> u32 {
    // SAFETY: Returns a structure and touches nothing else.
    unsafe { GetLocalTime() }.wHour.into()
}

/// Since the last key or movement of the mouse. Windows tells when it was, not what.
pub fn left_alone() -> Duration {
    let mut last = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: Fills the given structure, which states its size.
    if !unsafe { GetLastInputInfo(&mut last) }.as_bool() {
        return Duration::ZERO;
    }
    // SAFETY: Only reads a counter. Both begin again at zero after 49 days.
    let now = unsafe { GetTickCount() };
    Duration::from_millis(now.wrapping_sub(last.dwTime).into())
}

/// A test runs beside someone who works, so no window may ask for attention.
static QUIET: AtomicBool = AtomicBool::new(false);
/// A test on a desktop of its own, which has a keyboard of its own too.
static OWN_DESKTOP: AtomicBool = AtomicBool::new(false);

pub fn has_own_desktop() -> bool {
    OWN_DESKTOP.load(Ordering::Relaxed)
}

/// Lets a test window become the active one, unless a user works on this desktop.
pub fn use_own_desktop() {
    let mut name = [0_u16; 64];
    // SAFETY: The buffer is as large as it says, and the desktop of a thread needs no closing.
    let found = unsafe {
        GetThreadDesktop(GetCurrentThreadId()).and_then(|desktop| {
            GetUserObjectInformationW(
                HANDLE(desktop.0),
                UOI_NAME,
                Some(name.as_mut_ptr().cast()),
                size_of_val(&name) as u32,
                None,
            )
        })
    };
    let name = String::from_utf16_lossy(&name);
    OWN_DESKTOP.store(
        found.is_ok() && name.starts_with("dash-tests-"),
        Ordering::Relaxed,
    );
}

pub fn stay_quiet() {
    QUIET.store(true, Ordering::Relaxed);
}

/// Shows a window that has a question. If Windows does not allow it to come to the
/// front, its taskbar button flashes. GPUI's own function pretends that the user
/// pressed Alt, which can stop the page engine.
pub fn come_to_front(window: HostWindow) {
    let window = hwnd(window);
    if QUIET.load(Ordering::Relaxed) {
        // SAFETY: As below.
        unsafe {
            if IsIconic(window).as_bool() {
                let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            }
        }
        return;
    }
    let flash = FLASHWINFO {
        cbSize: size_of::<FLASHWINFO>() as u32,
        hwnd: window,
        dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
        ..Default::default()
    };
    // SAFETY: A window of this thread, and a structure that states its size.
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindow(window, SW_RESTORE);
        }
        if !SetForegroundWindow(window).as_bool() {
            let _ = FlashWindowEx(&flash);
        }
    }
}

/// The taskbar button of this window asks for attention until the user comes.
pub fn flash(window: HostWindow) {
    if QUIET.load(Ordering::Relaxed) {
        return;
    }
    let flash = FLASHWINFO {
        cbSize: size_of::<FLASHWINFO>() as u32,
        hwnd: hwnd(window),
        dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
        ..Default::default()
    };
    // SAFETY: A window of this thread, and a structure that states its size.
    let _ = unsafe { FlashWindowEx(&flash) };
}

fn set_frame<T>(window: HostWindow, attribute: DWMWINDOWATTRIBUTE, value: T) -> Result<()> {
    // SAFETY: The value outlives the call, which is told its size. Each caller passes
    // the type that the attribute asks for.
    unsafe {
        DwmSetWindowAttribute(
            hwnd(window),
            attribute,
            (&raw const value).cast(),
            size_of::<T>() as u32,
        )
    }
}

/// The title bar of a window: dark or light, in these colors (0xRRGGBB), and whether
/// Windows shows what is behind the window through it.
pub fn frame(
    window: HostWindow,
    dark: bool,
    (chrome, text): (u32, u32),
    glass: bool,
) -> Result<()> {
    set_frame(window, DWMWA_USE_IMMERSIVE_DARK_MODE, BOOL::from(dark))?;
    // Windows 10 does not know the rest, and keeps its own colors.
    let backdrop = if glass {
        DWMSBT_TRANSIENTWINDOW
    } else {
        DWMSBT_NONE
    };
    let _ = set_frame(window, DWMWA_CAPTION_COLOR, bgr(chrome));
    let _ = set_frame(window, DWMWA_TEXT_COLOR, bgr(text));
    let _ = set_frame(window, DWMWA_SYSTEMBACKDROP_TYPE, backdrop);
    Ok(())
}

/// Windows keeps blue in the higher byte. This goes both ways.
fn bgr(color: u32) -> u32 {
    let [_, red, green, blue] = color.to_be_bytes();
    u32::from_be_bytes([0, blue, green, red])
}

/// A number that Windows keeps for the user, such as a setting of its looks.
fn windows_setting(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let (mut value, mut size) = (0_u32, size_of::<u32>() as u32);
    // SAFETY: Both strings are constants. The call writes at most `size` bytes, and
    // only a value of this type.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    read.is_ok().then_some(value)
}

/// The accent color of Windows, and what keeps dash from being see-through.
pub fn system_look() -> SystemLook {
    let accent = windows_setting(w!("Software\\Microsoft\\Windows\\DWM"), w!("AccentColor"));
    let personal = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let transparent = windows_setting(personal, w!("EnableTransparency")) != Some(0)
        && !crate::control::pretends_solid();
    let mut power = SYSTEM_POWER_STATUS::default();
    // SAFETY: Fills the given structure.
    let saves = unsafe { GetSystemPowerStatus(&mut power) }.is_ok() && power.SystemStatusFlag == 1;
    SystemLook {
        accent: accent.map(|color| bgr(color & 0xff_ffff)),
        solid: match () {
            () if !knows_backdrops() => Some(Solid::OldWindows),
            () if !transparent => Some(Solid::TurnedOff),
            () if saves => Some(Solid::SavesEnergy),
            () => None,
        },
    }
}

/// Windows 11 22H2 and later can blur what is behind a window.
fn knows_backdrops() -> bool {
    static KNOWS: OnceLock<bool> = OnceLock::new();
    *KNOWS.get_or_init(|| {
        let mut version = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        // SAFETY: Fills the given structure, which states its size.
        let read = unsafe { RtlGetVersion(&mut version) };
        read.is_ok() && version.dwBuildNumber >= 22621
    })
}

/// The colors of the high contrast theme that the user has turned on.
pub fn high_contrast() -> Option<SystemColors> {
    let mut theme = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: This action fills the given structure, which states its size.
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            theme.cbSize,
            Some((&raw mut theme).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .ok()?;
    if !theme.dwFlags.contains(HCF_HIGHCONTRASTON) {
        return None;
    }
    let color = |index: SYS_COLOR_INDEX| {
        // SAFETY: Reads a number. Windows keeps blue in the highest byte.
        let [red, green, blue, _] = unsafe { GetSysColor(index) }.to_le_bytes();
        u32::from_be_bytes([0, red, green, blue])
    };
    Some(SystemColors {
        window: color(COLOR_WINDOW),
        text: color(COLOR_WINDOWTEXT),
        highlight: color(COLOR_HIGHLIGHT),
    })
}

/// Where the user keeps downloads. Empty if Windows does not say.
pub fn downloads_folder() -> PathBuf {
    known_folder(&FOLDERID_Downloads).unwrap_or_default()
}

/// Where programs keep what they know about this user.
pub fn local_folder() -> Option<PathBuf> {
    known_folder(&FOLDERID_LocalAppData)
}

fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    // SAFETY: The string is copied, and then freed the way the call asks for.
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let folder = path.to_string().unwrap_or_default();
        CoTaskMemFree(Some(path.0.cast()));
        Some(folder.into())
    }
}

/// Less than a tenth is left of the RAM, or of what Windows can promise to
/// programs in total.
pub fn memory_is_low() -> bool {
    memory().is_some_and(|status| {
        status.ullAvailPhys < status.ullTotalPhys / 10
            || status.ullAvailPageFile < status.ullTotalPageFile / 10
    })
}

/// What this PC has, in MB. Without an answer, as much as a small one.
pub fn ram_mb() -> u32 {
    let bytes = memory().map_or(8 << 30, |status| status.ullTotalPhys);
    u32::try_from(bytes >> 20).unwrap_or(u32::MAX)
}

fn memory() -> Option<MEMORYSTATUSEX> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: The structure is valid and its size is set.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status)
}

/// Milliseconds since Windows created this process.
pub fn process_age_ms() -> Result<u64> {
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    let (mut created, mut exited, mut kernel, mut user) = Default::default();
    // SAFETY: The pseudo handle is always valid, as are the out pointers.
    let now = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )?;
        GetSystemTimePreciseAsFileTime()
    };
    Ok(ticks(now).saturating_sub(ticks(created)) / 10_000)
}
