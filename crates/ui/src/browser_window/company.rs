//! Gives the companion its place in the window, its timer, the pointer, and the news.
//! It also knows when to offer help with a heavy tab, and when not to.

use std::{
    cell::Cell,
    collections::{BTreeSet, HashMap},
    rc::Rc,
    time::Duration,
};

use gpui::{
    AnyElement, Bounds, Context, Entity, Focusable, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Role, SharedString, Task, Window, canvas, div, point, prelude::*,
    px,
};
use tabs::{Tab, TabId};

use super::{BrowserEvent, BrowserWindow, geometry::Layout, popup::Anchor, sleep::site, tab_label};
use crate::{
    commands::Command,
    companion::{self, Companion, Kind, Mood, News, Next, Picture, Room},
    motion,
    popup::{Choice, Row},
    text_input::TextInput,
    theme::{self, Theme},
    until_free,
};

/// "off", [`QUIET`], or anything else for on. It is older than the other companions.
const ON: &str = "cat";
const QUIET: &str = "quiet";
const KIND: &str = "companion";
const CARE: &str = "companion-care";
/// Sites whose memory the user does not want to hear about.
const CARE_NOT: &str = "companion-care-not";
/// Minutes from one offer to the next.
const CARE_GAP: &str = "companion-care-gap";

/// The size of a sprite pixel in the sidebar and in the strip.
const LEDGE_DOT: f32 = 2.;
/// Its way from the ledge to the page of a new tab, and back.
const TRAVEL: Duration = Duration::from_millis(460);
/// How high that goes.
const ARC: f32 = 46.;
const SMALL_DOT: f32 = 1.;
/// Below this, the strip has no room for a companion.
const NARROWEST: Pixels = px(76.);
/// From the right end of the strip to the middle of the downloads button.
const DROP_LEFT: Pixels = px(60.);
/// What it needs in the row of a tab.
const PERCH: Pixels = px(38.);
/// The pointer has to go this far before a press becomes a lift.
const LIFT: f32 = 5.;

/// A tab that uses less than this is never worth a word.
const HEAVY_MB: u32 = 500;
const CARE_EVERY: Duration = Duration::from_secs(5 * 60);
const SHORTEST_GAP: u64 = 30;
/// Whoever says no often hears of it once a week at most.
const LONGEST_GAP: u64 = 7 * 24 * 60;

/// Looks for heavy tabs, and remembers the answers.
struct Care {
    on: bool,
    not: BTreeSet<String>,
    gap: u64,
    measure_at: Duration,
    offer_at: Duration,
    heavy_mb: u32,
}

/// A place on one of dash's own pages where it is drawn larger.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stage {
    pub left: Pixels,
    /// It stands on this line.
    pub ground: Pixels,
    pub width: Pixels,
    pub dot: f32,
}

impl Stage {
    /// Where it goes when it would be in the way.
    const ASIDE: f32 = 1.;

    /// Where it sits on this width, so that all of its home is there.
    fn seat(width: f32, kind: Kind) -> f32 {
        let half = companion::wide(kind) / 2.;
        (width * 0.84).min(width - half).max(half).round()
    }
}

/// Where they are, and how large it is drawn.
type Feet = (Point<Pixels>, f32);

/// On its way between two places. It was drawn there last, that large.
#[derive(Clone, Copy)]
struct Travel {
    since: Duration,
    from: Point<Pixels>,
    dot: f32,
}

/// The companion and everything that belongs to it.
pub(super) struct Company {
    /// `None` while it is turned off.
    pub it: Option<Companion>,
    /// Which one it is, also while it is off.
    pub kind: Kind,
    /// It shows what is going on, but only in still pictures.
    pub quiet: bool,
    /// The paper that the one before it has left on the ledge, until this one is there.
    left_paper: Option<f32>,
    pub name: Entity<TextInput>,
    /// The next time it moves.
    timer: Option<Task<()>>,
    /// It moves with every frame of the window.
    frames: bool,
    /// The next refresh of the screen will look after it.
    is_watched: bool,
    /// Where the tab is that it wants to sit at, in the window.
    perch: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Where the button went down on it.
    pressed: Option<Point<Pixels>>,
    care: Care,
    /// What was drawn last, and where.
    shown: Cell<Option<Picture>>,
    drawn_at: Rc<Cell<Point<Pixels>>>,
    perch_seen: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// In its own pixels, while it is on the page of a new tab.
    stage_width: Option<f32>,
    /// Who sat there.
    stage_kind: Option<Kind>,
    /// The list of suggestions has just opened or closed below it.
    pub aside: Option<bool>,
    /// Where it stood on the ledge, in its own pixels.
    ledge_x: f32,
    travel: Option<Travel>,
    /// Where its feet were drawn last, and how large.
    feet: Rc<Cell<Option<Feet>>>,
    /// For tests: night, and nobody there.
    pretended: Option<(bool, bool)>,
    /// How many tabs there were, to notice that all have been closed.
    tabs: usize,
}

impl Kind {
    fn coat_setting(self) -> &'static str {
        match self {
            Self::Cat => "coat-cat",
            Self::RedPanda => "coat-red-panda",
            Self::Rhino => "coat-rhino",
            Self::Owl => "coat-owl",
        }
    }

    fn name_setting(self) -> &'static str {
        match self {
            Self::Cat => "name-cat",
            Self::RedPanda => "name-red-panda",
            Self::Rhino => "name-rhino",
            Self::Owl => "name-owl",
        }
    }
}

/// A name fits into the line below the companion.
fn tidy_name(text: &str, kind: Kind) -> String {
    let name: String = text.trim().chars().take(20).collect();
    let name = name.trim();
    if name.is_empty() {
        kind.usual_name().into()
    } else {
        name.into()
    }
}

/// The one that these settings are about, if there is to be one.
pub fn chosen_companion(settings: &HashMap<String, String>) -> Option<Companion> {
    let setting = |name: &str| settings.get(name).map(String::as_str);
    let kind = setting(KIND)
        .and_then(Kind::from_setting)
        .unwrap_or_default();
    (setting(ON) != Some("off")).then(|| chosen(settings, kind, false))
}

pub fn is_quiet(settings: &HashMap<String, String>) -> bool {
    settings.get(ON).is_some_and(|it| it == QUIET)
}

fn chosen(settings: &HashMap<String, String>, kind: Kind, private: bool) -> Companion {
    let coat = settings.get(kind.coat_setting());
    let coat = coat.and_then(|coat| coat.parse().ok()).unwrap_or(0);
    let name = settings.get(kind.name_setting()).map_or("", String::as_str);
    Companion::new(kind, coat, tidy_name(name, kind), private)
}

impl Company {
    pub fn new(
        settings: &HashMap<String, String>,
        private: bool,
        cx: &mut Context<BrowserWindow>,
    ) -> Self {
        let setting = |name: &str| settings.get(name).map(String::as_str);
        let kind = setting(KIND)
            .and_then(Kind::from_setting)
            .unwrap_or_default();
        let is_on = setting(ON) != Some("off");
        let gap = setting(CARE_GAP).and_then(|gap| gap.parse().ok());
        Self {
            it: is_on.then(|| chosen(settings, kind, private)),
            kind,
            quiet: is_quiet(settings),
            left_paper: None,
            name: cx.new(|cx| TextInput::new("Its name", cx)),
            timer: None,
            frames: false,
            is_watched: false,
            perch: Rc::default(),
            pressed: None,
            care: Care {
                on: setting(CARE) != Some("off"),
                not: setting(CARE_NOT)
                    .map(|sites| sites.lines().map(str::to_owned).collect())
                    .unwrap_or_default(),
                gap: gap.unwrap_or(SHORTEST_GAP).clamp(SHORTEST_GAP, LONGEST_GAP),
                measure_at: CARE_EVERY,
                offer_at: CARE_EVERY,
                heavy_mb: HEAVY_MB,
            },
            shown: Cell::default(),
            drawn_at: Rc::default(),
            perch_seen: Rc::default(),
            stage_width: None,
            stage_kind: None,
            aside: None,
            ledge_x: 25.,
            travel: None,
            feet: Rc::default(),
            pretended: None,
            tabs: 1,
        }
    }

    /// For tests: the next step comes at once.
    pub fn rest(&mut self) {
        self.timer = None;
        self.frames = false;
    }

    pub fn cares(&self) -> bool {
        self.care.on
    }

    pub fn handed_over(&self) -> u32 {
        self.it.as_ref().map_or(0, Companion::handed_over)
    }
}

impl BrowserWindow {
    /// Listens to the same events that any other part of dash could.
    pub(super) fn tell_companion(
        &mut self,
        event: &BrowserEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let news = match *event {
            BrowserEvent::DownloadStarted(_) => News::DownloadStarted,
            BrowserEvent::DownloadFinished { ok, .. } => News::DownloadEnded(ok),
            BrowserEvent::TabSlept {
                tab,
                unloaded: false,
            } => News::TabSlept(tab),
            BrowserEvent::TabWoke(tab) => News::TabWoke(tab),
            BrowserEvent::DataDeleted(_, true) => News::TaskDone,
            _ => return,
        };
        self.tell_news(news, window, cx);
    }

    pub(super) fn tell_news(&mut self, news: News, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.started.elapsed();
        if let Some(it) = &mut self.company.it {
            it.tell(news, now);
            self.move_companion(window, cx);
        }
    }

    /// Call after anything that it may react to. Costs nothing if it does not.
    pub(super) fn update_companion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Of a muted tab there is nothing to hear.
        let heard = |id: &TabId| self.tabs.get(*id).is_some_and(|tab| !tab.muted);
        let playing = self.live.iter();
        let playing = playing
            .filter(|(_, live)| live.playing)
            .any(|(id, _)| heard(id));
        let offline = self
            .active_live()
            .is_some_and(|live| live.problem == Some(engine::LoadProblem::Offline));
        let tabs = self.tabs.list().len();
        let all_closed = tabs == 1 && self.company.tabs > 1 && self.tabs.active().url.is_empty();
        self.company.tabs = tabs;
        let now = self.started.elapsed();
        let awake = self.companion_awake(window);
        let heavy = match self.company.it.as_ref().map(Companion::mood) {
            Some(Mood::Caring(id)) => Some(id),
            _ => None,
        };
        let napping_on = match self.company.it.as_ref().map(Companion::mood) {
            Some(Mood::Napping(id)) => Some(id),
            _ => None,
        };
        let gone = napping_on.filter(|&id| self.tabs.get(id).is_none_or(|tab| !tab.is_asleep()));
        let settled = heavy.is_some_and(|id| {
            let tab = self.tabs.get(id);
            tab.is_none_or(Tab::is_asleep) || self.tabs.active().id == id
        });
        let Some(it) = &mut self.company.it else {
            return;
        };
        it.tell(News::Playing(playing), now);
        it.tell(News::Offline(offline), now);
        if settled {
            it.tell(News::HeavyTabSettled, now);
        }
        if let Some(gone) = gone {
            it.tell(News::TabWoke(gone), now);
        }
        if all_closed {
            it.tell(News::AllTabsClosed, now);
        }
        let moves = self.company.timer.is_some() || self.company.frames;
        if !awake {
            // It freezes as it is.
            self.company.timer = None;
            self.company.frames = false;
            self.company.pressed = None;
        } else if !moves || all_closed || it.is_outdated(now) {
            self.move_companion(window, cx);
        }
    }

    /// Nothing about it runs while nobody can see it.
    fn companion_awake(&self, window: &Window) -> bool {
        self.is_focused(window)
            && !self.is_fullscreen()
            && !self.pc.is_playing()
            && self.room(window).is_some()
    }

    fn move_companion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.company.timer = None;
        let has_begun = std::mem::take(&mut self.company.frames);
        if !self.companion_awake(window) {
            return;
        }
        let now = self.started.elapsed();
        let (Some(room), Some(it)) = (self.room(window), &mut self.company.it) else {
            return;
        };
        let before = it.mood();
        let next = it.step(now, room);
        // There, or something more important came up.
        if !it.is_sent() && !matches!(next, Next::Frame) {
            self.company.left_paper = None;
        }
        let has_changed = it.mood() != before;
        let ignored = it.was_ignored();
        if ignored {
            self.care_later(2);
        }
        match next {
            Next::Never => {}
            Next::Frame => {
                self.company.frames = true;
                // From then on it is drawn only when it is somewhere else.
                if !has_begun {
                    cx.notify();
                }
            }
            Next::After(wait) => {
                let wait = wait.max(Duration::from_millis(16));
                let timer = cx.background_executor().timer(wait);
                self.company.timer = Some(cx.spawn_in(window, async move |this, cx| {
                    timer.await;
                    until_free(cx.window_handle(), cx).await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.move_companion(window, cx);
                    });
                }));
            }
        }
        if has_changed || self.looks_new(window) {
            cx.notify();
        }
    }

    /// Whether another picture would be seen now than the one on screen. While it walks, most
    /// refreshes of a fast screen fall between two pixels.
    fn looks_new(&self, window: &Window) -> bool {
        let now = self.started.elapsed();
        self.company.it.as_ref().is_some_and(|it| {
            let picture = self.at_home(it.picture(now, self.is_companion_still()), window);
            self.company.shown.get() != Some(self.on_screen(picture, window))
        })
    }

    /// The same picture with its place in pixels of the screen, as `companion::paint` rounds it.
    fn on_screen(&self, mut picture: Picture, window: &Window) -> Picture {
        let scale = window.scale_factor();
        let unit = companion::device_dot(self.dot(window), scale);
        let ground = self.ground(window);
        picture.x = (f32::from(ground.x) * scale + picture.x * unit).round();
        picture.up = (f32::from(ground.y) * scale - picture.up * unit).round();
        picture
    }

    /// Once for every frame, before the window is drawn.
    pub(super) fn companion_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Its row says so again each time it is drawn, or the place is gone.
        let perch = self.company.perch.take();
        let mut has_moved = self.company.perch_seen.replace(perch) != perch;
        has_moved |= self.change_stage(window);
        if let Some(aside) = self.company.aside.take() {
            self.companion_aside(aside, window);
        }
        has_moved |= self.company.it.as_ref().is_some_and(Companion::is_sent);
        if self.company.frames || has_moved {
            self.move_companion(window, cx);
        }
        let now = self.started.elapsed();
        let travel = &mut self.company.travel;
        travel.take_if(|travel| now >= travel.since + TRAVEL);
        if self.company.travel.is_some() {
            motion::next_frame(window);
        } else if self.company.frames {
            self.watch_companion(window, cx);
        }
    }

    /// Looks at each refresh of the screen whether it is somewhere else now. It moves by its
    /// own large pixels, so most refreshes have nothing new to draw.
    fn watch_companion(&mut self, window: &Window, cx: &mut Context<Self>) {
        // The window is drawn for other reasons too, and one look for each refresh is enough.
        if std::mem::replace(&mut self.company.is_watched, true) {
            return;
        }
        let view = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = view.update(cx, |this, cx| {
                this.company.is_watched = false;
                if !this.company.frames || this.company.travel.is_some() {
                    return;
                }
                this.move_companion(window, cx);
                // If it is somewhere else, the window is drawn, and that looks again.
                if !this.looks_new(window) {
                    this.watch_companion(window, cx);
                }
            });
        });
    }

    /// It comes to the page of a new tab, and goes home when that is left. Returns
    /// whether it has to do either.
    fn change_stage(&mut self, window: &Window) -> bool {
        let stage = self.stage(window);
        let now = self.started.elapsed();
        let unit = companion::device_dot(self.dot(window), window.scale_factor());
        let width = stage.map(|stage| f32::from(stage.width) * window.scale_factor() / unit);
        let before = std::mem::replace(&mut self.company.stage_width, width);
        let kind = self.company.it.as_ref().map(|it| it.kind);
        let other = std::mem::replace(&mut self.company.stage_kind, kind) != kind;
        // Another one has another seat.
        if let (Some(_), Some(width)) = (before, width)
            && other
            && let Some(it) = &mut self.company.it
        {
            it.put(Stage::seat(width, it.kind), now);
            self.company.travel = None;
            return true;
        }
        if let (Some(before), Some(width)) = (before, width)
            && before != width
            && let Some(it) = &mut self.company.it
        {
            // Its own pixels are larger or smaller now, so the same number is another place.
            let place = it.x() / before * width;
            it.put(place, now);
            self.company.travel = None;
            return true;
        }
        if before.is_some() == width.is_some() {
            return false;
        }
        let Some(it) = &mut self.company.it else {
            return false;
        };
        match width {
            Some(width) => {
                self.company.ledge_x = it.x();
                it.put(Stage::seat(width, it.kind), now);
            }
            None => it.put(self.company.ledge_x, now),
        }
        it.watch(None, now);
        self.company.travel = None;
        if !self.is_companion_still()
            && let Some((from, dot)) = self.company.feet.get()
        {
            let since = now;
            self.company.travel = Some(Travel { since, from, dot });
        }
        true
    }

    /// The list below the search box is open, or no longer.
    fn companion_aside(&mut self, aside: bool, window: &Window) {
        let Some(stage) = self.stage(window) else {
            return;
        };
        let scale = window.scale_factor();
        let width = f32::from(stage.width) * scale / companion::device_dot(stage.dot, scale);
        if let Some(it) = &mut self.company.it {
            it.send(if aside {
                width * Stage::ASIDE
            } else {
                Stage::seat(width, it.kind)
            });
        }
    }

    /// It looks at this place on the page. Only while it is there itself.
    pub(super) fn companion_watches(
        &mut self,
        place: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.stage(window).is_none() || self.is_companion_still() {
            return;
        }
        let scale = window.scale_factor();
        let unit = companion::device_dot(self.dot(window), scale) / scale;
        let ground = self.ground(window);
        let now = self.started.elapsed();
        let Some(it) = &mut self.company.it else {
            return;
        };
        let place = place.map(|at| {
            (
                f32::from(at.x - ground.x) / unit,
                f32::from(ground.y - at.y) / unit,
            )
        });
        it.watch(place, now);
        self.move_companion(window, cx);
        cx.notify();
    }

    /// Not sitting at a heavy tab, and there at all.
    pub(super) fn companion_is_free(&self) -> bool {
        let it = self.company.it.as_ref();
        it.is_some_and(|it| !matches!(it.mood(), Mood::Caring(_)))
    }

    // Its place

    fn dot(&self, window: &Window) -> f32 {
        if let Some(stage) = self.stage(window) {
            return stage.dot;
        }
        match self.layout {
            Layout::Vertical if !self.is_slim() => LEDGE_DOT,
            _ => SMALL_DOT,
        }
    }

    /// The left end of the ground it stands on.
    fn ground(&self, window: &Window) -> Point<Pixels> {
        if let Some(stage) = self.stage(window) {
            return point(stage.left, stage.ground);
        }
        let size = window.viewport_size();
        match self.layout {
            Layout::Vertical => point(
                theme::SPACE_2,
                size.height - theme::STATUS_HEIGHT - theme::LEDGE_LINE,
            ),
            Layout::Horizontal => point(
                size.width
                    - theme::WINDOW_BUTTON * 3.
                    - px(super::strip::GAP) * 2.
                    - super::strip::DRAG
                    - self.strip_space(window),
                theme::STRIP_HEIGHT,
            ),
        }
    }

    /// In a call or before a camera, nothing jumps about for fun.
    pub(super) fn is_filmed(&self) -> bool {
        self.tabs.in_call()
    }

    /// Windows shows few animations, or the user wants it quiet.
    fn is_companion_still(&self) -> bool {
        self.reduced_motion || self.company.quiet
    }

    /// What it sits on at the page of a new tab: the middle in its own pixels, how high it is,
    /// and the pieces. It belongs to the scene and is hidden with it.
    fn home(&self, window: &Window) -> Option<(f32, f32, Vec<companion::Block>)> {
        let theme = Theme::of(window);
        if self.shows_welcome() || !self.has_scene(theme) {
            return None;
        }
        let stage = self.stage(window)?;
        let scale = window.scale_factor();
        let width = f32::from(stage.width) * scale / companion::device_dot(stage.dot, scale);
        let kind = self.company.it.as_ref()?.kind;
        let middle = Stage::seat(width, kind);
        let (high, blocks) = companion::home(self.choices.looks.look, theme.is_dark(), kind);
        // On a high one, its ears need room below the toolbar.
        let above = stage.ground - self.page_origin().1;
        let fits = high <= 5. || above >= px((super::new_tab::HIGH + high) * stage.dot);
        fits.then_some((middle, high, blocks))
    }

    /// The same picture, but standing on that and not in it.
    fn at_home(&self, mut picture: Picture, window: &Window) -> Picture {
        if let Some((middle, high, _)) = self.home(window)
            && !picture.small
        {
            let it = self.company.it.as_ref();
            let wide = it.map_or(0., |it| companion::wide(it.kind));
            let rise = companion::rise(high, picture.x - middle, wide);
            let is_up = it.is_some_and(Companion::is_up);
            picture.up = if is_up {
                picture.up.max(rise)
            } else {
                picture.up + rise
            };
        }
        picture
    }

    /// Where it can walk, if there is room for it.
    fn room(&self, window: &Window) -> Option<Room> {
        let ground = self.ground(window);
        let stage = self.stage(window);
        let (width, height, drop) = match self.layout {
            _ if let Some(stage) = stage => (stage.width, ground.y - theme::TOOLBAR_HEIGHT, None),
            Layout::Vertical => {
                let above = theme::TOOLBAR_HEIGHT + px(40.);
                let width = self.side_width - theme::SPACE_2 * 2.;
                (width, ground.y - above, None)
            }
            Layout::Horizontal => {
                let free = self.strip_space(window);
                let free = Some(free).filter(|&free| free >= NARROWEST)?;
                (free, px(6.), Some((free - DROP_LEFT).max(px(0.))))
            }
        };
        let scale = window.scale_factor();
        let device = companion::device_dot(self.dot(window), scale);
        let dots = |length: Pixels| f32::from(length) * scale / device;
        let view = self.tab_scroll.bounds();
        let perch = self.company.perch_seen.get();
        // Not on a tab that has been scrolled away.
        let perch = perch.filter(|_| stage.is_none()).filter(|place| {
            place.bottom() <= view.bottom() + px(1.) && place.top() >= view.top() - px(1.)
        });
        // On the search box, all of a wide one stays above it.
        let kind = self.company.it.as_ref().filter(|_| stage.is_some());
        let side = kind.map_or(companion::SIDE, |it| companion::wide(it.kind) / 2.);
        Some(Room {
            side,
            width: dots(width),
            height: dots(height).max(0.),
            still: self.is_companion_still(),
            tiny: stage.is_none() && (self.layout == Layout::Horizontal || self.is_slim()),
            drop: drop.map(dots),
            perch: perch.map(|place| {
                (
                    dots(place.center().x - ground.x),
                    dots(ground.y - place.bottom() + px(1.)),
                )
            }),
        })
    }

    /// The free width right of the new-tab button.
    fn strip_space(&self, window: &Window) -> Pixels {
        // Between the tabs, and before what the window is dragged by.
        let gap = px(super::strip::GAP);
        let count = self.tabs.list().iter().filter(|tab| !tab.pinned).count();
        self.strip_room(window) - (theme::STRIP_TAB_WIDTH + gap) * count as f32 - gap
    }

    /// The space in the row of the tab that it sits at. Any other tab has none.
    pub(super) fn perch(&self, tab: &Tab) -> Option<AnyElement> {
        let it = self.company.it.as_ref()?;
        if it.wants_perch() != Some(tab.id) || tab.pinned || self.company.stage_width.is_some() {
            return None;
        }
        let place = self.company.perch.clone();
        let seen = self.company.perch_seen.clone();
        let note = move |bounds: Bounds<Pixels>, window: &mut Window, _: &mut gpui::App| {
            place.set(Some(bounds));
            if seen.get() != Some(bounds) {
                window.request_animation_frame();
            }
        };
        let gap = div().w(PERCH).h_full().flex_none();
        Some(
            gap.child(canvas(note, |_, _, _, _| {}).size_full())
                .into_any_element(),
        )
    }

    /// For the sidebar: the line it stands on, and what it is up to.
    pub(super) fn sidebar_ledge(
        &self,
        theme: &'static Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let status = self.company.it.as_ref()?.status();
        let slim = self.is_slim();
        let foot = div()
            .flex_none()
            .child(
                self.companion_button(theme, cx)
                    .w_full()
                    .h(theme::LEDGE_HEIGHT),
            )
            // Without anybody on it, the line looks like something forgotten.
            .child(
                div()
                    .h(theme::LEDGE_LINE)
                    .rounded_full()
                    .when(!self.company.stage_width.is_some(), |line| {
                        line.bg(theme.border)
                    }),
            )
            .child(
                div()
                    .id("status")
                    .role(Role::Status)
                    .h(theme::STATUS_HEIGHT)
                    .px(theme::SPACE_2)
                    .flex()
                    .items_center()
                    .text_size(theme::TEXT_SMALL)
                    .text_color(theme.muted)
                    // There is no room to read it. Its button says the same.
                    .when(!slim, |foot| foot.child(div().truncate().child(status))),
            );
        Some(foot.into_any_element())
    }

    /// What the theme shows around the ledge. It is never behind a tab: it is as high as the
    /// place that the companion has there, and gone when the tabs need more than the rest.
    pub(super) fn ledge_scene(&self, theme: &'static Theme) -> Option<AnyElement> {
        const LEAST: Pixels = px(168.);
        let look = self.choices.looks.look;
        let shows = look.has_ledge_scene()
            && self.may_have_scenes(theme)
            && self.company.it.is_some()
            && !self.is_slim()
            && self.side_width >= LEAST;
        if !shows {
            return None;
        }
        let list = self.tab_scroll.clone();
        let is_free = move || list.max_offset().y <= px(0.5);
        let scene = crate::scene::side_scene(look, theme, LEDGE_DOT, is_free);
        let place = div()
            .absolute()
            .left(theme::SPACE_2)
            .right(theme::SPACE_2)
            .bottom(theme::STATUS_HEIGHT + theme::LEDGE_LINE)
            .h(theme::LEDGE_HEIGHT);
        Some(place.child(scene.size_full()).into_any_element())
    }

    /// For the strip: the rest of the row.
    pub(super) fn strip_ledge(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.company.it.as_ref()?;
        if self.strip_space(window) < NARROWEST {
            return None;
        }
        let area = self
            .companion_button(theme, cx)
            .w(self.strip_space(window))
            .h_full()
            // Beside the companion, which holds its own place.
            .window_control_area(gpui::WindowControlArea::Drag)
            .flex_none();
        Some(area.into_any_element())
    }

    /// For the keyboard and for screen readers. The pointer is watched where it is drawn.
    fn companion_button(
        &self,
        theme: &'static Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let label: SharedString = match &self.company.it {
            None => "".into(),
            Some(it) => {
                let status = it.status();
                let kind = it.kind.title().to_lowercase();
                format!("{}, the {kind}. {status}", it.name).into()
            }
        };
        div()
            .id("companion")
            .role(Role::Button)
            .aria_label(label)
            .tab_index(0)
            .rounded(theme.shape.radius)
            .border_2()
            .border_color(gpui::transparent_black())
            .focus_visible(|place| place.border_color(theme.accent))
            .on_click(cx.listener(|this, event: &gpui::ClickEvent, window, cx| {
                if event.is_keyboard() {
                    let at = this.company.drawn_at.get();
                    this.companion_clicked(at, window, cx);
                }
            }))
    }

    /// Above everything else in the window, because it can be lifted and sits on tabs.
    pub(super) fn companion(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.room(window)?;
        let now = self.started.elapsed();
        let (dot, ground) = (self.dot(window), self.ground(window));
        let travel = self.company.travel;
        let still = self.is_companion_still();
        let it = self.company.it.as_ref()?;
        let mut picture = self.at_home(it.picture(now, still), window);
        let home = self.home(window);
        let left_paper = self.company.left_paper;
        let theme = Theme::of(window);
        let on_screen = self.on_screen(picture, window);
        let it = self.company.it.as_mut()?;
        if let Some(travel) = travel {
            picture = picture.leaping(travel.from.x > ground.x + px(picture.x * dot));
        }
        let runs = it.runs(&picture);
        let half = companion::wide(it.kind) / 2.;
        self.company.shown.set(Some(on_screen));
        let view = cx.entity();
        let drawn_at = self.company.drawn_at.clone();
        let last_feet = self.company.feet.clone();
        let paint = move |_: Bounds<Pixels>, (): (), window: &mut Window, _: &mut gpui::App| {
            let scale = window.scale_factor();
            let unit = companion::device_dot(dot, scale) / scale;
            let feet = point(
                ground.x + px(picture.x * unit),
                ground.y - px(picture.up * unit),
            );
            let middle = if picture.small { 8. } else { 16. };
            drawn_at.set(point(feet.x, feet.y - px(middle * unit)));
            let mut size = if picture.small { SMALL_DOT } else { dot };
            let mut at = feet;
            if let Some(travel) = travel {
                let part = now.saturating_sub(travel.since).as_secs_f32() / TRAVEL.as_secs_f32();
                let part = part.clamp(0., 1.);
                let done = part * part * (3. - 2. * part);
                size = travel.dot + (size - travel.dot) * done;
                let arc = px((part * std::f32::consts::PI).sin() * ARC);
                at = travel.from + (feet - travel.from) * done - point(px(0.), arc);
            } else {
                last_feet.set(Some((feet, size)));
            }
            if let Some((middle, _, blocks)) = &home {
                for &(x, y, wide, high, color, part) in blocks {
                    let x = middle - half + x;
                    let block = Bounds::new(
                        point(
                            px((f32::from(ground.x) * scale).round() / scale + x * unit),
                            px((f32::from(ground.y) * scale).round() / scale - (y + high) * unit),
                        ),
                        gpui::size(px(wide * unit), px(high * unit)),
                    );
                    let color = gpui::Rgba {
                        a: part,
                        ..gpui::rgb(color)
                    };
                    window.paint_quad(gpui::fill(block, color));
                }
            }
            if let Some(x) = left_paper {
                folded_paper(
                    point(ground.x + px(x * unit), ground.y),
                    unit,
                    theme,
                    window,
                );
            }
            companion::paint(&runs, at.x, at.y, size, picture.mirrored, window);
            Self::watch_pointer(&view, ground, unit, window);
        };
        let overlay = canvas(|_, _, _| {}, paint).absolute().inset_0().size_full();
        if self.layout == Layout::Vertical || self.company.stage_width.is_some() {
            return Some(overlay.into_any_element());
        }
        // In the title bar, pressing it must not move the window.
        let unit = companion::device_dot(dot, window.scale_factor()) / window.scale_factor();
        let (wide, high) = (px(44. * unit), px(32. * unit));
        let body = div()
            .absolute()
            .left(ground.x + px(picture.x * unit) - wide / 2.)
            .top(ground.y - px(picture.up * unit) - high)
            .w(wide)
            .h(high)
            .occlude();
        let both = div().absolute().inset_0().child(body).child(overlay);
        Some(both.into_any_element())
    }

    // The pointer

    fn watch_pointer(view: &Entity<Self>, ground: Point<Pixels>, unit: f32, window: &mut Window) {
        let dots = move |at: Point<Pixels>| {
            (
                f32::from(at.x - ground.x) / unit,
                f32::from(ground.y - at.y) / unit,
            )
        };
        let this = view.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if !phase.capture() {
                return;
            }
            let at = dots(event.position);
            let is_held = this.update(cx, |this, cx| {
                this.pointer_moved(event, at, window, cx);
                this.company.pressed.is_some()
            });
            if is_held {
                cx.stop_propagation();
            }
        });
        let this = view.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if !phase.capture() {
                return;
            }
            let at = dots(event.position);
            let taken = this.update(cx, |this, cx| this.pointer_pressed(event, at, window, cx));
            if taken {
                cx.stop_propagation();
            }
        });
        let this = view.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase.capture() && event.button == MouseButton::Left {
                this.update(cx, |this, cx| {
                    this.pointer_released(event.position, window, cx)
                });
            }
        });
    }

    fn pointer_moved(
        &mut self,
        event: &MouseMoveEvent,
        at: (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.companion_awake(window) || self.is_companion_still() {
            return;
        }
        let now = self.started.elapsed();
        let Some(room) = self.room(window) else {
            return;
        };
        let is_down = event.pressed_button == Some(MouseButton::Left);
        if !is_down && self.company.pressed.is_some() {
            // The button came up outside the window.
            self.pointer_released(event.position, window, cx);
            return;
        }
        let pressed = self.company.pressed;
        let Some(it) = &mut self.company.it else {
            return;
        };
        if let Some(start) = pressed {
            let way = event.position - start;
            if it.is_held() || f32::from(way.x).hypot(f32::from(way.y)) > LIFT {
                it.hold(at.0, at.1, room, now);
                self.move_companion(window, cx);
                cx.notify();
            }
            return;
        }
        if is_down {
            // A tab is being dragged, or text is being marked.
            return;
        }
        // Far outside is how the window says that the pointer has left. That is no fast hand.
        let has_left = event.position.x < px(-5_000.);
        let picture = it.picture(now, false);
        let picture = self.at_home(picture, window);
        let Some(it) = &mut self.company.it else {
            return;
        };
        let from_middle = (at.0 - picture.x, at.1 - picture.up);
        if it.pointer((!has_left).then_some(from_middle), now) {
            self.move_companion(window, cx);
            cx.notify();
        }
    }

    fn pointer_pressed(
        &mut self,
        event: &MouseDownEvent,
        at: (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.is_fullscreen() || self.room(window).is_none() {
            return false;
        }
        let now = self.started.elapsed();
        let Some(it) = &self.company.it else {
            return false;
        };
        let picture = self.at_home(it.picture(now, self.is_companion_still()), window);
        if !it.is_at(at.0 - picture.x, at.1 - picture.up) {
            return false;
        }
        match event.button {
            MouseButton::Left => self.company.pressed = Some(event.position),
            MouseButton::Right => self.show_companion_menu(event.position, window, cx),
            _ => return false,
        }
        true
    }

    fn pointer_released(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.company.pressed.take().is_none() {
            return;
        }
        let now = self.started.elapsed();
        if let Some(it) = &mut self.company.it
            && it.is_held()
        {
            it.let_go(now);
            self.move_companion(window, cx);
            cx.notify();
            return;
        }
        self.companion_clicked(at, window, cx);
    }

    pub(super) fn companion_clicked(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.started.elapsed();
        let Some(it) = &mut self.company.it else {
            return;
        };
        if let Mood::Caring(tab) = it.mood() {
            self.offer_sleep(tab, at, window, cx);
            return;
        }
        it.poke(now);
        self.move_companion(window, cx);
        cx.notify();
    }

    fn show_companion_menu(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(it) = &self.company.it else { return };
        let mut rows = vec![Row::Note(it.name.clone().into()), Row::Separator];
        if !self.private {
            rows.push(Row::new("Choose another", "", Choice::CompanionSettings));
        }
        rows.push(Row::new(
            "Send home",
            "",
            Choice::Run(Command::SwitchCompanion),
        ));
        self.show_popup(Anchor::Pointer(at), rows, None, window, cx);
    }

    // Looking after the PC

    /// Every two seconds, as long as dash runs.
    pub(super) fn tick_companion(
        &mut self,
        night: bool,
        away: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.started.elapsed();
        let awake = self.companion_awake(window);
        let (night, away) = self.company.pretended.unwrap_or((night, away));
        let Some(it) = &mut self.company.it else {
            return;
        };
        if it.set_hours(night, away, now) && awake {
            self.move_companion(window, cx);
        }
        let care = &mut self.company.care;
        if care.on && awake && !away && now >= care.measure_at.max(care.offer_at) {
            care.measure_at = now + CARE_EVERY;
            self.measure_memory();
        }
    }

    /// New figures. Is there a tab that is worth a word?
    pub(super) fn care_for_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.started.elapsed();
        let care = &self.company.care;
        let is_free = self
            .company
            .it
            .as_ref()
            .is_some_and(|it| it.mood() == Mood::Idle);
        if !care.on || now < care.offer_at || !is_free || !self.companion_awake(window) {
            return;
        }
        let active = self.tabs.active().id;
        let heavy = self.tabs.list().iter().filter(|tab| {
            tab.id != active
                && !tab.pinned
                && !tab.is_asleep()
                && tab.awake_mb.is_some_and(|mb| mb >= care.heavy_mb)
                && !care.not.contains(site(&tab.url))
                && !self.sleep.keeps_awake(&tab.url)
                && self.tabs.busy(tab.id).is_none()
        });
        let Some(tab) = heavy.max_by_key(|tab| tab.awake_mb).map(|tab| tab.id) else {
            return;
        };
        self.care_later(1);
        self.company.perch.set(None);
        self.tell_news(News::HeavyTab(tab), window, cx);
    }

    /// The next offer comes after so many times the usual pause.
    fn care_later(&mut self, times: u32) {
        let care = &mut self.company.care;
        care.offer_at = self.started.elapsed() + Duration::from_secs(care.gap * 60) * times;
    }

    fn offer_sleep(
        &mut self,
        tab: TabId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(it) = self.tabs.get(tab) else { return };
        let mb = it.awake_mb.unwrap_or_default();
        let rows = vec![
            Row::Title(tab_label(it).to_owned().into()),
            Row::Note(format!("uses about {mb} MB, more than any other tab").into()),
            Row::Separator,
            Row::new(
                "Put it to sleep",
                "Nothing is lost",
                Choice::Care(tab, true),
            ),
            Row::new(
                "No, leave it",
                "Not asked again here",
                Choice::Care(tab, false),
            ),
        ];
        self.show_popup(Anchor::Pointer(at), rows, None, window, cx);
    }

    pub(super) fn answer_care(
        &mut self,
        tab: TabId,
        sleep: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if sleep {
            self.set_care_gap(SHORTEST_GAP);
            self.change_tab(tab, crate::popup::TabAction::SleepNow, window, cx);
        } else if let Some(url) = self.tabs.get(tab).map(|tab| tab.url.clone()) {
            // Not for this site again, and more seldom for all.
            self.company.care.not.insert(site(&url).to_owned());
            let sites: Vec<&str> = self.company.care.not.iter().map(String::as_str).collect();
            let sites = sites.join("\n");
            self.save_setting(CARE_NOT, sites);
            self.set_care_gap(self.company.care.gap * 2);
        }
        self.care_later(1);
        self.tell_news(News::HeavyTabSettled, window, cx);
    }

    fn set_care_gap(&mut self, minutes: u64) {
        let gap = minutes.clamp(SHORTEST_GAP, LONGEST_GAP);
        if gap != self.company.care.gap {
            self.company.care.gap = gap;
            self.save_setting(CARE_GAP, gap.to_string());
        }
    }

    /// For tests. Until dash ends, Windows is not asked again.
    pub(super) fn pretend_hours(
        &mut self,
        night: bool,
        away: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.company.pretended = Some((night, away));
        self.tick_companion(night, away, window, cx);
    }

    /// Where it was drawn last, if it is there.
    pub(super) fn companion_place(&self, window: &Window) -> Option<(i32, i32, &'static str)> {
        let doing = self.company.it.as_ref()?.doing();
        self.room(window)?;
        let at = self.company.drawn_at.get();
        Some((f32::from(at.x) as i32, f32::from(at.y) as i32, doing))
    }

    /// For tests: anything above this is heavy, and it looks now.
    pub(super) fn care_now(&mut self, heavy_mb: u32) {
        let care = &mut self.company.care;
        care.heavy_mb = heavy_mb;
        care.offer_at = Duration::ZERO;
        self.measure_memory();
    }

    pub(super) fn switch_care(&mut self, on: bool, cx: &mut Context<Self>) {
        self.company.care.on = on;
        self.save_setting(CARE, if on { "on" } else { "off" });
        if on {
            // Whoever turns it on again wants to hear of all of them.
            self.company.care.not.clear();
            self.save_setting(CARE_NOT, "");
            self.set_care_gap(SHORTEST_GAP);
        }
        cx.notify();
    }

    // Choosing it

    pub(super) fn switch_companion(
        &mut self,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.company.it.is_some() == on || (!on && self.guide_stops_leaving(window, cx)) {
            return;
        }
        self.save_setting(ON, if on { self.liveliness() } else { "off" });
        self.renew_companion(on, window, cx);
    }

    pub(super) fn choose_companion(
        &mut self,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.company.it.as_ref().is_some_and(|it| it.kind == kind) {
            return;
        }
        self.company.kind = kind;
        self.save_setting(KIND, kind.setting());
        self.save_setting(ON, self.liveliness());
        let paper = self.leaves_paper(window);
        self.renew_companion(true, window, cx);
        if let (Some((from, to)), Some(it)) = (paper, &mut self.company.it) {
            // The paper stays where it was, and the new one comes and takes it.
            it.put(from, self.started.elapsed());
            it.send(to);
            self.company.left_paper = Some(to);
            self.move_companion(window, cx);
        }
    }

    fn liveliness(&self) -> &'static str {
        if self.company.quiet { QUIET } else { "on" }
    }

    /// Where the present one leaves the paper with the steps, and from where the next one comes.
    fn leaves_paper(&self, window: &Window) -> Option<(f32, f32)> {
        let it = self.company.it.as_ref()?;
        let is_there = self.has_open_guide()
            && self.has_paper(window)
            && self.company.stage_width.is_none()
            && it.mood() == Mood::Idle
            && !self.is_companion_still()
            && self.companion_awake(window);
        let room = self.room(window).filter(|_| is_there)?;
        let to = it.x();
        // From the side with more room.
        let from = if to > room.width / 2. { 0. } else { room.width };
        Some((from, to))
    }

    pub(super) fn make_quiet(&mut self, quiet: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.company.quiet == quiet {
            return;
        }
        self.company.quiet = quiet;
        if self.company.it.is_some() {
            self.save_setting(ON, self.liveliness());
        }
        self.company.left_paper = None;
        self.company.travel = None;
        self.move_companion(window, cx);
        cx.notify();
    }

    fn renew_companion(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let new = on.then(|| chosen(&self.settings, self.company.kind, self.private));
        let old = std::mem::replace(&mut self.company.it, new);
        if let (Some(old), Some(new)) = (old, &mut self.company.it) {
            new.takes_over(&old);
        }
        self.company.timer = None;
        self.company.frames = false;
        self.show_companion_name(window, cx);
        self.tell_helper();
        self.tell_news(News::TaskDone, window, cx);
        self.update_companion(window, cx);
        cx.notify();
    }

    pub(super) fn choose_coat(&mut self, coat: usize, cx: &mut Context<Self>) {
        self.save_setting(self.company.kind.coat_setting(), coat.to_string());
        if let Some(it) = &mut self.company.it {
            it.coat = coat;
        }
        cx.notify();
    }

    /// The coat that this one would have.
    pub(super) fn coat_of(&self, kind: Kind) -> usize {
        let coat = self.settings.get(kind.coat_setting());
        coat.and_then(|coat| coat.parse().ok()).unwrap_or(0)
    }

    pub(super) fn show_companion_name(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(it) = &self.company.it {
            let name = it.name.clone();
            self.company
                .name
                .update(cx, |input, cx| input.set_text(&name, window, cx));
        }
    }

    pub(super) fn companion_named(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.company.name.focus_handle(cx).is_focused(window) {
            return;
        }
        let kind = self.company.kind;
        let name = tidy_name(self.company.name.read(cx).text(), kind);
        // An empty field is no choice, so the usual name may change later.
        let is_empty = self.company.name.read(cx).text().trim().is_empty();
        let saved = if is_empty {
            String::new()
        } else {
            name.clone()
        };
        self.save_setting(kind.name_setting(), saved);
        if let Some(it) = &mut self.company.it {
            it.name = name;
        }
        self.tell_helper();
        cx.notify();
    }
}

/// Folded once, on the ledge.
fn folded_paper(at: Point<Pixels>, unit: f32, theme: &Theme, window: &mut Window) {
    let mut block = |x: f32, y: f32, wide: f32, high: f32, color: gpui::Rgba| {
        let corner = point(at.x + px(x * unit), at.y - px((y + high) * unit));
        let size = gpui::size(px(wide * unit), px(high * unit));
        window.paint_quad(gpui::fill(Bounds::new(corner, size), color));
    };
    block(-5., 0., 10., 7., theme.muted);
    block(-4., 1., 8., 5., theme.raised);
    block(-4., 3., 8., 1., theme.border);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_always_fits() {
        assert_eq!(tidy_name("  ", Kind::Owl), Kind::Owl.usual_name());
        assert_eq!(tidy_name(" Mochi ", Kind::Cat), "Mochi");
        let long = "a name that never seems to end";
        assert_eq!(tidy_name(long, Kind::Cat).chars().count(), 20);
    }

    #[test]
    fn every_companion_keeps_its_own_coat_and_name() {
        let settings: HashMap<String, String> = [
            ("coat-rhino", "2"),
            ("name-rhino", "Bruno"),
            ("coat-owl", "no number"),
        ]
        .map(|(name, value)| (name.into(), value.into()))
        .into();
        let rhino = chosen(&settings, Kind::Rhino, false);
        assert_eq!((rhino.coat, rhino.name.as_str()), (2, "Bruno"));
        let owl = chosen(&settings, Kind::Owl, false);
        assert_eq!((owl.coat, owl.name.as_str()), (0, "Tuli"));
        for kind in Kind::ALL {
            assert_eq!(Kind::from_setting(kind.setting()), Some(kind));
        }
    }
}
