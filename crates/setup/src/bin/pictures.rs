//! `setup-pictures FOLDER X Y [DPI...]`: a picture of every step of the installer and the
//! uninstaller, light and dark. Installs nothing: it only shows the steps. The windows do not take
//! the keyboard. Not in the package.

use std::{
    ffi::c_void,
    fs, io,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use setup::{
    Found, Trouble, VERSION, Wishes,
    careful::Phase,
    engine,
    installer::{Installer, Step, World},
    look::{DARK, LIGHT},
    remover::{self, Remover},
    window::{View, Window},
    write_all,
};
use windows::Win32::{
    Foundation::RECT,
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject,
        UpdateWindow,
    },
    Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow},
    UI::WindowsAndMessaging::{
        DispatchMessageW, GetWindowRect, MSG, PM_REMOVE, PW_RENDERFULLCONTENT, PeekMessageW,
        SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
    },
};

fn main() {
    let words: Vec<_> = std::env::args().skip(1).collect();
    let [folder, x, y, sizes @ ..] = words.as_slice() else {
        eprintln!("setup-pictures FOLDER X Y [DPI...]");
        return;
    };
    let (x, y) = (x.parse().expect("a number"), y.parse().expect("a number"));
    let folder = Path::new(folder);
    fs::create_dir_all(folder).expect("a folder");
    let sizes: Vec<u32> = sizes
        .iter()
        .map(|it| it.parse().expect("a number"))
        .collect();
    for dpi in sizes {
        for (colors, theme) in [(LIGHT, "light"), (DARK, "dark")] {
            for (name, title, view) in views() {
                let window = Window::<()>::new(&title, Some((colors, dpi))).expect("a window");
                window.show(view);
                // SAFETY: A window of this program.
                unsafe {
                    let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
                    let _ = SetWindowPos(window.handle(), None, x, y, 0, 0, flags);
                }
                window.open(false);
                settle();
                take(&window, &folder.join(format!("{name}-{theme}-{dpi}.bmp")))
                    .expect("a picture");
            }
        }
    }
}

fn settle() {
    for _ in 0..12 {
        let mut message = MSG::default();
        // SAFETY: The usual loop, without waiting.
        unsafe {
            while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&raw const message);
            }
        }
        thread::sleep(Duration::from_millis(15));
    }
}

fn views() -> Vec<(&'static str, String, View)> {
    let world = World {
        files: &[],
        write: write_all,
        has_engine: || false,
        engine_address: engine::INSTALLER,
    };
    let programs = PathBuf::from(r"C:\Users\Sam\AppData\Local\Programs\dash");
    let mut installer = Installer::new(world).expect("folders");
    installer.found = None;
    installer.is_open = false;
    installer.wishes = Wishes {
        folder: programs.clone(),
        from: None,
        data: None,
        start_menu: true,
        desktop: false,
    };
    let title = format!("dash {VERSION} setup");
    let mut all = Vec::new();
    let mut add = |name, installer: &Installer| all.push((name, title.clone(), installer.view()));
    add("01-start", &installer);
    for (name, step) in [
        ("02-options", Step::Options(None)),
        ("03-installing", Step::Working(Phase::Installing, 620)),
        ("04-done", Step::Done(None)),
        ("06-stopped", Step::Failed(Trouble::Stopped)),
        (
            "07-disk-full",
            Step::Failed(Trouble::Full(programs.clone())),
        ),
        (
            "08-not-allowed",
            Step::Failed(Trouble::Denied(r"C:\Program Files\dash".into())),
        ),
        (
            "08b-not-empty",
            Step::Failed(Trouble::Taken(r"D:\Tools\Browsers\dash".into())),
        ),
        ("08c-no-folder", Step::Options(Some(Trouble::NoFolder))),
        ("08d-damaged", Step::Failed(Trouble::Damaged)),
        ("09-webview2-missing", Step::EngineMissing),
        ("10-webview2-coming", Step::GettingEngine(Some(410))),
        ("11-webview2-installing", Step::GettingEngine(None)),
        (
            "12-webview2-failed",
            Step::NoEngine("Microsoft's server can't be reached. Is this PC online?".into()),
        ),
    ] {
        installer.step = step;
        add(name, &installer);
    }
    installer.found = Some(Found {
        folder: programs.clone(),
        version: Some("0.1.0-beta.0".into()),
    });
    for (name, step) in [
        ("05-update", Step::Start),
        ("05b-updated", Step::Done(None)),
        ("05d-closing", Step::Closing),
        ("05e-copying", Step::Working(Phase::Copying, 340)),
        ("05f-starting", Step::Working(Phase::Starting, 0)),
        (
            "05g-back",
            Step::Failed(Trouble::DidNotStart { is_back: true }),
        ),
        ("05h-older", Step::Failed(Trouble::Older)),
        (
            "07b-no-room",
            Step::Failed(Trouble::NoRoomForCopy(programs.clone(), 412 << 20)),
        ),
        ("06b-still-open", Step::Failed(Trouble::Open)),
    ] {
        installer.step = step;
        add(name, &installer);
    }
    installer.moves = true;
    for (name, step) in [
        ("13-move", Step::Start),
        ("13b-where", Step::Options(None)),
        ("13c-same", Step::Options(Some(Trouble::Same))),
        ("13d-moving", Step::Working(Phase::Installing, 620)),
        (
            "13e-not-empty",
            Step::Failed(Trouble::Taken(r"D:\Tools\Browsers\dash".into())),
        ),
    ] {
        installer.step = step;
        add(name, &installer);
    }
    installer.moves = false;
    installer.step = Step::Start;
    installer.is_open = true;
    add("05c-update-open", &installer);
    installer.found = None;
    installer.wishes.data = Some(programs.clone());
    add("01b-portable-open", &installer);
    installer.is_open = false;
    add("01c-portable", &installer);
    let mut remover = Remover {
        folder: programs,
        data: vec![r"C:\Users\Sam\AppData\Local\dash\prototype".into()],
        with_data: false,
        step: remover::Step::Start,
    };
    for (name, with_data, step) in [
        ("13-remove-keep", false, remover::Step::Start),
        ("14-remove-delete", true, remover::Step::Start),
        ("15-removing", true, remover::Step::Working(300)),
        ("16-removed-kept", false, remover::Step::Done),
        ("17-removed-deleted", true, remover::Step::Done),
    ] {
        remover.with_data = with_data;
        remover.step = step;
        all.push((name, "Remove dash".into(), remover.view()));
    }
    all
}

/// With its frame, as Windows shows it.
fn take(window: &Window<()>, file: &Path) -> io::Result<()> {
    let window = window.handle();
    // SAFETY: Everything made here is given back here. The buffer has the size that is said.
    let (wide, high, points) = unsafe {
        let _ = UpdateWindow(window);
        let mut place = RECT::default();
        GetWindowRect(window, &raw mut place)?;
        let (wide, high) = (place.right - place.left, place.bottom - place.top);
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, wide, high);
        let before = SelectObject(memory, bitmap.into());
        let _ = PrintWindow(window, memory, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT));
        SelectObject(memory, before);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: wide,
                biHeight: -high,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut points = vec![0_u8; (wide * high * 4) as usize];
        let start: *mut c_void = points.as_mut_ptr().cast();
        GetDIBits(
            memory,
            bitmap,
            0,
            high as u32,
            Some(start),
            &raw mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        (wide, high, points)
    };
    let mut data = Vec::with_capacity(points.len() + 54);
    data.extend(b"BM");
    data.extend((points.len() as u32 + 54).to_le_bytes());
    data.extend(0_u32.to_le_bytes());
    data.extend(54_u32.to_le_bytes());
    data.extend(40_u32.to_le_bytes());
    data.extend(wide.to_le_bytes());
    data.extend((-high).to_le_bytes());
    data.extend(1_u16.to_le_bytes());
    data.extend(32_u16.to_le_bytes());
    data.extend([0; 24]);
    data.extend(points);
    fs::write(file, data)
}
