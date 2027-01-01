//! WebView2 implementation of [`BrowserEngine`].
//!
//! Two rules keep this free of re-entrancy bugs:
//! 1. Event handlers only copy values into a channel.
//! 2. `Inner` is never borrowed while a WebView2 method runs, because WebView2
//!    may deliver a callback during the call.

mod again;
mod agent;
mod blocking;
mod capture;
mod check;
mod downloads;
mod faster;
mod files;
mod film;
mod glow;
pub mod graphics;
mod guard;
mod memory;
mod menu;
mod place;
mod saving;
mod sorting;
mod warm;

pub use film::film_part;

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    time::{Duration, Instant},
};

use futures::channel::mpsc::UnboundedSender;
use serde_json::{Value, json};
use webview2_com::{
    AcceleratorKeyPressedEventHandler, ContainsFullScreenElementChangedEventHandler,
    ContentLoadingEventHandler, CoreWebView2EnvironmentOptions,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    DOMContentLoadedEventHandler, DevToolsProtocolEventReceivedEventHandler,
    DocumentTitleChangedEventHandler, DownloadStartingEventHandler, FaviconChangedEventHandler,
    FindActiveMatchIndexChangedEventHandler, FindMatchCountChangedEventHandler,
    FindStartCompletedHandler, FocusChangedEventHandler, FrameChildFrameCreatedEventHandler,
    FrameCreatedEventHandler, FrameDestroyedEventHandler, GetFaviconCompletedHandler,
    GetNonDefaultPermissionSettingsCompletedHandler, GetProcessExtendedInfosCompletedHandler,
    HistoryChangedEventHandler, IsDocumentPlayingAudioChangedEventHandler,
    LaunchingExternalUriSchemeEventHandler, Microsoft::Web::WebView2::Win32::*,
    MoveFocusRequestedEventHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler,
    PermissionRequestedEventHandler, ProcessFailedEventHandler, ScreenCaptureStartingEventHandler,
    ServerCertificateErrorDetectedEventHandler, SetPermissionStateCompletedHandler,
    ShowSaveAsUICompletedHandler, SourceChangedEventHandler, TrySuspendCompletedHandler,
    WebResourceRequestedEventHandler, WindowCloseRequestedEventHandler,
    ZoomFactorChangedEventHandler, take_pwstr,
};
use windows::{
    Win32::{
        Foundation::{E_FAIL, E_POINTER, HWND, RECT},
        System::Com::IStream,
        UI::Input::KeyboardAndMouse::{
            GetAsyncKeyState, GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT,
        },
    },
    core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, Result},
};

use crate::{
    BrowserEngine, Capture, Data, Device, DownloadId, EngineCommand, EngineEvent, EngineOptions,
    Filled, HostWindow, KeyChord, LoadProblem, PermissionId, PopupId, Preference, Preferences,
    ViewCommand, ViewId, ViewRect, may_open, programs,
};

/// The profile that private windows belong to. Nothing is ever saved in it.
const PRIVATE_PROFILE: PCWSTR = windows::core::w!("Private");
/// How long after Ctrl was last used a link click still counts as Ctrl+click.
const CTRL_CLICK_GRACE: Duration = Duration::from_millis(500);

pub struct WebView2Engine {
    shared: Rc<Shared>,
}

struct Shared {
    options: EngineOptions,
    events: UnboundedSender<EngineEvent>,
    inner: RefCell<Inner>,
    /// When the graphics process failed last.
    graphics_failed: Rc<Cell<Option<Instant>>>,
    /// See `EngineCommand::Helper`.
    helper: Rc<RefCell<Option<String>>>,
}

/// Reports of a failure that come so soon after another one are about the same one.
const SAME_FAILURE: Duration = Duration::from_secs(1);

/// What the engine is told when it starts, besides what a guarded window needs.
fn flags(options: &EngineOptions) -> Vec<String> {
    let mut flags = Vec::new();
    if options.fake_devices {
        // Weakens nothing: pages get a test pattern instead of the camera.
        flags.push("--use-fake-device-for-media-stream".to_owned());
    }
    if !options.graphics_card {
        // The same rules for pages, calculated on the processor.
        flags.push("--disable-gpu".to_owned());
    }
    flags
}

#[derive(Default)]
struct Inner {
    environment: Environment,
    views: HashMap<ViewId, View>,
    popups: HashMap<PopupId, Popup>,
    /// Numbers for popups and permission requests.
    next_number: u64,
    permissions: HashMap<PermissionId, Permission>,
    profile_prepared: bool,
    retiring: Vec<Retiring>,
    downloads: HashMap<DownloadId, downloads::Active>,
    films: HashMap<DownloadId, film::Running>,
    /// See `saving.rs`.
    saving: HashMap<u64, saving::Saving>,
    /// Where the user wanted files to go, in small letters, and whether one was there before.
    chosen: HashMap<String, bool>,
    /// The user has asked for the engine's own list of downloads.
    list_asked: Cell<bool>,
    /// When the user opened that list with the keyboard, to go on in it.
    list_has_keys: Cell<Option<Instant>>,
    /// When the user asked for it. If it closes right after that, it opens again, once.
    list_wanted: Cell<Option<Instant>>,
    /// See `sorting.rs`.
    sorting: HashMap<u64, sorting::Sorting>,
    /// See `EngineCommand::RevealNextDownload`.
    reveal_next: bool,
    blocker: blocking::Blocker,
    /// What to delete as soon as there is a view.
    clear_later: Vec<Data>,
    /// What is being deleted now.
    clearing: Vec<Data>,
    /// Answers of the engine about sites are to be forgotten as soon as there is a view.
    reset_later: bool,
    /// New pages that wait until what the user has just chosen is in force.
    held: Vec<HeldPage>,
    /// Private windows that are closing. No download may begin in them any more.
    ending: HashSet<HostWindow>,
    preferences: Preferences,
    /// What it did not take of them, in normal and in private windows.
    refused: [Vec<Preference>; 2],
    /// Measuring did not work the last time. Said only once.
    unmeasured: bool,
    /// Hosts for which the engine shows its own warning about the certificate.
    warned: HashSet<String>,
    measured: memory::Before,
    /// The frames inside each page.
    frames: HashMap<(ViewId, u32), ICoreWebView2Frame2>,
    guard: guard::State,
    /// Last time a page reported Ctrl going down or up.
    ctrl_used: Option<Instant>,
    /// See `warm.rs`.
    warm: warm::Warm,
}

/// See `Shared::hold_page`.
struct HeldPage {
    id: ViewId,
    url: String,
    since: Instant,
}

/// Something is wrong if a setting takes longer than this. The page comes anyway.
const HOLD_LIMIT: Duration = Duration::from_secs(5);

impl Inner {
    /// The engine works on something that the next page depends on.
    fn is_changing(&self) -> bool {
        !self.clearing.is_empty() || self.blocker.is_changing()
    }

    /// The window that this view is in, if it is a private one.
    fn private_host(&self, view: ViewId) -> Option<HostWindow> {
        match self.views.get(&view)? {
            View::Ready(view) => view.private.then_some(view.host),
            View::Creating { host, private, .. } => private.then_some(*host),
        }
    }
}

const EMPTY_PAGE: &str = "about:blank";
/// Leaves the old page time to end.
const EMPTY_FOR: Duration = Duration::from_secs(1);
/// A stuck page is closed as it is.
const EMPTY_LIMIT: Duration = Duration::from_secs(10);

/// A page is waiting for its new window. Dropping this answers "no window".
struct Popup {
    args: ICoreWebView2NewWindowRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}

impl Drop for Popup {
    fn drop(&mut self) {
        // SAFETY: Both objects are live and on their own thread. `Handled` stops
        // the engine from opening a window of its own.
        let answered = unsafe {
            self.args
                .SetHandled(true)
                .and_then(|()| self.deferral.Complete())
        };
        if let Err(error) = answered {
            tracing::warn!(%error, "answering a new-window request failed");
        }
    }
}

/// A page is waiting to use a device. Dropping this answers "no".
struct Permission {
    view: ViewId,
    args: ICoreWebView2PermissionRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
    device: Device,
    allowed: bool,
}

impl Drop for Permission {
    fn drop(&mut self) {
        let state = if self.allowed {
            COREWEBVIEW2_PERMISSION_STATE_ALLOW
        } else {
            COREWEBVIEW2_PERMISSION_STATE_DENY
        };
        // SAFETY: Both objects are live and on their own thread.
        let answered = unsafe {
            self.args
                .SetState(state)
                .and_then(|()| self.deferral.Complete())
        };
        if let Err(error) = answered {
            tracing::warn!(%error, "answering a permission request failed");
        }
    }
}

#[derive(Default)]
enum Environment {
    #[default]
    NotStarted,
    Starting,
    Ready(ICoreWebView2Environment),
}

enum View {
    /// WebView2 creates views asynchronously. Commands wait here meanwhile.
    Creating {
        host: HostWindow,
        url: String,
        popup: Option<PopupId>,
        private: bool,
        queued: Vec<ViewCommand>,
    },
    Ready(ReadyView),
}

#[derive(Clone)]
struct ReadyView {
    host: HostWindow,
    controller: ICoreWebView2Controller,
    core: ICoreWebView2,
    events: ViewEvents,
    was_suspended: Rc<Cell<bool>>,
    /// The server of the page that is loading could not prove who it is.
    distrusted: Rc<Cell<bool>>,
    /// dash asked for the page that comes next.
    asked: Rc<Cell<bool>>,
    /// The next "Save as" is for the whole page, not for a link or a picture in it.
    saves_page: Rc<Cell<bool>>,
    glow: glow::World,
    tracks: Rc<capture::Tracks>,
    private: bool,
    /// It only fetches a file. See `files.rs`.
    /// The page that a file belongs to, in a view that only fetches files.
    saves: Rc<RefCell<Option<String>>>,
}

/// Sends what one view reports, until dash is done with it. After that, its number
/// may already belong to a new view.
#[derive(Clone)]
struct ViewEvents {
    sender: UnboundedSender<EngineEvent>,
    closed: Rc<Cell<bool>>,
}

impl ViewEvents {
    fn is_closed(&self) -> bool {
        self.closed.get()
    }

    fn unbounded_send(&self, event: EngineEvent) -> Option<()> {
        if self.is_closed() {
            return None;
        }
        self.sender.unbounded_send(event).ok()
    }
}

/// A view that is being emptied before it closes. See [`Shared::retire`].
struct Retiring {
    id: ViewId,
    controller: ICoreWebView2Controller,
    since: Instant,
    /// The page is gone.
    empty: Rc<Cell<bool>>,
}

impl WebView2Engine {
    /// Starts no processes. The runtime starts with the first view.
    pub fn new(options: EngineOptions, events: UnboundedSender<EngineEvent>) -> Self {
        Self {
            shared: Rc::new(Shared {
                options,
                events,
                inner: RefCell::default(),
                graphics_failed: Rc::default(),
                helper: Rc::default(),
            }),
        }
    }
}

impl WebView2Engine {
    /// Only if a page will be opened in a moment, and before there is any window: this handles
    /// messages for a few milliseconds.
    pub fn warm_up(&self) {
        self.shared.warm_up();
    }
}

impl BrowserEngine for WebView2Engine {
    fn execute(&self, command: EngineCommand) {
        self.shared.execute(command);
    }
}

impl Drop for WebView2Engine {
    fn drop(&mut self) {
        self.shared.reset();
    }
}

impl Shared {
    fn execute(self: &Rc<Self>, command: EngineCommand) {
        let shared = self;
        match command {
            EngineCommand::Create {
                id,
                host,
                url,
                rect,
                visible,
                popup,
                private,
            } => {
                let queued = vec![ViewCommand::SetRect(rect), ViewCommand::SetVisible(visible)];
                shared.inner.borrow_mut().views.insert(
                    id,
                    View::Creating {
                        host,
                        url,
                        popup,
                        private,
                        queued,
                    },
                );
                shared.start_view(id);
            }
            EngineCommand::View(id, command) => {
                let ready = match shared.inner.borrow_mut().views.get_mut(&id) {
                    Some(View::Creating { queued, .. }) => {
                        queued.push(command);
                        return;
                    }
                    Some(View::Ready(view)) => view.clone(),
                    None => return,
                };
                // The user may have gone past the warning about its certificate. Then nobody
                // knows who the site is. dash looks at that too, and this is the second wall.
                if let ViewCommand::Fill(login) = &command
                    && shared
                        .inner
                        .borrow()
                        .warned
                        .contains(authority(&login.site))
                {
                    return shared.send(EngineEvent::LoginFilled(id, Filled::Moved));
                }
                if let ViewCommand::Navigate(url) = &command
                    && shared.redirect_held(id, url)
                {
                    return;
                }
                shared.run(id, &ready, command);
            }
            EngineCommand::Destroy(id) => shared.destroy(id),
            EngineCommand::WindowClosed(host) => shared.window_closed(host),
            EngineCommand::EndDownloads(host) => shared.end_downloads(host),
            EngineCommand::AnswerPermission(id, allowed) => {
                let request = shared.inner.borrow_mut().permissions.remove(&id);
                if let Some(mut request) = request {
                    request.allowed = allowed;
                    let capture = Capture {
                        camera: request.device == Device::Camera,
                        microphone: request.device == Device::Microphone,
                        screen: false,
                    };
                    if allowed && capture.is_any() {
                        if let Some(View::Ready(view)) =
                            shared.inner.borrow().views.get(&request.view)
                        {
                            view.tracks.forget();
                        }
                        shared.send(EngineEvent::CaptureStarted(request.view, capture));
                    }
                }
            }
            EngineCommand::MeasureMemory => {
                if let Err(error) = shared.measure_memory() {
                    shared.not_measured(&error);
                }
            }
            EngineCommand::Tidy => {
                shared.report_downloads();
                shared.close_retired();
                shared.let_pages_go();
                shared.tidy_blocking();
            }
            EngineCommand::Download(id, command) => shared.command_download(id, command),
            EngineCommand::PlaceDownload(number, place) => shared.place_download(number, place),
            EngineCommand::FinishSave(number, chosen) => shared.finish_save(number, chosen),
            EngineCommand::Hurry(id, how) => shared.hurry(id, how),
            EngineCommand::LookAtFilm {
                view,
                source,
                private,
            } => shared.look_at_film(view, source, private),
            EngineCommand::StopLooking(view) => shared.stop_looking(view),
            EngineCommand::LookAfterFilm(id) => shared.look_after_film(id),
            EngineCommand::SaveFilm(view, film) => shared.save_film(view, film),
            EngineCommand::LookAtDownload(id) => shared.look_at_download(id),
            EngineCommand::LimitDownload(id, limit) => shared.limit_download(id, limit),
            EngineCommand::RevealNextDownload => shared.inner.borrow_mut().reveal_next = true,
            EngineCommand::Clear(data, host) => shared.clear(data, host),
            EngineCommand::LetPagesGo => shared.let_pages_go(),
            EngineCommand::Prefer(preferences) => shared.prefer(preferences),
            EngineCommand::ShowCertificateWarning(host) => {
                shared.inner.borrow_mut().warned.insert(host);
            }
            EngineCommand::Helper(name) => *shared.helper.borrow_mut() = name,
            EngineCommand::Guard(guard) => shared.set_guard(guard),
            EngineCommand::AllowLocal(site) => {
                shared.inner.borrow_mut().guard.allow(site);
            }
            EngineCommand::AnswerHold(hold, yes) => shared.answer_hold(hold, yes),
            EngineCommand::Block(blocking) => shared.block(blocking),
            EngineCommand::ResetPermissions => shared.reset_permissions(),
            EngineCommand::Reset => shared.reset(),
        }
    }

    fn send(&self, event: EngineEvent) {
        // The receiver is gone only while the app is closing.
        let _ = self.events.unbounded_send(event);
    }

    fn clear(self: &Rc<Self>, data: Data, host: Option<HostWindow>) {
        if let Err(error) = self.clear_data(data, host) {
            tracing::error!(?data, %error, "the engine could not delete its data");
            self.cleared(data, false);
        }
    }

    // Pages that wait for a setting

    /// The user has just changed what the next page depends on, and the engine is still
    /// working on it. Returns whether the page waits.
    fn hold_page(&self, id: ViewId, url: &str) -> bool {
        let mut inner = self.inner.borrow_mut();
        let waits = id != blocking::VIEW && inner.is_changing();
        if waits {
            inner.held.push(HeldPage {
                id,
                url: url.to_owned(),
                since: Instant::now(),
            });
        }
        waits
    }

    /// A page that waits goes somewhere else in the end.
    fn redirect_held(&self, id: ViewId, url: &str) -> bool {
        let mut inner = self.inner.borrow_mut();
        let held = inner.held.iter_mut().find(|held| held.id == id);
        held.map(|held| url.clone_into(&mut held.url)).is_some()
    }

    fn let_pages_go(&self) {
        let ready: Vec<_> = {
            let inner = &mut *self.inner.borrow_mut();
            let changing = inner.is_changing();
            let late = |held: &mut HeldPage| !changing || held.since.elapsed() >= HOLD_LIMIT;
            inner.held.extract_if(.., late).collect()
        };
        for held in ready {
            let view = match self.inner.borrow().views.get(&held.id) {
                Some(View::Ready(view)) => view.clone(),
                _ => continue,
            };
            self.run(held.id, &view, ViewCommand::Navigate(held.url));
        }
    }

    fn drop_popup(&self, popup: Option<PopupId>) {
        // Taken out first, so that `inner` is free while the drop calls WebView2.
        let removed = popup.and_then(|popup| self.inner.borrow_mut().popups.remove(&popup));
        drop(removed);
    }

    fn reset(&self) {
        let old = std::mem::take(&mut *self.inner.borrow_mut());
        {
            let mut inner = self.inner.borrow_mut();
            // Never reuse numbers.
            inner.next_number = old.next_number;
            inner.preferences = old.preferences;
            // Nobody will say that these are done.
            inner.clear_later = [old.clear_later, old.clearing].concat();
            inner.reset_later = old.reset_later;
        }
        for view in old.views.into_values() {
            if let View::Ready(view) = view {
                close(&view.controller);
            }
        }
        for view in old.retiring {
            close(&view.controller);
        }
        if let warm::Warm::Waiting(_shelter, controller) = old.warm {
            close(&controller);
        }
    }

    /// Closes a view that dash no longer needs.
    ///
    /// WebView2 159 sometimes crashes as a whole, about two seconds after closing
    /// a page that was suspended. Without the page it does not, so such a view
    /// first loads an empty one, and closes when `Tidy` finds that done. The same
    /// goes for a view with downloads, which would otherwise get out of control.
    fn retire(&self, id: ViewId, view: ReadyView) {
        view.events.closed.set(true);
        if !view.was_suspended.get() && !self.has_downloads(id) {
            close(&view.controller);
            return;
        }
        let empty = Rc::new(Cell::new(false));
        let loaded = empty.clone();
        let completed = NavigationCompletedEventHandler::create(Box::new(move |core, _| {
            if let Some(core) = core {
                // SAFETY: `read_string` passes a valid out pointer.
                let url = read_string(|out| unsafe { core.Source(out) })?;
                loaded.set(url == EMPTY_PAGE);
            }
            Ok(())
        }));
        let mut token = 0;
        // SAFETY: The view is live, and the string outlives the call.
        let started = unsafe {
            view.core
                .add_NavigationCompleted(&completed, &mut token)
                .and_then(|()| view.controller.SetIsVisible(false))
                .and_then(|()| match view.was_suspended.get() {
                    true => view.core.cast::<ICoreWebView2_3>()?.Resume(),
                    false => Ok(()),
                })
                .and_then(|()| view.core.Navigate(&HSTRING::from(EMPTY_PAGE)))
        };
        if let Err(error) = started {
            tracing::warn!(%error, "a view could not be emptied before closing");
            close(&view.controller);
            return;
        }
        self.inner.borrow_mut().retiring.push(Retiring {
            id,
            controller: view.controller,
            since: Instant::now(),
            empty,
        });
    }

    fn destroy(self: &Rc<Self>, id: ViewId) {
        match self.take_view(id) {
            Some(View::Ready(view)) => self.retire(id, view),
            Some(View::Creating { popup, .. }) => self.drop_popup(popup),
            None => {}
        }
    }

    /// The view and everything that waits for it.
    fn take_view(self: &Rc<Self>, id: ViewId) -> Option<View> {
        self.drop_holds(id);
        let (removed, permissions) = {
            let mut inner = self.inner.borrow_mut();
            inner.frames.retain(|(view, _), _| *view != id);
            inner.held.retain(|held| held.id != id);
            let permissions: Vec<_> = inner
                .permissions
                .extract_if(|_, permission| permission.view == id)
                .collect();
            (inner.views.remove(&id), permissions)
        };
        // Outside the borrow, because answering calls WebView2.
        drop(permissions);
        removed
    }

    /// Windows has destroyed the pages with their window. They must not be asked again.
    fn window_closed(self: &Rc<Self>, host: HostWindow) {
        // Windows may give the number to another window.
        self.inner.borrow_mut().ending.remove(&host);
        let gone: Vec<_> = {
            let inner = self.inner.borrow();
            let views = inner.views.iter();
            let gone = views.filter(|(_, view)| match view {
                View::Ready(view) => view.host == host,
                View::Creating { host: other, .. } => *other == host,
            });
            gone.map(|(id, _)| *id).collect()
        };
        for id in gone {
            match self.take_view(id) {
                Some(View::Ready(view)) => {
                    view.events.closed.set(true);
                    self.forget_downloads(id);
                    check::forget(&view.core);
                    // SAFETY: The controller is not reachable from `Inner` any more. It has
                    // usually closed by itself, and then says so.
                    let _ = unsafe { view.controller.Close() };
                }
                Some(View::Creating { popup, .. }) => self.drop_popup(popup),
                None => {}
            }
        }
    }

    fn close_retired(&self) {
        let ready: Vec<_> = {
            let inner = &mut *self.inner.borrow_mut();
            let downloads = &inner.downloads;
            let done = |view: &mut Retiring| {
                let age = view.since.elapsed();
                ((view.empty.get() && age >= EMPTY_FOR) || age >= EMPTY_LIMIT)
                    && !downloads.values().any(|download| download.needs(view.id))
            };
            inner.retiring.extract_if(.., done).collect()
        };
        for view in ready {
            self.forget_downloads(view.id);
            close(&view.controller);
        }
    }

    /// Creates the view now, or starts the one shared environment first.
    fn start_view(self: &Rc<Self>, id: ViewId) {
        let environment = {
            let mut inner = self.inner.borrow_mut();
            match &inner.environment {
                Environment::Ready(environment) => Some(environment.clone()),
                Environment::Starting => return,
                Environment::NotStarted => {
                    inner.environment = Environment::Starting;
                    None
                }
            }
        };
        let result = match environment {
            Some(environment) => self.create_controller(&environment, id),
            None => self.create_environment(),
        };
        if let Err(error) = result {
            self.send(EngineEvent::CreateFailed(id, error.message()));
        }
    }

    fn create_environment(self: &Rc<Self>) -> Result<()> {
        let shared = self.clone();
        let handler =
            CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, env| {
                match result.and_then(|()| env.ok_or_else(|| E_POINTER.into())) {
                    Ok(environment) => shared.environment_ready(environment),
                    Err(error) => {
                        shared.inner.borrow_mut().environment = Environment::NotStarted;
                        shared.send(EngineEvent::EngineFailed(error.message()));
                    }
                }
                Ok(())
            }));
        let options = CoreWebView2EnvironmentOptions::default();
        // Pages cannot add extensions. dash itself adds one, if the user wants it.
        // SAFETY: Set before the options are shared.
        unsafe { options.set_are_browser_extensions_enabled(true) };
        let mut flags = flags(&self.options);
        if self.options.guarded {
            flags.extend(self.open_gate()?);
        }
        if !flags.is_empty() {
            // SAFETY: Set before the options are shared.
            unsafe { options.set_additional_browser_arguments(flags.join(" ")) };
        }
        let options: ICoreWebView2EnvironmentOptions = options.into();
        let profile = HSTRING::from(self.options.profile_dir.as_os_str());
        // SAFETY: Called on the STA UI thread. The strings outlive the call, and
        // the COM objects are reference counted by WebView2.
        unsafe {
            CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &profile, &options, &handler)
        }
    }

    fn environment_ready(self: &Rc<Self>, environment: ICoreWebView2Environment) {
        let waiting: Vec<ViewId> = {
            let mut inner = self.inner.borrow_mut();
            inner.environment = Environment::Ready(environment.clone());
            inner.views.keys().copied().collect()
        };
        for id in waiting {
            if let Err(error) = self.create_controller(&environment, id) {
                self.send(EngineEvent::CreateFailed(id, error.message()));
            }
        }
    }

    fn create_controller(
        self: &Rc<Self>,
        environment: &ICoreWebView2Environment,
        id: ViewId,
    ) -> Result<()> {
        let (host, private) = match self.inner.borrow().views.get(&id) {
            Some(View::Creating { host, private, .. }) => (HWND(host.0 as _), *private),
            _ => return Ok(()),
        };
        if !private && self.takes_warm(id) {
            return Ok(());
        }
        let shared = self.clone();
        let handler =
            CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |result, made| {
                let ready = result
                    .and_then(|()| made.ok_or_else(|| E_POINTER.into()))
                    .and_then(|controller| shared.controller_ready(id, controller));
                if let Err(error) = ready {
                    shared.inner.borrow_mut().views.remove(&id);
                    shared.send(EngineEvent::CreateFailed(id, error.message()));
                }
                Ok(())
            }));
        if !private {
            // SAFETY: Called on the UI thread with the live host window.
            return unsafe { environment.CreateCoreWebView2Controller(host, &handler) };
        }
        // SAFETY: As above. If private mode is not available, no view is created.
        unsafe {
            let environment = environment.cast::<ICoreWebView2Environment10>()?;
            let options = environment.CreateCoreWebView2ControllerOptions()?;
            // The engine's own list of downloads in a private window also has those of the profile
            // that it belongs to. This one is always empty.
            options.SetProfileName(PRIVATE_PROFILE)?;
            options.SetIsInPrivateModeEnabled(true)?;
            environment.CreateCoreWebView2ControllerWithOptions(host, &options, &handler)
        }
    }

    fn controller_ready(
        self: &Rc<Self>,
        id: ViewId,
        controller: ICoreWebView2Controller,
    ) -> Result<()> {
        // SAFETY: The controller was just created on this thread.
        let core = unsafe { controller.CoreWebView2() }?;
        let mut browser = 0;
        // SAFETY: `browser` is a valid out pointer.
        if unsafe { core.BrowserProcessId(&mut browser) }.is_ok() {
            graphics::note_browser(browser);
        }
        let (host, private) = match self.inner.borrow().views.get(&id) {
            Some(View::Creating { host, private, .. }) => (*host, *private),
            // It was closed before it was ready.
            _ => {
                close(&controller);
                return Ok(());
            }
        };
        let view = ReadyView {
            host,
            private,
            saves: Default::default(),
            tracks: Rc::default(),
            controller,
            core,
            events: ViewEvents {
                sender: self.events.clone(),
                // Nobody waits for news from the hidden page.
                closed: Rc::new(Cell::new(id == blocking::VIEW)),
            },
            was_suspended: Rc::default(),
            distrusted: Rc::default(),
            asked: Rc::default(),
            saves_page: Rc::default(),
            glow: Rc::default(),
        };

        let creating = {
            let mut inner = self.inner.borrow_mut();
            match inner.views.get_mut(&id) {
                Some(slot @ View::Creating { .. }) => {
                    Some(std::mem::replace(slot, View::Ready(view.clone())))
                }
                _ => None,
            }
        };
        let Some(View::Creating {
            url, popup, queued, ..
        }) = creating
        else {
            // Closed by the user before creation finished.
            close(&view.controller);
            return Ok(());
        };

        restrict(&view.core)?;
        // Settings go before this call and event handlers after it, as Microsoft's
        // reference for `put_NewWindow` asks.
        let popup = popup.and_then(|popup| self.inner.borrow_mut().popups.remove(&popup));
        if let Some(popup) = &popup {
            // SAFETY: The request is still waiting, and the view is new and unused.
            unsafe { popup.args.SetNewWindow(&view.core) }?;
        }
        self.subscribe(id, &view)?;
        self.prepare_profile(&view)?;
        check::watch(&view.core)?;
        if self.options.mute {
            // Not with the browser's flag: it then reports that nothing plays.
            self.run(id, &view, ViewCommand::SetMuted(true));
        }
        for command in queued {
            self.run(id, &view, command);
        }
        self.send(EngineEvent::Created(id));
        if popup.is_none() && !self.hold_page(id, &url) {
            self.run(id, &view, ViewCommand::Navigate(url));
        }
        // Dropping `popup` now lets the waiting page continue.
        drop(popup);
        self.continue_blocking();
        Ok(())
    }

    fn subscribe(self: &Rc<Self>, id: ViewId, view: &ReadyView) -> Result<()> {
        let ReadyView {
            controller,
            core,
            events,
            ..
        } = view;
        let mut token = 0;
        let sender = || events.clone();

        let events = sender();
        let title = DocumentTitleChangedEventHandler::create(Box::new(move |core, _| {
            if let Some(core) = core {
                // SAFETY: `read_string` passes a valid out pointer.
                let title = read_string(|out| unsafe { core.DocumentTitle(out) })?;
                let _ = events.unbounded_send(EngineEvent::TitleChanged(id, title));
            }
            Ok(())
        }));
        let events = sender();
        let source = SourceChangedEventHandler::create(Box::new(move |core, _| {
            if let Some(core) = core {
                // SAFETY: `read_string` passes a valid out pointer.
                let url = read_string(|out| unsafe { core.Source(out) })?;
                let _ = events.unbounded_send(EngineEvent::UrlChanged(id, url));
                // A page can also replace its current entry.
                report_history(id, &core, &events);
            }
            Ok(())
        }));
        let events = sender();
        let tracks = view.tracks.clone();
        let arrived = ContentLoadingEventHandler::create(Box::new(move |core, args| {
            tracks.restart();
            if let (Some(core), Some(args)) = (core, args) {
                // SAFETY: `read_bool` passes a valid out pointer.
                let error_page = read_bool(|out| unsafe { args.IsErrorPage(out) })?;
                let url = if error_page {
                    String::new()
                } else {
                    // SAFETY: `read_string` passes a valid out pointer.
                    read_string(|out| unsafe { core.Source(out) })?
                };
                let _ = events.unbounded_send(EngineEvent::ContentArrived(id, url));
            }
            Ok(())
        }));
        // Starting a navigation ends an unfinished one, whose end must not look
        // like the end of the new one.
        let latest = Rc::new(Cell::new(0));
        let events = sender();
        let current = latest.clone();
        let distrusted = view.distrusted.clone();
        let last = Rc::new(Cell::new(None));
        let completed = NavigationCompletedEventHandler::create(Box::new(move |view, args| {
            if let Some(args) = args {
                let mut number = 0;
                // SAFETY: `number` is a valid out pointer.
                unsafe { args.NavigationId(&mut number) }?;
                if number != current.get() {
                    return Ok(());
                }
                let mut ok = BOOL(0);
                // SAFETY: `ok` is a valid out pointer.
                unsafe { args.IsSuccess(&mut ok) }?;
                let ok = ok.as_bool();
                let mut status = COREWEBVIEW2_WEB_ERROR_STATUS::default();
                // SAFETY: `status` is a valid out pointer.
                unsafe { args.WebErrorStatus(&mut status) }?;
                // The engine reports every page that is given up like this: one with a
                // bad certificate, and its own second try, whose first reason stands.
                let given_up = status == COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED;
                let problem = match (ok, given_up) {
                    (true, _) => None,
                    (false, true) if distrusted.get() => Some(LoadProblem::Certificate),
                    (false, true) => last.get(),
                    (false, false) => problem(status),
                };
                last.set(problem);
                if !ok {
                    tracing::info!(view = id.0, status = status.0, "a page did not load");
                }
                let finished = EngineEvent::LoadFinished { id, ok, problem };
                let answer = args.cast::<ICoreWebView2NavigationCompletedEventArgs2>();
                let mut number = 0;
                if let Ok(answer) = answer {
                    // SAFETY: `number` is a valid out pointer.
                    unsafe { answer.HttpStatusCode(&mut number) }?;
                }
                let number = u16::try_from(number).unwrap_or(0);
                let (true, Some(view)) = (!ok && problem.is_none(), view) else {
                    let _ = events.unbounded_send(finished);
                    return Ok(());
                };
                // Most sites send a page of their own with an error, and what the user stopped
                // leaves the page from before. Otherwise the engine shows one, which names
                // another browser.
                let (events, current, last) = (events.clone(), current.clone(), last.clone());
                let mine = current.get();
                let page = view.clone();
                check::devtools(&view, "Page.getFrameTree", json!({}), move |tree| {
                    if current.get() != mine {
                        return;
                    }
                    let frame =
                        tree.map(|tree| tree["frameTree"]["frame"]["unreachableUrl"].clone());
                    let has_page = frame.is_none_or(|it| it.as_str().unwrap_or("").is_empty());
                    let tell = move |problem| {
                        last.set(problem);
                        let finished = EngineEvent::LoadFinished { id, ok, problem };
                        let _ = events.unbounded_send(finished);
                    };
                    if has_page {
                        return tell(None);
                    }
                    if number >= 400 {
                        return tell(Some(LoadProblem::Answer(number)));
                    }
                    // Only the engine's own page says what it was.
                    let all = json!({ "depth": -1 });
                    check::devtools(&page, "DOM.getDocument", all, move |text| {
                        if current.get() == mine {
                            tell(reason(&text.unwrap_or_default().to_string()));
                        }
                    });
                });
            }
            Ok(())
        }));
        let events = sender();
        let graphics_failed = self.graphics_failed.clone();
        let first = move || {
            let last = graphics_failed.replace(Some(Instant::now()));
            last.is_none_or(|last| last.elapsed() > SAME_FAILURE)
        };
        let failed = ProcessFailedEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                // SAFETY: `kind` is a valid out pointer.
                unsafe { args.ProcessFailedKind(&mut kind) }?;
                tracing::error!(view = id.0, kind = kind.0, "an engine process failed");
                // The engine restarts its other helper processes by itself.
                let event = match kind {
                    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => {
                        EngineEvent::EngineFailed("the page engine stopped".into())
                    }
                    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => {
                        EngineEvent::PageCrashed(id)
                    }
                    // Every page tells of the one process that they share.
                    COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED if first() => {
                        EngineEvent::GraphicsFailed
                    }
                    _ => return Ok(()),
                };
                let _ = events.unbounded_send(event);
            }
            Ok(())
        }));
        let events = sender();
        let new_page = view.distrusted.clone();
        let asked = view.asked.clone();
        let guarded = self.options.guarded;
        let starting = NavigationStartingEventHandler::create(Box::new(move |core, args| {
            let (mut by_itself, mut redirected) = (false, false);
            if let Some(args) = args {
                if let Some(wanted) = program_wanted(id, core.as_ref(), &args)? {
                    if !guarded {
                        let _ = events.unbounded_send(wanted);
                    }
                    return Ok(());
                }
                let mut number = 0;
                // SAFETY: `number` is a valid out pointer.
                unsafe { args.NavigationId(&mut number) }?;
                latest.set(number);
                // SAFETY: `read_bool` passes a valid out pointer.
                let by_user = read_bool(|out| unsafe { args.IsUserInitiated(out) })?;
                // SAFETY: As above.
                redirected = read_bool(|out| unsafe { args.IsRedirected(out) })?;
                by_itself = !by_user;
            }
            new_page.set(false);
            // A redirect belongs to a start that was already told.
            if !redirected {
                let by_itself = !asked.replace(false) && by_itself;
                let _ = events.unbounded_send(EngineEvent::LoadStarted(id, by_itself));
            }
            Ok(())
        }));
        let events = sender();
        let history = HistoryChangedEventHandler::create(Box::new(move |core, _| {
            if let Some(core) = core {
                report_history(id, &core, &events);
            }
            Ok(())
        }));
        let events = sender();
        let fullscreen =
            ContainsFullScreenElementChangedEventHandler::create(Box::new(move |core, _| {
                if let Some(core) = core {
                    // SAFETY: `read_bool` passes a valid out pointer.
                    let fullscreen =
                        read_bool(|out| unsafe { core.ContainsFullScreenElement(out) })?;
                    let event = EngineEvent::FullscreenChanged { id, fullscreen };
                    let _ = events.unbounded_send(event);
                }
                Ok(())
            }));
        let events = sender();
        let close_requested = WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
            let _ = events.unbounded_send(EngineEvent::CloseRequested(id));
            Ok(())
        }));
        let shared = Rc::downgrade(self);
        let new_window = NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
            match (shared.upgrade(), args) {
                (Some(shared), Some(args)) => shared.new_window(id, args),
                _ => Ok(()),
            }
        }));
        let events = sender();
        let zoom = ZoomFactorChangedEventHandler::create(Box::new(move |controller, _| {
            if let Some(controller) = controller {
                let mut zoom = 1.0;
                // SAFETY: `zoom` is a valid out pointer.
                unsafe { controller.ZoomFactor(&mut zoom) }?;
                let _ = events.unbounded_send(EngineEvent::ZoomChanged(id, zoom));
            }
            Ok(())
        }));
        let events = sender();
        let got_focus = FocusChangedEventHandler::create(Box::new(move |_, _| {
            let _ = events.unbounded_send(EngineEvent::GotFocus(id));
            Ok(())
        }));
        let events = sender();
        let move_focus = MoveFocusRequestedEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                let mut reason = COREWEBVIEW2_MOVE_FOCUS_REASON::default();
                // SAFETY: `reason` is a valid out pointer.
                unsafe { args.Reason(&mut reason) }?;
                // SAFETY: Plain setter on live event arguments.
                unsafe { args.SetHandled(true) }?;
                let forward = reason != COREWEBVIEW2_MOVE_FOCUS_REASON_PREVIOUS;
                let _ = events.unbounded_send(EngineEvent::FocusLeft { id, forward });
            }
            Ok(())
        }));
        let events = sender();
        let claims_key = self.options.claims_key;
        let shared = Rc::downgrade(self);
        let keys = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = &args
                && let Some(shared) = shared.upgrade()
                && is_ctrl(args)?
            {
                shared.inner.borrow_mut().ctrl_used = Some(Instant::now());
            }
            if let Some(args) = args
                && let Some(chord) = pressed_chord(&args)?
                && claims_key(chord)
            {
                // SAFETY: Plain setter on live event arguments.
                unsafe { args.SetHandled(true) }?;
                let _ = events.unbounded_send(EngineEvent::Shortcut(id, chord));
            }
            Ok(())
        }));

        // SAFETY: All handlers are reference counted by WebView2, capture only a
        // sender and plain values, and run on this thread. `token` is a valid out
        // pointer. Tokens are not kept, since handlers live as long as the view.
        unsafe {
            core.add_DocumentTitleChanged(&title, &mut token)?;
            core.add_SourceChanged(&source, &mut token)?;
            core.add_ContentLoading(&arrived, &mut token)?;
            core.add_NavigationCompleted(&completed, &mut token)?;
            core.add_ProcessFailed(&failed, &mut token)?;
            core.add_NavigationStarting(&starting, &mut token)?;
            core.add_HistoryChanged(&history, &mut token)?;
            core.add_ContainsFullScreenElementChanged(&fullscreen, &mut token)?;
            core.add_WindowCloseRequested(&close_requested, &mut token)?;
            core.add_NewWindowRequested(&new_window, &mut token)?;
            controller.add_ZoomFactorChanged(&zoom, &mut token)?;
            controller.add_GotFocus(&got_focus, &mut token)?;
            controller.add_MoveFocusRequested(&move_focus, &mut token)?;
            controller.add_AcceleratorKeyPressed(&keys, &mut token)?;
        }
        self.subscribe_newer(id, view)?;
        let environment = match &self.inner.borrow().environment {
            Environment::Ready(environment) if !self.options.guarded => Some(environment.clone()),
            _ => None,
        };
        if let Some(environment) = environment {
            menu::extend(id, core, &environment, view, &self.helper)?;
        }
        self.subscribe_for_sleep(id, view)?;
        self.subscribe_for_saving(id, view)?;
        if self.options.probe_requests {
            probe_requests(core)?;
        }
        if self.options.guarded {
            self.guard(id, view)?;
        }
        Ok(())
    }

    /// Events that came with later versions of the WebView2 interface.
    fn subscribe_newer(self: &Rc<Self>, id: ViewId, view: &ReadyView) -> Result<()> {
        let core = &view.core;
        let mut token = 0;
        let events = view.events.clone();
        let audio = IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |core, _| {
            if let Some(core) = core {
                let core = core.cast::<ICoreWebView2_8>()?;
                // SAFETY: `read_bool` passes a valid out pointer.
                let playing = read_bool(|out| unsafe { core.IsDocumentPlayingAudio(out) })?;
                let _ = events.unbounded_send(EngineEvent::AudioChanged { id, playing });
            }
            Ok(())
        }));
        let events = view.events.clone();
        let shared = Rc::downgrade(self);
        let distrusted = view.distrusted.clone();
        let certificate =
            ServerCertificateErrorDetectedEventHandler::create(Box::new(move |_, args| {
                if let (Some(args), Some(shared)) = (args, shared.upgrade()) {
                    // SAFETY: `read_string` passes a valid out pointer.
                    let url = read_string(|out| unsafe { args.RequestUri(out) })?;
                    // "Default" shows the engine's own warning. Never "always allow".
                    let action = if shared.inner.borrow().warned.contains(authority(&url)) {
                        COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_DEFAULT
                    } else {
                        distrusted.set(true);
                        COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_CANCEL
                    };
                    // SAFETY: Plain setter on live event arguments.
                    unsafe { args.SetAction(action) }?;
                    let _ = events.unbounded_send(EngineEvent::CertificateError(id, url));
                }
                Ok(())
            }));
        let events = view.events.clone();
        let icon = FaviconChangedEventHandler::create(Box::new(move |core, _| match core {
            Some(core) => request_icon(id, &core, events.clone()),
            None => Ok(()),
        }));
        // SAFETY: As in `subscribe`.
        unsafe {
            core.cast::<ICoreWebView2_8>()?
                .add_IsDocumentPlayingAudioChanged(&audio, &mut token)?;
            core.cast::<ICoreWebView2_14>()?
                .add_ServerCertificateErrorDetected(&certificate, &mut token)?;
            core.cast::<ICoreWebView2_15>()?
                .add_FaviconChanged(&icon, &mut token)?;
        }

        // SAFETY: A getter on a live view.
        let find = unsafe { core.cast::<ICoreWebView2_28>()?.Find() }?;
        let report = |events: ViewEvents| {
            move |find: Option<ICoreWebView2Find>| {
                if let Some(find) = find {
                    let _ = events.unbounded_send(find_result(id, &find)?);
                }
                Ok(())
            }
        };
        let changed = report(view.events.clone());
        let active =
            FindActiveMatchIndexChangedEventHandler::create(Box::new(move |find, _| changed(find)));
        let changed = report(view.events.clone());
        let count =
            FindMatchCountChangedEventHandler::create(Box::new(move |find, _| changed(find)));
        // SAFETY: As in `subscribe`.
        unsafe {
            find.add_ActiveMatchIndexChanged(&active, &mut token)?;
            find.add_MatchCountChanged(&count, &mut token)
        }
    }

    /// Runs inside the engine's event. Keeps the request for later, because a new
    /// view cannot be created here.
    fn new_window(
        &self,
        opener: ViewId,
        args: ICoreWebView2NewWindowRequestedEventArgs,
    ) -> Result<()> {
        // SAFETY: `read_string` passes a valid out pointer.
        let url = read_string(|out| unsafe { args.Uri(out) })?;
        // SAFETY: `read_bool` passes a valid out pointer.
        let by_user = read_bool(|out| unsafe { args.IsUserInitiated(out) })?;
        if programs::leads_out(&url) {
            // There would be a tab with nothing in it.
            // SAFETY: Plain setter on live event arguments.
            unsafe { args.SetHandled(true) }?;
            if !self.options.guarded {
                self.send(EngineEvent::ProgramWanted {
                    id: opener,
                    url,
                    origin: format!("https://{}", self.page_host(opener)),
                    by_user,
                });
            }
            return Ok(());
        }
        if !by_user {
            // WebView2 has no popup blocker of its own.
            // SAFETY: Plain setter on live event arguments.
            unsafe { args.SetHandled(true) }?;
            self.send(EngineEvent::PopupBlocked { opener, url });
            return Ok(());
        }
        if self.options.guarded && !self.inner.borrow().guard.is_open() {
            return self.open_guarded(opener, &args, url);
        }
        // SAFETY: Live event arguments.
        let deferral = unsafe { args.GetDeferral() }?;
        // SAFETY: Reads the keyboard. The high bit means "held now".
        let ctrl_held = unsafe { GetAsyncKeyState(VK_CONTROL.0.into()) } < 0;
        let (popup, background) = {
            let mut inner = self.inner.borrow_mut();
            // The request arrives after the click, so a quick Ctrl+click has
            // often let go of Ctrl already. The key events may come before or after.
            let just_used = inner
                .ctrl_used
                .is_some_and(|at| at.elapsed() < CTRL_CLICK_GRACE);
            inner.next_number += 1;
            let popup = PopupId(inner.next_number);
            inner.popups.insert(popup, Popup { args, deferral });
            (popup, ctrl_held || just_used)
        };
        self.send(EngineEvent::PopupRequested {
            opener,
            popup,
            url,
            background,
        });
        Ok(())
    }

    /// Events that decide whether a page may sleep or close.
    fn subscribe_for_sleep(self: &Rc<Self>, id: ViewId, view: &ReadyView) -> Result<()> {
        let core = &view.core;
        let mut token = 0;
        let events = view.events.clone();
        let ready = DOMContentLoadedEventHandler::create(Box::new(move |_, _| {
            let _ = events.unbounded_send(EngineEvent::DomReady(id));
            Ok(())
        }));
        // A download goes on after its tab is closed.
        let shared = Rc::downgrade(self);
        let download = DownloadStartingEventHandler::create(Box::new(move |core, args| {
            let mut writer = 0;
            if let Some(core) = core {
                // SAFETY: A live object and a valid out pointer.
                unsafe { core.BrowserProcessId(&mut writer) }?;
            }
            match (shared.upgrade(), args) {
                (Some(shared), Some(args)) if shared.options.guarded => {
                    shared.hold_download(id, args, writer)
                }
                (Some(shared), Some(args)) => shared.download_starting(id, &args, writer),
                _ => Ok(()),
            }
        }));
        // Most have ended in `NavigationStarting`. The engine would start a mail program without a
        // question. An agent's window refuses them all, see `guard`.
        if !self.options.guarded {
            let events = view.events.clone();
            let program =
                LaunchingExternalUriSchemeEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    // SAFETY: A plain setter on live event arguments, and valid out pointers.
                    let event = unsafe {
                        args.SetCancel(true)?;
                        EngineEvent::ProgramWanted {
                            id,
                            url: read_string(|out| args.Uri(out))?,
                            origin: read_string(|out| args.InitiatingOrigin(out))
                                .unwrap_or_default(),
                            by_user: read_bool(|out| args.IsUserInitiated(out))?,
                        }
                    };
                    let _ = events.unbounded_send(event);
                    Ok(())
                }));
            // SAFETY: As in `subscribe`.
            unsafe {
                core.cast::<ICoreWebView2_18>()?
                    .add_LaunchingExternalUriScheme(&program, &mut token)
            }?;
        }
        let events = view.events.clone();
        let tracks = view.tracks.clone();
        let screen = ScreenCaptureStartingEventHandler::create(Box::new(move |_, _| {
            tracks.forget();
            let capture = Capture {
                screen: true,
                ..Capture::default()
            };
            let _ = events.unbounded_send(EngineEvent::CaptureStarted(id, capture));
            Ok(())
        }));
        let shared = Rc::downgrade(self);
        let permission = PermissionRequestedEventHandler::create(Box::new(move |_, args| {
            match (shared.upgrade(), args) {
                (Some(shared), Some(args)) => shared.permission_requested(id, args),
                _ => Ok(()),
            }
        }));
        let shared = Rc::downgrade(self);
        let events = view.events.clone();
        let frame = FrameCreatedEventHandler::create(Box::new(move |_, args| {
            match (shared.upgrade(), args) {
                (Some(shared), Some(args)) => {
                    // SAFETY: Live event arguments.
                    shared.track_frame(id, events.clone(), unsafe { args.Frame() }?)
                }
                _ => Ok(()),
            }
        }));
        // SAFETY: As in `subscribe`.
        unsafe {
            core.cast::<ICoreWebView2_2>()?
                .add_DOMContentLoaded(&ready, &mut token)?;
            let newer = core.cast::<ICoreWebView2_4>()?;
            newer.add_DownloadStarting(&download, &mut token)?;
            newer.add_FrameCreated(&frame, &mut token)?;
            core.cast::<ICoreWebView2_27>()?
                .add_ScreenCaptureStarting(&screen, &mut token)?;
            core.add_PermissionRequested(&permission, &mut token)?;
        }

        let events = view.events.clone();
        let world = view.glow.clone();
        let video = DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            // SAFETY: `read_string` passes a valid out pointer.
            let json = read_string(|out| unsafe { args.ParameterObjectAsJson(out) })?;
            let json: Value = serde_json::from_str(&json).unwrap_or_default();
            if let Some(told) = again::called(&json) {
                let _ = events.unbounded_send(EngineEvent::AgainTold(id, told));
                return Ok(());
            }
            let event = match glow::called(&json, &world) {
                Some(glow::Report::Watched(plays)) => EngineEvent::VideoChanged(id, plays),
                Some(glow::Report::Film) => EngineEvent::VideoBegan(id),
                None => return Ok(()),
            };
            let _ = events.unbounded_send(event);
            Ok(())
        }));
        // SAFETY: As in `subscribe`. The string outlives the call.
        unsafe {
            core.GetDevToolsProtocolEventReceiver(&HSTRING::from(glow::CALLED))?
                .add_DevToolsProtocolEventReceived(&video, &mut token)?;
        }

        // These arrive only while `TryClose` has turned them on.
        for (name, closed) in [
            ("Page.javascriptDialogOpening", false),
            ("Page.javascriptDialogClosed", true),
        ] {
            let events = view.events.clone();
            // It must not hold the page: the page holds it, and neither would ever go.
            let handler =
                DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |page, args| {
                    let Some(args) = args else { return Ok(()) };
                    // SAFETY: `read_string` passes a valid out pointer.
                    let json = read_string(|out| unsafe { args.ParameterObjectAsJson(out) })?;
                    let json: Value = serde_json::from_str(&json).unwrap_or_default();
                    if closed {
                        if json["result"] == false {
                            if let Some(page) = page {
                                check::devtools(&page, "Page.disable", json!({}), |_| {});
                            }
                            let _ = events.unbounded_send(EngineEvent::CloseRefused(id));
                        }
                    } else if json["type"] == "beforeunload" {
                        let _ = events.unbounded_send(EngineEvent::ClosePrompt(id));
                    }
                    Ok(())
                }));
            // SAFETY: As in `subscribe`. The string outlives the call.
            unsafe {
                core.GetDevToolsProtocolEventReceiver(&HSTRING::from(name))?
                    .add_DevToolsProtocolEventReceived(&handler, &mut token)?;
            }
        }
        Ok(())
    }

    /// Remembers a frame, and the frames inside it, until they are gone.
    fn track_frame(
        self: &Rc<Self>,
        id: ViewId,
        events: ViewEvents,
        frame: ICoreWebView2Frame,
    ) -> Result<()> {
        if events.is_closed() {
            return Ok(());
        }
        let mut number = 0;
        // SAFETY: `number` is a valid out pointer.
        unsafe { frame.cast::<ICoreWebView2Frame5>()?.FrameId(&mut number) }?;
        let shared = Rc::downgrade(self);
        let gone = FrameDestroyedEventHandler::create(Box::new(move |_, _| {
            let removed = shared
                .upgrade()
                .and_then(|shared| shared.inner.borrow_mut().frames.remove(&(id, number)));
            drop(removed);
            Ok(())
        }));
        let shared = Rc::downgrade(self);
        let inside = FrameChildFrameCreatedEventHandler::create(Box::new(move |_, args| {
            match (shared.upgrade(), args) {
                (Some(shared), Some(args)) => {
                    // SAFETY: Live event arguments.
                    shared.track_frame(id, events.clone(), unsafe { args.Frame() }?)
                }
                _ => Ok(()),
            }
        }));
        let mut token = 0;
        // SAFETY: As in `subscribe`.
        unsafe {
            frame.add_Destroyed(&gone, &mut token)?;
            frame
                .cast::<ICoreWebView2Frame7>()?
                .add_FrameCreated(&inside, &mut token)?;
        }
        let frame = frame.cast()?;
        let replaced = self.inner.borrow_mut().frames.insert((id, number), frame);
        drop(replaced);
        Ok(())
    }

    /// dash keeps camera and microphone answers itself. If the engine kept them,
    /// it would no longer report when a page uses the device.
    fn permission_requested(
        &self,
        id: ViewId,
        args: ICoreWebView2PermissionRequestedEventArgs,
    ) -> Result<()> {
        let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
        // SAFETY: A valid out pointer.
        unsafe { args.PermissionKind(&mut kind) }?;
        if self.options.guarded {
            // An agent needs no camera, and nobody else may answer for the user.
            // SAFETY: Plain setters on live event arguments.
            unsafe {
                args.cast::<ICoreWebView2PermissionRequestedEventArgs3>()?
                    .SetSavesInProfile(false)?;
                return args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
            }
        }
        let Some(device) = device(kind) else {
            return Ok(());
        };
        // SAFETY: `read_string` passes a valid out pointer.
        let origin = read_string(|out| unsafe { args.Uri(out) })?;
        // SAFETY: Live event arguments.
        let deferral = unsafe {
            args.cast::<ICoreWebView2PermissionRequestedEventArgs3>()?
                .SetSavesInProfile(false)?;
            args.GetDeferral()
        }?;
        let request = Permission {
            view: id,
            args,
            deferral,
            device,
            allowed: false,
        };
        let permission = {
            let mut inner = self.inner.borrow_mut();
            inner.next_number += 1;
            let permission = PermissionId(inner.next_number);
            inner.permissions.insert(permission, request);
            permission
        };
        self.send(EngineEvent::PermissionRequested {
            id,
            permission,
            origin,
            device,
        });
        Ok(())
    }

    /// Before the first address. With the last page the engine forgets some of what it was
    /// told, and without a page nobody could tell it anything. So every new page brings all
    /// of it along.
    fn prepare_profile(self: &Rc<Self>, view: &ReadyView) -> Result<()> {
        // SAFETY: A getter on a live view.
        let profile = unsafe { view.core.cast::<ICoreWebView2_13>()?.Profile() }?;
        if view.private {
            // SAFETY: `read_bool` passes a valid out pointer.
            let private = read_bool(|out| unsafe { profile.IsInPrivateModeEnabled(out) })?;
            if !private {
                // Nothing has been loaded in it yet, and nothing will be.
                return Err(E_FAIL.into());
            }
            self.apply_preferences(&profile, true);
            color_private(&view.core, self.inner.borrow().preferences.dark);
            return Ok(());
        }
        self.apply_preferences(&profile, false);
        let clear = std::mem::take(&mut self.inner.borrow_mut().clear_later);
        for data in clear {
            self.clear(data, None);
        }
        if std::mem::take(&mut self.inner.borrow_mut().reset_later) {
            self.take_permissions(&profile, true)?;
        }
        // Once per start: moves answers that the engine itself saved into dash.
        if std::mem::replace(&mut self.inner.borrow_mut().profile_prepared, true) {
            return Ok(());
        }
        self.take_permissions(&profile, false)
    }

    /// Each by itself, and dash looks whether the engine really took it. What it did not take
    /// is reported.
    fn apply_preferences(&self, profile: &ICoreWebView2Profile, private: bool) {
        let mut refused = Vec::new();
        let chosen = self.inner.borrow().preferences.clone();
        // Tests say where their files go at first. A folder that cannot be used, such as one on
        // a drive that is gone, must not keep pages from opening: the next one is as good.
        let wanted = chosen.download_dir.clone();
        let folders = [chosen.download_dir, self.options.download_dir.clone()];
        let folders = folders.into_iter().flatten().filter(|it| it.is_absolute());
        for folder in folders {
            // SAFETY: A live profile. The string outlives the call.
            let set =
                unsafe { profile.SetDefaultDownloadFolderPath(&HSTRING::from(folder.as_os_str())) };
            match set {
                Ok(()) => break,
                Err(error) => {
                    tracing::warn!(%error, "a folder for downloads cannot be used");
                    if wanted.as_ref() == Some(&folder) {
                        refused.push(Preference::DownloadFolder);
                    }
                }
            }
        }
        let scheme = match chosen.dark {
            None => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_AUTO,
            Some(true) => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
            Some(false) => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT,
        };
        let took = |what, result: Result<bool>, refused: &mut Vec<Preference>| match result {
            Ok(true) => {}
            Ok(false) => refused.push(what),
            Err(error) => {
                tracing::error!(?what, %error, "the engine did not take a setting");
                refused.push(what);
            }
        };
        // SAFETY: Plain setters and getters on a live profile, with valid out pointers.
        let dark = unsafe {
            profile.SetPreferredColorScheme(scheme).and_then(|()| {
                let mut now = COREWEBVIEW2_PREFERRED_COLOR_SCHEME_AUTO;
                profile.PreferredColorScheme(&mut now)?;
                Ok(now == scheme)
            })
        };
        took(Preference::Dark, dark, &mut refused);
        let forms = profile.cast::<ICoreWebView2Profile6>();
        let passwords = chosen.passwords && !private;
        // SAFETY: As above.
        let set = forms.clone().and_then(|forms| unsafe {
            forms.SetIsPasswordAutosaveEnabled(passwords)?;
            Ok(read_bool(|out| forms.IsPasswordAutosaveEnabled(out))? == passwords)
        });
        took(Preference::Passwords, set, &mut refused);
        let autofill = chosen.autofill && !private;
        // SAFETY: As above.
        let set = forms.and_then(|forms| unsafe {
            forms.SetIsGeneralAutofillEnabled(autofill)?;
            Ok(read_bool(|out| forms.IsGeneralAutofillEnabled(out))? == autofill)
        });
        took(Preference::Autofill, set, &mut refused);
        self.say_refused(refused, private);
    }

    /// Only when that changes.
    fn say_refused(&self, refused: Vec<Preference>, private: bool) {
        let now = {
            let mut inner = self.inner.borrow_mut();
            let before = &mut inner.refused[usize::from(private)];
            if *before == refused {
                return;
            }
            *before = refused;
            let mut all = inner.refused.concat();
            all.sort_unstable();
            all.dedup();
            all
        };
        self.send(EngineEvent::PreferencesRefused(now));
    }

    /// Also applies them to the pages that are open. Without one, the next page brings them.
    fn prefer(&self, preferences: Preferences) {
        self.inner.borrow_mut().preferences = preferences;
        for private in [false, true] {
            let Some(core) = self.a_view(private) else {
                continue;
            };
            // SAFETY: A getter on a live view.
            let profile = core
                .cast::<ICoreWebView2_13>()
                .and_then(|core| unsafe { core.Profile() });
            match profile {
                Ok(profile) => self.apply_preferences(&profile, private),
                // It has just gone, and the next page brings them.
                Err(error) => tracing::warn!(%error, "a page has no profile"),
            }
        }
        let (views, dark) = {
            let inner = self.inner.borrow();
            let views = inner.views.values().filter_map(|view| match view {
                View::Ready(view) if view.private => Some(view.core.clone()),
                _ => None,
            });
            (views.collect::<Vec<_>>(), inner.preferences.dark)
        };
        for core in views {
            color_private(&core, dark);
        }
    }

    fn reset_permissions(&self) {
        let reset = || {
            let Some(core) = self.normal_view() else {
                self.inner.borrow_mut().reset_later = true;
                return Ok(());
            };
            // SAFETY: A getter on a live view.
            let profile = unsafe { core.cast::<ICoreWebView2_13>()?.Profile() }?;
            self.take_permissions(&profile, true)
        };
        if let Err(error) = reset() {
            tracing::error!(%error, "the engine could not reset permissions");
        }
    }

    /// A page of the profile on the disk.
    fn normal_view(&self) -> Option<ICoreWebView2> {
        self.a_view(false)
    }

    fn a_view(&self, private: bool) -> Option<ICoreWebView2> {
        let inner = self.inner.borrow();
        let mut ready = inner.views.values().filter_map(|view| match view {
            View::Ready(view) if view.private == private => Some(view.core.clone()),
            _ => None,
        });
        // One that has just died cannot speak for its profile.
        ready.find(|core| {
            let mut process = 0;
            // SAFETY: `process` is a valid out pointer.
            unsafe { core.BrowserProcessId(&mut process) }.is_ok()
        })
    }

    /// Takes back answers that the engine saved: all of them, or those that dash
    /// can keep instead, which are reported.
    fn take_permissions(&self, profile: &ICoreWebView2Profile, all: bool) -> Result<()> {
        let profile = profile.cast::<ICoreWebView2Profile4>()?;
        let settings = profile.clone();
        let events = self.events.clone();
        let found = GetNonDefaultPermissionSettingsCompletedHandler::create(Box::new(
            move |result, list| {
                result?;
                let Some(list) = list else { return Ok(()) };
                let mut count = 0;
                // SAFETY: Valid out pointers and indexes, on live objects.
                unsafe { list.Count(&mut count) }?;
                for index in 0..count {
                    let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                    let mut state = COREWEBVIEW2_PERMISSION_STATE::default();
                    // SAFETY: As above.
                    let saved = unsafe {
                        let saved = list.GetValueAtIndex(index)?;
                        saved.PermissionKind(&mut kind)?;
                        saved.PermissionState(&mut state)?;
                        saved
                    };
                    let device = device(kind);
                    if device.is_none() && !all {
                        continue;
                    }
                    // SAFETY: `read_string` passes a valid out pointer.
                    let origin = read_string(|out| unsafe { saved.PermissionOrigin(out) })?;
                    let reset =
                        SetPermissionStateCompletedHandler::create(Box::new(|result| result));
                    // SAFETY: The string outlives the call.
                    unsafe {
                        settings.SetPermissionState(
                            kind,
                            &HSTRING::from(&origin),
                            COREWEBVIEW2_PERMISSION_STATE_DEFAULT,
                            &reset,
                        )
                    }?;
                    if let Some(device) = device.filter(|_| !all) {
                        let _ = events.unbounded_send(EngineEvent::PermissionFound {
                            origin,
                            device,
                            allowed: state == COREWEBVIEW2_PERMISSION_STATE_ALLOW,
                        });
                    }
                }
                Ok(())
            },
        ));
        // SAFETY: The handler is reference counted and runs on this thread.
        unsafe { profile.GetNonDefaultPermissionSettings(&found) }
    }

    fn tell_memory(
        &self,
        processes: Option<&ICoreWebView2ProcessExtendedInfoCollection>,
        main_frames: &HashMap<u32, ViewId>,
    ) -> Result<()> {
        let mut before = std::mem::take(&mut self.inner.borrow_mut().measured);
        let measured = memory::estimate(processes, main_frames, &mut before);
        self.inner.borrow_mut().measured = before;
        let memory::Measured {
            pages,
            parts,
            devtools,
            card,
        } = measured?;
        self.send(EngineEvent::MemoryMeasured {
            pages,
            parts,
            devtools,
            card,
        });
        Ok(())
    }

    fn measure_memory(self: &Rc<Self>) -> Result<()> {
        let (environment, views) = {
            let inner = self.inner.borrow();
            let Environment::Ready(environment) = &inner.environment else {
                drop(inner);
                // Without a page there is only dash itself, which needs memory too.
                return self.tell_memory(None, &HashMap::new());
            };
            let ready = inner.views.iter().filter_map(|(id, view)| match view {
                View::Ready(view) => Some((*id, view.core.clone())),
                View::Creating { .. } => None,
            });
            (environment.clone(), ready.collect::<Vec<_>>())
        };
        let mut main_frames = HashMap::new();
        for (id, core) in views {
            let mut frame = 0;
            // SAFETY: `frame` is a valid out pointer.
            let asked = core
                .cast::<ICoreWebView2_20>()
                .and_then(|core| unsafe { core.FrameId(&mut frame) });
            match asked {
                Ok(()) => _ = main_frames.insert(frame, id),
                // The others are still worth measuring.
                Err(error) => tracing::warn!(view = id.0, %error, "a page has no process"),
            }
        }
        let shared = self.clone();
        let done =
            GetProcessExtendedInfosCompletedHandler::create(Box::new(move |result, processes| {
                let told = result.and_then(|()| match processes {
                    Some(processes) => shared.tell_memory(Some(&processes), &main_frames),
                    None => Err(E_POINTER.into()),
                });
                match told {
                    Ok(()) => shared.inner.borrow_mut().unmeasured = false,
                    Err(error) => shared.not_measured(&error),
                }
                Ok(())
            }));
        // SAFETY: The handler is reference counted and runs on this thread.
        unsafe {
            environment
                .cast::<ICoreWebView2Environment13>()?
                .GetProcessExtendedInfos(&done)
        }
    }

    /// The engine ends its processes with the last page, and then has nothing to say.
    fn not_measured(&self, error: &windows::core::Error) {
        let (first, pages) = {
            let mut inner = self.inner.borrow_mut();
            let first = !std::mem::replace(&mut inner.unmeasured, true);
            let ready = |view: &View| matches!(view, View::Ready(_));
            (first, inner.views.values().any(ready))
        };
        if pages {
            // The next try comes soon. Until then the last figures are the best there are.
            if first {
                tracing::warn!(%error, "measuring memory failed");
            }
            return;
        }
        // Then there is only dash itself.
        if let Err(error) = self.tell_memory(None, &HashMap::new())
            && first
        {
            tracing::warn!(%error, "dash could not measure itself");
        }
    }

    /// Closing a view skips the page's "Leave this page?" question, so the page is
    /// closed the way a browser does it, and the view follows.
    fn try_close(&self, id: ViewId, view: &ReadyView) {
        let core = &view.core;
        let events = view.events.clone();
        let page = core.clone();
        // Turned on only now, to learn about the question and its answer.
        check::devtools(core, "Page.enable", json!({}), move |_| {
            check::devtools(&page, "Page.close", json!({}), move |answer| {
                if answer.is_none() {
                    // It cannot be asked, for example because it crashed.
                    let _ = events.unbounded_send(EngineEvent::CloseRequested(id));
                }
            });
        });
    }

    fn frames(&self, id: ViewId) -> Vec<ICoreWebView2Frame2> {
        let inner = self.inner.borrow();
        let frames = inner.frames.iter().filter(|((view, _), _)| *view == id);
        frames.map(|(_, frame)| frame.clone()).collect()
    }

    fn check(&self, id: ViewId, view: &ReadyView) {
        let frames = self.frames(id);
        let events = view.events.clone();
        check::check(&view.core, frames, move |result| {
            let _ = events.unbounded_send(EngineEvent::Checked(id, result));
        });
    }

    fn find(&self, id: ViewId, view: &ReadyView, term: &str) -> Result<()> {
        let core = &view.core;
        let environment = match &self.inner.borrow().environment {
            Environment::Ready(environment) => environment.clone(),
            _ => return Ok(()),
        };
        let events = view.events.clone();
        // SAFETY: Live objects on the UI thread. The string outlives the call.
        unsafe {
            let options = environment
                .cast::<ICoreWebView2Environment15>()?
                .CreateFindOptions()?;
            options.SetFindTerm(&HSTRING::from(term))?;
            options.SetShouldHighlightAllMatches(true)?;
            options.SetSuppressDefaultFindDialog(true)?;
            let find = core.cast::<ICoreWebView2_28>()?.Find()?;
            let started = find.clone();
            let done = FindStartCompletedHandler::create(Box::new(move |result| {
                result?;
                let _ = events.unbounded_send(find_result(id, &started)?);
                Ok(())
            }));
            find.Start(&options, &done)
        }
    }

    fn run(&self, id: ViewId, view: &ReadyView, command: ViewCommand) {
        let name = command_name(&command);
        if let Err(error) = self.try_run(id, view, command) {
            tracing::warn!(view = id.0, command = name, %error, "engine command failed");
            if name == "suspend" {
                self.send(EngineEvent::SuspendFinished { id, ok: false });
            }
        }
    }

    fn try_run(&self, id: ViewId, view: &ReadyView, command: ViewCommand) -> Result<()> {
        let ReadyView {
            controller, core, ..
        } = view;
        if matches!(
            command,
            ViewCommand::Navigate(_)
                | ViewCommand::Reload
                | ViewCommand::ReloadFresh
                | ViewCommand::Back
                | ViewCommand::Forward
        ) {
            view.asked.set(true);
        }
        // SAFETY: The view is alive and every call is on the UI thread that
        // created it. Strings outlive the calls that use them.
        unsafe {
            match command {
                ViewCommand::Navigate(url) => {
                    // The hidden page of the ad blocker is not of the web, and a download
                    // that is asked for again can have its content in the address.
                    let known = id == blocking::VIEW || may_open(&url) || url.starts_with("data:");
                    if !known {
                        tracing::warn!(view = id.0, "refused an address that is not of the web");
                    }
                    let url = if known { &url } else { EMPTY_PAGE };
                    if let Some(page) = &*view.saves.borrow() {
                        files::navigate(core, url, page);
                        return Ok(());
                    }
                    core.Navigate(&HSTRING::from(url))
                }
                ViewCommand::SaveEverything(page) => {
                    *view.saves.borrow_mut() = Some(page);
                    files::save_everything(core)
                }
                ViewCommand::Reload => core.Reload(),
                ViewCommand::ReloadFresh => {
                    check::devtools(core, "Page.reload", json!({ "ignoreCache": true }), |_| ());
                    Ok(())
                }
                ViewCommand::SavePage => {
                    // `saving.rs` asks where to.
                    view.saves_page.set(true);
                    let done = ShowSaveAsUICompletedHandler::create(Box::new(|_, _| Ok(())));
                    core.cast::<ICoreWebView2_25>()?.ShowSaveAsUI(&done)
                }
                ViewCommand::Stop => core.Stop(),
                ViewCommand::Back => core.GoBack(),
                ViewCommand::Forward => core.GoForward(),
                ViewCommand::SetMuted(muted) => core
                    .cast::<ICoreWebView2_8>()?
                    .SetIsMuted(muted || self.options.mute),
                ViewCommand::SetZoom(zoom) => controller.SetZoomFactor(zoom),
                ViewCommand::Print => core
                    .cast::<ICoreWebView2_16>()?
                    .ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER),
                ViewCommand::OpenDevTools => core.OpenDevToolsWindow(),
                ViewCommand::ShowDownloadWarnings { keyboard } => {
                    let list = core.cast::<ICoreWebView2_9>()?;
                    // Asking for a list that is open closes it.
                    let is_open = read_bool(|out| list.IsDefaultDownloadDialogOpen(out))?;
                    let inner = self.inner.borrow();
                    inner.list_asked.set(true);
                    inner.list_has_keys.set(keyboard.then(Instant::now));
                    inner.list_wanted.set(Some(Instant::now()));
                    drop(inner);
                    match (is_open, keyboard) {
                        (false, _) => list.OpenDefaultDownloadDialog(),
                        // It is new, and gets the keyboard, when it opens again.
                        (true, true) => list.CloseDefaultDownloadDialog(),
                        (true, false) => Ok(()),
                    }
                }
                ViewCommand::Find(term) => self.find(id, view, &term),
                ViewCommand::FindStep { forward: true } => {
                    core.cast::<ICoreWebView2_28>()?.Find()?.FindNext()
                }
                ViewCommand::FindStep { forward: false } => {
                    core.cast::<ICoreWebView2_28>()?.Find()?.FindPrevious()
                }
                ViewCommand::StopFind => core.cast::<ICoreWebView2_28>()?.Find()?.Stop(),
                ViewCommand::SetRect(rect) => {
                    let done = controller.SetBounds(to_win32(rect));
                    place::correct(controller);
                    done
                }
                ViewCommand::SetVisible(visible) => {
                    let done = controller.SetIsVisible(visible);
                    place::correct(controller);
                    done
                }
                ViewCommand::SetLowMemory(low) => core
                    .cast::<ICoreWebView2_19>()?
                    .SetMemoryUsageTargetLevel(if low {
                        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
                    } else {
                        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
                    }),
                ViewCommand::Suspend => {
                    view.was_suspended.set(true);
                    let events = view.events.clone();
                    let done =
                        TrySuspendCompletedHandler::create(Box::new(move |result, suspended| {
                            let ok = result.is_ok() && suspended;
                            let _ = events.unbounded_send(EngineEvent::SuspendFinished { id, ok });
                            Ok(())
                        }));
                    core.cast::<ICoreWebView2_3>()?.TrySuspend(&done)
                }
                ViewCommand::Resume => {
                    let done = core.cast::<ICoreWebView2_3>()?.Resume();
                    place::correct(controller);
                    done
                }
                ViewCommand::CorrectPlace => {
                    place::correct(controller);
                    Ok(())
                }
                ViewCommand::TryClose => {
                    self.try_close(id, view);
                    Ok(())
                }
                ViewCommand::Fail(graphics) => {
                    let what = if graphics {
                        "Browser.crashGpuProcess"
                    } else {
                        "Page.crash"
                    };
                    check::devtools(core, what, json!({}), |_| {});
                    Ok(())
                }
                ViewCommand::AskLeave => {
                    let events = view.events.clone();
                    check::would_ask(core, self.frames(id), move |asks| {
                        let _ = events.unbounded_send(EngineEvent::LeaveAnswered(id, asks));
                    });
                    Ok(())
                }
                ViewCommand::Check => {
                    self.check(id, view);
                    Ok(())
                }
                ViewCommand::AskClick => {
                    let events = view.events.clone();
                    let frames = self.frames(id);
                    let left = Rc::new(Cell::new(frames.len() + 1));
                    check::aside(core, frames, move |aside| {
                        left.set(left.get().saturating_sub(1));
                        // One "yes" is enough. "No" needs an answer from everyone.
                        if aside || left.get() == 0 {
                            let _ = events.unbounded_send(EngineEvent::ClickWas { id, aside });
                        }
                    });
                    Ok(())
                }
                ViewCommand::PretendOffline(offline) => {
                    let speed = json!({
                        "offline": offline, "latency": 0,
                        "downloadThroughput": -1, "uploadThroughput": -1,
                    });
                    check::devtools(core, "Network.enable", json!({}), |_| {});
                    check::devtools(core, "Network.emulateNetworkConditions", speed, |_| {});
                    Ok(())
                }
                ViewCommand::WatchVideo => {
                    glow::watch(core, view.glow.clone());
                    Ok(())
                }
                ViewCommand::FindFilm => {
                    let events = view.events.clone();
                    film::find(core, move |found| {
                        let _ = events.unbounded_send(EngineEvent::FilmFound(id, found));
                    });
                    Ok(())
                }
                ViewCommand::Again(what) => {
                    let events = view.events.clone();
                    again::command(core, what, move |trouble| {
                        let _ = events.unbounded_send(EngineEvent::AgainDone(id, what, trouble));
                    });
                    Ok(())
                }
                ViewCommand::AskAgain => {
                    let events = view.events.clone();
                    again::state(core, move |state| {
                        let _ = events.unbounded_send(EngineEvent::AgainStands(id, state));
                    });
                    Ok(())
                }
                ViewCommand::ReadColors => {
                    let events = view.events.clone();
                    glow::read(core, &view.glow, move |colors| {
                        let _ = events.unbounded_send(EngineEvent::ColorsRead(id, colors));
                    });
                    Ok(())
                }
                ViewCommand::ReadPage { selected } => {
                    let events = self.events.clone();
                    check::read_page(core, selected, move |tree| {
                        let _ = events.unbounded_send(EngineEvent::PageRead { id, selected, tree });
                    });
                    Ok(())
                }
                ViewCommand::ReadWords => {
                    let events = self.events.clone();
                    check::read_words(core, move |words| {
                        let _ = events.unbounded_send(EngineEvent::WordsRead(id, words));
                    });
                    Ok(())
                }
                ViewCommand::ReadLinks => {
                    let events = self.events.clone();
                    check::read_links(core, move |links| {
                        let _ = events.unbounded_send(EngineEvent::LinksRead(id, links));
                    });
                    Ok(())
                }
                ViewCommand::Fill(login) => {
                    let events = self.events.clone();
                    check::fill(core, &login, move |filled| {
                        let _ = events.unbounded_send(EngineEvent::LoginFilled(id, filled));
                    });
                    Ok(())
                }
                ViewCommand::Agent(number, ask) => {
                    let events = view.events.clone();
                    agent::ask(core, ask, move |says| {
                        let _ = events.unbounded_send(EngineEvent::AgentSays(id, number, says));
                    });
                    Ok(())
                }
                ViewCommand::Press(x, y) => {
                    agent::click(core, x, y);
                    Ok(())
                }
                ViewCommand::AskCapture => {
                    let events = view.events.clone();
                    let has_frames = !self.frames(id).is_empty();
                    capture::ask(core, view.tracks.clone(), has_frames, move |uses| {
                        let _ = events.unbounded_send(EngineEvent::CaptureSeen(id, uses));
                    });
                    Ok(())
                }
                ViewCommand::ReadScroll => {
                    let events = view.events.clone();
                    check::read_scroll(core, move |url, scroll| {
                        let _ = events.unbounded_send(EngineEvent::ScrollRead { id, url, scroll });
                    });
                    Ok(())
                }
                ViewCommand::RestoreScroll(x, y) => {
                    check::restore_scroll(core, (x, y));
                    Ok(())
                }
                ViewCommand::AnswerLeave(leave) => {
                    let answer = json!({ "accept": leave });
                    check::devtools(core, "Page.handleJavaScriptDialog", answer, |_| {});
                    Ok(())
                }
                ViewCommand::PressKey(key) => {
                    let (code, text) = match key.as_str() {
                        "Backspace" => (8, ""),
                        "Enter" => (13, "\r"),
                        key => (u32::from(key.as_bytes()[0].to_ascii_uppercase()), key),
                    };
                    for kind in ["keyDown", "keyUp"] {
                        let mut event = json!({
                            "type": kind, "key": key, "windowsVirtualKeyCode": code,
                        });
                        if kind == "keyDown" && !text.is_empty() {
                            event["text"] = text.into();
                        }
                        check::devtools(core, "Input.dispatchKeyEvent", event, |_| {});
                    }
                    Ok(())
                }
                ViewCommand::InsertText(text) => {
                    check::devtools(core, "Input.insertText", json!({ "text": text }), |_| {});
                    Ok(())
                }
                ViewCommand::ClickAt { x, y, middle } => {
                    let button = if middle { "middle" } else { "left" };
                    for kind in ["mousePressed", "mouseReleased"] {
                        let event = json!({
                            "type": kind, "x": x, "y": y, "button": button, "clickCount": 1,
                        });
                        check::devtools(core, "Input.dispatchMouseEvent", event, |_| {});
                    }
                    Ok(())
                }
                ViewCommand::ResetHistory => {
                    let page = core.clone();
                    let events = view.events.clone();
                    let reset = "Page.resetNavigationHistory";
                    check::devtools(core, reset, json!({}), move |_| {
                        report_history(id, &page, &events);
                    });
                    Ok(())
                }
                ViewCommand::Focus | ViewCommand::FocusEnd { .. } if self.options.quiet => Ok(()),
                ViewCommand::Focus => {
                    controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)
                }
                ViewCommand::FocusEnd { forward } => controller.MoveFocus(if forward {
                    COREWEBVIEW2_MOVE_FOCUS_REASON_NEXT
                } else {
                    COREWEBVIEW2_MOVE_FOCUS_REASON_PREVIOUS
                }),
                ViewCommand::HostMoved => controller.NotifyParentWindowPositionChanged(),
            }
        }
    }
}

/// Closes every path from page script into dash, and leaves shortcuts to dash so
/// that each one works the same with and without focus in the page.
fn restrict(core: &ICoreWebView2) -> Result<()> {
    // SAFETY: Plain setters on a live view, on its own thread.
    unsafe {
        let settings = core.Settings()?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings
            .cast::<ICoreWebView2Settings3>()?
            .SetAreBrowserAcceleratorKeysEnabled(false)
    }
}

/// `None` for what the user or the page stopped, and for an answer from the server.
fn problem(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> Option<LoadProblem> {
    Some(match status {
        COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED => LoadProblem::Offline,
        COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED => LoadProblem::NotFound,
        COREWEBVIEW2_WEB_ERROR_STATUS_REDIRECT_FAILED => LoadProblem::Circles,
        COREWEBVIEW2_WEB_ERROR_STATUS_ERROR_HTTP_INVALID_SERVER_RESPONSE => LoadProblem::Nonsense,
        COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT
        | COREWEBVIEW2_WEB_ERROR_STATUS_SERVER_UNREACHABLE => LoadProblem::Refused,
        COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT | COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET => {
            LoadProblem::Interrupted
        }
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID => LoadProblem::Certificate,
        _ => return None,
    })
}

/// What the engine's own page gives as the reason. Without one it is a warning, such as the one
/// of SmartScreen, and must stay.
fn reason(page: &str) -> Option<LoadProblem> {
    let code = page.split_once("ERR_")?.1;
    let end = code.find(|it: char| !it.is_ascii_uppercase() && it != '_');
    let code = &code[..end.unwrap_or(code.len())];
    Some(match code {
        "INTERNET_DISCONNECTED" => LoadProblem::Offline,
        "NAME_NOT_RESOLVED" => LoadProblem::NotFound,
        "CONNECTION_REFUSED" | "CONNECTION_FAILED" | "ADDRESS_UNREACHABLE" => LoadProblem::Refused,
        "CONNECTION_RESET"
        | "CONNECTION_CLOSED"
        | "CONNECTION_TIMED_OUT"
        | "TIMED_OUT"
        | "NETWORK_CHANGED" => LoadProblem::Interrupted,
        "EMPTY_RESPONSE" | "INVALID_RESPONSE" => LoadProblem::Nonsense,
        "BLOCKED_BY_CLIENT" => LoadProblem::Blocked,
        _ => LoadProblem::Other,
    })
}

/// The host and port of an address.
fn authority(url: &str) -> &str {
    let rest = url.split_once("://").map_or("", |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host)
}

fn device(kind: COREWEBVIEW2_PERMISSION_KIND) -> Option<Device> {
    match kind {
        COREWEBVIEW2_PERMISSION_KIND_CAMERA => Some(Device::Camera),
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE => Some(Device::Microphone),
        COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION => Some(Device::Location),
        COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS => Some(Device::Notifications),
        COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ => Some(Device::Clipboard),
        _ => None,
    }
}

fn report_history(id: ViewId, core: &ICoreWebView2, events: &ViewEvents) {
    let events = events.clone();
    check::read_history(core, move |entries, at| {
        let _ = events.unbounded_send(EngineEvent::HistoryChanged { id, entries, at });
    });
}

/// Asks for the page's icon as a PNG that the engine has decoded and re-encoded.
fn request_icon(id: ViewId, core: &ICoreWebView2, events: ViewEvents) -> Result<()> {
    let core = core.cast::<ICoreWebView2_15>()?;
    // SAFETY: `read_string` passes a valid out pointer.
    if read_string(|out| unsafe { core.FaviconUri(out) })?.is_empty() {
        let _ = events.unbounded_send(EngineEvent::IconChanged(id, None));
        return Ok(());
    }
    let done = GetFaviconCompletedHandler::create(Box::new(move |result, stream| {
        result?;
        let icon = stream.map(|stream| read_icon(&stream)).transpose()?;
        let icon = icon.flatten();
        let _ = events.unbounded_send(EngineEvent::IconChanged(id, icon));
        Ok(())
    }));
    // SAFETY: The handler is reference counted and runs on this thread.
    unsafe { core.GetFavicon(COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, &done) }
}

/// Returns `None` for an empty or unreasonably large icon.
fn read_icon(stream: &IStream) -> Result<Option<Vec<u8>>> {
    const LIMIT: usize = 256 * 1024;
    let mut icon = Vec::new();
    let mut part = [0u8; 8192];
    loop {
        let mut read = 0;
        // SAFETY: The buffer is valid for its length, and `read` for writing.
        unsafe { stream.Read(part.as_mut_ptr().cast(), part.len() as u32, Some(&mut read)) }
            .ok()?;
        if read == 0 {
            return Ok((!icon.is_empty()).then_some(icon));
        }
        icon.extend_from_slice(&part[..read as usize]);
        if icon.len() > LIMIT {
            return Ok(None);
        }
    }
}

fn find_result(id: ViewId, find: &ICoreWebView2Find) -> Result<EngineEvent> {
    let (mut active, mut count) = (0, 0);
    // SAFETY: Both are valid out pointers.
    unsafe {
        find.ActiveMatchIndex(&mut active)?;
        find.MatchCount(&mut count)?;
    }
    // The engine reports -1 when no match is selected.
    let positive = |value: i32| u32::try_from(value).unwrap_or(0);
    Ok(EngineEvent::FindResult {
        id,
        active: positive(active),
        count: positive(count),
    })
}

/// Reads the address of every request and lets it continue. This is the least
/// work an ad blocker could do, so it shows the unavoidable cost.
fn probe_requests(core: &ICoreWebView2) -> Result<()> {
    let handler = WebResourceRequestedEventHandler::create(Box::new(|_, args| {
        if let Some(args) = args {
            // SAFETY: Live event arguments on the UI thread.
            let request = unsafe { args.Request() }?;
            // SAFETY: `read_string` passes a valid out pointer.
            let url = read_string(|out| unsafe { request.Uri(out) })?;
            std::hint::black_box(url);
        }
        Ok(())
    }));
    let mut token = 0;
    // SAFETY: The handler is reference counted and the strings are static.
    unsafe {
        core.cast::<ICoreWebView2_22>()?
            .AddWebResourceRequestedFilterWithRequestSourceKinds(
                windows::core::w!("*"),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )?;
        core.add_WebResourceRequested(&handler, &mut token)
    }
}

fn is_ctrl(args: &ICoreWebView2AcceleratorKeyPressedEventArgs) -> Result<bool> {
    let mut virtual_key = 0;
    // SAFETY: A valid out pointer and live arguments.
    unsafe { args.VirtualKey(&mut virtual_key) }?;
    Ok(virtual_key == u32::from(VK_CONTROL.0))
}

/// Returns the key combination for key-down events only.
fn pressed_chord(args: &ICoreWebView2AcceleratorKeyPressedEventArgs) -> Result<Option<KeyChord>> {
    let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
    let mut virtual_key = 0;
    // SAFETY: Both are valid out pointers and the arguments are live.
    unsafe {
        args.KeyEventKind(&mut kind)?;
        args.VirtualKey(&mut virtual_key)?;
    }
    let down = kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
        || kind == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN;
    // SAFETY: Reads this thread's keyboard state. The high bit means "held".
    let held = |key: u16| unsafe { GetKeyState(key.into()) } < 0;
    Ok(down.then(|| KeyChord {
        virtual_key,
        ctrl: held(VK_CONTROL.0),
        shift: held(VK_SHIFT.0),
        alt: held(VK_MENU.0),
    }))
}

fn close(controller: &ICoreWebView2Controller) {
    // SAFETY: A getter on a live controller.
    if let Ok(core) = unsafe { controller.CoreWebView2() } {
        check::forget(&core);
    }
    // SAFETY: The controller is live and no longer reachable from `Inner`.
    if let Err(error) = unsafe { controller.Close() } {
        tracing::warn!(%error, "closing a view failed");
    }
}

fn read_string(read: impl FnOnce(*mut PWSTR) -> Result<()>) -> Result<String> {
    let mut value = PWSTR::null();
    read(&mut value)?;
    Ok(take_pwstr(value))
}

fn read_bool(read: impl FnOnce(*mut BOOL) -> Result<()>) -> Result<bool> {
    let mut value = BOOL(0);
    read(&mut value)?;
    Ok(value.as_bool())
}

fn to_win32(rect: ViewRect) -> RECT {
    RECT {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}

/// A private profile takes the color scheme, says that it has it, and shows every page light.
/// Seen with WebView2 159. So each of its pages is told by itself.
fn color_private(core: &ICoreWebView2, dark: Option<bool>) {
    let value = match dark {
        None => "",
        Some(true) => "dark",
        Some(false) => "light",
    };
    let features = json!({ "features": [{ "name": "prefers-color-scheme", "value": value }] });
    check::devtools(core, "Emulation.setEmulatedMedia", features, |answer| {
        if answer.is_none() {
            tracing::warn!("a private page does not know whether it should be dark");
        }
    });
}

/// For logs. Never includes the address.
fn command_name(command: &ViewCommand) -> &'static str {
    match command {
        ViewCommand::Navigate(_) => "navigate",
        ViewCommand::SaveEverything(_) => "save everything",
        ViewCommand::Reload => "reload",
        ViewCommand::ReloadFresh => "reload fresh",
        ViewCommand::SavePage => "save page",
        ViewCommand::Stop => "stop",
        ViewCommand::Back => "back",
        ViewCommand::Forward => "forward",
        ViewCommand::SetMuted(_) => "set muted",
        ViewCommand::SetZoom(_) => "set zoom",
        ViewCommand::Print => "print",
        ViewCommand::OpenDevTools => "open devtools",
        ViewCommand::ShowDownloadWarnings { .. } => "show download warnings",
        ViewCommand::Find(_) => "find",
        ViewCommand::FindStep { .. } => "find step",
        ViewCommand::StopFind => "stop find",
        ViewCommand::SetRect(_) => "set rect",
        ViewCommand::SetVisible(_) => "set visible",
        ViewCommand::SetLowMemory(_) => "set low memory",
        ViewCommand::Suspend => "suspend",
        ViewCommand::Resume => "resume",
        ViewCommand::Focus => "focus",
        ViewCommand::HostMoved => "host moved",
        ViewCommand::CorrectPlace => "correct place",
        ViewCommand::TryClose => "try close",
        ViewCommand::Check => "check",
        ViewCommand::AskClick => "ask about the click",
        ViewCommand::FocusEnd { .. } => "focus an end",
        ViewCommand::PretendOffline(_) => "pretend to be offline",
        ViewCommand::WatchVideo => "watch video",
        ViewCommand::ReadColors => "read colors",
        ViewCommand::Again(_) => "show again",
        ViewCommand::AskAgain => "ask about the video",
        ViewCommand::ReadPage { .. } => "read page",
        ViewCommand::ReadWords => "read the selected words",
        ViewCommand::ReadLinks => "read links",
        ViewCommand::FindFilm => "find a film",
        ViewCommand::Fill(_) => "fill in a login",
        ViewCommand::Agent(..) => "ask for the agent",
        ViewCommand::Press(..) => "press for the agent",
        ViewCommand::AskCapture => "ask what is captured",
        ViewCommand::ReadScroll => "read scroll",
        ViewCommand::RestoreScroll(..) => "restore scroll",
        ViewCommand::ResetHistory => "reset history",
        ViewCommand::Fail(_) => "fail",
        ViewCommand::AskLeave => "ask leave",
        ViewCommand::AnswerLeave(_) => "answer leave",
        ViewCommand::PressKey(_) => "press key",
        ViewCommand::InsertText(_) => "insert text",
        ViewCommand::ClickAt { .. } => "click",
    }
}

/// Ends the way to another program before the engine looks for one, and says what was wanted.
/// If there is no such program, the engine would ask the user to choose one.
fn program_wanted(
    id: ViewId,
    core: Option<&ICoreWebView2>,
    args: &ICoreWebView2NavigationStartingEventArgs,
) -> Result<Option<EngineEvent>> {
    // SAFETY: `read_string` passes a valid out pointer.
    let url = read_string(|out| unsafe { args.Uri(out) })?;
    if !programs::leads_out(&url) {
        return Ok(None);
    }
    // SAFETY: A plain setter on live event arguments, and valid out pointers.
    let (origin, by_user) = unsafe {
        args.SetCancel(true)?;
        let origin = core.map(|core| read_string(|out| core.Source(out)));
        (
            origin.transpose()?,
            read_bool(|out| args.IsUserInitiated(out))?,
        )
    };
    Ok(Some(EngineEvent::ProgramWanted {
        id,
        url,
        origin: origin.unwrap_or_default(),
        by_user,
    }))
}
