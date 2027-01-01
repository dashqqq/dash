//! The settings page. Every change works at once and is saved.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use engine::{Data, EngineCommand, Preference, Preferences};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ClickEvent, Context, Entity, FocusHandle, Focusable,
    FontWeight, PathPromptOptions, Pixels, Point, Rgba, Role, SharedString, Stateful, Window,
    WindowBackgroundAppearance, canvas, div, point, prelude::*, px,
};

use super::{BrowserWindow, Timer, popup::Anchor, sleep::after};
use crate::{
    Action,
    address::{ENGINES, SearchEngine},
    blocker,
    commands::{Command, TileDown, TileLeft, TileRight, TileUp},
    companion::{self, Kind, News},
    controls::{
        field, icon, icon_button, main_button, quiet_button, segments, switch, text_button, title,
    },
    icons,
    motion::{self, surface},
    popup::{Choice, Row},
    scene::small_scene,
    scrolling::Smooth,
    speeds::Pace,
    text_input::TextInput,
    theme::{self, Accent, Chosen, Look, Theme},
    until_free,
};

const THEME: &str = "theme";
const LOOK: &str = "look";
const ACCENT: &str = "accent";
const SCENES: &str = "scenes";
const ENGINE: &str = "search-engine";
const OWN_ENGINE: &str = "search-engine-own";
pub(super) const START: &str = "start-with";
const SECTION: &str = "settings-section";
const PASSWORDS: &str = "save-passwords";
const AUTOFILL: &str = "fill-forms";
/// Off unless the user turns it on. `docs/AGENT.md` says what it cannot hold back.
const AGENT: &str = "agent-mode";
const SORT: &str = "sort-files";
const FOLDER: &str = "download-folder";
/// What the engine was asked to delete, but has not confirmed.
const DELETING: &str = "deleting";

const REFUSED: &str = "Not in force: the page engine did not take this. dash tries again with \
                       every new page. If it stays like this, start dash again.";

/// Of the picture of a theme.
pub(super) const LOOK_HEIGHT: Pixels = px(84.);
const GALLERY_HEIGHT: Pixels = px(104.);

/// The width of the list of sections.
const SECTION_LIST: Pixels = px(168.);
/// What to say when something does not work.
const VERSION: &str = concat!("dash ", env!("CARGO_PKG_VERSION"));

/// Accents to pick from. Any other can be typed.
const SWATCHES: [(u32, &str); 6] = [
    (0xe5484d, "Red"),
    (0xf5a524, "Amber"),
    (0x46a758, "Green"),
    (0x3e9ee8, "Blue"),
    (0x8e6be8, "Violet"),
    (0xe667a8, "Pink"),
];

/// Three side by side.
pub(super) fn cards_in_rows(cards: Vec<AnyElement>, columns: usize) -> Vec<gpui::Div> {
    let mut rows: Vec<Vec<AnyElement>> = Vec::new();
    for (index, card) in cards.into_iter().enumerate() {
        if index % columns == 0 {
            rows.push(Vec::new());
        }
        rows.last_mut().expect("just added").push(card);
    }
    let row = |cards| div().flex().gap(theme::SPACE_2).children(cards);
    rows.into_iter().map(row).collect()
}

/// A window with a new tab in this theme, as small as its place.
fn look_picture(look: Look, there: &'static Theme, who: Option<(Kind, usize)>) -> gpui::Div {
    let line = |width: f32, color: Rgba| {
        div()
            .h(px(4.))
            .w(gpui::relative(width))
            .rounded(there.shape.small.min(px(2.)))
            .bg(color)
    };
    let faint = Rgba {
        a: 0.6,
        ..there.muted
    };
    let sidebar = div()
        .w(px(52.))
        .h_full()
        .p(px(6.))
        .flex()
        .flex_col()
        .gap(px(5.))
        .child(
            div()
                .h(px(12.))
                .px(px(4.))
                .flex()
                .items_center()
                .rounded(there.shape.small)
                .bg(there.selected)
                .child(line(0.8, there.text)),
        )
        .child(div().px(px(4.)).child(line(0.6, faint)))
        .child(div().px(px(4.)).child(line(0.75, faint)));
    let round = there.shape.small.min(px(6.));
    // A new tab: its scene, the title and the search box.
    let page = div()
        .flex_1()
        .h_full()
        .pt(px(6.))
        .pr(px(6.))
        .pb(px(6.))
        .child(
            div()
                .relative()
                .size_full()
                .overflow_hidden()
                .rounded(round)
                .when(look != Look::Glass, |page| page.bg(there.page))
                .when(there.is_flat() || there.shape.pixels, |page| {
                    page.border_1().border_color(there.border)
                })
                .child(small_scene(look, there, round, who))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(5.))
                .child(line(0.3, there.text))
                .child(
                    div()
                        .relative()
                        .w(gpui::relative(0.56))
                        .h(px(12.))
                        .px(px(3.))
                        .flex()
                        .items_center()
                        .justify_end()
                        .rounded(there.shape.small.min(px(4.)))
                        .border_1()
                        .border_color(there.border)
                        .bg(there.raised)
                        .child(
                            div()
                                .size(px(6.))
                                .rounded(there.shape.small.min(px(3.)))
                                .bg(there.accent),
                        ),
                ),
        );
    // Something colorful behind it shows what see-through means.
    let behind = gpui::linear_gradient(
        120.,
        gpui::linear_color_stop(gpui::rgb(0x3f7fc4), 0.),
        gpui::linear_color_stop(gpui::rgb(0xc47a4f), 1.),
    );
    div()
        .size_full()
        .overflow_hidden()
        .rounded(there.shape.radius)
        .bg(behind)
        .child(
            div()
                .size_full()
                .flex()
                .bg(there.chrome)
                .child(sidebar)
                .child(page),
        )
}

/// Everything that trying a theme can change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Before {
    looks: Chosen,
    scenes: bool,
}

/// Which themes the gallery shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Light,
    Dark,
    Pixel,
}

impl Filter {
    const ALL: [Self; 4] = [Self::All, Self::Light, Self::Dark, Self::Pixel];

    fn shows(self, look: Look) -> bool {
        match self {
            Self::All | Self::Dark => true,
            Self::Light => look.has_light(),
            Self::Pixel => look.is_pixel(),
        }
    }

    /// The side in its pictures, if it is about one.
    fn dark(self) -> Option<bool> {
        match self {
            Self::Light => Some(false),
            Self::Dark => Some(true),
            _ => None,
        }
    }
}

/// The present one first, then the new ones, then the others.
fn gallery(now: Look, filter: Filter) -> Vec<Look> {
    let mut looks = Look::ALL.to_vec();
    looks.sort_by_key(|&look| (look != now, !look.is_new()));
    looks.retain(|&look| filter.shows(look));
    looks
}

/// Where an arrow key leads in the gallery. At an edge it stays.
fn tile_beside(at: usize, all: usize, columns: usize, step: Step) -> usize {
    let last = all.saturating_sub(1);
    match step {
        Step::Left => at.saturating_sub(1),
        Step::Right => (at + 1).min(last),
        Step::Up => at.checked_sub(columns).unwrap_or(at),
        // The last row may be shorter.
        Step::Down if at / columns < last / columns => (at + columns).min(last),
        Step::Down => at,
    }
}

#[derive(Clone, Copy)]
enum Step {
    Up,
    Down,
    Left,
    Right,
}

/// What the user picks from a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    /// Something to look at behind the page of a new tab.
    Scenes(bool),
    /// `None` follows Windows.
    Dark(Option<bool>),
    Look(Look),
    Accent(Accent),
    /// By its place in `ENGINES`.
    Engine(usize),
    OwnEngine,
    /// Back to the one that the user has typed in or brought.
    UseOwnEngine,
    /// Start with a new tab instead of the tabs from last time.
    NewTab(bool),
    Delete(Data),
}

/// The choices that no other part of the window keeps.
pub(super) struct Choices {
    pub looks: Chosen,
    pub own_accent: Entity<TextInput>,
    pub(super) section: Section,
    /// Counts the changes of the section, which then comes in anew.
    pub(super) section_turn: u64,
    pub engine: SearchEngine,
    /// Not one of `ENGINES`. It stays to choose from while another one is used.
    own_search: Option<SearchEngine>,
    /// What stood in the address bar when its search engine was to be changed.
    pub words: Option<String>,
    pub own_engine: Entity<TextInput>,
    /// The field for it is shown.
    /// Off is a plain background.
    pub scenes: bool,
    /// What there was before a theme was tried. Nothing about looks is saved meanwhile.
    pub(super) before: Option<Before>,
    filter: Filter,
    /// A theme was tried with the keyboard just now, so Tab leads to "Keep theme".
    tried_by_key: bool,
    /// The first steps: which one, and whether the facts are open.
    pub step: usize,
    /// What is chosen about ads in the first steps, and whether the user went on with it.
    pub ads: bool,
    pub ads_answered: bool,
    pub facts: bool,
    /// The companion whose picture is pointed at, and since when.
    greets: Option<(Kind, Instant)>,
    choosing_engine: bool,
    engine_note: Option<&'static str>,
    pub new_tab: bool,
    pub(super) passwords: bool,
    autofill: bool,
    /// Agent mode is in the menu.
    pub agent: bool,
    /// What to know before it is turned on is on screen.
    agent_advice: bool,
    folder: Option<PathBuf>,
    /// It is on a drive that is not there, or nothing can be written to it.
    folder_gone: bool,
    /// What the engine says that it does not take.
    refused: Vec<Preference>,
    /// New files go into folders by their kind.
    sort: bool,
    /// Where Windows keeps downloads.
    usual_folder: PathBuf,
    deleting: Vec<Data>,
    deleted: Option<SharedString>,
}

/// What only the engine can delete, with a name for the settings file.
const DELETABLE: [(Data, &str); 3] = [
    (Data::Sites, "sites"),
    (Data::Cache, "cache"),
    (Data::Forms, "forms"),
];

fn what(data: Data) -> &'static str {
    match data {
        Data::History => "History",
        Data::Downloads => "The list of downloads",
        Data::Cache => "Cached files",
        Data::Sites => "Cookies and site data",
        Data::Forms => "Saved passwords and form entries",
    }
}

fn is_on(setting: Option<String>) -> bool {
    setting.as_deref() == Some("on")
}

impl Choices {
    pub fn new(
        setting: impl Fn(&str) -> Option<String>,
        usual_folder: PathBuf,
        cx: &mut Context<BrowserWindow>,
    ) -> Self {
        let deleting = setting(DELETING).unwrap_or_default();
        let deleting = DELETABLE
            .iter()
            .filter(|(_, name)| deleting.lines().any(|line| line == *name));
        Self {
            looks: Chosen {
                look: setting(LOOK)
                    .and_then(|look| Look::from_setting(&look))
                    .unwrap_or_default(),
                dark: match setting(THEME).as_deref() {
                    Some("dark") => Some(true),
                    Some("light") => Some(false),
                    _ => None,
                },
                accent: setting(ACCENT)
                    .and_then(|accent| Accent::from_setting(&accent))
                    .unwrap_or_default(),
            },
            own_accent: cx.new(|cx| TextInput::new("#rrggbb", cx)),
            section: setting(SECTION)
                .and_then(|name| Section::ALL.into_iter().find(|it| it.name() == name))
                .unwrap_or_default(),
            section_turn: 0,
            engine: setting(ENGINE)
                .and_then(|address| SearchEngine::new(&address))
                .unwrap_or_default(),
            own_search: [OWN_ENGINE, ENGINE]
                .into_iter()
                .filter_map(|name| SearchEngine::new(&setting(name)?))
                .find(SearchEngine::is_own),
            words: None,
            own_engine: cx.new(|cx| TextInput::new("https://example.com/search?q=%s", cx)),
            scenes: setting(SCENES).as_deref() != Some("off"),
            before: None,
            filter: Filter::default(),
            tried_by_key: false,
            step: 0,
            ads: true,
            ads_answered: false,
            facts: false,
            greets: None,
            choosing_engine: false,
            engine_note: None,
            new_tab: setting(START).as_deref() == Some("new-tab"),
            passwords: is_on(setting(PASSWORDS)),
            autofill: is_on(setting(AUTOFILL)),
            agent: setting(AGENT).is_some_and(|it| it == "on"),
            agent_advice: false,
            folder: setting(FOLDER).map(PathBuf::from),
            folder_gone: false,
            refused: Vec::new(),
            usual_folder,
            sort: setting(SORT).is_some_and(|it| it == "on"),
            deleting: deleting.map(|&(data, _)| data).collect(),
            deleted: None,
        }
    }

    fn folder(&self) -> &PathBuf {
        let own = self.folder.as_ref().filter(|_| !self.folder_gone);
        own.unwrap_or(&self.usual_folder)
    }

    fn preferences(&self) -> Preferences {
        let folder = Some(self.folder().clone());
        Preferences {
            // A theme without a light side asks sites for their dark one.
            dark: if self.looks.look == Look::Ink {
                Some(true)
            } else {
                self.looks.dark
            },
            passwords: self.passwords,
            autofill: self.autofill,
            download_dir: folder.filter(|folder| !folder.as_os_str().is_empty()),
            sort: self.sort,
        }
    }
}

/// Whether files can be saved there. `thorough` tries it, with a file that is gone at once.
fn is_usable(folder: &Path, thorough: bool) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    const DELETE_ON_CLOSE: u32 = 0x0400_0000;
    if !folder.is_absolute() || !folder.is_dir() {
        return false;
    }
    let name = folder.join(format!(".dash-{}.tmp", std::process::id()));
    !thorough
        || std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(DELETE_ON_CLOSE)
            .open(name)
            .is_ok()
}

/// The small text below a setting. One that is not in force must also be heard.
pub(super) fn about_line(about: SharedString, theme: &'static Theme) -> gpui::AnyElement {
    let words = div().text_size(theme::TEXT_SMALL);
    if about != REFUSED {
        return words
            .text_color(theme.muted)
            .child(about)
            .into_any_element();
    }
    warning_line(about, theme).into_any_element()
}

/// Something that the user should know about the setting above it.
pub(super) fn warning_line(
    text: impl Into<SharedString>,
    theme: &'static Theme,
) -> Stateful<gpui::Div> {
    let text = text.into();
    div()
        .id(text.clone())
        .role(Role::Status)
        .aria_label(text.clone())
        .text_size(theme::TEXT_SMALL)
        .text_color(theme.warning)
        .child(text)
}

/// One line: what it is, a sentence about it, and what to change it with.
pub(super) fn row(
    label: impl Into<SharedString>,
    about: impl Into<SharedString>,
    theme: &'static Theme,
) -> gpui::Div {
    let about = about.into();
    div()
        .w_full()
        .min_h(px(44.))
        .py(theme::SPACE_2)
        .flex()
        .items_center()
        .gap(theme::SPACE_3)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(label.into())
                .when(!about.is_empty(), |text| {
                    text.child(about_line(about, theme))
                }),
        )
}

pub(super) fn section(title: &'static str, theme: &'static Theme) -> Stateful<gpui::Div> {
    div()
        .id(title)
        .role(Role::Group)
        .aria_label(title)
        .w_full()
        .flex()
        .flex_col()
        .child(
            div()
                .id("title")
                .role(Role::Heading)
                .aria_label(title)
                .pb(theme::SPACE_1)
                .text_size(theme::TEXT_HEADING)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text)
                .child(title),
        )
}

fn coats_name(kind: Kind, coat: usize) -> &'static str {
    kind.coats()[coat.min(3)].name
}

/// It sits and looks at the user.
fn portrait(kind: Kind, coat: usize, dot: f32, greets: Option<Duration>) -> impl IntoElement {
    let paint = move |area: Bounds<Pixels>, (): (), window: &mut Window, _: &mut App| {
        let (runs, up) = companion::portrait(kind, coat, greets);
        let (middle, foot) = (area.center().x, area.bottom() - px(up.round() * dot));
        companion::paint(&runs, middle, foot, dot, false, window);
    };
    canvas(|_, _, _| {}, paint)
        .w(px(BROAD * dot))
        .h(px(HIGH * dot))
        .flex_none()
}

/// The space for a companion in a card, in its own pixels.
const BROAD: f32 = 40.;
const HIGH: f32 = 32.;

/// The size of the companion in a card of the first steps.
pub(super) fn card_dot(width: Pixels, height: Pixels) -> f32 {
    let words = px(118.);
    let wide = f32::from(width - words) / BROAD;
    let high = f32::from(height - theme::SPACE_2 * 2.) / HIGH;
    wide.min(high).floor().clamp(2., 6.)
}

/// What is seen of the settings at one time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Section {
    #[default]
    Look,
    Companion,
    Start,
    Moving,
    Memory,
    Downloads,
    Blocking,
    Privacy,
    Trials,
}

impl Section {
    pub const ALL: [Self; 9] = [
        Self::Look,
        Self::Companion,
        Self::Start,
        Self::Moving,
        Self::Memory,
        Self::Downloads,
        Self::Blocking,
        Self::Privacy,
        Self::Trials,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Look => "Look",
            Self::Companion => "Companion",
            Self::Start => "Start and updates",
            Self::Moving => "Moving in",
            Self::Memory => "Memory and games",
            Self::Downloads => "Downloads",
            Self::Blocking => "Ad blocking",
            Self::Privacy => "Privacy",
            Self::Trials => "Experimental",
        }
    }
}

/// Scrolls a setting into view when the Tab key reaches it.
#[derive(Default)]
pub(super) struct Reveal {
    pub wanted: Rc<Cell<bool>>,
    /// The list of sections stays where it is, and only the settings scroll.
    fixed: Cell<bool>,
    rows: RefCell<HashMap<SharedString, FocusHandle>>,
    /// How many themes are beside each other.
    columns: Cell<usize>,
}

/// The button that keeps a theme, for `Reveal`.
const KEEP: &str = "keep theme";

fn tile(look: Look) -> SharedString {
    format!("theme {}", look.name()).into()
}

impl BrowserWindow {
    /// Each section has its own place, if they do not share the page with their list.
    fn settings_place(&self) -> Smooth {
        let section = self.reveal.fixed.get().then_some(self.choices.section);
        self.library
            .place(super::library::Screen::Settings, section)
    }

    pub(super) fn row(
        &self,
        label: impl Into<SharedString>,
        about: impl Into<SharedString>,
        theme: &'static Theme,
        cx: &App,
    ) -> gpui::Div {
        let label = label.into();
        let (focus, reveals) = self.revealed(label.clone(), cx);
        row(label, about, theme)
            .relative()
            .track_focus(&focus)
            .child(reveals)
    }

    fn focus_of(&self, name: impl Into<SharedString>, cx: &App) -> FocusHandle {
        let mut rows = self.reveal.rows.borrow_mut();
        let focus = rows.entry(name.into());
        focus.or_insert_with(|| cx.focus_handle()).clone()
    }

    /// For something in the settings that comes into view when the keyboard reaches it.
    fn revealed(&self, name: SharedString, cx: &App) -> (FocusHandle, AnyElement) {
        let focus = self.focus_of(name, cx);
        let (inside, wanted) = (focus.clone(), self.reveal.wanted.clone());
        let scroll = self.settings_place().handle().clone();
        let look = move |row: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            if !wanted.get() || !inside.contains_focused(window, cx) {
                return;
            }
            wanted.set(false);
            let view = scroll.bounds();
            // Not right at the edge, where its frame would touch it.
            let (above, below) = (
                view.top() + theme::SPACE_2 - row.top(),
                row.bottom() + theme::SPACE_2 - view.bottom(),
            );
            let step = if above > px(0.) {
                above
            } else {
                -below.max(px(0.))
            };
            if step != px(0.) {
                let now = scroll.offset();
                scroll.set_offset(point(now.x, now.y + step));
                window.request_animation_frame();
            }
        };
        let reveals = canvas(look, |_, _, _, _| {}).absolute().inset_0();
        (focus, reveals.into_any_element())
    }

    /// Brings this row into view, and the keyboard to it.
    pub(super) fn reveal_row(
        &mut self,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let row = self.focus_of(label, cx);
        self.reveal.wanted.set(true);
        window.focus(&row, cx);
    }

    /// The themes that the gallery shows now, in its order.
    fn in_gallery(&self) -> Vec<Look> {
        let looks = self.choices.looks;
        let kept = self.choices.before.map_or(looks.look, |it| it.looks.look);
        gallery(kept, self.choices.filter)
    }

    /// The theme in the gallery that has the keyboard.
    pub(super) fn tile_with_keyboard(&self, window: &Window, cx: &App) -> Option<Look> {
        let looks = self.in_gallery().into_iter();
        looks
            .into_iter()
            .find(|&look| self.focus_of(tile(look), cx).is_focused(window))
    }

    /// An arrow key in the gallery.
    fn step_tile(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        let looks = self.in_gallery();
        let now = self.tile_with_keyboard(window, cx);
        let Some(at) = looks.iter().position(|&look| Some(look) == now) else {
            return;
        };
        let to = tile_beside(at, looks.len(), self.reveal.columns.get().max(1), step);
        self.choices.tried_by_key = false;
        self.go_to_tile(looks[to], window, cx);
    }

    fn go_to_tile(&mut self, look: Look, window: &mut Window, cx: &mut Context<Self>) {
        self.reveal.wanted.set(true);
        window.focus(&self.focus_of(tile(look), cx), cx);
        cx.notify();
    }

    /// Somebody who has just tried a theme with the keyboard wants to keep it, or to go back.
    /// The bar is far away for the Tab key otherwise.
    pub(super) fn go_to_keep(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_next = std::mem::take(&mut self.choices.tried_by_key)
            && self.choices.before.is_some()
            && self.notice.is_none()
            && self.tile_with_keyboard(window, cx).is_some();
        if is_next {
            window.focus(&self.focus_of(KEEP, cx), cx);
            cx.notify();
        }
        is_next
    }

    /// One of the two buttons of the bar. With the keyboard, back to the gallery afterwards.
    fn decide(
        &mut self,
        keeps: bool,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.end_trying(keeps, window, cx);
        let is_there = self.screen() == Some(super::library::Screen::Settings)
            && self.choices.section == Section::Look;
        let look = self.choices.looks.look;
        if event.is_keyboard() && is_there && self.choices.filter.shows(look) {
            self.go_to_tile(look, window, cx);
        }
    }

    // Using them

    pub(super) fn send_preferences(&self) {
        let preferences = self.choices.preferences();
        self.send(Action::Engine(EngineCommand::Prefer(preferences)));
        self.tell_helper();
    }

    /// Settings must not show anything that is not so.
    pub(super) fn preferences_refused(&mut self, what: Vec<Preference>, cx: &mut Context<Self>) {
        cx.emit(super::BrowserEvent::Refused(what.clone()));
        self.choices.refused = what;
        cx.notify();
    }

    /// What to say about a setting: `about`, unless it is not in force.
    pub(super) fn about(&self, what: Preference, about: &'static str) -> &'static str {
        match self.choices.refused.contains(&what) {
            true => REFUSED,
            false => about,
        }
    }

    /// Before the first page is made. A private window goes along with the normal one.
    pub(super) fn start_choices(&mut self) {
        if self.private {
            return;
        }
        theme::choose(self.choices.looks);
        self.send_preferences();
        // dash was closed before the engine had done it.
        for &data in &self.choices.deleting {
            self.send(Action::Engine(EngineCommand::Clear(data, Some(self.host))));
        }
    }

    /// The frame that Windows draws follows Windows, unless told otherwise.
    pub(super) fn color_frame(&mut self, window: &Window) {
        let theme = Theme::of(window);
        self.framed = Some(theme);
        let number = |color: Rgba| u32::from(color) >> 8;
        let glass = theme.is_glass();
        window.set_background_appearance(if glass {
            WindowBackgroundAppearance::MicaBackdrop
        } else {
            WindowBackgroundAppearance::Opaque
        });
        self.send(Action::Frame {
            window: self.host,
            dark: theme.is_dark(),
            // Also in front of a blur, where the title could not be read otherwise.
            colors: (number(theme.chrome), number(theme.text)),
            glass,
        });
    }

    fn looks_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        theme::choose(self.choices.looks);
        self.send_preferences();
        self.color_frame(window);
        cx.refresh_windows();
    }

    /// Not while a theme is only tried.
    fn save_looks(&mut self) {
        if self.choices.before.is_some() {
            return;
        }
        let Chosen { look, dark, accent } = self.choices.looks;
        let dark = dark.map_or("system", |dark| if dark { "dark" } else { "light" });
        let scenes = if self.choices.scenes { "on" } else { "off" };
        for (name, value) in [
            (LOOK, look.setting()),
            (THEME, dark.to_owned()),
            (ACCENT, accent.setting()),
            (SCENES, scenes.to_owned()),
        ] {
            if self.settings.get(name) != Some(&value) {
                self.save_setting(name, value);
            }
        }
    }

    /// Shows a theme in the real window. If dash ends meanwhile, nothing has changed.
    pub(super) fn try_look(&mut self, look: Look, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.choices.before.unwrap_or(Before {
            looks: self.choices.looks,
            scenes: self.choices.scenes,
        });
        if look == before.looks.look {
            if self.choices.before.is_some() {
                self.end_trying(false, window, cx);
            }
            return;
        }
        let begins = self.choices.before.replace(before).is_none();
        self.choices.looks.look = look;
        self.looks_changed(window, cx);
        if begins && !self.is_filmed() {
            self.tell_news(News::Curious, window, cx);
        }
        self.place_page(window, cx);
        cx.notify();
    }

    /// Keeps the theme that is tried, or brings back exactly what was there.
    pub(super) fn end_trying(&mut self, keeps: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(before) = self.choices.before.take() else {
            return;
        };
        if keeps {
            self.save_looks();
        } else {
            self.choices.looks = before.looks;
            self.choices.scenes = before.scenes;
            self.looks_changed(window, cx);
        }
        self.place_page(window, cx);
        cx.notify();
    }

    /// For tests.
    pub(super) fn describe_theme(&self) -> String {
        let tried = if self.choices.before.is_some() {
            " tried"
        } else {
            ""
        };
        let lively = match (&self.company.it, self.company.quiet) {
            (None, _) => "off",
            (_, true) => "quiet",
            _ => "usual",
        };
        let look = self.choices.looks.look.setting();
        format!("{look}{tried}, lively {lively}")
    }

    /// Above the page while a theme is tried, on every tab.
    pub(super) fn trying_bar(
        &self,
        theme: &'static Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.choices.before?;
        let words = format!("You are trying {}", self.choices.looks.look.name());
        let bar = Self::bar()
            .id("trying")
            .role(Role::Status)
            .aria_label(words.clone())
            .child(div().flex_1().min_w_0().truncate().child(words))
            .child(
                quiet_button("trying-cancel", "Cancel", theme).on_click(cx.listener(
                    |this, event, window, cx| {
                        this.decide(false, event, window, cx);
                    },
                )),
            )
            .child(
                main_button("trying-keep", "Keep theme", theme)
                    .track_focus(&self.focus_of(KEEP, cx).tab_index(0).tab_stop(true))
                    .on_click(cx.listener(|this, event, window, cx| {
                        this.decide(true, event, window, cx);
                    })),
            );
        Some(bar.into_any_element())
    }

    pub(super) fn set_choice(
        &mut self,
        setting: Setting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match setting {
            Setting::Scenes(on) => {
                self.choices.scenes = on;
                self.save_looks();
            }
            Setting::Dark(dark) => {
                self.choices.looks.dark = dark;
                self.save_looks();
                self.looks_changed(window, cx);
            }
            Setting::Look(look) => {
                self.choices.looks.look = look;
                self.save_looks();
                self.looks_changed(window, cx);
            }
            Setting::Accent(accent) => {
                self.choices.looks.accent = accent;
                self.save_looks();
                self.looks_changed(window, cx);
            }
            Setting::Engine(index) => {
                if let Some(engine) = ENGINES
                    .get(index)
                    .and_then(|(_, address)| SearchEngine::new(address))
                {
                    self.choices.choosing_engine = false;
                    self.use_engine(engine, cx);
                }
            }
            Setting::UseOwnEngine => {
                if let Some(engine) = self.choices.own_search.clone() {
                    self.choices.choosing_engine = false;
                    self.use_engine(engine, cx);
                }
            }
            Setting::OwnEngine => {
                if self.screen() != Some(super::library::Screen::Settings) {
                    self.choices.words = None;
                    self.open_screen(super::library::Screen::Settings, window, cx);
                }
                self.show_section(Section::Start, window, cx);
                self.choices.choosing_engine = true;
                self.choices.engine_note = None;
                window.focus(&self.choices.own_engine.focus_handle(cx), cx);
            }
            Setting::NewTab(new_tab) => {
                self.choices.new_tab = new_tab;
                self.save_setting(START, if new_tab { "new-tab" } else { "tabs" });
            }
            Setting::Delete(Data::Downloads) => {
                self.clear_downloads(window, cx);
                self.drop_safe_copy(cx);
                self.choices.deleted = Some("The list of downloads is empty now.".into());
            }
            Setting::Delete(data) => {
                self.forget_drafts(window, cx);
                self.drop_safe_copy(cx);
                self.delete_data(data);
            }
        }
        if matches!(setting, Setting::Engine(_) | Setting::UseOwnEngine) {
            self.give_back_words(window, cx);
        }
        cx.notify();
    }

    /// Says in the search box where the words go.
    pub(super) fn name_engine(&mut self, cx: &mut Context<Self>) {
        let words = format!("Search with {}", self.choices.engine.name());
        self.search
            .update(cx, |input, cx| input.set_placeholder(words.into(), cx));
    }

    pub(super) fn use_engine(&mut self, engine: SearchEngine, cx: &mut Context<Self>) {
        self.save_setting(ENGINE, engine.address());
        if engine.is_own() {
            self.save_setting(OWN_ENGINE, engine.address());
            self.choices.own_search = Some(engine.clone());
        }
        self.choices.engine = engine;
        self.choices.engine_note = None;
        self.name_engine(cx);
    }

    pub(super) fn show_engines(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = &self.choices.engine;
        let known = ENGINES.iter().enumerate();
        let mut choices: Vec<_> = known
            .map(|(index, &(name, address))| {
                let is_now = address == now.address();
                (name.into(), is_now, Setting::Engine(index))
            })
            .collect();
        if let Some(own) = &self.choices.own_search {
            let name = own.name().to_owned().into();
            choices.push((name, own == now, Setting::UseOwnEngine));
        }
        choices.push(("Another one…".into(), false, Setting::OwnEngine));
        self.show_choices("Search with", choices, at, window, cx);
    }

    /// The magnifying glass of the search box and the address bar.
    pub(super) fn engine_button(
        &self,
        id: &'static str,
        theme: &'static Theme,
        cx: &mut Context<Self>,
        place: impl Fn(&Self, &Window) -> Point<Pixels> + 'static,
    ) -> Stateful<gpui::Div> {
        let name = self.choices.engine.name();
        crate::controls::small_button(id, icons::FIND, "Search with", theme)
            .aria_label(format!("Search with {name}. Change"))
            .on_click(Self::on_click(cx, move |this, window, cx| {
                let at = place(this, window);
                if this.popup.just_closed != Some(Anchor::Pointer(at)) {
                    let typed = this.address_typed;
                    let words = typed.then(|| this.address.read(cx).text().to_owned());
                    this.show_engines(at, window, cx);
                    this.choices.words = words;
                }
            }))
    }

    /// Another engine, but the same words.
    fn give_back_words(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(words) = self.choices.words.take() else {
            return;
        };
        window.focus(&self.address.focus_handle(cx), cx);
        self.address
            .update(cx, |input, cx| input.set_text(&words, window, cx));
        self.address_typed = true;
    }

    pub(super) fn own_engine_focused(&self, window: &Window, cx: &Context<Self>) -> bool {
        self.choices.own_engine.focus_handle(cx).is_focused(window)
    }

    pub(super) fn save_own_engine(&mut self, cx: &mut Context<Self>) {
        match SearchEngine::new(self.choices.own_engine.read(cx).text()) {
            Some(engine) => {
                self.choices.choosing_engine = false;
                self.use_engine(engine, cx);
            }
            None => {
                self.choices.engine_note =
                    Some("It must start with https:// and have %s once, where the words go.");
            }
        }
        cx.notify();
    }

    pub(super) fn switch_passwords(&mut self, on: bool, cx: &mut Context<Self>) {
        self.choices.passwords = on;
        self.save_setting(PASSWORDS, if on { "on" } else { "off" });
        self.send_preferences();
        cx.notify();
    }

    fn switch_autofill(&mut self, on: bool, cx: &mut Context<Self>) {
        self.choices.autofill = on;
        self.save_setting(AUTOFILL, if on { "on" } else { "off" });
        self.send_preferences();
        cx.notify();
    }

    fn switch_agent(&mut self, on: bool, cx: &mut Context<Self>) {
        self.choices.agent = on;
        self.choices.agent_advice = false;
        self.save_setting(AGENT, if on { "on" } else { "off" });
        cx.notify();
    }

    fn choose_download_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Where the files go now, or the usual place if that is gone.
        let folder = self.choices.folder.as_ref();
        let folder = folder.unwrap_or(&self.choices.usual_folder);
        gpui_platform_windows::start_next_prompt_in(folder.clone());
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Save downloads here".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let folder = paths.into_iter().next();
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.use_download_folder(folder, window, cx);
            });
        })
        .detach();
    }

    /// `None` is the usual one.
    pub(super) fn use_download_folder(
        &mut self,
        folder: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = folder.as_ref().map(|folder| folder.to_string_lossy());
        self.save_setting(FOLDER, name.unwrap_or_default());
        self.choices.folder = folder;
        self.choices.folder_gone = false;
        self.send_preferences();
        self.look_for_folder(true, window, cx);
        cx.notify();
    }

    /// Without its folder the engine would drop a download without a word.
    pub(super) fn look_for_folder(
        &mut self,
        thorough: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.choices.folder.clone() else {
            return;
        };
        let thorough = thorough || self.choices.folder_gone;
        let asked = folder.clone();
        let there = cx.background_spawn(async move { is_usable(&asked, thorough) });
        cx.spawn_in(window, async move |this, cx| {
            let gone = !there.await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let same = this.choices.folder.as_ref() == Some(&folder);
                if !same || this.choices.folder_gone == gone {
                    return;
                }
                this.choices.folder_gone = gone;
                this.send_preferences();
                if gone {
                    let words = "dash cannot save in your folder for downloads now. Files go to \
                                 the usual folder until it is back.";
                    this.say_done(words, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn sort_files(&mut self, on: bool, cx: &mut Context<Self>) {
        self.save_setting(SORT, if on { "on" } else { "off" });
        self.choices.sort = on;
        self.send_preferences();
        cx.notify();
    }

    fn delete_data(&mut self, data: Data) {
        if !self.choices.deleting.contains(&data) {
            self.choices.deleting.push(data);
        }
        self.guide = None;
        self.save_deleting();
        self.choices.deleted = Some(format!("Deleting: {}…", what(data)).into());
        self.send(Action::Engine(EngineCommand::Clear(data, Some(self.host))));
    }

    fn save_deleting(&mut self) {
        let names = DELETABLE.iter();
        let names = names.filter(|(data, _)| self.choices.deleting.contains(data));
        let names: Vec<&str> = names.map(|&(_, name)| name).collect();
        self.save_setting(DELETING, names.join("\n"));
    }

    pub(super) fn data_deleted(&mut self, data: Data, ok: bool, cx: &mut Context<Self>) {
        cx.emit(super::BrowserEvent::DataDeleted(data, ok));
        // dash also clears things that the user did not ask for on this page.
        let Some(at) = self.choices.deleting.iter().position(|&it| it == data) else {
            return;
        };
        if ok {
            self.choices.deleting.remove(at);
            self.save_deleting();
        }
        let name = what(data);
        self.choices.deleted = Some(if ok {
            format!("Deleted: {name}.").into()
        } else {
            format!("Not deleted: {name}. dash tries again when it starts.").into()
        });
        cx.notify();
    }

    // Asking

    fn show_choices(
        &mut self,
        title: &'static str,
        choices: Vec<(SharedString, bool, Setting)>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = choices.iter().position(|&(_, current, _)| current);
        let mut rows = vec![Row::Note(title.into()), Row::Separator];
        let selected = current.map(|index| index + rows.len());
        rows.extend(choices.into_iter().map(|(label, current, setting)| {
            let detail = if current { "Current" } else { "" };
            Row::new(label, detail, Choice::Set(setting))
        }));
        self.show_popup(Anchor::Pointer(at), rows, selected, window, cx);
    }

    fn ask_delete(
        &mut self,
        data: Data,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (delete, detail) = match data {
            Data::Sites => ("Delete", "Signs you out"),
            _ => ("Delete", "No undo"),
        };
        let choice = match data {
            Data::History => Choice::DeleteAll,
            data => Choice::Set(Setting::Delete(data)),
        };
        let rows = vec![
            Row::Note(format!("{}?", what(data)).into()),
            Row::Separator,
            Row::new(delete, detail, choice),
            Row::new("Keep", "", Choice::Nothing),
        ];
        self.show_popup(Anchor::Pointer(at), rows, None, window, cx);
    }

    // Drawing

    pub(super) fn settings_page(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chosen = self.choices.section;
        let (left, _) = self.page_origin();
        let (right, _) = self.page_margins();
        let wide = window.viewport_size().width - left - right >= px(760.);
        // Where there is little room, the list takes none of it away for good.
        let high = self.page_area(window).1;
        let fixed = high >= if wide { px(470.) } else { px(620.) };
        self.reveal.fixed.set(fixed);
        let smooth = self.settings_place();
        smooth.step(window);
        let column = div().w_full().max_w(theme::COLUMN).flex().flex_col();
        let column = match chosen {
            Section::Look => column.children(self.look_section(theme, window, cx)),
            Section::Companion => column.children(self.companion_section(theme, window, cx)),
            Section::Start => column
                .child(self.start_section(theme, window, cx))
                .children(self.updates_section(theme, window, cx)),
            Section::Moving => column
                .child(section("Moving in", theme).child(self.moving_view(theme, window, cx)))
                .child(
                    row("Passwords", "dash can fill in those that you export", theme).child(
                        text_button("move-to-passwords", "Privacy settings", theme).on_click(
                            Self::on_click(cx, |this, window, cx| {
                                this.show_section(Section::Privacy, window, cx);
                            }),
                        ),
                    ),
                ),
            Section::Memory => column
                .child(self.gauge(theme, window))
                .child(self.sleep_section(theme, cx))
                .child(self.games_section(theme, cx))
                .child(self.graphics_section(theme, cx)),
            Section::Downloads => column.child(self.downloads_section(theme, cx)),
            Section::Blocking => column.child(self.blocking_section(theme, window, cx)),
            Section::Privacy => column
                .child(self.privacy_section(theme, cx))
                .child(self.passwords_section(theme, window, cx))
                .child(self.delete_section(theme, cx)),
            Section::Trials => column.child(self.trials_section(theme, cx)),
        };
        let here = motion::from(
            window,
            ("settings-in", self.choices.section_turn),
            0.,
            1.,
            motion::PAGE,
        );
        let list = self.section_list(wide, theme, window, cx);
        let column = div().opacity(here).child(column.gap(theme::SPACE_6));
        let page = div()
            .w_full()
            .max_w(theme::COLUMN + SECTION_LIST + theme::SPACE_6 * 3.)
            .mx_auto()
            .px(theme::SPACE_6)
            .flex()
            .when(!wide, |page| page.flex_col());
        let page = if fixed {
            page.h_full()
                .when(wide, |page| page.gap(theme::SPACE_6))
                .child(list.pt(theme::SPACE_6))
                .child(
                    div()
                        .id("settings")
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(smooth.handle())
                        .child(column.py(theme::SPACE_6)),
                )
                .into_any_element()
        } else {
            div()
                .id("settings")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(smooth.handle())
                .child(
                    page.py(theme::SPACE_6)
                        .gap(theme::SPACE_6)
                        .child(list)
                        .child(column.flex_1().min_w_0()),
                )
                .into_any_element()
        };
        div()
            .relative()
            .size_full()
            .child(page)
            .child(smooth.bar(theme))
            .into_any_element()
    }

    /// Beside the settings, or above them in a narrow window.
    fn section_list(
        &self,
        wide: bool,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let chosen = self.choices.section;
        let at = Section::ALL.iter().position(|&it| it == chosen);
        let step = f32::from(theme::CONTROL + theme::SPACE_1);
        let top = at.unwrap_or_default() as f32 * step;
        let top = motion::to(window, "section", top, motion::PAGE);
        let items = Section::ALL
            .into_iter()
            .enumerate()
            .map(|(index, section)| {
                let on = section == chosen;
                div()
                    .id(("section", index))
                    .role(Role::Tab)
                    .aria_label(section.name())
                    .aria_selected(on)
                    .relative()
                    .h(theme::CONTROL)
                    .px(theme::SPACE_3)
                    .flex()
                    .items_center()
                    .rounded(theme.shape.radius)
                    .tab_index(0)
                    .border_2()
                    .border_color(gpui::transparent_black())
                    .focus_visible(|item| item.border_color(theme.accent))
                    .when(!on, |item| {
                        item.text_color(theme.muted).child(
                            surface(theme.hover, theme.selected, theme.shape.radius).grow(px(2.)),
                        )
                    })
                    .when(on && !wide, |item| item.bg(theme.selected))
                    .child(div().relative().child(section.name()))
                    .on_click(Self::on_click(cx, move |this, window, cx| {
                        this.show_section(section, window, cx);
                    }))
            });
        let items: Vec<_> = items.collect();
        let version = div()
            .id("version")
            .role(Role::Status)
            .aria_label(VERSION)
            .px(theme::SPACE_3)
            .text_size(theme::TEXT_SMALL)
            .text_color(theme.muted)
            .child(VERSION);
        let (below, beside) = if wide {
            (Some(version), None)
        } else {
            (None, Some(version))
        };
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(theme::SPACE_4)
            .when(wide, |list| list.w(SECTION_LIST))
            .child(
                div()
                    .px(theme::SPACE_3)
                    .flex()
                    .items_end()
                    .justify_between()
                    .child(title("Settings", theme))
                    // Takes no height away where there is little of it.
                    .children(beside),
            )
            .child(
                div()
                    .id("sections")
                    .role(Role::TabList)
                    .aria_label("Settings")
                    .relative()
                    .flex()
                    .gap(theme::SPACE_1)
                    .when(wide, |list| {
                        list.flex_col().child(
                            div()
                                .absolute()
                                .left_0()
                                .top(px(top))
                                .w_full()
                                .h(theme::CONTROL)
                                .rounded(theme.shape.radius)
                                .bg(theme.selected),
                        )
                    })
                    .when(!wide, |list| list.flex_wrap())
                    .children(items),
            )
            .children(below)
    }

    /// Whether anyone looks at the gauge.
    pub(super) fn shows_memory(&self) -> bool {
        self.screen() == Some(super::library::Screen::Settings)
            && self.choices.section == Section::Memory
    }

    pub(super) fn show_section(
        &mut self,
        section: Section,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if section == Section::Companion {
            self.show_companion_name(window, cx);
        }
        if section == Section::Memory {
            self.look_at_memory();
        }
        if section == Section::Moving {
            self.look_for_browsers(window, cx);
        }
        if self.choices.section != section {
            self.choices.section = section;
            self.choices.section_turn += 1;
            // Settings come back after a restart as they were left.
            self.save_setting(SECTION, section.name());
        }
        cx.notify();
    }

    /// A button that shows the present choice and opens the others.
    pub(super) fn choice_button(
        id: &'static str,
        about: &'static str,
        now: impl Into<SharedString>,
        theme: &'static Theme,
        cx: &mut Context<Self>,
        open: impl Fn(&mut Self, Point<Pixels>, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        let now = now.into();
        text_button(id, now.clone(), theme)
            .aria_label(format!("{about}: {now}. Change"))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                open(this, event.position(), window, cx);
            }))
    }

    pub(super) fn side_choice(
        &self,
        theme: &'static Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        const SIDES: [Option<bool>; 3] = [None, Some(false), Some(true)];
        let chosen = self.choices.looks.dark;
        let side = SIDES.iter().position(|&side| side == chosen);
        segments(
            "side",
            "Light or dark",
            &["Windows", "Light", "Dark"],
            side.unwrap_or_default(),
            theme,
            Box::new(cx.listener(move |this, &index: &usize, window, cx| {
                this.set_choice(Setting::Dark(SIDES[index]), window, cx);
            })),
        )
    }

    fn look_section(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let chosen = self.choices.looks;
        let scenes = self.choices.scenes;
        let sides = self.side_choice(theme, cx);
        let filter = self.choices.filter;
        // Beside the list of sections there is less room. Three only where whole names fit.
        const ROOM_FOR_THREE: Pixels = px(600.);
        let (left, _) = self.page_origin();
        let (right, _) = self.page_margins();
        let room = window.viewport_size().width - left - right;
        let beside = match room >= px(760.) {
            true => SECTION_LIST + theme::SPACE_6 * 3.,
            false => theme::SPACE_6 * 2.,
        };
        let columns = if room - beside >= ROOM_FOR_THREE {
            3
        } else {
            2
        };
        self.reveal.columns.set(columns);
        let looks = self.in_gallery();
        let stop = [self.tile_with_keyboard(window, cx), Some(chosen.look)];
        let stop = stop.into_iter().flatten().find(|it| looks.contains(it));
        let stop = stop.or(looks.first().copied());
        let cards = looks.into_iter().map(|look| {
            self.look_card(look, GALLERY_HEIGHT, stop, theme, window, cx)
                .into_any_element()
        });
        let mut cards: Vec<_> = cards.collect();
        // The last row is as wide as the others.
        while !cards.len().is_multiple_of(columns) {
            cards.push(div().flex_1().p(px(6.)).border_2().into_any_element());
        }
        let rows = cards_in_rows(cards, columns);
        // One stop for the Tab key, and the arrow keys inside.
        let tiles = div()
            .id("gallery")
            .key_context("Gallery")
            .role(Role::RadioGroup)
            .aria_label("Themes")
            .flex()
            .flex_col()
            .gap(theme::SPACE_3)
            .children(rows)
            .on_action(cx.listener(|this, _: &TileUp, window, cx| {
                this.step_tile(Step::Up, window, cx);
            }))
            .on_action(cx.listener(|this, _: &TileDown, window, cx| {
                this.step_tile(Step::Down, window, cx);
            }))
            .on_action(cx.listener(|this, _: &TileLeft, window, cx| {
                this.step_tile(Step::Left, window, cx);
            }))
            .on_action(cx.listener(|this, _: &TileRight, window, cx| {
                this.step_tile(Step::Right, window, cx);
            }));
        let filters = segments(
            "theme-filter",
            "Show themes",
            &["All", "Light", "Dark", "Pixel"],
            Filter::ALL.iter().position(|&it| it == filter).unwrap_or(0),
            theme,
            Box::new(cx.listener(|this, &index: &usize, _, cx| {
                this.choices.filter = Filter::ALL[index];
                cx.notify();
            })),
        );
        let solid = theme::solid_glass().filter(|_| chosen.look == Look::Glass);
        let themes = section("Themes", theme)
            .gap(theme::SPACE_3)
            .child(div().flex().child(filters))
            .child(tiles)
            .children(solid.map(|solid| {
                let why = div().id("solid").role(Role::Status).text_color(theme.muted);
                why.aria_label(solid.why()).child(solid.why())
            }))
            .child(self.accent_row(theme, window, cx))
            .child(
                self.row(
                    "Plain background",
                    "A new tab without the scene of the theme",
                    theme,
                    cx,
                )
                .child(
                    switch("plain", "Plain background", !scenes, theme).on_click(Self::on_click(
                        cx,
                        move |this, window, cx| {
                            this.set_choice(Setting::Scenes(!scenes), window, cx);
                        },
                    )),
                ),
            );

        // Before the themes: all of them follow it, and their list is long.
        let side_row = self
            .row(
                "Light or dark",
                self.about(Preference::Dark, "Also what sites are asked to look like"),
                theme,
                cx,
            )
            .child(sides);

        let glow = self.glow.is_some();
        let sidebar = self.chosen_layout == super::geometry::Layout::Vertical;
        let slim = self.side.is_slim();
        let window_part =
            section("Window", theme)
                .child(
                    self.row(
                        "Tabs in a sidebar",
                        "Otherwise, and in a narrow window, along the top",
                        theme,
                        cx,
                    )
                    .child(
                        switch("sidebar-tabs", "Tabs in a sidebar", sidebar, theme).on_click(
                            Self::on_click(cx, |this, window, cx| {
                                this.run(Command::SwitchLayout, window, cx);
                            }),
                        ),
                    ),
                )
                .when(sidebar, |part| {
                    let about = "Ctrl+Shift+B. You can also pull the edge of the sidebar.";
                    part.child(self.row("Icons only", about, theme, cx).child(
                        switch("sidebar-icons", "Icons only", slim, theme).on_click(
                            Self::on_click(cx, |this, window, cx| {
                                this.run(Command::SwitchSidebar, window, cx)
                            }),
                        ),
                    ))
                })
                .child(
                    self.row(
                        "Video glow",
                        "The frame takes on the colors of a playing video",
                        theme,
                        cx,
                    )
                    .child(
                        switch("glow", "Video glow", glow, theme).on_click(Self::on_click(
                            cx,
                            move |this, window, cx| {
                                this.switch_glow(!glow, window, cx);
                            },
                        )),
                    ),
                );
        vec![
            side_row.into_any_element(),
            themes.into_any_element(),
            window_part.into_any_element(),
        ]
    }

    fn companion_section(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let is_on = self.company.it.is_some();
        let cards: Vec<_> = Kind::ALL
            .into_iter()
            .map(|kind| {
                self.companion_card(kind, 2., None, theme, window, cx)
                    .into_any_element()
            })
            .collect();
        let who = section("Companion", theme)
            .gap(theme::SPACE_3)
            .child(div().text_color(theme.muted).child(
                "Lives beside your tabs, brings your downloads and looks after memory. \
                 Point at it, stroke it, or pick it up.",
            ))
            .child(div().flex().gap(theme::SPACE_2).children(cards));
        let kind = self.company.kind;
        let coat = self.coat_of(kind);
        let coats = kind.coats();
        let coats = coats.iter().enumerate().map(|(index, one)| {
            let on = index == coat;
            let part = motion::to(
                window,
                format!("coat-{}-{index}", kind.setting()),
                f32::from(on),
                motion::MARK,
            );
            div()
                .id(("coat", index))
                .role(Role::RadioButton)
                .aria_label(format!("Coat: {}", one.name))
                .aria_selected(on)
                .relative()
                .w(px(56.))
                .h(px(48.))
                .flex()
                .items_end()
                .justify_center()
                .pb(px(4.))
                .rounded(theme.shape.radius)
                .tab_index(0)
                .border_2()
                .border_color(Rgba {
                    a: part.clamp(0., 1.),
                    ..theme.accent
                })
                .focus_visible(|coat| coat.border_color(theme.text))
                .child(surface(theme.hover, theme.selected, theme.shape.radius).grow(px(2.)))
                .child(portrait(kind, index, 1., None))
                .on_click(Self::on_click(cx, move |this, _, cx| {
                    this.choose_coat(index, cx);
                }))
        });
        let coats: Vec<_> = coats.collect();
        let name = field(&self.company.name, theme, window, cx);
        let own = section("Make it yours", theme)
            .child(
                self.row("Name", "", theme, cx)
                    .child(name.w(px(200.)).flex_none()),
            )
            .child(
                self.row("Coat", coats_name(kind, coat), theme, cx)
                    .child(div().flex().gap(theme::SPACE_1).children(coats)),
            );
        let cares = self.company.cares();
        let life = section("What it does", theme)
            .child(
                self.row(
                    "How lively it is",
                    "Quiet: it still says what is going on, but never moves. Off: nothing about \
                     it is drawn or runs",
                    theme,
                    cx,
                )
                .child(segments(
                    "liveliness",
                    "How lively it is",
                    &["Usual", "Quiet", "Off"],
                    match (is_on, self.company.quiet) {
                        (false, _) => 2,
                        (true, quiet) => quiet.into(),
                    },
                    theme,
                    Box::new(cx.listener(|this, &index: &usize, window, cx| {
                        if index == 2 {
                            return this.switch_companion(false, window, cx);
                        }
                        this.make_quiet(index == 1, window, cx);
                        this.switch_companion(true, window, cx);
                    })),
                )),
            )
            .when(is_on, |life| {
                life.child(
                    self.row(
                        "Look for heavy tabs",
                        "It goes to the tab that uses the most memory and offers to put it to \
                         sleep. Seldom, and never again for a site where you said no.",
                        theme,
                        cx,
                    )
                    .child(
                        switch("care", "Look for heavy tabs", cares, theme).on_click(
                            Self::on_click(cx, move |this, _, cx| {
                                this.switch_care(!cares, cx);
                            }),
                        ),
                    ),
                )
            });
        let mut parts = vec![who.into_any_element()];
        if is_on {
            parts.push(own.into_any_element());
        }
        parts.push(life.into_any_element());
        parts
    }

    pub(super) fn companion_card(
        &self,
        kind: Kind,
        dot: f32,
        // As high as this, with the words at the side.
        beside: Option<Pixels>,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let on = self.company.it.as_ref().is_some_and(|it| it.kind == kind);
        let greets = self.choices.greets.filter(|greets| greets.0 == kind);
        let greets = greets.map(|(_, since)| since.elapsed());
        let greets = greets.map(|since| {
            if self.reduced_motion {
                return companion::GREETS;
            }
            if since < companion::GREETS {
                motion::next_frame(window);
            }
            since
        });
        let part = motion::to(
            window,
            format!("companion-{}", kind.setting()),
            f32::from(on),
            motion::MARK,
        );
        div()
            .id(kind.setting())
            .role(Role::RadioButton)
            .aria_label(format!("{}. {}", kind.title(), kind.about()))
            .aria_selected(on)
            .relative()
            .flex_1()
            .min_w_0()
            .px(theme::SPACE_2)
            .flex()
            .items_center()
            .gap(theme::SPACE_2)
            .map(|card| match beside {
                Some(height) => card.h(height).pr(theme::SPACE_3),
                None => card.flex_col().pt(theme::SPACE_3).pb(theme::SPACE_2),
            })
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                let greets = this.choices.greets;
                if *over {
                    this.choices.greets = Some((kind, Instant::now()));
                } else if greets.is_some_and(|greets| greets.0 == kind) {
                    this.choices.greets = None;
                }
                cx.notify();
            }))
            .rounded(theme.shape.large)
            .tab_index(0)
            .border_2()
            .border_color(Rgba {
                a: part.clamp(0., 1.),
                ..theme.accent
            })
            .focus_visible(|card| card.border_color(theme.text))
            .child(surface(theme.hover, theme.selected, theme.shape.large).grow(px(2.)))
            .child(portrait(kind, self.coat_of(kind), dot, greets))
            .child(
                div()
                    .map(|words| match beside {
                        Some(_) => words.flex_1().min_w_0(),
                        None => words.w_full().text_center(),
                    })
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(kind.title()))
                    .child(
                        div()
                            .text_size(theme::TEXT_SMALL)
                            .text_color(theme.muted)
                            .child(kind.about()),
                    ),
            )
            .on_click(Self::on_click(cx, move |this, window, cx| {
                this.choose_companion(kind, window, cx);
            }))
    }

    /// A small picture of dash in this theme, in its real colors.
    pub(super) fn look_card(
        &self,
        look: Look,
        // Of the picture.
        height: Pixels,
        // In the gallery, pressing it shows the theme, and only "Keep theme" saves it. This is the
        // card where the Tab key stops.
        stop: Option<Look>,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tries = stop.is_some();
        let chosen = self.choices.looks;
        let on = chosen.look == look;
        let accent = theme::accent_now();
        let side = self.choices.filter.dark().filter(|_| tries);
        let dark = side.unwrap_or_else(|| theme::wants_dark(window));
        let there = theme::build(look, dark, accent, true);
        let kept = self.choices.before.map_or(chosen.look, |it| it.looks.look);
        let state = match () {
            _ if !tries => None,
            _ if look == kept => Some("Current"),
            _ if on => Some("Trying"),
            _ if look.is_new() => Some("New"),
            _ => None,
        };
        let part = motion::to(
            window,
            format!("look-{}", look.name()),
            f32::from(on),
            motion::MARK,
        );
        let (focus, reveals) = self.revealed(tile(look), cx);
        let is_stop = stop.is_none_or(|stop| stop == look);
        let who = self.company.it.as_ref();
        let who = who.map(|it| (it.kind, self.coat_of(it.kind)));
        // Made only for the cards in view. The window is drawn again for every step of the wheel.
        let picture = canvas(
            move |bounds, window, cx| {
                let seen = window.content_mask().bounds.intersect(&bounds);
                let in_view = seen.size.width > px(0.) && seen.size.height > px(0.);
                in_view.then(|| {
                    let mut picture = look_picture(look, there, who).into_any_element();
                    let room = bounds.size.map(AvailableSpace::Definite);
                    picture.prepaint_as_root(bounds.origin, room, window, cx);
                    picture
                })
            },
            |_, picture, window, cx| {
                if let Some(mut picture) = picture {
                    picture.paint(window, cx);
                }
            },
        );
        let picture = picture.h(height).w_full();
        div()
            .id(SharedString::from(look.name()))
            .role(Role::RadioButton)
            .aria_label(match state {
                Some(state) => format!("{}. {}. {state}", look.name(), look.about()),
                None => format!("{}. {}", look.name(), look.about()),
            })
            .aria_selected(on)
            .relative()
            .flex_1()
            .min_w_0()
            .p(px(6.))
            .flex()
            .flex_col()
            .gap(theme::SPACE_2)
            .rounded(theme.shape.large)
            .track_focus(&focus.tab_index(0).tab_stop(is_stop))
            .border_2()
            .border_color(Rgba {
                a: part.clamp(0., 1.),
                ..theme.accent
            })
            .focus_visible(|card| card.border_color(theme.text))
            .child(surface(theme.hover, theme.selected, theme.shape.large).grow(px(2.)))
            .when(tries, |card| card.child(reveals))
            .child(picture)
            .child(
                div()
                    .px(px(4.))
                    .pb(px(2.))
                    .child(
                        div()
                            .flex()
                            .gap(theme::SPACE_1)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(look.name()),
                            )
                            .children(state.map(|state| {
                                div()
                                    .flex_none()
                                    .text_size(theme::TEXT_SMALL)
                                    .text_color(theme.muted)
                                    .child(state)
                            })),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(theme::TEXT_SMALL)
                            .text_color(theme.muted)
                            .child(look.about()),
                    ),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if tries {
                    this.choices.tried_by_key = event.is_keyboard();
                    this.try_look(look, window, cx);
                } else {
                    this.set_choice(Setting::Look(look), window, cx);
                }
                cx.notify();
            }))
    }

    fn accent_row(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let now = self.choices.looks.accent;
        let own = theme::build(
            self.choices.looks.look,
            theme::wants_dark(window),
            None,
            true,
        );
        let mut dots = vec![(Accent::OfTheme, "The theme's own", own.accent)];
        // As it will look, which is not always what was asked for.
        let dark = theme::wants_dark(window);
        let seen = |color| theme::build(self.choices.looks.look, dark, Some(color), true).accent;
        if let Some(color) = theme::system_accent() {
            dots.push((Accent::OfWindows, "As in Windows", seen(color)));
        }
        dots.extend(SWATCHES.map(|(color, name)| (Accent::Own(color), name, seen(color))));
        let dots = dots
            .into_iter()
            .enumerate()
            .map(|(index, (accent, name, color))| {
                let on = accent == now;
                div()
                    .id(("accent", index))
                    .role(Role::RadioButton)
                    .aria_label(format!("Accent: {name}"))
                    .aria_selected(on)
                    .size(px(24.))
                    .flex_none()
                    .p(px(3.))
                    .rounded(theme.shape.radius.max(px(1.)) * 1.5)
                    .border_2()
                    .border_color(if on { theme.text } else { gpui::rgba(0) })
                    .tab_index(0)
                    .focus_visible(|dot| dot.border_color(theme.accent))
                    .relative()
                    .child(
                        surface(
                            theme.selected,
                            theme.border,
                            theme.shape.radius.max(px(1.)) * 1.5,
                        )
                        .grow(px(2.)),
                    )
                    .child(
                        div()
                            .relative()
                            .size_full()
                            .rounded(theme.shape.radius)
                            .bg(color),
                    )
                    .on_click(Self::on_click(cx, move |this, window, cx| {
                        this.set_choice(Setting::Accent(accent), window, cx);
                    }))
            });
        let dots: Vec<_> = dots.collect();
        let about = match now {
            Accent::OfTheme => "The theme's own",
            Accent::OfWindows => "As in Windows",
            Accent::Own(_) => "Your own, made lighter or darker if it is hard to see",
        };
        let input = field(&self.choices.own_accent, theme, window, cx);
        div()
            .w_full()
            .py(theme::SPACE_2)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme::SPACE_3)
            .child(
                div().flex_1().min_w(px(160.)).child("Accent color").child(
                    div()
                        .text_size(theme::TEXT_SMALL)
                        .text_color(theme.muted)
                        .child(about),
                ),
            )
            .child(div().flex().flex_none().gap(px(2.)).children(dots))
            .child(input.flex_none().w(px(92.)))
    }

    /// Six digits in the field are a color, at once.
    pub(super) fn accent_edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(color) = theme::read_color(self.choices.own_accent.read(cx).text()) {
            self.set_choice(Setting::Accent(Accent::Own(color)), window, cx);
        }
    }

    fn start_section(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let starts = [(false, "Tabs from last time"), (true, "A new tab")];
        let now = starts[usize::from(self.choices.new_tab)].1;
        let engine = self.choices.engine.name().to_owned();
        section("Start and search", theme)
            .child(
                self.row(
                    "When dash starts",
                    "Pinned tabs always come back, and so do all tabs after a crash",
                    theme,
                    cx,
                )
                .child(Self::choice_button(
                    "start",
                    "When dash starts",
                    now,
                    theme,
                    cx,
                    move |this, at, window, cx| {
                        let choices = starts.map(|(choice, name)| {
                            let now = choice == this.choices.new_tab;
                            (name.into(), now, Setting::NewTab(choice))
                        });
                        this.show_choices("When dash starts", choices.into(), at, window, cx);
                    },
                )),
            )
            .child(
                self.row(
                    "Search with",
                    "For words typed in the address bar",
                    theme,
                    cx,
                )
                .child(Self::choice_button(
                    "engine",
                    "Search with",
                    engine,
                    theme,
                    cx,
                    Self::show_engines,
                )),
            )
            .when(self.choices.choosing_engine, |section| {
                section.child(
                    div()
                        .pb(theme::SPACE_3)
                        .flex()
                        .items_center()
                        .gap(theme::SPACE_2)
                        .child(field(&self.choices.own_engine, theme, window, cx))
                        .child(
                            main_button("save-engine", "Use it", theme)
                                .on_click(Self::on_click(cx, |this, _, cx| {
                                    this.save_own_engine(cx)
                                })),
                        ),
                )
            })
            .children(self.choices.engine_note.map(|note| {
                div()
                    .id("engine-note")
                    .role(Role::Alert)
                    .aria_label(note)
                    .pb(theme::SPACE_3)
                    .text_color(theme.warning)
                    .child(note)
            }))
    }

    fn sleep_section(&self, theme: &'static Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let timer = |timer, id, label, about, cx: &mut Context<Self>| {
            self.row(label, about, theme, cx).child(Self::choice_button(
                id,
                label,
                after(self.sleep.minutes(timer)),
                theme,
                cx,
                move |this, at, window, cx| {
                    this.show_times(timer, Anchor::Pointer(at), window, cx);
                },
            ))
        };
        let sites = self.sleep.sites().map(str::to_owned).enumerate();
        section("Sleeping tabs", theme)
            .child(self.limit_row(theme, cx))
            .child(timer(
                Timer::Suspend,
                "suspend",
                "Pause background tabs",
                "A paused page stays in memory but does nothing",
                cx,
            ))
            .child(timer(
                Timer::Unload,
                "unload",
                "Close their pages to free memory",
                "Never one with unsaved text. The page loads again when you return",
                cx,
            ))
            .children(sites.map(|(index, name)| {
                let label = format!("Let {name} sleep again");
                self.row(name.clone(), "Never sleeps", theme, cx).child(
                    icon_button("let-sleep", icons::CLOSE, "Remove", theme)
                        .id(("let-sleep", index))
                        .aria_label(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.keep_site_awake(name.clone(), false);
                            cx.notify();
                        })),
                )
            }))
            .when(self.sleep.sites().next().is_none(), |section| {
                section.child(self.row(
                    "Sites that never sleep",
                    "None yet. Right-click a tab to add its site.",
                    theme,
                    cx,
                ))
            })
    }

    fn downloads_section(&self, theme: &'static Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let folder = match (&self.choices.folder, self.choices.folder_gone) {
            (Some(own), true) => format!(
                "{}: dash cannot save there now. Files go to {} until it is back",
                own.display(),
                self.choices.usual_folder.display()
            ),
            _ => self.choices.folder().to_string_lossy().into_owned(),
        };
        let own = self.choices.folder.is_some();
        let limit = self.downloads.limit().to_string();
        section("Downloads", theme)
            .child(
                self.row("Save files in", folder, theme, cx)
                    .when(
                        self.choices.refused.contains(&Preference::DownloadFolder),
                        |row| row.child(div().text_color(theme.warning).child("Not in force")),
                    )
                    .when(own, |row| {
                        row.child(
                            text_button("usual-folder", "Use the usual folder", theme).on_click(
                                Self::on_click(cx, |this, window, cx| {
                                    this.use_download_folder(None, window, cx);
                                }),
                            ),
                        )
                    })
                    .child(
                        text_button("folder", "Change…", theme).on_click(Self::on_click(
                            cx,
                            |this, window, cx| {
                                this.choose_download_folder(window, cx);
                            },
                        )),
                    ),
            )
            .child(
                self.row(
                    "Sort into folders",
                    "Pictures, Videos, Music, Documents, Archives, Programs. For new files",
                    theme,
                    cx,
                )
                .child(
                    switch("sort", "Sort into folders", self.choices.sort, theme).on_click(
                        Self::on_click(cx, |this, _, cx| {
                            this.sort_files(!this.choices.sort, cx);
                        }),
                    ),
                ),
            )
            .child(self.pace_row(false, theme, cx))
            .child(self.pace_row(true, theme, cx))
            .child(
                self.row("Downloads at once", "The others wait", theme, cx)
                    .child(
                        text_button("download-limit", limit.clone(), theme)
                            .aria_label(format!("Downloads at once: {limit}. Change"))
                            .on_click(Self::on_click(cx, |this, window, cx| {
                                this.change_download_limit(window, cx);
                            })),
                    ),
            )
    }

    fn pace_row(&self, night: bool, theme: &'static Theme, cx: &mut Context<Self>) -> gpui::Div {
        let (id, label, about, pace) = match night {
            false => (
                "pace",
                "Speed",
                "For large files. A call or a video in dash always gets room, and a game pauses \
                 them. Balanced leaves some of your line free, Background most of it",
                self.speeds.day.name(),
            ),
            true => (
                "pace-night",
                "Speed at night",
                "From 23:00 to 7:00, by the clock of this PC",
                self.speeds.night.map_or("As by day", Pace::name),
            ),
        };
        self.row(label, about, theme, cx).child(
            text_button(id, pace, theme)
                .aria_label(format!("{label}: {pace}. Change"))
                .on_click(Self::on_click(cx, move |this, window, cx| {
                    this.change_pace(night, window, cx);
                })),
        )
    }

    fn privacy_section(&self, theme: &'static Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let autofill = self.choices.autofill;
        section("Permissions and forms", theme)
            .child(
                self.row(
                    "Site permissions",
                    "Camera, microphone, location, notifications, clipboard",
                    theme,
                    cx,
                )
                .child(
                    text_button("permissions", "Review", theme).on_click(Self::on_click(
                        cx,
                        |this, window, cx| {
                            this.run(Command::Permissions, window, cx);
                        },
                    )),
                ),
            )
            .child(
                self.row(
                    "Remember what you enter in forms",
                    self.about(
                        Preference::Autofill,
                        "Such as names and addresses. Microsoft WebView2 keeps them in dash's \
                         profile folder on this PC.",
                    ),
                    theme,
                    cx,
                )
                .child(
                    switch(
                        "autofill",
                        "Remember what you enter in forms",
                        autofill,
                        theme,
                    )
                    .on_click(Self::on_click(cx, move |this, _, cx| {
                        this.switch_autofill(!autofill, cx);
                    })),
                ),
            )
    }

    fn agent_advice(theme: &'static Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let point = |text: &'static str| {
            div()
                .flex()
                .gap(theme::SPACE_3)
                .child(icon(icons::WARNING, theme.warning))
                .child(div().flex_1().min_w_0().child(text))
        };
        div()
            .id("agent-advice")
            .role(Role::Group)
            .aria_label("Before you turn it on")
            .my(theme::SPACE_3)
            .p(theme::SPACE_5)
            .flex()
            .flex_col()
            .gap(theme::SPACE_3)
            .rounded(theme.shape.large)
            .bg(theme.raised)
            .border(theme.shape.edge)
            .border_color(theme.border)
            .child(
                div()
                    .text_size(theme::TEXT_HEADING)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Before you turn it on"),
            )
            .child(point(
                "Don't give the agent secrets: no passwords, codes, card numbers or private \
                 text. What it knows, it could type into the wrong page.",
            ))
            .child(point(
                "Web pages can lie to an agent. Read each question before you allow it. dash \
                 shows the text and the site.",
            ))
            .child(point(
                "Stay and watch. \"Pause\" and \"Stop\" are always there.",
            ))
            .child(
                div()
                    .pt(theme::SPACE_2)
                    .flex()
                    .gap(theme::SPACE_2)
                    .child(
                        main_button("agent-on", "Turn on", theme)
                            .on_click(Self::on_click(cx, |this, _, cx| {
                                this.switch_agent(true, cx)
                            })),
                    )
                    .child(text_button("agent-not-now", "Not now", theme).on_click(
                        Self::on_click(cx, |this, _, cx| this.switch_agent(false, cx)),
                    )),
            )
    }

    fn trials_section(&self, theme: &'static Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let on = self.choices.agent;
        section("Agent mode", theme).child(
            self.row(
                "Let an AI agent use a window of its own",
                "Such as Claude Code, on this PC. It opens from the menu, with an empty profile, \
                 and asks you before the agent types your words, sends, buys or deletes. \
                 Experimental: it is not proven that no page can trick an agent.",
                theme,
                cx,
            )
            .child(
                switch("agent-mode", "Agent mode", on, theme).on_click(Self::on_click(
                    cx,
                    move |this, _, cx| {
                        // First the advice, then the switch.
                        if on || this.choices.agent_advice {
                            this.switch_agent(false, cx);
                        } else {
                            this.choices.agent_advice = true;
                            cx.notify();
                        }
                    },
                )),
            ),
        )
        .children(self.choices.agent_advice.then(|| Self::agent_advice(theme, cx)))
        .when(on, |section| {
            section.child(
                self.row(
                    "Open the agent window",
                    "Also in the menu, as \"Agent mode…\". It shows how to connect an agent",
                    theme,
                    cx,
                )
                .child(
                    text_button("agent-open", "Open", theme).on_click(Self::on_click(
                        cx,
                        |this, window, cx| this.run(Command::Agent, window, cx),
                    )),
                ),
            )
        })
    }

    fn delete_section(&self, theme: &'static Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = [
            (Data::History, "Every page in the history, and the cache"),
            (
                Data::Sites,
                "Signs you out everywhere. Text that sites keep for you is lost",
            ),
            (Data::Cache, "Copies of pages and pictures"),
            (Data::Downloads, "The files stay"),
            (Data::Forms, "What the two switches above have saved"),
        ];
        let rows = rows.into_iter().enumerate().map(|(index, (data, about))| {
            self.row(what(data), about, theme, cx).child(
                text_button("delete", "Delete…", theme)
                    .id(("delete", index))
                    .aria_label(format!("Delete: {}", what(data)))
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        this.ask_delete(data, event.position(), window, cx);
                    })),
            )
        });
        let rows: Vec<_> = rows.collect();
        section("Delete browsing data", theme)
            .children(rows)
            .children(self.choices.deleted.clone().map(|note| {
                div()
                    .id("deleted")
                    .role(Role::Status)
                    .aria_label(note.clone())
                    .pb(theme::SPACE_3)
                    .text_color(theme.muted)
                    .child(note)
            }))
    }

    fn blocking_section(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let there = self.blocker.has_files();
        let on = self.blocker.is_on();
        let section = section("Ad blocking", theme);
        let section =
            if there {
                let about = format!(
                    "uBlock Origin Lite {}. {}. Private windows do not use it.",
                    blocker::VERSION,
                    self.blocker.status().trim_end_matches('.')
                );
                section.child(self.row("Block ads and trackers", about, theme, cx).child(
                    switch("blocking", "Block ads and trackers", on, theme).on_click(
                        Self::on_click(cx, move |this, _, cx| this.switch_blocking(!on, cx)),
                    ),
                ))
            } else if let Some(part) = self.blocker.fetching() {
                section
                    .child(super::moving::working(
                        "Downloading uBlock Origin Lite…",
                        part,
                        theme,
                        window,
                    ))
                    .child(
                        div().flex().child(
                            text_button("blocker-stop", "Stop", theme)
                                .on_click(Self::on_click(cx, |this, _, _| this.stop_fetching())),
                        ),
                    )
            } else {
                let about = format!(
                    "With uBlock Origin Lite {} by Raymond Hill and others, which is not part of \
                     dash. \"Turn on\" downloads 9 MB from its official page, \
                     github.com/uBlockOrigin/uBOL-home, and checks that it is exactly the file \
                     that was tested with dash. Licence: GPL-3.0.",
                    blocker::VERSION,
                );
                let trouble = self.blocker.trouble();
                section
                    .child(
                        self.row("Block ads and trackers", about, theme, cx)
                            .child(main_button("blocker-get", "Turn on", theme).on_click(
                                Self::on_click(cx, |this, _, cx| this.want_blocking(cx)),
                            )),
                    )
                    .children(trouble.map(|words| {
                        // For someone who gets it from its page.
                        let words = format!("{words} The file is called {}.", blocker::FILE);
                        div()
                            .id("blocker-trouble")
                            .role(Role::Status)
                            .aria_label(words.clone())
                            .py(theme::SPACE_2)
                            .child(words)
                    }))
                    .child(
                        div()
                            .ml(-theme::SPACE_3)
                            .flex()
                            .child(
                                quiet_button("blocker-file", "Choose file…", theme).on_click(
                                    Self::on_click(cx, |this, window, cx| {
                                        this.choose_blocker_file(window, cx);
                                    }),
                                ),
                            )
                            .child(
                                quiet_button("blocker-page", "Its page and licence", theme)
                                    .on_click(Self::on_click(cx, |this, window, cx| {
                                        this.open_tab(blocker::RELEASE.into(), false, window, cx);
                                    })),
                            ),
                    )
            };
        let exceptions = self.blocking_exceptions().into_iter().enumerate();
        section.children(exceptions.map(|(index, name)| {
            let label = format!("Block ads on {name} again");
            self.row(name.clone(), "Nothing is blocked here", theme, cx)
                .child(
                    icon_button("block-again", icons::CLOSE, "Remove", theme)
                        .id(("block-again", index))
                        .aria_label(label)
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.block_site_again(&name, cx)),
                        ),
                )
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_keys_stay_in_the_gallery() {
        use Step::*;
        for (at, all, columns, step, to) in [
            (0, 16, 3, Up, 0),
            (0, 16, 3, Left, 0),
            (0, 16, 3, Down, 3),
            (4, 16, 3, Up, 1),
            (2, 16, 3, Right, 3),
            // The last row has one theme only.
            (14, 16, 3, Down, 15),
            (15, 16, 3, Down, 15),
            (15, 16, 3, Right, 15),
            (13, 16, 2, Down, 15),
            (0, 1, 2, Down, 0),
        ] {
            assert_eq!(tile_beside(at, all, columns, step), to, "{at} of {all}");
        }
    }

    #[test]
    fn the_gallery_begins_with_the_present_theme() {
        let all = gallery(Look::Monsoon, Filter::All);
        assert_eq!(all[..3], [Look::Monsoon, Look::Gothic, Look::Berry]);
        assert_eq!(all.len(), Look::ALL.len());
        assert!(!gallery(Look::Ink, Filter::Light).contains(&Look::Ink));
        let pixel = gallery(Look::Dash, Filter::Pixel);
        assert_eq!(pixel.first(), Some(&Look::Gothic));
        assert_eq!(pixel.last(), Some(&Look::Arcade));
    }

    #[test]
    fn everything_that_can_be_deleted_is_remembered_until_it_is() {
        // The history and the list of downloads are dash's own.
        for data in [Data::Sites, Data::Cache, Data::Forms] {
            assert!(DELETABLE.iter().any(|&(other, _)| other == data));
        }
    }
}
