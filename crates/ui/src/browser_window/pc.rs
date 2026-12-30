//! Care for the PC: how much memory dash may use, and staying out of the way of games.

use std::{
    collections::{BTreeSet, HashMap},
    time::Duration,
};

use gpui::{AnyElement, Context, Role, SharedString, Window, div, prelude::*, px, relative};
use tabs::{Held, KeepAwake, TabId};

use super::{Anchor, BrowserEvent, BrowserWindow, settings::section, tab_label};
use crate::{
    controls::{switch, text_button},
    motion,
    popup::{Choice, Row},
    theme::{self, Theme},
};

const LIMIT: &str = "memory-limit";
const GAMES: &str = "game-mode";
const NOT_GAMES: &str = "not-games";

/// Between two looks at the memory, while background tabs are loaded.
const MEASURE_EVERY: Duration = Duration::from_secs(30);
/// An unloaded page gives its memory back over this time.
const SETTLE: Duration = Duration::from_secs(25);
/// Programs to choose from in the settings.
const REMEMBERED: usize = 4;
/// Tabs named in the settings, when dash cannot reach the limit.
const NAMED: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Limit {
    #[default]
    Auto,
    None,
    /// In MB.
    Of(u32),
}

impl Limit {
    pub fn from_setting(value: Option<&str>) -> Self {
        match value {
            Some("none") => Self::None,
            Some(value) => match value.parse() {
                Ok(mb) if mb > 0 => Self::Of(mb),
                _ => Self::Auto,
            },
            None => Self::Auto,
        }
    }

    fn setting(self) -> String {
        match self {
            Self::Auto => "auto".into(),
            Self::None => "none".into(),
            Self::Of(mb) => mb.to_string(),
        }
    }

    /// For a PC with this much memory. Automatic is a quarter of it.
    fn mb(self, ram: u32) -> Option<u32> {
        match self {
            Self::Auto => Some((ram / 4).clamp(1024, 8192)),
            Self::None => None,
            Self::Of(mb) => Some(mb),
        }
    }

    fn label(self, ram: u32) -> String {
        match self {
            Self::Auto => format!("Automatic ({})", amount(self.mb(ram).unwrap_or_default())),
            Self::None => "No limit".into(),
            Self::Of(mb) => amount(mb),
        }
    }
}

/// "850 MB", "2 GB" or "1.4 GB".
fn amount(mb: u32) -> String {
    if mb < 1000 {
        return format!("{mb} MB");
    }
    let gb = format!("{:.1}", f64::from(mb) / 1024.);
    format!("{} GB", gb.trim_end_matches(".0"))
}

fn why(held: Held) -> &'static str {
    match held {
        Held::Awake(KeepAwake::Audio) => "plays sound",
        Held::Awake(KeepAwake::Capture) => "uses the camera, microphone or screen",
        Held::Awake(KeepAwake::Call) => "is in a call",
        Held::Awake(KeepAwake::Download) => "is downloading",
        Held::Awake(KeepAwake::DevTools) => "has developer tools open",
        Held::Awake(KeepAwake::Pinned) => "is pinned",
        Held::Awake(KeepAwake::Steered) => "has video shortcuts on",
        Held::Awake(KeepAwake::Site) => "is on a site that never sleeps",
        Held::Unsaved => "has text you have not sent",
        Held::Pdf => "shows a PDF, which would lose its place",
        Held::Linked => "is tied to another tab",
        Held::MayAsk => "may want to ask before it closes",
        Held::JustUsed => "was open a moment ago",
        Held::Loading => "is still loading",
        Held::Refused => "could not sleep, and is asked again soon",
    }
}

pub(super) struct Pc {
    limit: Limit,
    /// What this PC has, in MB.
    ram: u32,
    /// All of dash, when it was last measured.
    used: Option<u32>,
    /// The last figure there was, for whoever looks. The limit must not go by an old one.
    shown: Option<u32>,
    /// Since when someone has waited for the first one.
    waits_since: Option<Duration>,
    /// When someone opened the section, and which gauge that is. A new one does not slide.
    opened_at: Duration,
    gauge: u64,
    measure_at: Duration,
    /// A page has just gone, so a figure from now would be too high.
    settling: bool,
    games: bool,
    not_games: BTreeSet<String>,
    /// The program that has the whole screen, as Windows says.
    in_front: Option<String>,
    /// It is there since the last look, so it is no accident.
    playing: bool,
    /// The last ones, for the settings.
    noticed: Vec<String>,
}

impl Pc {
    pub fn new(settings: &HashMap<String, String>, ram: u32) -> Self {
        let get = |name| settings.get(name).map(String::as_str);
        Self {
            limit: Limit::from_setting(get(LIMIT)),
            ram,
            used: None,
            shown: None,
            waits_since: None,
            opened_at: Duration::ZERO,
            gauge: 0,
            measure_at: Duration::ZERO,
            settling: false,
            games: get(GAMES) != Some("off"),
            not_games: get(NOT_GAMES)
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect(),
            in_front: None,
            playing: false,
            noticed: Vec::new(),
        }
    }

    /// Everything waits for the end of a game.
    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// Another program covers the screen, whether it is a game or a film.
    pub fn fills_screen(&self) -> bool {
        self.playing || self.in_front.is_some()
    }

    fn is_over(&self) -> bool {
        let limit = self.limit.mb(self.ram);
        matches!((self.used, limit), (Some(used), Some(limit)) if used > limit)
    }

    /// What Windows says now. Returns whether the game begins or ends.
    fn see(&mut self, in_front: Option<String>) -> bool {
        let is_game = |name: &String| self.games && !self.not_games.contains(name);
        let stays = in_front.is_some() && in_front == self.in_front;
        let playing = in_front.as_ref().is_some_and(is_game) && (stays || self.playing);
        if let Some(name) = &in_front
            && !self.noticed.contains(name)
        {
            self.noticed.insert(0, name.clone());
            self.noticed.truncate(REMEMBERED);
        }
        self.in_front = in_front;
        std::mem::replace(&mut self.playing, playing) != playing
    }
}

/// So long after the section was opened, new figures appear and do not slide.
const ARRIVING: Duration = Duration::from_secs(1);
/// So long nobody misses a figure that is not there yet.
const PATIENCE: Duration = Duration::from_secs(3);

impl BrowserWindow {
    /// Before the tabs are looked at.
    pub(super) fn tick_pc(
        &mut self,
        in_front: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pc.see(in_front) {
            self.game_changed(window, cx);
        }
        self.sleep.over_budget = self.pc.is_over() && !self.pc.playing;
        self.sleep.game = self.pc.playing;
        let now = self.schedule.now;
        if self.pc.playing || now < self.pc.measure_at {
            return;
        }
        let watched = self.shows_memory() && self.is_focused(window);
        let limited = self.pc.limit != Limit::None && self.has_loaded_background();
        if watched || limited {
            self.pc.settling = false;
            self.pc.measure_at = if watched { now } else { now + MEASURE_EVERY };
            self.measure_memory();
        }
    }

    fn has_loaded_background(&self) -> bool {
        let active = self.tabs.active().id;
        let mut list = self.tabs.list().iter();
        list.any(|tab| tab.id != active && tab.page == tabs::Page::Loaded)
    }

    fn game_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let playing = self.pc.playing;
        let mut commands = self.downloads.hold(playing);
        commands.extend(self.downloads.pause_for_game(playing));
        self.command_downloads(commands);
        if !playing {
            self.pc.measure_at = self.schedule.now + SETTLE;
        }
        self.update_companion(window, cx);
        self.update_glow(window, cx);
        cx.emit(BrowserEvent::Game(playing));
        cx.notify();
    }

    /// Someone looks at the figures now, and must not wait for the next round.
    pub(super) fn look_at_memory(&mut self) {
        self.pc.opened_at = self.started.elapsed();
        self.pc.gauge += 1;
        if self.pc.shown.is_none() && self.pc.waits_since.is_none() {
            self.pc.waits_since = Some(self.started.elapsed());
        }
        self.measure_memory();
    }

    /// A page is gone. What it used follows slowly.
    pub(super) fn wait_for_memory(&mut self) {
        self.pc.used = None;
        self.pc.settling = true;
        self.sleep.over_budget = false;
        self.pc.measure_at = self.schedule.now + SETTLE;
    }

    pub(super) fn memory_used(&mut self, mb: u32, cx: &mut Context<Self>) {
        let new = self.pc.shown.replace(mb) != Some(mb);
        self.pc.waits_since = None;
        if self.started.elapsed() < self.pc.opened_at + ARRIVING {
            self.pc.gauge += 1;
        }
        if new && self.shows_memory() {
            cx.notify();
        }
        // Another reason to measure must not hurry the pages that are going.
        if self.pc.settling && !self.shows_memory() {
            return;
        }
        self.pc.used = Some(mb);
    }

    pub(super) fn set_memory_limit(&mut self, limit: Limit, cx: &mut Context<Self>) {
        self.pc.limit = limit;
        self.pc.settling = false;
        self.save_setting(LIMIT, limit.setting());
        self.pc.measure_at = Duration::ZERO;
        cx.notify();
    }

    pub(super) fn switch_games(&mut self, on: bool, cx: &mut Context<Self>) {
        self.pc.games = on;
        self.save_setting(GAMES, if on { "on" } else { "off" });
        cx.notify();
    }

    pub(super) fn except_game(&mut self, name: String, except: bool, cx: &mut Context<Self>) {
        if except {
            self.pc.not_games.insert(name);
        } else {
            self.pc.not_games.remove(&name);
        }
        let names: Vec<&str> = self.pc.not_games.iter().map(String::as_str).collect();
        self.save_setting(NOT_GAMES, names.join("\n"));
        cx.notify();
    }

    /// Used, the limit, and the tabs that keep dash from reaching it.
    pub(super) fn budget(&self) -> (Option<u32>, Option<u32>, Vec<(TabId, Held)>) {
        let held = self.sleep.with_rules(|rules| self.tabs.held(rules));
        (self.pc.used, self.pc.limit.mb(self.pc.ram), held)
    }

    pub(super) fn show_limits(&mut self, at: Anchor, window: &mut Window, cx: &mut Context<Self>) {
        let ram = self.pc.ram;
        let sizes = [1, 2, 3, 4, 6, 8, 12, 16, 24, 32].map(|gb| Limit::Of(gb * 1024));
        let sizes = sizes.into_iter().filter(|it| it.mb(ram) <= Some(ram));
        let choices = [Limit::Auto].into_iter().chain(sizes).chain([Limit::None]);
        let mut rows = vec![Row::Note("Memory for dash".into()), Row::Separator];
        rows.extend(choices.map(|limit| {
            let detail = if limit == self.pc.limit {
                "Current"
            } else {
                ""
            };
            Row::new(limit.label(ram), detail, Choice::MemoryLimit(limit))
        }));
        self.show_popup(at, rows, None, window, cx);
    }

    // In the settings

    pub(super) fn gauge(&self, theme: &'static Theme, window: &Window) -> AnyElement {
        let (_, limit, held) = self.budget();
        let used = self.pc.shown;
        // Without a limit, compared with the whole PC.
        let whole = limit.unwrap_or(self.pc.ram).max(1);
        let over = self.pc.is_over();
        let part = used.unwrap_or_default() as f32 / whole as f32;
        // Another opening of the section starts with what is true now, and so do the figures that
        // come a moment later. Otherwise the bar would begin to slide when the section stands still.
        let part = motion::to(
            window,
            ("gauge", self.pc.gauge),
            part.clamp(0., 1.),
            motion::TAB,
        );
        // The first figure is there at once. Only if it is not, dash says why nothing is.
        let since = self.pc.waits_since;
        let long = since.is_some_and(|since| self.started.elapsed() >= since + PATIENCE);
        let now = used.map_or_else(
            || if long { "Measuring…" } else { "\u{2007}" }.to_owned(),
            amount,
        );
        let of = match (used, limit) {
            (None, _) => String::new(),
            (_, Some(limit)) => format!("of {}", amount(limit)),
            (_, None) => format!("of the {} in this PC", amount(self.pc.ram)),
        };
        let (about, names) = self.explain(over, limit.is_some(), &held);
        section("Memory now", theme)
            .gap(theme::SPACE_2)
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(theme::SPACE_2)
                    .child(div().text_size(theme::TEXT_TITLE).child(now.clone()))
                    .child(div().text_color(theme.muted).child(of.clone())),
            )
            .child(
                div()
                    .id("gauge")
                    .role(Role::ProgressIndicator)
                    .aria_label(format!("dash uses {now} {of}"))
                    .w_full()
                    .h(px(8.))
                    .rounded(px(4.))
                    .bg(theme.selected)
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(relative(part))
                            .rounded(px(4.))
                            .bg(if over { theme.warning } else { theme.accent }),
                    ),
            )
            .child(div().text_color(theme.muted).child(about))
            .children(names.into_iter().map(|line| div().truncate().child(line)))
            .into_any_element()
    }

    /// A sentence, and a line for each tab that is in the way.
    fn explain(
        &self,
        over: bool,
        limited: bool,
        held: &[(TabId, Held)],
    ) -> (&'static str, Vec<SharedString>) {
        if !limited {
            return ("Tabs sleep only after the times below.", Vec::new());
        }
        if !over {
            let about = "If dash needs more, it closes the page you have not used for longest. \
                         The tab stays, and loads again when you open it.";
            return (about, Vec::new());
        }
        let active = self.tabs.active().id;
        let awaited = self.tabs.list().iter().any(|tab| {
            tab.id != active
                && tab.page == tabs::Page::Loaded
                && !held.iter().any(|&(id, _)| id == tab.id)
        });
        if awaited {
            return (
                "Over the limit. The next tab is about to sleep.",
                Vec::new(),
            );
        }
        if held.is_empty() {
            let about = "Over the limit. All other tabs sleep already, so this is what the open \
                         page and dash need.";
            return (about, Vec::new());
        }
        let line = |&(id, held): &(TabId, Held)| {
            let tab = self.tabs.get(id)?;
            Some(format!("{} {}", tab_label(tab), why(held)).into())
        };
        let mut lines: Vec<SharedString> = held.iter().filter_map(line).take(NAMED).collect();
        if held.len() > NAMED {
            lines.push(format!("and {} more", held.len() - NAMED).into());
        }
        ("Over the limit. These tabs cannot sleep now:", lines)
    }

    pub(super) fn limit_row(&self, theme: &'static Theme, cx: &mut Context<Self>) -> AnyElement {
        self.row(
            "Memory limit",
            "Pages with sound, calls or unsaved text stay, even above it",
            theme,
            cx,
        )
        .child(Self::choice_button(
            "memory-limit",
            "Memory limit",
            self.pc.limit.label(self.pc.ram),
            theme,
            cx,
            |this, at, window, cx| this.show_limits(Anchor::Pointer(at), window, cx),
        ))
        .into_any_element()
    }

    pub(super) fn games_section(
        &self,
        theme: &'static Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let on = self.pc.games;
        let line = |name: &String, except: bool, cx: &mut Context<Self>| {
            let (about, label) = if except {
                ("Not a game. dash goes on as usual", "Treat as a game")
            } else {
                ("Had the whole screen", "Not a game")
            };
            let id = SharedString::from(format!("game-{name}"));
            let chosen = name.clone();
            self.row(name.clone(), about, theme, cx).child(
                text_button("game", label, theme)
                    .id(id)
                    .aria_label(format!("{label}: {name}"))
                    .on_click(Self::on_click(cx, move |this, _, cx| {
                        this.except_game(chosen.clone(), !except, cx);
                    })),
            )
        };
        let noticed = self.pc.noticed.iter();
        let noticed = noticed.filter(|name| !self.pc.not_games.contains(*name));
        let noticed: Vec<_> = noticed.map(|name| line(name, false, cx)).collect();
        let excepted: Vec<_> = self
            .pc
            .not_games
            .iter()
            .map(|name| line(name, true, cx))
            .collect();
        section("Games", theme)
            .child(
                self.row(
                    "Make room for games",
                    "While another program has the whole screen, background tabs sleep, nothing \
                     in dash moves and waiting downloads wait. Sound and calls go on.",
                    theme,
                    cx,
                )
                .child(
                    switch("games", "Make room for games", on, theme)
                        .on_click(Self::on_click(cx, move |this, _, cx| {
                            this.switch_games(!on, cx)
                        })),
                ),
            )
            .when(on, |section| section.children(noticed).children(excepted))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_are_read_and_fit_the_pc() {
        for limit in [Limit::Auto, Limit::None, Limit::Of(3072)] {
            assert_eq!(Limit::from_setting(Some(&limit.setting())), limit);
        }
        for nonsense in [None, Some(""), Some("-1"), Some("0"), Some("x")] {
            assert_eq!(Limit::from_setting(nonsense), Limit::Auto);
        }
        assert_eq!(Limit::Auto.mb(16_000), Some(4000));
        assert_eq!(Limit::Auto.mb(2000), Some(1024));
        assert_eq!(Limit::Auto.mb(200_000), Some(8192));
        assert_eq!(amount(850), "850 MB");
        assert_eq!(
            (amount(2048), amount(1434)),
            ("2 GB".into(), "1.4 GB".into())
        );
    }

    #[test]
    fn a_game_counts_from_the_second_look_and_ends_at_once() {
        let mut pc = Pc::new(&HashMap::new(), 16_000);
        let game = || Some("game.exe".to_owned());
        assert!(!pc.see(game()));
        assert!(!pc.see(None));
        assert!(!pc.see(game()));
        assert!(pc.see(game()) && pc.is_playing());
        assert!(!pc.see(game()));
        assert!(pc.see(None) && !pc.is_playing());
        assert_eq!(pc.noticed, ["game.exe"]);
    }

    #[test]
    fn exceptions_and_the_switch_are_obeyed_even_during_a_game() {
        let film = || Some("film.exe".to_owned());
        let settings = HashMap::from([(NOT_GAMES.to_owned(), "film.exe".to_owned())]);
        let mut pc = Pc::new(&settings, 16_000);
        assert!(!pc.see(film()) && !pc.see(film()));
        pc.not_games.clear();
        assert!(pc.see(film()) && pc.is_playing());
        pc.games = false;
        assert!(pc.see(film()) && !pc.is_playing());
    }
}
