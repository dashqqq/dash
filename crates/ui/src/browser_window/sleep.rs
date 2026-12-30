//! Tab sleeping as the window sees it: the user's choices, the clock, memory
//! estimates, and the events that other parts of dash can listen to.

use std::{
    collections::{BTreeSet, HashMap},
    time::Duration,
};

use engine::{BlockState, Colors, EngineCommand, PageCheck, Part, Usage, ViewCommand, ViewId};
use gpui::{Context, EventEmitter, Window};
use tabs::{Ask, Check, KeepAwake, Page, Rules, Tab, TabId};

use super::BrowserWindow;
use crate::{Action, address};

const SITES_SETTING: &str = "never-sleep-sites";

/// A suspended page gives memory back over a few seconds.
const MEASURE_DELAY: Duration = Duration::from_secs(10);
/// How often to notice that developer tools were closed, while some are open.
const DEVTOOLS_CHECK: Duration = Duration::from_secs(60);
/// Nobody is at the PC.
const AWAY: Duration = Duration::from_secs(5 * 60);

/// So long a page may take to begin, before dash looks whether it uses anything.
const CAPTURE_STARTS: Duration = Duration::from_secs(5);
/// So often dash looks whether it still does.
const CAPTURE_LOOK: Duration = Duration::from_secs(2);

/// Something that happened in the browser. Subscribe to `BrowserWindow`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrowserEvent {
    /// Sent again when a suspended tab is unloaded.
    TabSlept {
        tab: TabId,
        unloaded: bool,
    },
    TabWoke(TabId),
    /// What a page uses of the camera, the microphone and the screen has changed.
    Captures(TabId, tabs::Capture),
    /// Settings that the engine did not take.
    Refused(Vec<engine::Preference>),
    DataDeleted(engine::Data, bool),
    /// The window should close, but this many tabs may lose something.
    CloseQuestion {
        tabs: usize,
    },
    /// The colors of a playing video, or `None` if it cannot be read.
    VideoRead {
        tab: TabId,
        colors: Option<Colors>,
    },
    AudioStarted(TabId),
    AudioStopped(TabId),
    /// The file of this download is there already.
    HasAlready(i64),
    /// What came of comparing a checksum.
    Checked(i64, &'static str),
    /// What dash knows about the video of a page.
    Film(String),
    /// For the test of "Show again".
    Again(String),
    /// What the list of links shows.
    Links(String),
    /// The page waits until the user says what it may use.
    SiteAsks(TabId),
    /// The ad blocker has done what the user wanted, or failed.
    Blocking(BlockState),
    DownloadStarted(TabId),
    DownloadFinished {
        tab: TabId,
        ok: bool,
    },
    /// A row of the downloads list is in another phase, or was asked about.
    DownloadChanged {
        id: i64,
        phase: &'static str,
        received: i64,
    },
    /// Another program has the whole screen, or no longer.
    Game(bool),
    /// For tests: where the companion was drawn last, in the window, and what it does.
    Companion(Option<(i32, i32, &'static str)>),
    /// For tests: a typed letter is on the screen.
    KeyShown(Duration),
    /// For tests: the watch over motion has ended.
    Moved,
    /// The way to a site has been checked, or another service has answered.
    PathKnown(String),
    /// What moving in found or did, in words.
    BroughtOver(String),
    /// What became of passwords from another browser. Never what they are.
    Logins(String),
    /// A page was turned into this much Markdown, or it had no text.
    Markdown(Option<usize>),
    /// For tests.
    Budget,
    /// Matches from the history were found, and then drawn, this long after the
    /// user typed.
    Suggested {
        found: Duration,
        shown: Duration,
    },
}

impl EventEmitter<BrowserEvent> for BrowserWindow {}

/// What the app looks up every two seconds.
#[derive(Clone, Debug, Default)]
pub struct Pulse {
    /// Counts from the start of dash.
    pub now: Duration,
    pub low_memory: bool,
    /// Windows is set to show few animations.
    pub reduced_motion: bool,
    /// On the clock of the PC, from 0 to 23.
    pub hour: u32,
    /// Since the last key or movement of the mouse, in any program.
    pub left_alone: Duration,
    /// The program that fills a whole screen, such as "game.exe".
    pub in_front: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timer {
    Suspend,
    Unload,
}

impl Timer {
    fn setting(self) -> &'static str {
        match self {
            Self::Suspend => "suspend-minutes",
            Self::Unload => "unload-minutes",
        }
    }

    /// What the user can choose. `None` is never.
    pub fn choices(self) -> &'static [Option<u64>] {
        match self {
            Self::Suspend => &[
                Some(1),
                Some(2),
                Some(5),
                Some(10),
                Some(30),
                Some(60),
                None,
            ],
            Self::Unload => &[
                Some(5),
                Some(10),
                Some(15),
                Some(30),
                Some(60),
                Some(120),
                Some(240),
                None,
            ],
        }
    }

    pub fn label(self, minutes: Option<u64>) -> String {
        match self {
            Self::Suspend => format!("Suspend tabs: {}", after(minutes).to_lowercase()),
            Self::Unload => format!("Unload tabs: {}", after(minutes).to_lowercase()),
        }
    }
}

pub fn after(minutes: Option<u64>) -> String {
    match minutes {
        None => "Never".into(),
        Some(1) => "After 1 minute".into(),
        Some(minutes) if minutes < 60 => format!("After {minutes} minutes"),
        Some(60) => "After 1 hour".into(),
        Some(minutes) => format!("After {} hours", minutes / 60),
    }
}

/// Shorter times for tests. They replace the user's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TestTimes {
    pub suspend: Option<Duration>,
    pub unload: Option<Duration>,
}

pub(super) struct SleepChoices {
    suspend: Option<u64>,
    unload: Option<u64>,
    test: TestTimes,
    sites: BTreeSet<String>,
    low_memory: bool,
    pub over_budget: bool,
    pub game: bool,
}

impl SleepChoices {
    pub fn new(settings: &HashMap<String, String>, test: TestTimes) -> Self {
        let minutes = |timer: Timer, normal| match settings.get(timer.setting()) {
            Some(value) if value == "never" => None,
            Some(value) => value.parse().ok().or(normal),
            None => normal,
        };
        let sites = settings.get(SITES_SETTING).map_or("", String::as_str);
        Self {
            suspend: minutes(Timer::Suspend, Some(5)),
            unload: minutes(Timer::Unload, Some(15)),
            test,
            sites: sites.lines().map(str::to_owned).collect(),
            low_memory: false,
            over_budget: false,
            game: false,
        }
    }

    pub fn minutes(&self, timer: Timer) -> Option<u64> {
        match timer {
            Timer::Suspend => self.suspend,
            Timer::Unload => self.unload,
        }
    }

    /// Runs `then` with the rules for the tab engine.
    pub fn with_rules<T>(&self, then: impl FnOnce(&Rules) -> T) -> T {
        let time = |minutes: Option<u64>| minutes.map(|minutes| Duration::from_secs(minutes * 60));
        then(&Rules {
            suspend_after: self.test.suspend.or(time(self.suspend)),
            unload_after: self.test.unload.or(time(self.unload)),
            low_memory: self.low_memory,
            over_budget: self.over_budget,
            game: self.game,
            never_sleeps: &|url| self.keeps_awake(url),
        })
    }

    /// The sites that never sleep.
    pub fn sites(&self) -> impl Iterator<Item = &str> {
        self.sites.iter().map(String::as_str)
    }

    pub fn keeps_awake(&self, url: &str) -> bool {
        self.sites.contains(site(url))
    }
}

/// The name that "this site" stands for.
pub(super) fn site(url: &str) -> &str {
    address::host(address::authority(url)).trim_start_matches("www.")
}

fn capture(uses: engine::Capture) -> tabs::Capture {
    tabs::Capture {
        camera: uses.camera,
        microphone: uses.microphone,
        screen: uses.screen,
    }
}

/// In words, or nothing. For the tab and for screen readers.
pub(super) fn capture_label(uses: tabs::Capture) -> Option<&'static str> {
    Some(match (uses.screen, uses.camera, uses.microphone) {
        (true, false, false) => "sees your screen",
        (true, true, _) => "uses your camera and sees your screen",
        (true, false, true) => "uses your microphone and sees your screen",
        (false, true, true) => "uses your camera and microphone",
        (false, true, false) => "uses your camera",
        (false, false, true) => "uses your microphone",
        (false, false, false) => return None,
    })
}

/// What a page does, for the task manager.
pub(super) fn busy_label(busy: KeepAwake) -> &'static str {
    match busy {
        KeepAwake::Audio => "Awake, playing sound",
        KeepAwake::Capture => "Awake, uses camera, mic or screen",
        KeepAwake::Call => "Awake, in a call",
        KeepAwake::Download => "Awake, downloading",
        KeepAwake::DevTools => "Awake, developer tools open",
        KeepAwake::Steered => "Awake, video shortcuts are on",
        KeepAwake::Pinned | KeepAwake::Site => "Awake",
    }
}

/// The question before "Sleep now".
pub(super) fn sleep_question(ask: Ask, name: &str) -> String {
    match ask {
        Ask::Call => format!("\u{201c}{name}\u{201d} is in a call. Sleeping ends it."),
        Ask::Capture => format!(
            "\u{201c}{name}\u{201d} uses your camera, microphone or screen. Sleeping ends that."
        ),
        Ask::Unsaved => format!(
            "\u{201c}{name}\u{201d} has text that you have not sent. It stays there while the tab sleeps."
        ),
        Ask::Both => format!(
            "\u{201c}{name}\u{201d} is in a call or records, and has something that would be lost. \
             It cannot sleep until one of them is over."
        ),
    }
}

/// When to do the things that are not tied to one tab.
#[derive(Default)]
pub(super) struct Schedule {
    pub now: Duration,
    measure_at: Option<Duration>,
    /// When developer tools were last opened, if any may still be open.
    devtools_at: Option<Duration>,
    /// When to look next what a page uses, and what the looks have shown.
    captures: HashMap<TabId, Looks>,
}

/// Whether a page still uses a camera, a microphone or the screen.
#[derive(Default)]
pub(super) struct Looks {
    /// `None` if dash cannot tell, until the page begins with something new.
    next: Option<Duration>,
    seen: bool,
    /// So often in a row nothing was found.
    missed: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Depth {
    Awake,
    Suspended,
    Unloaded,
}

impl Depth {
    fn of(tab: &Tab) -> Self {
        match (tab.is_asleep(), tab.page) {
            (false, _) => Self::Awake,
            (true, Page::Unloaded) => Self::Unloaded,
            (true, _) => Self::Suspended,
        }
    }
}

impl BrowserWindow {
    /// Call about every two seconds.
    pub fn tick(&mut self, pulse: Pulse, window: &mut Window, cx: &mut Context<Self>) {
        let now = pulse.now;
        self.schedule.now = now;
        self.sleep.low_memory = pulse.low_memory;
        self.tick_pc(pulse.in_front, window, cx);
        let still = pulse.reduced_motion || self.pc.is_playing();
        if still != self.windows_is_still {
            self.windows_is_still = still;
            self.reduced_motion = still;
            self.update_companion(window, cx);
            self.update_glow(window, cx);
            cx.notify();
        }
        // The accent, transparency or high contrast may have changed in Windows.
        let theme = crate::theme::Theme::of(window);
        if self
            .framed
            .is_some_and(|framed| !std::ptr::eq(framed, theme))
        {
            self.color_frame(window);
        }
        let night = !(7..22).contains(&pulse.hour);
        self.tick_companion(night, pulse.left_alone >= AWAY, window, cx);
        self.send(Action::Engine(EngineCommand::Tidy));
        self.give_up_closing(now, window, cx);
        self.tick_downloads(window, cx);
        self.look_at_pace(pulse.hour);
        self.look_at_captures();
        self.tick_updates(pulse.left_alone, window, cx);
        let effects = self.sleep.with_rules(|rules| self.tabs.tick(now, rules));
        if !effects.is_empty() {
            self.apply(effects, window, cx);
        }

        let schedule = &mut self.schedule;
        let measure = schedule.measure_at.is_some_and(|at| now >= at)
            || schedule
                .devtools_at
                .is_some_and(|at| now >= at + DEVTOOLS_CHECK);
        let watched = self.shows_tasks() && self.is_focused(window);
        if watched && !measure {
            self.measure_memory();
        }
        let schedule = &mut self.schedule;
        if measure {
            schedule.measure_at = None;
            schedule.devtools_at = schedule.devtools_at.map(|_| now);
            self.measure_memory();
        }
        // A page cannot be asked once a link has started to replace it, so the
        // position is noted while the user reads. This also helps after a crash.
        if self.is_focused(window) && self.active_live().is_some_and(|live| !live.loading) {
            self.command_active(ViewCommand::ReadScroll);
        }
    }

    pub(super) fn measure_memory(&self) {
        self.send(Action::Engine(EngineCommand::MeasureMemory));
    }

    pub(super) fn memory_measured(
        &mut self,
        pages: Vec<(ViewId, Usage)>,
        parts: Vec<(Part, Usage)>,
        devtools: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let all = pages.iter().map(|(_, usage)| usage.mb);
        let all = all.chain(parts.iter().map(|(_, usage)| usage.mb)).sum();
        self.memory_used(all, cx);
        for &(id, usage) in &pages {
            self.tabs.set_memory(TabId(id.0), usage.mb);
        }
        self.usage_measured(&pages, parts);
        // Their window needs a moment to appear.
        let settled = |at| self.schedule.now >= at + MEASURE_DELAY;
        if !devtools && self.schedule.devtools_at.is_some_and(settled) {
            self.schedule.devtools_at = None;
            self.tabs.devtools_all_closed();
        }
        self.tabs_changed(window, cx);
        self.care_for_tabs(window, cx);
    }

    pub(super) fn open_devtools(&mut self) {
        let id = self.tabs.active().id;
        self.tabs.devtools_opened(id);
        self.schedule.devtools_at = Some(self.schedule.now);
        self.command_page(id, ViewCommand::OpenDevTools);
    }

    pub(super) fn checked(
        &mut self,
        id: TabId,
        check: Option<PageCheck>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let check = check.map(|check| Check {
            unsaved: check.unsaved,
            pdf: check.pdf,
            linked: check.linked,
            call: check.call,
        });
        let effects = self
            .sleep
            .with_rules(|rules| self.tabs.checked(id, check, rules));
        self.apply(effects, window, cx);
    }

    pub(super) fn suspend_finished(
        &mut self,
        id: TabId,
        ok: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tabs.suspend_finished(id, ok);
        self.schedule.measure_at = Some(self.schedule.now + MEASURE_DELAY);
        self.tabs_changed(window, cx);
    }

    /// The page may use it from now on. A camera takes a moment to start.
    pub(super) fn capture_started(
        &mut self,
        tab: TabId,
        uses: engine::Capture,
        cx: &mut Context<Self>,
    ) {
        self.tabs.capture_started(tab, capture(uses));
        let looks = Looks {
            next: Some(self.schedule.now + CAPTURE_STARTS),
            ..Looks::default()
        };
        self.schedule.captures.insert(tab, looks);
        cx.emit(BrowserEvent::Captures(tab, self.captured(tab)));
        cx.notify();
    }

    fn captured(&self, tab: TabId) -> tabs::Capture {
        self.tabs.get(tab).map(Tab::capture).unwrap_or_default()
    }

    fn look_at_captures(&mut self) {
        let now = self.schedule.now;
        let tabs = &self.tabs;
        let mut due = Vec::new();
        self.schedule.captures.retain(|&tab, looks| {
            let uses = tabs.get(tab).is_some_and(|tab| tab.capture().is_any());
            if uses && looks.next.is_some_and(|next| now >= next) {
                looks.next = Some(now + CAPTURE_STARTS);
                due.push(tab);
            }
            uses
        });
        for tab in due {
            self.command_page(tab, ViewCommand::AskCapture);
        }
    }

    pub(super) fn capture_seen(
        &mut self,
        tab: TabId,
        uses: Option<engine::Capture>,
        cx: &mut Context<Self>,
    ) {
        let now = self.schedule.now;
        let Some(looks) = self.schedule.captures.get_mut(&tab) else {
            return;
        };
        let Some(uses) = uses else {
            // Then it counts as used until another page is there. That is the safe side.
            looks.next = None;
            return;
        };
        if uses.is_any() {
            looks.seen = true;
            looks.missed = 0;
            looks.next = Some(now + CAPTURE_LOOK);
        } else {
            looks.missed += 1;
            if !looks.seen && looks.missed < 2 {
                return;
            }
        }
        let uses = capture(uses);
        if self.captured(tab) != uses {
            self.tabs.set_capture(tab, uses);
            cx.emit(BrowserEvent::Captures(tab, uses));
            cx.notify();
        }
    }

    /// Tells listeners which tabs fell asleep or woke. Tabs that are new here do
    /// not count, or every restart would announce all of them.
    pub(super) fn announce_sleep(&mut self, cx: &mut Context<Self>) {
        let depths: HashMap<TabId, Depth> = self
            .tabs
            .list()
            .iter()
            .map(|tab| (tab.id, Depth::of(tab)))
            .collect();
        let before = std::mem::replace(&mut self.depths, depths);
        for (&tab, &depth) in &self.depths {
            if before.get(&tab).is_none_or(|&before| before == depth) {
                continue;
            }
            cx.emit(match depth {
                Depth::Awake => BrowserEvent::TabWoke(tab),
                Depth::Suspended => BrowserEvent::TabSlept {
                    tab,
                    unloaded: false,
                },
                Depth::Unloaded => BrowserEvent::TabSlept {
                    tab,
                    unloaded: true,
                },
            });
        }
    }

    // Choices

    pub(super) fn set_timer(&mut self, timer: Timer, minutes: Option<u64>) {
        match timer {
            Timer::Suspend => self.sleep.suspend = minutes,
            Timer::Unload => self.sleep.unload = minutes,
        }
        let value = minutes.map_or("never".into(), |minutes| minutes.to_string());
        self.save_setting(timer.setting(), value);
    }

    pub(super) fn set_never_sleeps(&mut self, id: TabId, never: bool) {
        let Some(tab) = self.tabs.get(id) else { return };
        let site = site(&tab.url).to_owned();
        self.keep_site_awake(site, never);
    }

    pub(super) fn keep_site_awake(&mut self, site: String, never: bool) {
        if never {
            self.sleep.sites.insert(site);
        } else {
            self.sleep.sites.remove(&site);
        }
        let sites: Vec<&str> = self.sleep.sites.iter().map(String::as_str).collect();
        self.save_setting(SITES_SETTING, sites.join("\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_sites_are_read_from_the_settings() {
        let choices = |settings: &[(&str, &str)]| {
            let settings = settings
                .iter()
                .map(|&(name, value)| (name.to_owned(), value.to_owned()))
                .collect();
            SleepChoices::new(&settings, TestTimes::default())
        };
        let normal = choices(&[]);
        assert_eq!((normal.suspend, normal.unload), (Some(5), Some(15)));
        // A time chosen earlier stays, even one that used to be the default.
        assert_eq!(choices(&[("unload-minutes", "30")]).unload, Some(30));
        let chosen = choices(&[
            ("suspend-minutes", "10"),
            ("unload-minutes", "never"),
            ("never-sleep-sites", "a.example\nb.example"),
        ]);
        assert_eq!((chosen.suspend, chosen.unload), (Some(10), None));
        assert!(chosen.keeps_awake("https://www.a.example:8/x"));
        assert!(!chosen.keeps_awake("https://other.a.example/"));
        assert_eq!(choices(&[("suspend-minutes", "?")]).suspend, Some(5));
    }

    #[test]
    fn the_normal_times_can_be_chosen_again() {
        let normal = SleepChoices::new(&HashMap::new(), TestTimes::default());
        for timer in [Timer::Suspend, Timer::Unload] {
            assert!(timer.choices().contains(&normal.minutes(timer)));
        }
        assert_eq!(after(Some(120)), "After 2 hours");
    }
}
