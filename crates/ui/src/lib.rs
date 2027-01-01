//! Interface views. They never call the engine or Win32 directly: they send an
//! [`Action`], and the app runs it after the current GPUI update has finished.

mod address;
mod agent_window;
mod blocker;
mod bookmark_file;
mod browser_window;
mod checksum;
mod commands;
mod companion;
mod controls;
mod downloads;
mod glow;
mod icons;
mod motion;
mod popup;
mod program;
mod scene;
mod scrolling;
mod security;
mod site_icon;
mod site_name;
mod speeds;
mod text_input;
mod theme;
mod updates;

pub use agent_window::{AgentStartup, AgentWindow, PASSED_ON};
pub use blocker::BlockerFiles;
pub use browser_window::graphics::wanted_at_start as graphics_card_wanted;
pub use browser_window::leftovers::folders_by_kind;
pub use browser_window::{
    Answer, BrowserEvent, BrowserWindow, Control, DownloadControl, LoginPlace, LoginStep,
    MovingStep, Pulse, Startup, TestTimes, UpdateStep, opens_a_page,
};
pub use browser_window::{guide::GuideStep, news::NewsStep, steer::Step as VideoStep};
pub use commands::claims_key;
pub use downloads::HELPERS;
pub use icons::Icons;
pub use movein::Places;
pub use theme::{Solid, SystemColors, SystemLook, set_high_contrast, set_system_look};
pub use updates::UpdatePlace;
pub use vault::HTTP_FOR_TESTS;

use std::{collections::HashMap, path::PathBuf, time::Duration};

use engine::{EngineCommand, HostWindow, ViewRect};
use gpui::{AnyWindowHandle, AppContext, AsyncApp};

/// Work that must run outside a GPUI update, in order.
#[derive(Debug, PartialEq)]
pub enum Action {
    Engine(EngineCommand),
    /// Move keyboard input from the page back to dash.
    FocusHost(HostWindow),
    /// Tie a popup to its window so that it stays above it, but not above
    /// other apps, and never takes focus.
    AdoptPopup {
        popup: HostWindow,
        owner: HostWindow,
    },
    /// Show a popup. `rect` is relative to the owner's client area.
    PlacePopup {
        popup: HostWindow,
        owner: HostWindow,
        rect: ViewRect,
    },
    HidePopup(HostWindow),
    /// How Windows draws the frame of this window, and what is behind it.
    Frame {
        window: HostWindow,
        dark: bool,
        /// The title bar and its text, as 0xRRGGBB.
        colors: (u32, u32),
        glass: bool,
    },
    /// From a window of the engine to this one, or to its page if there is one. Never from another
    /// window of dash.
    KeyboardBack {
        window: HostWindow,
        page: Option<engine::ViewId>,
    },
    /// The window has a question for the user.
    ComeToFront(HostWindow),
    /// The user keeps this window, so Windows need not wait for it to close.
    ReleaseSession(HostWindow),
    /// As with a double click in Explorer. Only after the user asked for it.
    OpenFile(PathBuf),
    ShowInFolder(PathBuf),
    /// Give this address to the program that Windows has for it. The user has said yes.
    OpenProgram(String),
    /// A private window that behaves as these settings say.
    /// On the screen of the window that asks, with these settings.
    /// Beside this window, with these settings, and at this address of the web.
    OpenPrivate(HostWindow, HashMap<String, String>, Option<String>),
    /// The window for an agent, as a program of its own that gets only these settings.
    OpenAgent(Vec<(String, String)>),
    /// Nobody can reach the agent's window from now on.
    EndAgentSession,
    /// The user wants dash to start again. Goes back to `BrowserWindow::restart`, because only
    /// the app knows of private windows.
    AskRestart(HostWindow),
    /// dash starts again once its last window has closed.
    StartAgain,
    /// The same, but the setup of the new version starts it.
    Install,
    /// The taskbar button of this window asks for attention.
    Flash(HostWindow),
    /// Windows shall give these two keys to this window, also while another program is in front.
    /// Nothing gives them back. The answer goes to `BrowserWindow::video_keys_answered`.
    VideoKeys {
        window: HostWindow,
        turn: u32,
        keys: Option<[u32; 2]>,
    },
}

/// Waits until GPUI can be used. Call this after every other wait in a task, right
/// before the update.
///
/// Windows can run a task in the middle of a GPUI update, while a native call waits.
/// GPUI then refuses the update, or panics. After this function has returned, nothing
/// can come in between. If the window is closed it returns, and the update fails.
pub async fn until_free(window: AnyWindowHandle, cx: &mut AsyncApp) {
    let mut waited = false;
    let busy = |error: anyhow::Error| !has_ended(&error.to_string());
    while cx.update_window(window, |_, _, _| ()).is_err_and(busy) {
        if !std::mem::replace(&mut waited, true) {
            tracing::info!("a task waits for a window update to end");
        }
        let soon = Duration::from_millis(1);
        cx.background_executor().timer(soon).await;
    }
}

/// Whether GPUI refuses an update for good. Its error for "busy" is private, so
/// anything unknown counts as busy: giving up would leave dash deaf.
fn has_ended(error: &str) -> bool {
    matches!(
        error,
        "app was released" | "app is quitting" | "window not found"
    )
}

pub use address::{NO_FILES, is_on_this_pc};

/// Registers key bindings. Call once at startup.
pub fn init(cx: &mut gpui::App) {
    text_input::bind_keys(cx);
    commands::bind_keys(cx);
}

/// For the fuzzer, see `fuzz/README.md`. Not in any normal build.
#[cfg(fuzzing)]
pub fn fuzz_words(text: &str) {
    let (one, two) = text.split_once('\n').unwrap_or((text, ""));
    for engine in [
        address::SearchEngine::new(one),
        address::SearchEngine::brought(one),
    ] {
        if let Some(address) = engine.and_then(|engine| engine.resolve(two)) {
            assert!(url_is_plain(&address), "{address}");
        }
    }
    if let Some(address) = address::typed_address(one) {
        assert!(url_is_plain(&address), "{address}");
    }
    let _ = (
        address::short(one),
        address::host_in(one),
        checksum::wanted(one),
    );
    let titles: Vec<String> = two.lines().map(str::to_owned).collect();
    let _ = site_name::site_name(one, &titles, titles.first().map(String::as_str));
    let _ = security::of(one, two, &Default::default());
}

#[cfg(fuzzing)]
fn url_is_plain(address: &str) -> bool {
    let lower = address.to_ascii_lowercase();
    let known = ["http://", "https://", "about:"];
    known.iter().any(|it| lower.starts_with(it)) && !address.contains(char::is_control)
}

#[cfg(fuzzing)]
pub fn fuzz_bookmarks(html: &str) {
    if let Ok(found) = bookmark_file::read(html, "Imported", 0) {
        let written = bookmark_file::write(&found.bookmarks);
        let again = bookmark_file::read(&written, "Imported", 0);
        assert!(found.bookmarks.is_empty() || again.is_ok());
    }
}
