//! The main window: tabs, toolbar, and the area the page covers.
//!
//! This file holds state and behaviour. `views` draws it, `popup` runs the popup
//! window, and `geometry` decides where the page goes.

mod blocking;
mod closing;
pub(crate) mod company;
mod control;
mod films;
mod focus;
mod geometry;
pub(crate) mod graphics;
pub(crate) mod guide;
pub(crate) mod leftovers;
mod library;
mod light;
mod links;
mod logins;
mod markdown;
mod moving;
mod new_tab;
pub(crate) mod news;
mod path;
mod pc;
mod permissions;
mod popup;
mod settings;
mod side;
mod sleep;
pub mod steer;
mod strip;
mod tab_search;
mod tasks;
mod transfers;
mod trouble;
mod updates;
mod views;
mod zoom;

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use engine::{
    EngineCommand, EngineEvent, HostWindow, LoadProblem, MenuChoice, PopupId, ViewCommand, ViewId,
};
use futures::channel::mpsc::UnboundedSender;
use gpui::{
    AnyWindowHandle, App, Bounds, Context, Entity, FocusHandle, Focusable, Image, ImageFormat,
    Pixels, Point, ScrollHandle, SharedString, Subscription, Task, Window, prelude::*,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use storage::{Page as Visit, Saved, Sites, Span, Store, is_check};
use tabs::{Ask, Draft, Effect, NewTab, Page, Session, Tab, TabId, Tabs};

use self::markdown::Wanted;
use crate::glow::Glow;
use crate::{
    Action, BlockerFiles, address,
    bookmark_file::is_web,
    commands::{Command, command},
    downloads::{Downloads, is_helper},
    motion,
    popup::{Choice, Chosen, PopupList, Shown, TabAction},
    scrolling::Smooth,
    security,
    site_icon::SiteIcon,
    speeds::{Pace, Speeds},
    text_input::{Edited, MenuWanted, TextInput},
    theme, until_free,
};
use blocking::Blocker;
use closing::{Closing, Leaving};
use company::Company;
use geometry::Layout;
use library::{Library, Screen};
use pc::Pc;
use permissions::Permissions;
use popup::{Anchor, PopupWindow};
use settings::Choices;
use sleep::{Depth, Schedule, SleepChoices};
use tasks::Tasks;

pub use control::{Control, DownloadControl, LoginStep, MovingStep, UpdateStep};
pub use logins::LoginPlace;
pub use pc::Limit;
pub use permissions::Answer;
pub(crate) use settings::Setting;
pub(crate) use sleep::Timer;
pub use sleep::{BrowserEvent, Pulse, TestTimes};
pub(crate) use transfers::DownloadAction;

const LAYOUT_SETTING: &str = "tab-layout";

/// Crashes in a row after which dash asks before restoring the session.
const CRASH_LIMIT: u32 = 2;

const ZOOM_STEPS: [f64; 17] = [
    0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1., 1.1, 1.25, 1.5, 1.75, 2., 2.5, 3., 4., 5.,
];

/// What the window needs from the app.
pub struct Startup {
    pub actions: UnboundedSender<Action>,
    pub store: Store,
    pub saved: Saved,
    /// A window that leaves nothing behind. `store` must be `Store::nothing()`.
    pub private: bool,
    /// Tabs are numbered from here on. No two windows may share a number.
    pub first_id: u64,
    /// Opened after the saved tabs. The first one is selected.
    pub urls: Vec<String>,
    /// Windows is set to show few animations.
    pub reduced_motion: bool,
    /// Where Windows keeps downloads.
    pub downloads_folder: std::path::PathBuf,
    pub blocker: BlockerFiles,
    /// `None` never looks for a new version.
    pub updates: Option<crate::UpdatePlace>,
    /// Where to look for other browsers. `None` finds none.
    pub browsers: Option<movein::Places>,
    /// For the notes about unfinished downloads.
    pub notes: std::path::PathBuf,
    /// A folder for things that are deleted right after their use.
    pub scratch: std::path::PathBuf,
    pub logins: LoginPlace,
    pub test_times: TestTimes,
    /// The memory of this PC, in MB.
    pub ram_mb: u32,
}

/// What dash knows about a page that currently exists.
struct Live {
    icon: Option<SiteIcon>,
    loading: bool,
    /// Address of the content on screen. Empty before the first content arrives
    /// and on error pages.
    arrived: String,
    playing: bool,
    fullscreen: bool,
    zoom: f64,
    /// Opened by another page, and perhaps still linked to it.
    popup: bool,
    /// Why there is no page. dash shows a page of its own then.
    problem: Option<LoadProblem>,
    /// The host and port whose certificate was not valid.
    untrusted: String,
    /// The video that it plays, if that can be saved.
    film: Option<engine::FilmSource>,
}

/// What an unloaded page looked like.
#[derive(Clone)]
struct Resting {
    icon: Option<SiteIcon>,
}

impl Default for Live {
    fn default() -> Self {
        Self {
            icon: None,
            loading: true,
            arrived: String::new(),
            playing: false,
            fullscreen: false,
            zoom: 1.,
            popup: false,
            problem: None,
            untrusted: String::new(),
            film: None,
        }
    }
}

/// The bar that asks the user something.
enum Notice {
    PopupBlocked(String),
    /// Restoring may be what makes dash crash. Until the user answers, the saved
    /// session on disk is left alone.
    RestoreAfterCrashes(Session),
    /// The saved data was damaged.
    Mishap(storage::Mishap),
    /// What draws pages failed several times.
    Graphics,
    /// Before the user's own "Sleep now".
    Sleep(TabId, Ask),
    /// Another version of dash.
    Update(updates::About),
    /// A page wants another program to open this.
    Program {
        tab: TabId,
        url: String,
        question: String,
    },
}

/// A closed tab on its way out.
struct Ghost {
    label: SharedString,
    place: Bounds<Pixels>,
    since: Instant,
}

#[derive(Default)]
struct FindResult {
    active: u32,
    count: u32,
}

pub struct BrowserWindow {
    host: HostWindow,
    handle: AnyWindowHandle,
    actions: UnboundedSender<Action>,
    store: Store,
    private: bool,
    /// Every choice that is saved, by name.
    settings: HashMap<String, String>,
    reduced_motion: bool,
    /// The dots of loading tabs will be drawn again soon.
    pulses: bool,
    /// What Windows said last about animations.
    windows_is_still: bool,
    /// For tests.
    motion_seen: Vec<Duration>,
    /// The theme that the frame of the window was colored for.
    framed: Option<&'static theme::Theme>,
    choices: Choices,
    tasks: Tasks,

    tabs: Tabs,
    live: HashMap<TabId, Live>,
    resting: HashMap<TabId, Resting>,
    closing: HashMap<TabId, Closing>,
    leaving: Leaving,
    /// Counts attempts to close the window, so that old timers do nothing.
    round: u32,
    sleep: SleepChoices,
    schedule: Schedule,
    /// How deeply each tab slept when listeners were last told.
    depths: HashMap<TabId, Depth>,
    permissions: Permissions,
    blocker: Blocker,
    /// Hosts whose certificate the engine warned about.
    warned_hosts: HashSet<String>,
    /// Those for which the user asked to see the engine's own warning.
    warning_wanted: HashSet<String>,
    /// New tabs that wait to hear which mouse button was used.
    waiting_tabs: Vec<NewTab>,
    saved_session: Session,

    library: Library,
    /// The address that each tab last added to the history. Loading it again, or
    /// waking the tab, is not another visit.
    visited: HashMap<TabId, String>,
    /// When that was, and whether the page then went on by itself.
    visit_times: HashMap<TabId, (Instant, bool)>,
    /// What a new tab offers.
    sites: Sites,
    /// By host.
    site_icons: HashMap<String, SiteIcon>,
    /// Those of tabs that have not been loaded since dash started, by site. `None` is
    /// one that was asked for.
    tab_icons: HashMap<String, Option<SiteIcon>>,
    /// The same for the lines of the history and the bookmarks.
    line_icons: HashMap<String, Option<SiteIcon>>,
    /// "Cancel" in the question before closing.
    stay: FocusHandle,
    /// History that matched what was typed last.
    found: Vec<Visit>,
    suggesting: Option<Task<()>>,
    downloads: Downloads,
    leftovers: leftovers::Leftovers,
    speeds: Speeds,
    /// Whether the companion was told that the files come quickly.
    is_quick: bool,
    /// The engine's list of downloads should go once none is running.
    clear_downloads_later: bool,

    company: Company,
    /// `None` while it is turned off.
    glow: Option<Glow>,
    /// The next blend, or the next look at the video.
    glow_timer: Option<Task<()>>,
    started: Instant,
    /// Tests cannot give dash the focus or take it, so they can say what it has.
    test_focus: Option<bool>,

    /// As the user wants it, and as there is room for.
    chosen_layout: Layout,
    side: side::Side,
    /// How wide the sidebar is in this window, as it is now.
    side_width: Pixels,
    layout: Layout,
    tab_scroll: ScrollHandle,
    tab_smooth: Smooth,
    /// The same for the tabs along the top.
    strip_smooth: Smooth,
    /// What was typed on the page of a new tab, in its address bar and its search box, while
    /// another tab is selected.
    follow: RefCell<strip::Follow>,
    /// The tab under the pointer, whose whole name appears soon.
    named_tab: Option<TabId>,
    /// Which tabs were asleep when the pointer came to the sidebar, while it is there.
    rows: strip::Rows,
    name_timer: Option<Task<()>>,
    address: Entity<TextInput>,
    find_input: Entity<TextInput>,
    /// The page is asked for its selected words. This was in the field before.
    find_asks: Option<(TabId, String)>,
    find_selected: bool,
    /// The steps that the companion holds. Nowhere else.
    guide: Option<guide::Guide>,
    guide_explained: bool,
    tab_search: tab_search::TabSearch,
    /// The large box on the page of a new tab.
    search: Entity<TextInput>,
    find: Option<FindResult>,
    /// A search was sent and not answered yet.
    find_waiting: Option<Instant>,
    /// The user has typed into the address bar since it last showed the page.
    address_typed: bool,
    notice: Option<Notice>,
    /// Their pages may not ask for another program again by themselves: the user said no.
    no_programs: HashSet<TabId>,

    popup: PopupWindow,
    popup_list: Entity<PopupList>,

    /// Focused when neither the address bar nor another control is.
    resting_focus: FocusHandle,
    /// Stands for the page, after dash's own controls.
    page_stop: FocusHandle,
    /// Windows waits for this window, to shut down for example.
    session_ends: bool,
    reveal: settings::Reveal,
    pc: Pc,
    tab_list: FocusHandle,
    /// The tab that the arrow keys have reached.
    tab_cursor: Option<TabId>,
    /// Where that tab is drawn, for its menu.
    tab_place: Rc<Cell<Option<Point<Pixels>>>>,
    /// Where each tab was drawn last, and its name.
    tab_places: motion::Places,
    tab_names: RefCell<HashMap<u64, SharedString>>,
    /// Tabs that have just closed.
    ghosts: Vec<Ghost>,
    /// Counts the times that a page of dash itself came up.
    page_turn: u64,
    graphics: graphics::Graphics,
    updates: updates::Updates,
    steer: steer::Steer,
    /// The way to a site, while the user looks into it.
    path: Option<path::Path>,
    logins: logins::Logins,
    moving: moving::Moving,
    reading: Option<markdown::Reading>,
    /// What a page links to.
    links: Option<links::Links>,
    film: Option<films::Panel>,
    page_has_focus: bool,
    /// What had the keyboard when it was no longer there.
    focus_missing: Option<FocusHandle>,
    zooms: zoom::Zooms,
    /// The user pressed F11. A page can also ask for fullscreen by itself.
    fullscreen_chosen: bool,
    fullscreen_applied: bool,
    _subscriptions: Vec<Subscription>,
}

/// Whether a page from the web is loaded as soon as the window is there. With only a new tab
/// the engine stays off, as `PRIVACY.md` promises. If unsure, no.
pub fn opens_a_page(saved: &Saved, urls: &[String]) -> bool {
    if !urls.is_empty() {
        return true;
    }
    let starts_new = saved.settings.get(settings::START).map(String::as_str) == Some("new-tab");
    let session = &saved.session;
    let first = session.tabs.get(session.active);
    !starts_new && saved.crashes < CRASH_LIMIT && first.is_some_and(|tab| is_web(&tab.url))
}

impl BrowserWindow {
    /// Its native window.
    pub fn host(&self) -> HostWindow {
        self.host
    }

    pub fn new(startup: Startup, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Startup {
            actions,
            store,
            saved,
            private,
            first_id,
            urls,
            reduced_motion,
            downloads_folder,
            notes,
            blocker,
            updates: update_place,
            browsers,
            scratch,
            logins,
            test_times,
            ram_mb,
        } = startup;
        let address = cx.new(|cx| TextInput::new("Search or enter address", cx).takes_all());
        let find_input = cx.new(|cx| TextInput::new("Find in page", cx));
        let tab_field = cx.new(|cx| TextInput::new("Find a tab", cx));
        let search = cx.new(|cx| TextInput::new("Search the web", cx));
        let popup_list = cx.new(|_| PopupList::default());
        let tab_scroll = ScrollHandle::new();
        let library = Library::new(cx);
        let this = cx.entity();
        let choices = Choices::new(
            |name| saved.settings.get(name).cloned(),
            downloads_folder,
            cx,
        );
        let company = Company::new(&saved.settings, private, cx);
        let mut subscriptions = vec![
            cx.subscribe_in(
                &this,
                window,
                |this, _, event: &BrowserEvent, window, cx| {
                    this.tell_companion(event, window, cx);
                },
            ),
            cx.subscribe_in(&address, window, |this, _, _: &Edited, window, cx| {
                this.address_edited(window, cx);
            }),
            // However the focus goes, what was typed goes with it, except in a new tab. While another app is in
            // front, the bar still has the focus of this window.
            cx.on_blur(&address.focus_handle(cx), window, |this, window, cx| {
                if !this.address_focused(window, cx) && !this.is_new_tab() {
                    this.show_page_address(window, cx);
                    cx.notify();
                }
            }),
            cx.subscribe_in(
                &choices.own_accent,
                window,
                |this, _, _: &Edited, window, cx| {
                    this.accent_edited(window, cx);
                },
            ),
            cx.subscribe_in(&company.name, window, |this, _, _: &Edited, window, cx| {
                this.companion_named(window, cx);
            }),
            cx.subscribe_in(&search, window, |this, _, _: &Edited, window, cx| {
                this.search_edited(window, cx);
            }),
            cx.subscribe(&library.search, |this, _, _: &Edited, cx| {
                this.library_edited(cx);
            }),
            cx.subscribe(&popup_list, |_, _, shown: &Shown, cx| {
                cx.emit(BrowserEvent::Suggested {
                    found: shown.found,
                    shown: shown.shown,
                });
            }),
            cx.subscribe_in(&tab_field, window, |this, _, _: &Edited, window, cx| {
                this.show_found_tabs(false, window, cx);
            }),
            cx.on_blur(&tab_field.focus_handle(cx), window, |this, window, cx| {
                this.end_tab_search(window, cx);
            }),
            cx.subscribe_in(&find_input, window, |this, _, _: &Edited, _, cx| {
                this.find_edited(cx);
            }),
            cx.subscribe_in(
                &popup_list,
                window,
                |this, _, chosen: &Chosen, window, cx| {
                    this.popup.clicked = true;
                    this.choose(chosen.0.clone(), window, cx);
                    this.popup.clicked = false;
                },
            ),
            cx.observe_window_bounds(window, |this, window, cx| this.place_page(window, cx)),
            cx.observe_window_appearance(window, |this, window, cx| {
                this.color_frame(window);
                cx.notify();
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                this.activation_changed(window, cx);
            }),
        ];
        let fields = [
            &address,
            &search,
            &find_input,
            &tab_field,
            &library.search,
            &library.title,
            &library.url,
            &company.name,
            &choices.own_accent,
            &choices.own_engine,
        ];
        let menus = fields.map(|field| {
            cx.subscribe_in(
                field,
                window,
                |this, field, wanted: &MenuWanted, window, cx| {
                    this.show_field_menu(field, wanted.0, window, cx);
                },
            )
        });
        subscriptions.extend(menus);
        let handle = Window::window_handle(window);
        if private {
            theme::mark_private(handle);
        }
        let unfinished =
            |file: &&storage::Download| file.state == storage::DownloadState::Unfinished;
        let unfinished = saved.downloads.iter().filter(unfinished);
        // Of these, only those that dash itself was getting can go on.
        let goes_on = |file: &&storage::Download| match file.state {
            storage::DownloadState::Unfinished => saved.fetches.contains_key(&file.id),
            state => state == storage::DownloadState::Waiting,
        };
        let goes_on = saved.downloads.iter().filter(goes_on);
        let goes_on: Vec<_> = goes_on.map(|file| file.id).collect();
        let unfinished: Vec<_> = unfinished
            .map(|file| {
                (
                    file.id,
                    file.path.clone(),
                    saved.parts.get(&file.id).copied(),
                )
            })
            .collect();
        let chosen_layout =
            Layout::from_setting(saved.settings.get(LAYOUT_SETTING).map(String::as_str));
        let side = |name: &str| saved.settings.get(name).map(String::as_str);
        let side = side::Side::new(side(side::WIDTH_SETTING), side(side::SLIM_SETTING));
        let width = window.viewport_size().width;
        let zooms = saved.settings.get(zoom::ZOOMS);
        let zooms = zooms.map_or_else(Default::default, |text| zoom::Zooms::read(text));
        let mut this = Self {
            host: native_handle(window).unwrap_or(HostWindow(0)),
            handle,
            actions,
            store,
            private,
            settings: saved.settings.clone(),
            reduced_motion,
            pulses: false,
            windows_is_still: reduced_motion,
            choices,
            framed: None,
            motion_seen: Vec::new(),
            tasks: Tasks::default(),
            tabs: Tabs::numbered_from(first_id),
            live: HashMap::new(),
            resting: HashMap::new(),
            closing: HashMap::new(),
            leaving: Leaving::default(),
            round: 0,
            sleep: SleepChoices::new(&saved.settings, test_times),
            pc: Pc::new(&saved.settings, ram_mb),
            schedule: Schedule::default(),
            depths: HashMap::new(),
            permissions: Permissions::new(saved.permissions),
            blocker: Blocker::new(blocker, |name| saved.settings.get(name).cloned()),
            warned_hosts: HashSet::new(),
            warning_wanted: HashSet::new(),
            waiting_tabs: Vec::new(),
            saved_session: saved.session.clone(),
            library,
            visited: HashMap::new(),
            visit_times: HashMap::new(),
            sites: Sites::default(),
            site_icons: HashMap::new(),
            tab_icons: HashMap::new(),
            found: Vec::new(),
            suggesting: None,
            downloads: Downloads::new(
                saved.downloads,
                saved
                    .settings
                    .get(transfers::LIMIT_SETTING)
                    .map(String::as_str),
                first_id - 1,
            ),
            leftovers: Default::default(),
            speeds: Speeds::new(notes.clone(), saved.speeds),
            is_quick: false,
            clear_downloads_later: false,
            company,
            glow: (saved.settings.get(light::GLOW_SETTING).map(String::as_str) != Some("off"))
                .then(Glow::new),
            glow_timer: None,
            started: Instant::now(),
            test_focus: None,
            chosen_layout,
            layout: chosen_layout.fitting(width, &side),
            side_width: side.width_in(width),
            side,
            tab_smooth: Smooth::over(tab_scroll.clone()),
            strip_smooth: Smooth::along(tab_scroll.clone()),
            tab_scroll,
            follow: RefCell::default(),
            named_tab: None,
            rows: strip::Rows::default(),
            name_timer: None,
            address,
            find_input,
            find_asks: None,
            find_selected: false,
            guide: None,
            guide_explained: false,
            tab_search: tab_search::TabSearch {
                field: tab_field,
                open: false,
            },
            search,
            find: None,
            find_waiting: None,
            address_typed: false,
            notice: None,
            no_programs: HashSet::new(),
            popup: PopupWindow::default(),
            popup_list,
            resting_focus: cx.focus_handle(),
            session_ends: false,
            reveal: settings::Reveal::default(),
            stay: cx.focus_handle(),
            line_icons: HashMap::new(),
            page_stop: cx.focus_handle().tab_index(0).tab_stop(true),
            tab_list: cx.focus_handle().tab_index(0).tab_stop(true),
            tab_cursor: None,
            tab_place: Rc::default(),
            tab_places: motion::Places::default(),
            tab_names: RefCell::default(),
            ghosts: Vec::new(),
            page_turn: 0,
            graphics: graphics::Graphics::new(&saved.settings),
            updates: updates::Updates::new(update_place.as_ref(), &saved.settings),
            steer: steer::Steer::new(&saved.settings),
            path: None,
            logins: logins::Logins::new(logins, &saved.settings),
            moving: moving::Moving::new(browsers.filter(|_| !private), scratch),
            reading: None,
            links: None,
            film: None,
            page_has_focus: false,
            focus_missing: None,
            zooms,
            fullscreen_chosen: false,
            fullscreen_applied: false,
            _subscriptions: subscriptions,
        };
        window.focus(&this.resting_focus, cx);
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            view.update(cx, |this, cx| this.may_leave(window, cx))
                .unwrap_or(true)
        });

        let setting = |name| Pace::from_setting(this.settings.get(name));
        let (day, night) = (
            setting(transfers::PACE_SETTING),
            setting(transfers::NIGHT_SETTING),
        );
        (this.speeds.day, this.speeds.night) = (day.unwrap_or_default(), night);
        this.start_choices();
        this.look_for_folder(true, window, cx);
        for (id, fetch) in saved.fetches {
            if let Some(item) = this.downloads.get_mut(id) {
                item.fetch = Some(fetch);
            }
        }
        if !private {
            this.count_parts(window, cx);
            this.tidy_notes(notes, cx);
        }
        this.settle_downloads(unfinished, window, cx);
        this.color_frame(window);
        let mut session = saved.session;
        // After a crash the tabs are the user's only way back to them.
        let again = this.starts_again() || update_place.is_some_and(|it| it.is_first);
        if this.choices.new_tab && !again && saved.crashes == 0 && saved.mishap.is_none() {
            session.keep_pinned();
        }
        if saved.crashes >= CRASH_LIMIT && !session.tabs.is_empty() {
            this.notice = Some(Notice::RestoreAfterCrashes(std::mem::take(&mut session)));
        }
        if let Some(mishap) = saved.mishap {
            this.notice = Some(Notice::Mishap(mishap));
            // The safe copy can be older than the end of the first steps, and whoever had data
            // to lose has seen them.
            this.end_welcome();
        }
        this.open_first_tabs(session, urls, window, cx);
        this.know_screens();
        this.name_engine(cx);
        // Settings may be the first page, in the section that was open last time.
        this.show_companion_name(window, cx);
        if this.screen() == Some(Screen::Settings) {
            this.show_section(this.choices.section, window, cx);
        }
        if this.screen().is_some() {
            this.refresh_screen(cx);
        }
        // The user can type at once, also in a private window that was just opened.
        if this.screen().is_some() || this.is_new_tab() {
            this.focus_tab(window, cx);
        }
        this.give_back_draft(window, cx);
        if saved.crashes < CRASH_LIMIT {
            this.downloads.go_on(&goes_on);
            let commands = this.downloads.fill();
            this.command_downloads(commands);
        }
        this.begin_updates();
        this.load_bookmarks(window, cx);
        this.load_sites(cx);
        this.start_blocking();
        this
    }

    fn open_first_tabs(
        &mut self,
        session: Session,
        urls: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut urls = urls.into_iter();
        let mut background = false;
        let effects = if session.tabs.is_empty() {
            // The first address uses the blank tab that is already there.
            urls.next().map_or_else(Vec::new, |url| {
                background = true;
                self.tabs.navigate(url)
            })
        } else {
            self.restore_tabs(session)
        };
        self.apply(effects, window, cx);
        self.show_active_url(window, cx);
        for url in urls {
            self.open_tab(url, background, window, cx);
            background = true;
        }
    }

    /// Opening tabs from last time is not a visit.
    fn restore_tabs(&mut self, session: Session) -> Vec<Effect> {
        let effects = self.tabs.restore(session);
        for tab in self.tabs.list() {
            self.visited
                .entry(tab.id)
                .or_insert_with(|| tab.url.clone());
        }
        effects
    }

    /// Notes a page in the history: only its address and title, and only pages
    /// from the web.
    fn note_visit(&mut self, id: TabId) {
        /// Longer addresses hold data rather than a place.
        const LONGEST: usize = 2048;
        let Some(tab) = self.tabs.get(id) else { return };
        let known = self.visited.get(&id) == Some(&tab.url);
        if !known && is_web(&tab.url) && tab.url.len() <= LONGEST && !is_check(&tab.title) {
            let before = self.visited.insert(id, tab.url.clone());
            if let Some((_, true)) = self.visit_times.insert(id, (Instant::now(), false))
                && let Some(before) = before
            {
                self.store.drop_visit(before);
            }
            self.store.add_visit(tab.url.clone(), tab.title.clone());
        }
    }

    /// Another page comes. If this one was there only for a moment, the history keeps the
    /// other one, once it is there: it may also be a file or fail to load.
    fn page_goes_on(&mut self, id: TabId, by_itself: bool) {
        const MOMENT: Duration = Duration::from_secs(5);
        if let Some((since, passing)) = self.visit_times.get_mut(&id) {
            *passing = by_itself && since.elapsed() < MOMENT;
        }
    }

    /// The title says more about a visit than the address did.
    fn title_arrived(&mut self, id: TabId, title: String) {
        let Some(tab) = self.tabs.get(id) else { return };
        let (url, was_check) = (tab.url.clone(), is_check(&tab.title));
        let known = self.visited.get(&id) == Some(&url);
        self.tabs.set_title(id, title.clone());
        if known && is_check(&title) {
            self.visited.remove(&id);
            self.visit_times.remove(&id);
            self.store.drop_visit(url);
        } else if known && !title.is_empty() {
            self.store.set_title(url, title);
        } else if was_check && self.live.get(&id).is_some_and(|live| !live.loading) {
            self.note_visit(id);
        }
    }

    // Engine

    pub fn handle_event(
        &mut self,
        event: EngineEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            EngineEvent::EngineFailed(error) => {
                tracing::error!(%error, "the page engine is not running");
                self.engine_failed(window, cx);
            }
            EngineEvent::CreateFailed(id, error) => {
                tracing::error!(view = id.0, %error, "a page view was not created");
                self.page_crashed(TabId(id.0), window, cx);
            }
            EngineEvent::GraphicsFailed => self.graphics_failed(window, cx),
            EngineEvent::PageCrashed(id) => self.page_crashed(TabId(id.0), window, cx),
            EngineEvent::Created(_) => {}
            EngineEvent::SuspendFinished { id, ok } => {
                self.suspend_finished(TabId(id.0), ok, window, cx);
            }
            EngineEvent::LeaveAnswered(id, asks) => {
                self.leave_answered(TabId(id.0), asks, window, cx);
            }
            EngineEvent::Checked(id, check) => {
                self.held(TabId(id.0), check, window, cx);
                self.checked(TabId(id.0), check, window, cx);
            }
            EngineEvent::MemoryMeasured {
                pages,
                parts,
                devtools,
                card,
            } => {
                self.graphics.card = card;
                self.memory_measured(pages, parts, devtools, window, cx);
            }
            EngineEvent::DataCleared(data, ok) => self.data_deleted(data, ok, cx),
            EngineEvent::ClickWas { id, aside } => {
                self.open_waiting(Some(TabId(id.0)), aside, window, cx);
            }
            // Only in the window of an agent.
            EngineEvent::AgentSays(..)
            | EngineEvent::Held { .. }
            | EngineEvent::HeldBack(..)
            | EngineEvent::LocalRefused(..)
            | EngineEvent::LeadsInside { .. } => {}
            EngineEvent::BlockingChanged(state) => self.blocking_changed(state, cx),
            EngineEvent::PreferencesRefused(what) => self.preferences_refused(what, cx),
            EngineEvent::DownloadsEnded(host) if host == self.host => {
                self.downloads_ended(window, cx);
            }
            EngineEvent::DownloadsEnded(_) => {}
            EngineEvent::CaptureStarted(id, uses) => self.capture_started(TabId(id.0), uses, cx),
            EngineEvent::CaptureSeen(id, uses) => self.capture_seen(TabId(id.0), uses, cx),
            EngineEvent::DownloadStarted {
                id,
                view,
                url,
                path,
                writer,
            } => self.download_started(id, view, (url, path, writer), window, cx),
            EngineEvent::DownloadChanged {
                id,
                state,
                received,
                total,
            } => {
                self.download_progress(id, state, received, total, window, cx);
                // This happens often, and usually nothing on screen shows it.
                return;
            }
            EngineEvent::DownloadPulse(id) => {
                self.download_pulse(id);
                return;
            }
            EngineEvent::DownloadFaster(id, status) => {
                self.download_faster(id, status, window, cx);
                return;
            }
            EngineEvent::DownloadNotFaster(id, why) => {
                self.download_not_faster(id, why, window, cx);
            }
            EngineEvent::DownloadNamed(id, path) => self.downloads.named(id, path),
            EngineEvent::PermissionRequested {
                id,
                permission,
                origin,
                device,
            } => self.permission_requested(TabId(id.0), permission, origin, device, window, cx),
            EngineEvent::PermissionFound {
                origin,
                device,
                allowed,
            } => self.permission_found(origin, device, allowed),
            EngineEvent::WordsRead(id, words) => self.find_words(TabId(id.0), words, window, cx),
            EngineEvent::PageRead { id, selected, tree } => {
                self.page_read(TabId(id.0), selected, tree, window, cx);
            }
            EngineEvent::FilmFound(id, found) => self.film_found(id, found, cx),
            EngineEvent::FilmRead(id, found) => self.film_read(id, found, window, cx),
            EngineEvent::FilmPulse(_, id) => {
                self.send(Action::Engine(EngineCommand::LookAfterFilm(id)));
                return;
            }
            EngineEvent::FilmRefused(id) => self.film_refused(id),
            EngineEvent::LinksRead(id, links) => self.links_read(TabId(id.0), links, cx),
            EngineEvent::DownloadPlaced(number, place) => {
                self.send(Action::Engine(EngineCommand::PlaceDownload(number, place)));
                return;
            }
            EngineEvent::SaveChosen(number, chosen) => {
                self.send(Action::Engine(EngineCommand::FinishSave(number, chosen)));
                return;
            }
            EngineEvent::LoginFilled(id, filled) => {
                self.login_filled(TabId(id.0), filled, window, cx);
            }
            EngineEvent::ScrollRead { id, url, scroll } => {
                self.tabs.set_scroll(TabId(id.0), &url, scroll);
                self.save_session();
                if self.tabs.active().id == TabId(id.0) {
                    self.leave(window, cx);
                }
                // It comes every two seconds, and nothing of it can be seen.
                return;
            }
            EngineEvent::VideoBegan(id) => {
                if self.tabs.active().id == TabId(id.0) {
                    self.find_film(TabId(id.0));
                }
            }
            EngineEvent::AgainDone(id, what, trouble) => {
                cx.emit(BrowserEvent::Again(format!(
                    "{} {what:?} {trouble:?}",
                    id.0
                )));
                self.steered(TabId(id.0), what, trouble, window, cx);
            }
            EngineEvent::AgainTold(id, told) => {
                cx.emit(BrowserEvent::Again(format!("{} {told:?}", id.0)));
                self.steered_later(TabId(id.0), told, window, cx);
            }
            EngineEvent::AgainStands(id, state) => {
                cx.emit(BrowserEvent::Again(format!("{} state {state}", id.0)));
            }
            EngineEvent::VideoChanged(id, plays) => {
                self.video_changed(TabId(id.0), plays, window, cx);
            }
            EngineEvent::ColorsRead(id, colors) => {
                self.colors_read(TabId(id.0), colors, window, cx);
            }
            EngineEvent::DomReady(id) => {
                if self.tabs.active().id == TabId(id.0) {
                    self.watch_video();
                }
                if let Some((x, y)) = self.tabs.take_scroll(TabId(id.0)) {
                    self.command_page(TabId(id.0), ViewCommand::RestoreScroll(x, y));
                }
            }
            EngineEvent::TitleChanged(id, title) => {
                self.title_arrived(TabId(id.0), title);
                self.tabs_changed(window, cx);
            }
            EngineEvent::UrlChanged(id, url) => {
                let id = TabId(id.0);
                // The bar has the focus, but nobody has typed in it.
                let untouched =
                    self.address.read(cx).text() == address::shown(&self.tabs.active().url);
                self.tabs.set_url(id, url);
                self.film_moved(id, cx);
                // The page has moved on by itself, without loading another one.
                if self.live.get(&id).is_some_and(|live| !live.loading) {
                    self.note_visit(id);
                }
                self.tabs_changed(window, cx);
                if self.tabs.active().id == id {
                    if !self.address_focused(window, cx) {
                        self.show_active_url(window, cx);
                    } else if untouched {
                        self.show_page_address(window, cx);
                        self.address
                            .update(cx, |input, cx| input.select_everything(window, cx));
                    }
                }
            }
            EngineEvent::LoadStarted(id, by_itself) => {
                self.page_goes_on(TabId(id.0), by_itself);
                self.update_live(id, |live| live.loading = true);
                self.tabs.set_loading(TabId(id.0), true);
            }
            EngineEvent::ContentArrived(id, url) => {
                if !url.is_empty() {
                    self.problem_over(TabId(id.0));
                    self.zoom_as_known(TabId(id.0), &url, cx);
                }
                self.update_live(id, |live| {
                    live.arrived = url;
                    live.film = None;
                });
                self.permissions.new_document(TabId(id.0));
                self.program_page_gone(TabId(id.0), window, cx);
                self.video_changed(TabId(id.0), false, window, cx);
                self.steered_page_goes(TabId(id.0), window, cx);
                let effects = self.tabs.content_arrived(TabId(id.0));
                self.apply(effects, window, cx);
            }
            EngineEvent::LoadFinished { id, .. } if is_helper(id) => {
                self.downloads.helper_loaded(id, self.started.elapsed());
                self.film_page_ready(id);
            }
            EngineEvent::LoadFinished { id, ok, problem } => {
                let tab = TabId(id.0);
                if ok {
                    self.note_visit(tab);
                    self.problem_over(tab);
                } else {
                    self.load_failed(tab, problem, window, cx);
                    self.page_goes_on(tab, false);
                }
                self.update_live(id, |live| live.loading = false);
                self.tabs.load_finished(tab);
                // Without a link back, its opener may be unloaded.
                if self.live.get(&tab).is_some_and(|live| live.popup) {
                    self.command_page(tab, ViewCommand::Check);
                }
                self.tabs_changed(window, cx);
            }
            EngineEvent::HistoryChanged { id, entries, at } => {
                self.tabs.set_history(TabId(id.0), entries, at);
                self.tabs_changed(window, cx);
            }
            EngineEvent::IconChanged(id, icon) => {
                let Some(png) = icon else {
                    self.update_live(id, |live| live.icon = None);
                    cx.notify();
                    return;
                };
                if !self.private
                    && let Some(tab) = self.tabs.get(TabId(id.0))
                {
                    self.store.save_icon(tab.url.clone(), png.clone());
                }
                let renderer = cx.svg_renderer();
                let look = cx.background_spawn(async move {
                    let image = Arc::new(Image::from_bytes(ImageFormat::Png, png));
                    let pixels = image.to_image_data(renderer).ok()?;
                    Some(SiteIcon::new(image, pixels.as_bytes(0)?))
                });
                let main = self.handle;
                cx.spawn(async move |this, cx| {
                    let icon = look.await;
                    until_free(main, cx).await;
                    let _ = this.update(cx, |this, cx| {
                        this.update_live(id, |live| live.icon = icon);
                        cx.notify();
                    });
                })
                .detach();
            }
            EngineEvent::AudioChanged { id, playing } => {
                let tab = TabId(id.0);
                self.update_live(id, |live| live.playing = playing);
                self.tabs.set_playing(tab, playing);
                self.update_companion(window, cx);
                cx.emit(if playing {
                    BrowserEvent::AudioStarted(tab)
                } else {
                    BrowserEvent::AudioStopped(tab)
                });
            }
            EngineEvent::ZoomChanged(id, zoom) => self.page_zoomed(TabId(id.0), zoom, cx),
            EngineEvent::FullscreenChanged { id, fullscreen } => {
                self.update_live(id, |live| live.fullscreen = fullscreen);
                self.place_page(window, cx);
            }
            EngineEvent::PopupRequested {
                opener,
                popup: PopupId(popup),
                url,
                background,
            } => {
                let new = NewTab {
                    url,
                    background,
                    opener: Some(TabId(opener.0)),
                    popup: Some(popup),
                };
                if background {
                    self.open_new(new, window, cx);
                } else {
                    self.ask_which_button(new, window, cx);
                }
            }
            EngineEvent::PopupBlocked { opener, url } => {
                if self.tabs.active().id == TabId(opener.0)
                    && self.notice.is_none()
                    && engine::may_open(&url)
                {
                    self.notice = Some(Notice::PopupBlocked(url));
                    self.place_page(window, cx);
                }
            }
            EngineEvent::ProgramWanted {
                id,
                url,
                origin,
                by_user,
            } => self.program_wanted(TabId(id.0), url, &origin, by_user, window, cx),
            EngineEvent::CloseRequested(id) => self.close_now(TabId(id.0), window, cx),
            EngineEvent::ClosePrompt(id) => self.close_prompt(TabId(id.0), window, cx),
            EngineEvent::CloseRefused(id) => self.close_refused(TabId(id.0)),
            EngineEvent::CertificateError(id, url) => {
                let host = address::authority(&url).to_owned();
                self.update_live(id, |live| live.untrusted.clone_from(&host));
                self.warned_hosts.insert(host);
            }
            EngineEvent::FindResult { id, active, count } => {
                if self.tabs.active().id == TabId(id.0)
                    && let Some(find) = &mut self.find
                {
                    *find = FindResult { active, count };
                    // The engine begins behind what is selected if that is exactly what it looks
                    // for, and that is the one meant.
                    if active > 0 && std::mem::take(&mut self.find_selected) && count > 1 {
                        self.command_active(ViewCommand::FindStep { forward: false });
                    }
                    self.find_waiting = None;
                }
            }
            // Replacing a search makes the engine focus the page. Take it back, or
            // the rest of the word would be typed into the page.
            EngineEvent::GotFocus(_) if self.awaits_find() && self.find_focused(window, cx) => {
                self.send(Action::FocusHost(self.host));
            }
            EngineEvent::GotFocus(id) => {
                if self.tabs.active().id == TabId(id.0) && self.page_took_focus(cx) {
                    window.focus(&self.resting_focus, cx);
                    self.show_active_url(window, cx);
                }
            }
            // Its list stays, but the next shortcut would be lost in it. After Ctrl+Shift+N the
            // user would go on in a normal window and believe that it is a private one.
            EngineEvent::WarningCame(id) if self.tabs.active().id == TabId(id.0) => {
                self.take_keyboard_back(window, cx);
            }
            EngineEvent::WarningCame(_) => {}
            EngineEvent::FocusLeft { forward, .. } => self.focus_left_page(forward, window, cx),
            EngineEvent::MenuChosen(id, choice) => {
                self.page_menu_chosen(TabId(id.0), choice, window, cx);
            }
            EngineEvent::Shortcut(_, chord) => {
                if let Some(command) = command(chord) {
                    self.run(command, window, cx);
                }
            }
        }
        cx.notify();
    }

    /// The page has a hand in what is opened, so `open_tab` looks at it again.
    fn page_menu_chosen(
        &mut self,
        from: TabId,
        choice: MenuChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (url, background) = match choice {
            MenuChoice::OpenLink(url) => (url, true),
            MenuChoice::OpenPicture(url) => (url, true),
            MenuChoice::Give(steps) => return self.take_guide(steps, window, cx),
            MenuChoice::Search(words) if let Some(why) = address::refusal(&words) => {
                self.say_done(why, window, cx);
                return;
            }
            MenuChoice::Search(words) => (self.choices.engine.search(&words), false),
            MenuChoice::OpenPrivately(url) => {
                if !self.private && engine::may_open(&url) {
                    let settings = self.settings.clone();
                    self.send(Action::OpenPrivate(self.host, settings, Some(url)));
                }
                return;
            }
        };
        if engine::may_open(&url) {
            let new = NewTab {
                url,
                background,
                opener: Some(from),
                ..Default::default()
            };
            self.open_new(new, window, cx);
        }
    }

    /// Another page is there now, and the question was not its own.
    fn program_page_gone(&mut self, gone: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.no_programs.remove(&gone);
        if matches!(self.notice, Some(Notice::Program { tab, .. }) if tab == gone) {
            self.notice = None;
            self.place_page(window, cx);
        }
    }

    fn program_wanted(
        &mut self,
        tab: TabId,
        url: String,
        origin: &str,
        by_user: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Only the page that is looked at may ask, and not over and over.
        let may_ask = tab == self.tabs.active().id && (by_user || !self.no_programs.contains(&tab));
        let is_free = matches!(
            self.notice,
            None | Some(Notice::PopupBlocked(_) | Notice::Program { .. } | Notice::Sleep(..))
        );
        let Some(scheme) = engine::program_scheme(&url).filter(|_| may_ask && is_free) else {
            tracing::info!("a page may not open another program");
            return;
        };
        let question = crate::program::question(address::authority(origin), &scheme);
        self.notice = Some(Notice::Program { tab, url, question });
        self.place_page(window, cx);
    }

    fn update_live(&mut self, id: ViewId, change: impl FnOnce(&mut Live)) {
        // Events can still arrive just after a tab closes.
        if let Some(live) = self.live.get_mut(&TabId(id.0)) {
            change(live);
        }
    }

    fn active_live(&self) -> Option<&Live> {
        self.live.get(&self.tabs.active().id)
    }

    fn page_crashed(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.live.remove(&id);
        let closing = self.closing.remove(&id);
        self.permissions.forget(id);
        if closing.is_some_and(|it| !it.is_asking()) {
            // Nobody is left to say yes, and the user wants it gone.
            self.close_now(id, window, cx);
            return;
        }
        let effects = self.tabs.page_crashed(id);
        self.apply(effects, window, cx);
        if self.tabs.active().id == id {
            self.take_focus(window, cx);
        }
    }

    fn engine_failed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.live.clear();
        let closing = std::mem::take(&mut self.closing);
        self.downloads_failed();
        self.permissions = Permissions::default_waiting(std::mem::take(&mut self.permissions));
        self.tabs.engine_crashed();
        for (id, _) in closing.into_iter().filter(|(_, it)| !it.is_asking()) {
            self.close_now(id, window, cx);
        }
        self.tell_news(crate::companion::News::DownloadsLost, window, cx);
        self.start_blocking();
        self.take_focus(window, cx);
        self.place_page(window, cx);
    }

    fn send(&self, action: Action) {
        // The receiver is gone only while the app is closing.
        let _ = self.actions.unbounded_send(action);
    }

    fn command_page(&self, id: TabId, command: ViewCommand) {
        self.send(Action::Engine(EngineCommand::View(ViewId(id.0), command)));
    }

    fn command_active(&self, command: ViewCommand) {
        self.command_page(self.tabs.active().id, command);
    }

    // Tabs

    /// Carries out what the tab engine decided, then updates everything that
    /// shows tabs.
    fn apply(&mut self, effects: Vec<Effect>, window: &mut Window, cx: &mut Context<Self>) {
        for effect in effects {
            match effect {
                Effect::Load { id, url, popup } => {
                    let resting = self.resting.remove(&id);
                    let zoom = self.zooms.of(&url);
                    self.live.insert(
                        id,
                        Live {
                            icon: resting.and_then(|resting| resting.icon),
                            popup: popup.is_some(),
                            zoom,
                            ..Default::default()
                        },
                    );
                    self.send(Action::Engine(EngineCommand::Create {
                        id: ViewId(id.0),
                        host: self.host,
                        url,
                        rect: self.page_rect(window),
                        visible: false,
                        popup: popup.map(PopupId),
                        private: self.private,
                    }));
                    if zoom != 1. {
                        self.command_page(id, ViewCommand::SetZoom(zoom));
                    }
                }
                Effect::Navigate(id, url) => self.command_page(id, ViewCommand::Navigate(url)),
                Effect::Reload(id) => self.command_page(id, ViewCommand::Reload),
                Effect::Show(id) => {
                    self.command_page(id, ViewCommand::SetRect(self.page_rect(window)));
                    if self.live.get(&id).is_none_or(|live| live.problem.is_none()) {
                        self.command_page(id, ViewCommand::SetVisible(true));
                    }
                }
                Effect::Hide(id) => {
                    self.command_page(id, ViewCommand::ReadScroll);
                    self.command_page(id, ViewCommand::SetVisible(false));
                }
                Effect::SetMuted(id, muted) => {
                    self.command_page(id, ViewCommand::SetMuted(muted));
                }
                Effect::Close(id) => {
                    self.leave_ghost(id);
                    self.downloads.tab_closed(id);
                    self.live.remove(&id);
                    self.closing.remove(&id);
                    self.permissions.forget(id);
                    self.send(Action::Engine(EngineCommand::Destroy(ViewId(id.0))));
                }
                Effect::Unload(id) => {
                    self.wait_for_memory();
                    if let Some(Live { icon, .. }) = self.live.remove(&id) {
                        self.resting.insert(id, Resting { icon });
                    }
                    self.closing.remove(&id);
                    self.permissions.forget(id);
                    self.send(Action::Engine(EngineCommand::Destroy(ViewId(id.0))));
                }
                Effect::Back(id) => self.command_page(id, ViewCommand::Back),
                Effect::Forward(id) => self.command_page(id, ViewCommand::Forward),
                Effect::Suspend(id) => self.command_page(id, ViewCommand::Suspend),
                Effect::Resume(id) => self.command_page(id, ViewCommand::Resume),
                Effect::Check(id) => {
                    // Measured first, while the page is still awake.
                    self.measure_memory();
                    self.command_page(id, ViewCommand::ReadScroll);
                    self.command_page(id, ViewCommand::Check);
                }
                Effect::AskLeave(id) => self.command_page(id, ViewCommand::AskLeave),
                Effect::AskSleep(id, ask) => self.ask_sleep(id, ask, window, cx),
                Effect::ResetHistory(id) => self.command_page(id, ViewCommand::ResetHistory),
            }
        }
        self.tabs_changed(window, cx);
    }

    fn leave_ghost(&mut self, id: TabId) {
        if self.named_tab == Some(id) {
            self.named_tab = None;
            self.name_timer = None;
        }
        let label = self.tab_names.borrow_mut().remove(&id.0);
        let place = self.tab_places.borrow_mut().remove(&id.0);
        if let (Some(label), Some(place), false) = (label, place, self.reduced_motion) {
            self.ghosts.push(Ghost {
                label,
                place,
                since: Instant::now(),
            });
        }
    }

    /// A tab is dragged across another one, and takes its place once it is past the
    /// middle.
    fn drag_past(
        &mut self,
        dragged: TabId,
        id: TabId,
        place: Bounds<Pixels>,
        pointer: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if dragged == id || !place.contains(&pointer) {
            return;
        }
        let at = |id| self.tabs.list().iter().position(|tab| tab.id == id);
        let (Some(from), Some(to)) = (at(dragged), at(id)) else {
            return;
        };
        let middle = place.center();
        let past = match self.layout {
            Layout::Vertical => pointer.y > middle.y,
            Layout::Horizontal => pointer.x > middle.x,
        };
        if past == (to > from) {
            self.move_tab(dragged, id, window, cx);
        }
    }

    fn tabs_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.announce_sleep(cx);
        self.resting
            .retain(|&id, _| self.tabs.get(id).is_some_and(Tab::is_asleep));
        self.visited.retain(|&id, _| self.tabs.get(id).is_some());
        self.visit_times
            .retain(|&id, _| self.tabs.get(id).is_some());
        self.know_screens();
        self.load_tab_icons(cx);
        if let Some(Notice::Sleep(id, _)) = &self.notice
            && self.tabs.get(*id).is_none_or(Tab::is_asleep)
        {
            self.notice = None;
            self.place_page(window, cx);
        }
        self.steering_follows(window, cx);
        self.show_found_tabs(true, window, cx);
        self.refresh_tab_menu(window, cx);
        let name = if self.private { "dash private" } else { "dash" };
        window.set_window_title(&format!("{} - {name}", tab_label(self.tabs.active())));
        self.save_session();
        self.update_companion(window, cx);
        cx.notify();
    }

    fn save_session(&mut self) {
        if !matches!(self.notice, Some(Notice::RestoreAfterCrashes(_))) {
            let session = self.tabs.session();
            if session != self.saved_session {
                self.saved_session = session.clone();
                self.store.save_session(session);
            }
        }
    }

    /// Runs a change that may select another tab, then moves focus to suit it.
    fn change_tabs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Tabs) -> Vec<Effect>,
    ) {
        let before = self.tabs.active().id;
        let effects = change(&mut self.tabs);
        self.apply(effects, window, cx);
        if self.tabs.active().id != before {
            self.selection_changed(before, window, cx);
        }
    }

    /// What was typed there stays there, until a page takes its place.
    fn keep_draft(&mut self, tab: TabId, cx: &App) {
        let blank = |tab: &Tab| tab.url.is_empty() && self.screen_of(tab).is_none();
        if !self.tabs.get(tab).is_some_and(blank) {
            return;
        }
        let address = self.address_typed.then(|| self.address.read(cx).text());
        let search = self.search.read(cx).text();
        let draft = Draft {
            address: address.unwrap_or_default().to_owned(),
            search: search.to_owned(),
        };
        self.tabs.set_draft(tab, draft);
    }

    /// After each letter. It is on the disk a moment later, or never for a private window.
    fn note_draft(&mut self, cx: &App) {
        self.keep_draft(self.tabs.active().id, cx);
        self.save_session();
    }

    /// With the user's other traces.
    fn forget_drafts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.forget_drafts();
        if self.is_new_tab() {
            self.show_page_address(window, cx);
            self.search
                .update(cx, |input, cx| input.set_text("", window, cx));
        }
        self.save_session();
        self.store.forget_drafts();
    }

    fn give_back_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Draft { address, search }) = self.tabs.active().draft().cloned() else {
            return;
        };
        if !search.is_empty() {
            self.search
                .update(cx, |input, cx| input.set_text(&search, window, cx));
        }
        if !address.is_empty() {
            window.focus(&self.address.focus_handle(cx), cx);
            self.address
                .update(cx, |input, cx| input.set_text(&address, window, cx));
            self.address_typed = true;
        }
    }

    fn selection_changed(&mut self, before: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_draft(before, cx);
        self.page_turn += 1;
        self.stop_glow();
        self.watch_video();
        self.hide_popup(cx);
        self.find_waiting = None;
        if self.find.take().is_some() {
            self.command_page(before, ViewCommand::StopFind);
        }
        if matches!(
            self.notice,
            Some(Notice::PopupBlocked(_) | Notice::Program { .. })
        ) {
            self.notice = None;
        }
        self.show_active_url(window, cx);
        self.refresh_screen(cx);
        self.place_page(window, cx);
        self.focus_tab(window, cx);
        self.give_back_draft(window, cx);
    }

    /// A link from another program, already checked.
    pub fn open_from_outside(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open_tab(url, false, window, cx);
    }

    fn open_tab(
        &mut self,
        url: String,
        background: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // An empty address is a page of dash itself.
        if !url.is_empty() && !engine::may_open(&url) {
            tracing::warn!("refused an address that is not of the web");
            return;
        }
        let new = NewTab {
            url,
            background,
            ..Default::default()
        };
        self.open_new(new, window, cx);
    }

    fn open_new(&mut self, new: NewTab, window: &mut Window, cx: &mut Context<Self>) {
        self.change_tabs(window, cx, |tabs| tabs.open(new).1);
    }

    /// The engine does not say how a link was clicked, but the page has noticed. If it
    /// is busy, the new tab opens in front.
    fn ask_which_button(&mut self, new: NewTab, window: &mut Window, cx: &mut Context<Self>) {
        const PATIENCE: Duration = Duration::from_millis(150);
        let Some(opener) = new.opener else { return };
        self.waiting_tabs.push(new);
        self.command_page(opener, ViewCommand::AskClick);
        let timer = cx.background_executor().timer(PATIENCE);
        cx.spawn_in(window, async move |this, cx| {
            timer.await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.open_waiting(Some(opener), false, window, cx);
            });
        })
        .detach();
    }

    fn open_waiting(
        &mut self,
        opener: Option<TabId>,
        background: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let waiting = self.waiting_tabs.extract_if(.., |new| new.opener == opener);
        let waiting: Vec<_> = waiting.collect();
        for mut new in waiting {
            new.background = background;
            self.open_new(new, window, cx);
        }
    }

    fn select_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.change_tabs(window, cx, |tabs| tabs.activate(id));
    }

    fn move_tab(&mut self, id: TabId, target: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.tabs.list().iter().position(|tab| tab.id == target);
        if let Some(index) = index {
            self.tabs.move_to(id, index);
            self.tabs_changed(window, cx);
        }
    }

    fn change_tab(
        &mut self,
        id: TabId,
        action: TabAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            TabAction::Pin(pinned) => {
                self.tabs.set_pinned(id, pinned);
                self.tabs_changed(window, cx);
            }
            TabAction::Mute(muted) => {
                let effects = self.tabs.set_muted(id, muted);
                self.apply(effects, window, cx);
                self.update_companion(window, cx);
            }
            TabAction::Duplicate => self.change_tabs(window, cx, |tabs| tabs.duplicate(id)),
            TabAction::Close => self.close_tab(id, window, cx),
            TabAction::CloseOthers => self.close_others(id, window, cx),
            TabAction::CloseAfter => self.close_after(id, window, cx),
            TabAction::Reload if self.tabs.active().id == id => {
                self.run(Command::Reload, window, cx);
            }
            TabAction::Reload => self.command_page(id, ViewCommand::Reload),
            TabAction::SleepNow => match self.tabs.sleep_question(id) {
                Some(ask) => self.ask_sleep(id, ask, window, cx),
                None => self.put_to_sleep(id, false, window, cx),
            },
            TabAction::NeverSleep(never) => self.set_never_sleeps(id, never),
        }
    }

    /// At once, and not when dash next looks after its tabs.
    fn put_to_sleep(
        &mut self,
        id: TabId,
        agreed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_tabs(window, cx, |tabs| match agreed {
            true => tabs.sleep_anyway(id),
            false => tabs.sleep_now(id),
        });
        let now = self.schedule.now;
        let effects = self.sleep.with_rules(|rules| self.tabs.tick(now, rules));
        self.apply(effects, window, cx);
    }

    fn ask_sleep(&mut self, id: TabId, ask: Ask, window: &mut Window, cx: &mut Context<Self>) {
        // What says that data was damaged or tabs are waiting is more important.
        if !matches!(
            self.notice,
            Some(Notice::Mishap(_) | Notice::RestoreAfterCrashes(_))
        ) {
            self.notice = Some(Notice::Sleep(id, ask));
            self.place_page(window, cx);
        }
        cx.notify();
    }

    // Commands

    fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            Command::FocusAddress => self.focus_address(window, cx),
            Command::NewTab => {
                self.open_tab(String::new(), false, window, cx);
                self.focus_tab(window, cx);
            }
            Command::CloseTab => self.close_tab(self.tabs.active().id, window, cx),
            Command::ReopenTab => self.change_tabs(window, cx, Tabs::reopen_closed),
            Command::NextTab => self.change_tabs(window, cx, |tabs| tabs.step(true)),
            Command::PreviousTab => self.change_tabs(window, cx, |tabs| tabs.step(false)),
            Command::SelectTab(number) => {
                self.change_tabs(window, cx, |tabs| tabs.select_number(number));
            }
            Command::MoveTab { forward } => {
                self.tabs.move_active(forward);
                self.tabs_changed(window, cx);
            }
            Command::Back | Command::Forward => {
                let effects = self.tabs.step_history(command == Command::Forward);
                self.apply(effects, window, cx);
                self.leave_address(window, cx);
            }
            // Nothing has arrived that the engine could load again.
            Command::Reload if self.problem() == Some(LoadProblem::Certificate) => {
                self.load_again();
            }
            Command::Reload => {
                let effects = self.tabs.reload();
                self.apply(effects, window, cx);
                self.leave_address(window, cx);
            }
            Command::ReloadFresh => {
                if self.problem().is_none() && self.active_live().is_some() {
                    self.command_active(ViewCommand::ReloadFresh);
                    self.leave_address(window, cx);
                } else {
                    self.run(Command::Reload, window, cx);
                }
            }
            Command::Find => self.open_find(window, cx),
            Command::FindTab => self.open_tab_search(window, cx),
            Command::FindNext | Command::FindPrevious => {
                if self.find.is_some() {
                    let forward = command == Command::FindNext;
                    self.command_active(ViewCommand::FindStep { forward });
                } else {
                    self.open_find(window, cx);
                }
            }
            Command::Print => self.command_active(ViewCommand::Print),
            Command::SavePageAs => {
                if self.tabs.active().page == Page::Loaded {
                    self.command_active(ViewCommand::SavePage);
                }
            }
            Command::CloseWindow => self.quit(window, cx),
            Command::ClearData if self.private => {}
            Command::ClearData => {
                self.run(Command::Settings, window, cx);
                self.show_section(settings::Section::Privacy, window, cx);
            }
            Command::ZoomIn => self.zoom(|zoom| next_zoom(zoom, true), cx),
            Command::ZoomOut => self.zoom(|zoom| next_zoom(zoom, false), cx),
            Command::ZoomReset => self.zoom(|_| 1., cx),
            Command::Fullscreen => {
                self.fullscreen_chosen = !self.fullscreen_chosen;
                self.hide_popup(cx);
                self.place_page(window, cx);
            }
            Command::DevTools => {
                if self.tabs.active().page == Page::Loaded {
                    self.open_devtools();
                }
            }
            Command::WhyNot => self.find_out_why(window, cx),
            Command::CopyPage => self.read_page(false, Wanted::Copy, cx),
            Command::CopySelection => self.read_page(true, Wanted::Copy, cx),
            Command::DownloadLinks => self.show_links(window, cx),
            Command::SavePage => self.read_page(false, Wanted::Save(None), cx),
            Command::Menu => self.show_main_menu(window, cx),
            Command::PrivateWindow => {
                self.send(Action::OpenPrivate(self.host, self.settings.clone(), None));
            }
            Command::Agent if !self.choices.agent => {}
            Command::Agent => {
                let passed = crate::PASSED_ON
                    .iter()
                    .filter_map(|&name| Some((name.to_owned(), self.settings.get(name)?.clone())));
                self.send(Action::OpenAgent(passed.collect()));
            }
            Command::Permissions => self.open_screen(Screen::Permissions, window, cx),
            // They belong to the normal windows.
            Command::Settings if self.private => {}
            Command::Settings => self.open_screen(Screen::Settings, window, cx),
            Command::Tasks => {
                self.open_screen(Screen::Tasks, window, cx);
                self.measure_memory();
            }
            Command::History | Command::Bookmarks | Command::BookmarkPage if self.private => {}
            Command::History | Command::Bookmarks | Command::BookmarkPage => {
                self.run_library_command(command, window, cx);
            }
            Command::Downloads => {
                self.take_focus(window, cx);
                self.toggle_downloads(window, cx);
            }
            Command::SwitchCompanion => {
                self.switch_companion(self.company.it.is_none(), window, cx);
            }
            Command::SwitchGlow => self.switch_glow(self.glow.is_none(), window, cx),
            Command::SwitchSidebar => self.switch_slim(window, cx),
            Command::SwitchLayout => {
                self.chosen_layout = self.chosen_layout.other();
                self.save_setting(LAYOUT_SETTING, self.chosen_layout.setting());
                self.place_page(window, cx);
            }
        }
        cx.notify();
    }

    /// Keeps a choice, also for private windows that open later.
    fn save_setting(&mut self, name: &'static str, value: impl Into<String>) {
        let value = value.into();
        self.settings.insert(name.into(), value.clone());
        self.store.save_setting(name, value);
    }

    fn zoom(&mut self, change: impl FnOnce(f64) -> f64, cx: &mut Context<Self>) {
        if let Some(live) = self.active_live() {
            let zoom = change(live.zoom);
            self.zoom_site(self.tabs.active().id, zoom, cx);
        }
    }

    fn choose(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        // The downloads panel stays open while the user works in it.
        let stays = matches!(
            choice,
            Choice::Download(..)
                | Choice::DownloadLimit
                | Choice::DownloadPace(_)
                | Choice::ClearDownloads
                | Choice::Guide(
                    guide::GuideStep::Done | guide::GuideStep::Back | guide::GuideStep::Again
                )
                | Choice::Run(Command::ZoomIn | Command::ZoomOut | Command::ZoomReset)
        );
        // Closing the list forgets the logins in it, unless one was chosen.
        let chosen = matches!(choice, Choice::Fill(_) | Choice::FillAnyway);
        let logins = chosen.then(|| self.take_logins()).flatten();
        if !stays {
            self.hide_popup(cx);
        }
        self.keep_logins(logins);
        self.end_tab_search(window, cx);
        match choice {
            Choice::Open(url) => self.open(url, window, cx),
            Choice::SwitchTo(id) => {
                // Clear what was typed, or it would stay in this tab's address bar.
                self.show_active_url(window, cx);
                if self.tabs.active().id == id {
                    self.focus_page(window, cx);
                } else {
                    self.select_tab(id, window, cx);
                }
            }
            Choice::Run(command) => self.run(command, window, cx),
            Choice::Tab(id, action) => self.change_tab(id, action, window, cx),
            Choice::Field(action) => self.act_on_field(action, window, cx),
            Choice::PageTools => self.show_page_tools(window, cx),
            Choice::ShowTimes(timer) => self.show_times(timer, Anchor::MainMenu, window, cx),
            Choice::Set(setting) => self.set_choice(setting, window, cx),
            Choice::DeleteBookmark(id) => {
                let at = self.line_menu_place();
                self.delete_bookmark(id, at, window, cx);
            }
            Choice::SetTimer(timer, minutes) => self.set_timer(timer, minutes),
            Choice::MemoryLimit(limit) => self.set_memory_limit(limit, cx),
            Choice::OpenNew(url) => self.open_tab(url, false, window, cx),
            Choice::DeleteVisit(id, url) => {
                self.delete_history(Span::Page(id), Some(url), window, cx);
            }
            Choice::DeleteSite(site) => {
                self.delete_history(Span::Site(site), None, window, cx);
            }
            Choice::DeleteSince(seconds) => {
                let since = Span::Since(storage::now() - seconds);
                self.delete_history(since, None, window, cx);
            }
            Choice::AskDeleteAll => self.ask_delete_all(window, cx),
            Choice::DeleteAll => self.delete_history(Span::Everything, None, window, cx),
            Choice::MoveBookmark(id, folder) => self.move_bookmark(id, folder, window, cx),
            Choice::EditBookmark(id) => self.edit_bookmark(id, window, cx),
            Choice::RemoveBookmark(id) => self.remove_bookmark(id, window, cx),
            Choice::ChooseFolder(folder) => self.choose_folder(folder),
            Choice::Download(id, action) => self.change_download(id, action, window, cx),
            Choice::DownloadPace(night) => self.change_pace(night, window, cx),
            Choice::DownloadLimit => self.change_download_limit(window, cx),
            Choice::ClearDownloads => self.clear_downloads(window, cx),
            Choice::LookAtFilm => self.show_film(window, cx),
            Choice::SaveFilm(number) => self.choose_film(number, window, cx),
            Choice::ResetPermissions => self.reset_permissions(window, cx),
            Choice::Fill(name) => self.fill_login(&name, cx),
            Choice::FillAnyway => self.fill_anyway(cx),
            Choice::DeleteLogins => self.delete_logins(window, cx),
            Choice::BlockHere(on) => self.switch_blocking_here(on, cx),
            Choice::Care(tab, sleep) => self.answer_care(tab, sleep, window, cx),
            Choice::Steer(step) => self.steer_step(step, window, cx),
            Choice::Guide(step) => self.guide_step(step, window, cx),
            Choice::News(step) => self.news_step(step, window, cx),
            Choice::CompanionSettings => {
                self.run(Command::Settings, window, cx);
                self.show_section(settings::Section::Companion, window, cx);
            }
            Choice::Nothing => {}
        }
        cx.notify();
    }

    // Address bar and focus

    fn address_focused(&self, window: &Window, cx: &Context<Self>) -> bool {
        self.address.focus_handle(cx).is_focused(window)
    }

    fn search_focused(&self, window: &Window, cx: &Context<Self>) -> bool {
        self.search.focus_handle(cx).is_focused(window)
    }

    fn find_focused(&self, window: &Window, cx: &Context<Self>) -> bool {
        self.find_input.focus_handle(cx).is_focused(window)
    }

    /// What the address bar may say about the page. Beside typed text that is nothing.
    fn address_mark(&self, cx: &App) -> security::Mark {
        security::mark(
            self.address.read(cx).text(),
            &self.tabs.active().url,
            self.active_live().map_or("", |live| &live.arrived),
            &self.warned_hosts,
        )
    }

    fn show_page_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.address_typed = false;
        let url = address::shown(&self.tabs.active().url).into_owned();
        self.address
            .update(cx, |input, cx| input.set_text(&url, window, cx));
    }

    fn show_active_url(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_page_address(window, cx);
        self.search
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.library
            .search
            .update(cx, |input, cx| input.set_text("", window, cx));
    }

    /// The user went on with the page instead of what they had typed.
    fn leave_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.address_focused(window, cx) {
            self.show_active_url(window, cx);
            self.focus_page(window, cx);
        }
    }

    /// Moves keyboard input from the page to dash.
    fn take_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page_has_focus = false;
        self.send(Action::FocusHost(self.host));
        window.focus(&self.resting_focus, cx);
    }

    /// As `take_focus`, but the button that opens a menu with the keyboard keeps the
    /// focus, so that the user is still there when the menu closes.
    fn focus_for_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.control_focused(window, cx) {
            self.take_focus(window, cx);
        }
    }

    fn focus_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.fullscreen_chosen {
            self.fullscreen_chosen = false;
            self.place_page(window, cx);
        }
        self.store.prepare_suggestions();
        self.take_focus(window, cx);
        window.focus(&self.address.focus_handle(cx), cx);
        self.address
            .update(cx, |input, cx| input.select_everything(window, cx));
        cx.notify();
    }

    fn focus_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page_goes_first(cx);
        window.focus(&self.resting_focus, cx);
        if self.problem().is_some() {
            self.take_focus(window, cx);
            window.focus(&self.library.page, cx);
        } else if self.tabs.active().page == Page::Loaded {
            self.page_has_focus = true;
            self.command_active(ViewCommand::Focus);
        }
    }

    /// The page, or a field to type an address in if there is no page yet.
    fn focus_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.tabs.active().page {
            Page::Loaded => self.focus_page(window, cx),
            Page::Unloaded if let Some(screen) = self.screen() => {
                self.take_focus(window, cx);
                let focus = if screen.has_search() {
                    self.library.search.focus_handle(cx)
                } else {
                    self.library.page.clone()
                };
                window.focus(&focus, cx);
            }
            Page::Unloaded if self.is_new_tab() => {
                self.store.prepare_suggestions();
                self.take_focus(window, cx);
                // The first steps have no search box.
                let focus = if self.shows_welcome() {
                    self.library.page.clone()
                } else {
                    self.search.focus_handle(cx)
                };
                window.focus(&focus, cx);
            }
            Page::Unloaded => self.focus_address(window, cx),
            Page::Crashed { .. } => self.take_focus(window, cx),
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(choice) = self.popup_choice(cx) {
            self.choose(choice, window, cx);
        } else if self.popup.is_shown() && !self.popup.follows_typing() {
            // Nothing in the open list is marked, and nothing behind it may be pressed.
        } else if self.stay.is_focused(window) {
            self.answer_leaving(false, window, cx);
        } else if self.submit_list(window, cx) || self.submit_screen(window, cx) {
            cx.notify();
        } else if self.own_engine_focused(window, cx) {
            self.save_own_engine(cx);
        } else if self.find_focused(window, cx) {
            self.run(Command::FindNext, window, cx);
        } else if self.address_focused(window, cx)
            && let Some(url) = self.choices.engine.resolve(self.address.read(cx).text())
        {
            self.open(url, window, cx);
        } else if self.search_focused(window, cx)
            && let Some(url) = self.choices.engine.resolve(self.search.read(cx).text())
        {
            self.open(url, window, cx);
        } else if self.refuse_path(window, cx) {
        } else {
            // A button may have the focus.
            cx.propagate();
        }
    }

    /// Whether the path of a file is typed where an address belongs. Then dash says so once more,
    /// and nothing else happens.
    fn refuse_path(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_path = |field: &Entity<TextInput>| address::refusal(field.read(cx).text()).is_some();
        if self.address_focused(window, cx) && is_path(&self.address) {
            self.address_edited(window, cx);
        } else if self.search_focused(window, cx) && is_path(&self.search) {
            self.search_edited(window, cx);
        } else {
            return false;
        }
        true
    }

    /// Alt+Enter: what Enter would open, in a new tab.
    fn submit_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = match self.popup_choice(cx) {
            Some(Choice::Open(url)) => Some(url),
            Some(_) => return,
            None => None,
        };
        let field = match (
            self.address_focused(window, cx),
            self.search_focused(window, cx),
        ) {
            (true, _) => &self.address,
            (_, true) => &self.search,
            _ => return,
        };
        let typed = || self.choices.engine.resolve(field.read(cx).text());
        let Some(url) = chosen.or_else(typed) else {
            self.refuse_path(window, cx);
            return;
        };
        self.hide_popup(cx);
        self.show_active_url(window, cx);
        self.open_tab(url, false, window, cx);
        self.focus_page(window, cx);
    }

    /// Ctrl+Enter: a word becomes www.….com.
    fn submit_completed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let word = address::completed(self.address.read(cx).text());
        match word.filter(|_| self.address_focused(window, cx)) {
            Some(url) => {
                self.hide_popup(cx);
                self.open(url, window, cx);
            }
            None => self.submit(window, cx),
        }
    }

    fn open(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        let effects = self.tabs.navigate(url);
        self.apply(effects, window, cx);
        self.show_active_url(window, cx);
        self.focus_page(window, cx);
    }

    /// Escape: closes the innermost thing that is open.
    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab_search.open {
            self.end_tab_search(window, cx);
            self.focus_page(window, cx);
        } else if self.popup.is_at(Anchor::Address) {
            // The suggestions and what was typed go together, and the address is back.
            self.hide_popup(cx);
            self.show_page_address(window, cx);
            self.note_draft(cx);
            self.address
                .update(cx, |input, cx| input.select_everything(window, cx));
        } else if self.popup.is_shown() {
            self.hide_popup(cx);
        } else if matches!(self.leaving, Leaving::Question { .. }) {
            self.answer_leaving(false, window, cx);
        } else if self.find.is_some() && !self.address_focused(window, cx) {
            self.close_find(window, cx);
        } else if self.address_focused(window, cx) {
            self.show_active_url(window, cx);
            self.note_draft(cx);
            self.focus_page(window, cx);
        } else if self.cancel_screen(window, cx) {
        } else if self.choices.before.is_some() {
            self.end_trying(false, window, cx);
        } else if self.active_live().is_some_and(|live| live.loading) {
            self.command_active(ViewCommand::Stop);
        }
        cx.notify();
    }

    // Find

    fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.active().page != Page::Loaded {
            return;
        }
        self.end_tab_search(window, cx);
        self.find.get_or_insert_default();
        self.take_focus(window, cx);
        window.focus(&self.find_input.focus_handle(cx), cx);
        self.find_input
            .update(cx, |input, cx| input.select_everything(window, cx));
        self.place_page(window, cx);
        let before = self.find_input.read(cx).text().to_owned();
        self.find_asks = Some((self.tabs.active().id, before));
        self.command_active(ViewCommand::ReadWords);
    }

    /// The words that were selected when the user began to search. Without any, the last search
    /// again, as other browsers do.
    fn find_words(
        &mut self,
        tab: TabId,
        words: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((asked, before)) = self.find_asks.take() else {
            return;
        };
        // Typing is faster than the page.
        let untouched = self.find_input.read(cx).text() == before;
        if asked != tab || self.tabs.active().id != tab || self.find.is_none() || !untouched {
            return;
        }
        // Windows selects the space after a word, too. Then the engine finds the word itself first.
        let is_exact = words.as_ref().is_some_and(|it| it.trim() == it);
        if let Some(words) = words {
            self.find_input.update(cx, |input, cx| {
                input.set_text(words.trim(), window, cx);
                input.select_everything(window, cx);
            });
        }
        self.find_edited(cx);
        self.find_selected = is_exact;
    }

    fn find_edited(&mut self, cx: &mut Context<Self>) {
        let term = self.find_input.read(cx).text().to_owned();
        self.find_selected = false;
        self.find_waiting = (!term.is_empty()).then(Instant::now);
        if term.is_empty() {
            self.find = Some(FindResult::default());
            self.command_active(ViewCommand::StopFind);
        } else {
            self.command_active(ViewCommand::Find(term));
        }
        cx.notify();
    }

    /// Whether the engine may still take the keyboard for a search. After that it is the user
    /// who has clicked on the page, and an answer need not come: nothing found stays nothing.
    fn awaits_find(&self) -> bool {
        const LATE: Duration = Duration::from_millis(500);
        self.find_waiting
            .is_some_and(|since| since.elapsed() < LATE)
    }

    /// One of the two buttons at the side of a mouse, over dash itself. Over a page the engine
    /// takes them.
    pub fn side_button(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let command = if forward {
            Command::Forward
        } else {
            Command::Back
        };
        self.run(command, window, cx);
    }

    /// Windows says so. The engine is silent if it has searched before, because it believes that
    /// it had the keyboard all the time.
    pub fn page_has_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find_focused(window, cx) && !self.awaits_find() && self.page_took_focus(cx) {
            window.focus(&self.resting_focus, cx);
            cx.notify();
        }
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find = None;
        self.find_waiting = None;
        self.command_active(ViewCommand::StopFind);
        self.place_page(window, cx);
        self.focus_page(window, cx);
    }

    // Notices

    fn has_notice(&self) -> bool {
        self.notice.is_some()
            || self.choices.before.is_some()
            || self.device_question().is_some()
            || self.leaving_text().is_some()
    }

    /// Whether the selected page waits for the camera or microphone.
    fn device_question(&self) -> Option<String> {
        self.permissions.question(self.tabs.active().id)
    }

    fn answer_notice(&mut self, accepted: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(notice) = self.notice.take() else {
            return;
        };
        self.place_page(window, cx);
        match notice {
            Notice::PopupBlocked(url) if accepted => self.open_tab(url, false, window, cx),
            Notice::RestoreAfterCrashes(session) if accepted => {
                let before = self.tabs.active().id;
                let effects = self.restore_tabs(session);
                self.apply(effects, window, cx);
                if self.tabs.active().id != before {
                    self.selection_changed(before, window, cx);
                }
            }
            Notice::Program { url, .. } if accepted => {
                self.focus_page(window, cx);
                self.send(Action::OpenProgram(url));
            }
            Notice::Program { tab, .. } => {
                self.no_programs.insert(tab);
                self.focus_page(window, cx);
            }
            Notice::Graphics if accepted => self.show_graphics(window, cx),
            Notice::Update(about) => self.answer_update(about, accepted, window, cx),
            Notice::Sleep(id, ask) if accepted && ask != Ask::Both => {
                self.put_to_sleep(id, true, window, cx);
            }
            _ => self.tabs_changed(window, cx),
        }
    }

    // Window

    fn activation_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_window_active() {
            self.hide_popup(cx);
        } else if self.page_has_focus {
            self.focus_page(window, cx);
        }
        if window.is_window_active() {
            self.look_for_folder(false, window, cx);
        }
        self.update_companion(window, cx);
        self.update_glow(window, cx);
    }

    fn is_focused(&self, window: &Window) -> bool {
        self.test_focus.unwrap_or(window.is_window_active())
    }
}

/// What to call a tab.
fn tab_label(tab: &Tab) -> &str {
    if !tab.title.is_empty() {
        return &tab.title;
    }
    match address::authority(&tab.url) {
        "" => "New tab",
        host => host,
    }
}

fn next_zoom(zoom: f64, larger: bool) -> f64 {
    // Engine values can differ from a step by a rounding error.
    let next = if larger {
        ZOOM_STEPS.iter().find(|&&step| step > zoom + 0.005)
    } else {
        ZOOM_STEPS.iter().rfind(|&&step| step < zoom - 0.005)
    };
    next.copied().unwrap_or(zoom)
}

pub(crate) fn native_handle(window: &Window) -> Option<HostWindow> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HostWindow(handle.hwnd.get())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_moves_one_step_and_stops_at_the_ends() {
        assert_eq!(next_zoom(1., true), 1.1);
        assert_eq!(next_zoom(1.1000001, true), 1.25);
        assert_eq!(next_zoom(0.95, false), 0.9);
        assert_eq!(next_zoom(4., true), 5.);
        assert_eq!(next_zoom(5., true), 5.);
        assert_eq!(next_zoom(0.25, false), 0.25);
    }
}
