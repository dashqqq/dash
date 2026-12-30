//! "Video shortcuts": two keys that work while another program is in front. One pauses or plays
//! the video of one tab, the other shows its last ten seconds again. Only from "Start" to "Stop",
//! only for the video that the user has chosen, and never by itself after a restart.
//!
//! Windows gives dash the two keys, and nothing else that is typed.

use engine::{Again, AgainCommand, AgainTrouble, ViewCommand};
use gpui::{Context, SharedString, Window};
use tabs::{Page, TabId};

use super::{BrowserEvent, BrowserWindow, popup::Anchor, tab_label};
use crate::{
    Action, icons,
    popup::{Choice, Row},
};

/// "Show again", and "Play or pause".
const SETTINGS: [&str; 2] = ["show-again-key", "play-or-pause-key"];
const NAMES: [&str; 2] = ["Show the last 10 seconds again", "Play or pause"];

/// A key of the keyboard as Windows numbers it. Only those that one hand finds and that nobody
/// types text with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key(u32);

const PAUSE: Key = Key(0x13);
const INSERT: Key = Key(0x2D);

impl Key {
    fn number_pad() -> impl Iterator<Item = Self> {
        (0x60..=0x6F).filter(|it| *it != 0x6C).map(Self)
    }

    fn beyond_f12() -> impl Iterator<Item = Self> {
        (0x7C..=0x87).map(Self)
    }

    fn all() -> impl Iterator<Item = Self> {
        [PAUSE, INSERT]
            .into_iter()
            .chain(Self::number_pad())
            .chain(Self::beyond_f12())
    }

    pub fn number(self) -> u32 {
        self.0
    }

    /// Never another key, whatever the settings say.
    pub fn from_number(number: u32) -> Option<Self> {
        Self::all().find(|it| it.0 == number)
    }

    fn name(self) -> String {
        match self.0 {
            0x13 => "Pause".into(),
            0x2D => "Insert".into(),
            0x60..=0x69 => format!("Num {}", self.0 - 0x60),
            0x6A => "Num *".into(),
            0x6B => "Num +".into(),
            0x6D => "Num -".into(),
            0x6E => "Num .".into(),
            0x6F => "Num /".into(),
            _ => format!("F{}", self.0 - 0x7C + 13),
        }
    }
}

/// What a row of the panel does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The panel, for this tab.
    Show(TabId),
    Start,
    Stop,
    /// The keys to choose from, for the first or the second.
    Keys(usize, Group),
    Take(usize, Key),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    All,
    NumberPad,
    BeyondF12,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Off,
    /// The page looks for the video.
    Looking(TabId),
    /// Windows is asked for the keys.
    Asking(TabId),
    On(TabId),
}

pub(super) struct Steer {
    keys: [Key; 2],
    state: State,
    /// Which tab the open panel is about.
    shown: Option<TabId>,
    /// Why nothing happened, until the next thing works.
    said: Option<SharedString>,
    /// Presses that were on their way when it was stopped have another number.
    turn: u32,
}

impl Steer {
    pub fn new(settings: &std::collections::HashMap<String, String>) -> Self {
        let kept = |at: usize| {
            let number = settings.get(SETTINGS[at])?.parse().ok()?;
            Key::from_number(number)
        };
        let keys = [kept(0).unwrap_or(PAUSE), kept(1).unwrap_or(INSERT)];
        Self {
            keys: if keys[0] == keys[1] {
                [PAUSE, INSERT]
            } else {
                keys
            },
            state: State::Off,
            shown: None,
            said: None,
            turn: 0,
        }
    }

    /// The tab whose video the keys belong to.
    pub fn tab(&self) -> Option<TabId> {
        match self.state {
            State::On(tab) => Some(tab),
            _ => None,
        }
    }

    fn target(&self) -> Option<TabId> {
        match self.state {
            State::Off => None,
            State::Looking(tab) | State::Asking(tab) | State::On(tab) => Some(tab),
        }
    }

    pub fn describe(&self) -> String {
        let [again, toggle] = self.keys.map(Key::name);
        let said = self.said.as_deref().unwrap_or("nothing");
        format!(
            "{:?} | {} | {again} | {toggle} | {said}",
            self.state, self.turn
        )
    }
}

fn words(trouble: AgainTrouble) -> Option<&'static str> {
    Some(match trouble {
        // It stands where it should.
        AgainTrouble::Start => return None,
        AgainTrouble::Ad => "An ad is playing. dash leaves ads alone.",
        AgainTrouble::Loading => "The video is still loading.",
        AgainTrouble::None => "Play the video first, then press Start.",
        AgainTrouble::Several => "This page plays more than one video.",
        AgainTrouble::Protected => "This video is protected, and dash leaves it alone.",
        AgainTrouble::Live => "A live video cannot go back.",
        AgainTrouble::Gone => "The page shows another video now.",
    })
}

impl BrowserWindow {
    /// Private windows leave nothing behind, and their videos are nobody else's business.
    pub(super) fn can_steer(&self, tab: TabId) -> bool {
        let page = self.tabs.get(tab);
        !self.private && page.is_some_and(|it| it.page == Page::Loaded && !it.is_asleep())
    }

    pub(super) fn steer_row(&self, tab: TabId) -> Option<Row> {
        let step = |label: &'static str, detail: &'static str, step| {
            Row::new(label, detail, Choice::Steer(step)).icon(icons::AGAIN)
        };
        if self.steer.tab().is_some() {
            return Some(step("Stop video shortcuts", "", Step::Stop));
        }
        self.can_steer(tab)
            .then(|| step("Video shortcuts", "›", Step::Show(tab)))
    }

    pub(super) fn steer_step(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        match step {
            Step::Show(tab) => {
                self.steer.shown = Some(tab);
                self.steer.said = None;
                self.show_steering(window, cx);
            }
            Step::Start => {
                let Some(tab) = self.steer.shown.filter(|&tab| self.can_steer(tab)) else {
                    return;
                };
                self.stop_steering(None, window, cx);
                self.steer.said = None;
                self.steer.state = State::Looking(tab);
                self.command_page(tab, ViewCommand::Again(AgainCommand::Arm));
            }
            Step::Stop => self.stop_steering(None, window, cx),
            Step::Keys(which, group) => self.show_keys(which, group, window, cx),
            Step::Take(which, key) => self.take_key(which, key, window, cx),
        }
        cx.notify();
    }

    fn take_key(&mut self, which: usize, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.steer.keys;
        self.steer.keys[which] = key;
        if self.steer.keys[1 - which] == key {
            // They change places.
            self.steer.keys[1 - which] = before[which];
        }
        if self.steer.keys != before {
            for (name, key) in SETTINGS.into_iter().zip(self.steer.keys) {
                self.save_setting(name, key.number().to_string());
            }
        }
        self.show_steering(window, cx);
    }

    /// What the keys do, which they are, and what that means for a game.
    fn show_steering(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let [again, toggle] = self.steer.keys.map(Key::name);
        let key = |which: usize, key: &str| {
            let choice = Choice::Steer(Step::Keys(which, Group::All));
            Row::new(NAMES[which], format!("{key}  ›"), choice)
        };
        let mut rows = vec![
            Row::Title("Video shortcuts".into()),
            Row::Note(
                "For watching beside another program. Some games keep all keys for themselves."
                    .into(),
            ),
            key(0, &again),
            key(1, &toggle),
            Row::Separator,
        ];
        if let Some(tab) = self.steer.shown.and_then(|tab| self.tabs.get(tab)) {
            rows.push(Row::Note(format!("Video: {}", tab_label(tab)).into()));
        }
        rows.push(Row::Note(
            format!(
                "While this is on, dash gets {again} and {toggle}. Other programs won't get \
                 those keys. This tab stays awake until you stop."
            )
            .into(),
        ));
        if let Some(said) = &self.steer.said {
            rows.push(Row::Separator);
            rows.push(Row::Note(said.clone()));
        }
        rows.push(Row::Separator);
        rows.push(Row::new("Start", "", Choice::Steer(Step::Start)).icon(icons::AGAIN));
        self.show_popup(Anchor::MainMenu, rows, None, window, cx);
    }

    fn show_keys(
        &mut self,
        which: usize,
        group: Group,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.steer.keys[which];
        let row = |key: Key| {
            let detail = if key == now { "Current" } else { "" };
            Row::new(key.name(), detail, Choice::Steer(Step::Take(which, key)))
        };
        let more = |label: &'static str, group| {
            Row::new(label, "›", Choice::Steer(Step::Keys(which, group)))
        };
        let mut rows = vec![Row::Title(NAMES[which].into()), Row::Separator];
        match group {
            Group::All => {
                rows.extend([PAUSE, INSERT].map(row));
                rows.push(more("A key of the number pad", Group::NumberPad));
                rows.push(more("F13 to F24", Group::BeyondF12));
            }
            Group::NumberPad => {
                rows.push(Row::Note("These work while Num Lock is on.".into()));
                rows.extend(Key::number_pad().map(row));
            }
            Group::BeyondF12 => {
                rows.push(Row::Note(
                    "Some keyboards and mice can send these from a key of their own.".into(),
                ));
                rows.extend(Key::beyond_f12().map(row));
            }
        }
        self.show_popup(Anchor::MainMenu, rows, None, window, cx);
    }

    /// The keys go back to Windows at once, whatever the page does.
    pub(super) fn stop_steering(
        &mut self,
        why: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_on = self.steer.tab().is_some();
        let Some(tab) = self.steer.target() else {
            return;
        };
        self.steer.state = State::Off;
        self.steer.turn += 1;
        self.tabs.set_steered(None);
        self.send(Action::VideoKeys {
            window: self.host,
            turn: self.steer.turn,
            keys: None,
        });
        if self.tabs.get(tab).is_some_and(|it| it.page == Page::Loaded) {
            self.command_page(tab, ViewCommand::Again(AgainCommand::Stop));
        }
        if let Some(why) = why {
            self.steer.said = Some(why.into());
            if was_on {
                self.say_done(format!("Video shortcuts are off. {why}"), window, cx);
            }
        }
        cx.notify();
    }

    /// The tab has gone, sleeps, or shows another page.
    pub(super) fn steering_follows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.steer.target()
            && !self.can_steer(tab)
        {
            self.stop_steering(Some("Its tab is closed or asleep."), window, cx);
        }
    }

    pub(super) fn steered_page_goes(
        &mut self,
        tab: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.steer.target() == Some(tab) {
            self.stop_steering(words(AgainTrouble::Gone), window, cx);
        }
    }

    /// The page has answered.
    pub(super) fn steered(
        &mut self,
        tab: TabId,
        what: AgainCommand,
        trouble: Option<AgainTrouble>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (self.steer.state, what, trouble) {
            (State::Looking(target), AgainCommand::Arm, None) if target == tab => {
                self.steer.state = State::Asking(tab);
                self.steer.turn += 1;
                self.send(Action::VideoKeys {
                    window: self.host,
                    turn: self.steer.turn,
                    keys: Some(self.steer.keys.map(Key::number)),
                });
            }
            (State::Looking(target), AgainCommand::Arm, Some(trouble)) if target == tab => {
                self.steer.state = State::Off;
                self.steer.said = words(trouble).map(Into::into);
                self.show_steering(window, cx);
            }
            (State::On(target), _, Some(AgainTrouble::Gone)) if target == tab => {
                self.stop_steering(words(AgainTrouble::Gone), window, cx);
            }
            (State::On(target), _, trouble) if target == tab => {
                self.steer.said = trouble.and_then(words).map(Into::into);
            }
            _ => {}
        }
        cx.notify();
    }

    /// Something came of it later.
    pub(super) fn steered_later(
        &mut self,
        tab: TabId,
        told: Again,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.steer.tab() != Some(tab) {
            return;
        }
        match told {
            Again::Gone => self.stop_steering(words(AgainTrouble::Gone), window, cx),
            Again::Denied => {
                self.steer.said =
                    Some("The page does not let dash play it. Press play there.".into());
            }
            Again::Shown { .. } => self.steer.said = None,
        }
        cx.notify();
    }

    /// Windows has given dash the keys, or says which one it cannot have.
    pub fn video_keys_answered(
        &mut self,
        turn: u32,
        taken: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let State::Asking(tab) = self.steer.state else {
            return;
        };
        if turn != self.steer.turn {
            return;
        }
        match taken {
            None => {
                self.steer.state = State::On(tab);
                self.tabs.set_steered(Some(tab));
                let [again, toggle] = self.steer.keys.map(Key::name);
                let words = format!("{again}: last 10 seconds again. {toggle}: play or pause.");
                self.say_done(words, window, cx);
                self.steering_follows(window, cx);
            }
            Some(key) => {
                let name = Key::from_number(key).map_or("this key".into(), Key::name);
                self.stop_steering(None, window, cx);
                self.steer.said = Some(
                    format!("Another program already uses {name}. Choose another key.").into(),
                );
                self.show_steering(window, cx);
            }
        }
        cx.emit(BrowserEvent::Again(format!(
            "keys {}",
            self.steer.describe()
        )));
        cx.notify();
    }

    /// One of the two keys was pressed, wherever the user is.
    pub fn video_key(&mut self, turn: u32, which: usize) {
        if turn != self.steer.turn {
            return;
        }
        if let State::On(tab) = self.steer.state {
            let what = match which {
                0 => AgainCommand::Again,
                _ => AgainCommand::Toggle,
            };
            self.command_page(tab, ViewCommand::Again(what));
        }
    }

    /// For tests.
    pub fn describe_steering(&self) -> String {
        self.steer.describe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_keys_that_nobody_types_with() {
        let all: Vec<_> = Key::all().collect();
        assert_eq!(all.len(), 2 + 15 + 12);
        let names: std::collections::HashSet<_> = all.iter().map(|it| it.name()).collect();
        assert_eq!(names.len(), all.len());
        assert_eq!(Key(0x60).name(), "Num 0");
        assert_eq!(
            (Key(0x7C).name(), Key(0x87).name()),
            ("F13".into(), "F24".into())
        );
        for typed in (0x30..=0x5A).chain([0x08, 0x09, 0x0D, 0x1B, 0x20, 0x2E, 0x6C, 0x7B, 0]) {
            assert_eq!(Key::from_number(typed), None, "{typed:#x}");
        }
    }

    #[test]
    fn damaged_settings_give_the_usual_keys() {
        let with = |one: &str, two: &str| {
            let pair = [(SETTINGS[0], one), (SETTINGS[1], two)];
            Steer::new(&pair.map(|(a, b)| (a.into(), b.into())).into()).keys
        };
        assert_eq!(with("65", "x"), [PAUSE, INSERT]);
        assert_eq!(with("45", "45"), [PAUSE, INSERT]);
        assert_eq!(with("45", "19"), [INSERT, PAUSE]);
        assert_eq!(with("124", "96"), [Key(0x7C), Key(0x60)]);
    }
}
