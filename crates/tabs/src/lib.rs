//! The list of tabs as plain logic: no interface, Windows calls, clock or I/O.
//!
//! Every operation returns the [`Effect`]s the page engine must carry out, in
//! order. There is always at least one tab, and pinned tabs always come first.

mod history;
mod sleep;
#[cfg(test)]
mod sleep_tests;
#[cfg(test)]
mod tests;

use std::time::Duration;

use history::{History, Step};
use sleep::Sleep;

pub use history::Entry;
pub use sleep::{Ask, Capture, Check, Held, KeepAwake, Rules};

/// Closed tabs that can be reopened.
const CLOSED_LIMIT: usize = 25;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TabId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// No page exists: a blank tab, or one that loads when it is selected.
    Unloaded,
    Loaded,
    /// The page's process stopped. `has_view` is false if the whole engine did.
    Crashed {
        has_view: bool,
    },
}

#[derive(Clone, Debug)]
pub struct Tab {
    pub id: TabId,
    /// Empty for a blank tab.
    pub url: String,
    pub title: String,
    pub pinned: bool,
    pub muted: bool,
    pub page: Page,
    /// The tab whose link or script opened this one.
    opener: Option<TabId>,
    history: History,
    sleep: Sleep,
    /// Estimated memory of the page, last measured awake and suspended.
    pub awake_mb: Option<u32>,
    asleep_mb: Option<u32>,
    /// Its address was a file. Opening it again would only download that once more.
    only_file: bool,
    /// The page of dash itself that it shows, while it has no address.
    own: Option<String>,
    draft: Draft,
    /// When it was selected last, as a count. 0 if never.
    used: u64,
}

/// How a page of dash itself is written down between two starts. Never opened by the engine.
const OWN: &str = "dash:";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Create a page view. `popup` is set when it answers an engine request, and
    /// then the engine opens the address itself.
    Load {
        id: TabId,
        url: String,
        popup: Option<u64>,
    },
    Navigate(TabId, String),
    Reload(TabId),
    Back(TabId),
    Forward(TabId),
    /// Cut the engine's own back/forward list down to the current page.
    ResetHistory(TabId),
    Show(TabId),
    Hide(TabId),
    SetMuted(TabId, bool),
    Close(TabId),
    /// Ask the page what sleeping could lose. Answer with [`Tabs::checked`].
    Check(TabId),
    /// Answer with [`Tabs::suspend_finished`].
    Suspend(TabId),
    Resume(TabId),
    /// Ask whether the page would warn before being left. Answer with
    /// [`Tabs::leave_answered`].
    AskLeave(TabId),
    /// Close the page to free its memory. The tab stays.
    Unload(TabId),
    /// Ask the user before this tab sleeps. For yes there is [`Tabs::sleep_anyway`].
    AskSleep(TabId, Ask),
}

/// What survives a restart.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    pub tabs: Vec<SavedTab>,
    pub active: usize,
}

impl Session {
    /// Leaves only the pinned tabs, behind a new one.
    pub fn keep_pinned(&mut self) {
        self.tabs.retain(|tab| tab.pinned);
        if !self.tabs.is_empty() {
            self.active = self.tabs.len();
            self.tabs.push(SavedTab::default());
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedTab {
    pub url: String,
    pub title: String,
    pub pinned: bool,
    pub muted: bool,
    /// The back/forward list, and the position of the current page in it.
    pub history: Vec<Entry>,
    pub position: usize,
    /// Estimated memory of the page when it was last awake.
    pub awake_mb: Option<u32>,
    pub draft: Draft,
}

/// What the user has typed in a new tab, and not opened yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Draft {
    /// In the address bar.
    pub address: String,
    /// In the search box of the page.
    pub search: String,
}

impl Draft {
    pub fn is_empty(&self) -> bool {
        self.address.is_empty() && self.search.is_empty()
    }
}

#[derive(Default)]
pub struct NewTab {
    /// Empty for a blank tab.
    pub url: String,
    pub background: bool,
    pub opener: Option<TabId>,
    pub popup: Option<u64>,
}

#[cfg_attr(test, derive(Clone))]
struct Closed {
    index: usize,
    tab: SavedTab,
}

#[cfg_attr(test, derive(Clone))]
pub struct Tabs {
    list: Vec<Tab>,
    active: TabId,
    next_id: u64,
    /// How often a tab was selected so far.
    selections: u64,
    closed: Vec<Closed>,
    /// Time since dash started, as of the last tick.
    now: Duration,
}

impl Default for Tabs {
    fn default() -> Self {
        Self::numbered_from(1)
    }
}

impl Tabs {
    /// One blank tab with this number. Later tabs count on from there.
    pub fn numbered_from(first: u64) -> Self {
        let mut tabs = Self {
            list: Vec::new(),
            active: TabId(0),
            next_id: first,
            selections: 0,
            closed: Vec::new(),
            now: Duration::ZERO,
        };
        tabs.active = tabs.insert(0, SavedTab::default(), None);
        tabs
    }
}

impl Tabs {
    pub fn list(&self) -> &[Tab] {
        &self.list
    }

    pub fn active(&self) -> &Tab {
        &self.list[self.active_index()]
    }

    pub fn active_index(&self) -> usize {
        // `active` always names a tab in the list.
        self.index(self.active).unwrap_or(0)
    }

    pub fn get(&self, id: TabId) -> Option<&Tab> {
        self.list.iter().find(|tab| tab.id == id)
    }

    pub fn can_reopen(&self) -> bool {
        !self.closed.is_empty()
    }

    fn get_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.list.iter_mut().find(|tab| tab.id == id)
    }

    fn index(&self, id: TabId) -> Option<usize> {
        self.list.iter().position(|tab| tab.id == id)
    }

    fn pinned_count(&self) -> usize {
        self.list.iter().filter(|tab| tab.pinned).count()
    }

    /// Adds an unloaded tab near `index`, respecting the pinned group.
    fn insert(&mut self, index: usize, mut saved: SavedTab, opener: Option<TabId>) -> TabId {
        let own = saved.url.strip_prefix(OWN).map(str::to_owned);
        if own.is_some() {
            saved.url.clear();
            saved.history.clear();
            saved.position = 0;
        }
        let id = TabId(self.next_id);
        self.next_id += 1;
        let pinned = self.pinned_count();
        let index = if saved.pinned {
            index.min(pinned)
        } else {
            index.clamp(pinned, self.list.len())
        };
        let history = if saved.history.is_empty() && !saved.url.is_empty() {
            History::new(vec![Entry::from(&*saved.url)], 0)
        } else {
            History::new(saved.history, saved.position)
        };
        let tab = Tab {
            id,
            url: saved.url,
            title: saved.title,
            pinned: saved.pinned,
            muted: saved.muted,
            page: Page::Unloaded,
            opener,
            history,
            sleep: Sleep::default(),
            awake_mb: saved.awake_mb,
            asleep_mb: None,
            only_file: false,
            own,
            draft: saved.draft,
            used: 0,
        };
        self.list.insert(index, tab);
        id
    }

    fn load(&mut self, id: TabId, popup: Option<u64>, effects: &mut Vec<Effect>) {
        let Some(tab) = self.get_mut(id) else { return };
        if tab.url.is_empty() && popup.is_none() {
            return;
        }
        tab.forget_page();
        tab.page = Page::Loaded;
        tab.sleep = Sleep::for_new_page(popup.is_some());
        effects.push(Effect::Load {
            id,
            url: tab.url.clone(),
            popup,
        });
        if tab.muted {
            effects.push(Effect::SetMuted(id, true));
        }
    }

    // Opening and closing

    pub fn open(&mut self, new: NewTab) -> (TabId, Vec<Effect>) {
        let index = match new.opener.and_then(|opener| self.index(opener)) {
            // After the opener and the tabs it has already opened.
            Some(opener) => {
                let siblings = self.list[opener + 1..]
                    .iter()
                    .take_while(|tab| tab.opener == new.opener);
                opener + 1 + siblings.count()
            }
            None => self.list.len(),
        };
        let saved = SavedTab {
            url: new.url,
            ..Default::default()
        };
        let id = self.insert(index, saved, new.opener);
        let mut effects = Vec::new();
        self.load(id, new.popup, &mut effects);
        if !new.background {
            effects.extend(self.activate(id));
        }
        (id, effects)
    }

    /// Adds tabs that do not load before the user opens them.
    pub fn add_unloaded(&mut self, tabs: Vec<SavedTab>) {
        for saved in tabs {
            self.insert(self.list.len(), saved, None);
        }
    }

    pub fn duplicate(&mut self, id: TabId) -> Vec<Effect> {
        let Some(index) = self.index(id) else {
            return Vec::new();
        };
        let copy = self.list[index].saved();
        self.open_saved(index + 1, copy)
    }

    pub fn reopen_closed(&mut self) -> Vec<Effect> {
        match self.closed.pop() {
            Some(closed) => self.open_saved(closed.index, closed.tab),
            None => Vec::new(),
        }
    }

    fn open_saved(&mut self, index: usize, saved: SavedTab) -> Vec<Effect> {
        let id = self.insert(index, saved, None);
        self.activate(id)
    }

    pub fn close(&mut self, id: TabId) -> Vec<Effect> {
        let Some(index) = self.index(id) else {
            return Vec::new();
        };
        let mut effects = Vec::new();
        if self.active == id {
            effects = self.leave(id);
            // It is being removed, so there is no need to hide it first.
            effects.retain(|effect| *effect != Effect::Hide(id));
        }
        let index = self.index(id).unwrap_or(index);
        let tab = self.list.remove(index);
        if tab.has_view() {
            effects.push(Effect::Close(id));
        }
        for other in &mut self.list {
            if other.opener == Some(id) {
                other.opener = None;
            }
        }
        if !tab.url.is_empty() {
            self.closed.push(Closed {
                index,
                tab: tab.saved(),
            });
            if self.closed.len() > CLOSED_LIMIT {
                self.closed.remove(0);
            }
        }
        effects
    }

    /// Selects another tab because this one closes or goes to sleep: the page used last that
    /// is awake. Never wakes one for this, and never shows a page of dash's own that nobody
    /// asked for. Without such a page, a new tab.
    pub(crate) fn leave(&mut self, id: TabId) -> Vec<Effect> {
        let from = self.index(id).unwrap_or(0);
        let last_used = |fits: fn(&Tab) -> bool| {
            let others = self.list.iter().enumerate();
            let others = others.filter(|(_, tab)| tab.id != id && fits(tab));
            // Among pages that were only opened in the background, the nearest.
            others
                .max_by_key(|(index, tab)| (tab.used, std::cmp::Reverse(index.abs_diff(from))))
                .map(|(_, tab)| tab.id)
        };
        let next = last_used(Tab::is_awake).or_else(|| last_used(Tab::is_blank));
        let next = match next {
            Some(next) => next,
            None => self.insert(self.list.len(), SavedTab::default(), None),
        };
        self.activate(next)
    }

    // Selecting

    pub fn activate(&mut self, id: TabId) -> Vec<Effect> {
        let mut effects = Vec::new();
        let Some(page) = self.get(id).map(|tab| tab.page) else {
            return effects;
        };
        if page == Page::Unloaded {
            self.load(id, None, &mut effects);
        }
        if self.active == id && effects.is_empty() {
            return effects;
        }
        self.selections += 1;
        let used = self.selections;
        if let Some(tab) = self.get_mut(id) {
            tab.sleep.selected();
            tab.used = used;
        }
        // Show the new page before hiding the old one, to avoid a flash.
        if self.is_loaded(id) {
            effects.push(Effect::Show(id));
        }
        let previous = std::mem::replace(&mut self.active, id);
        if previous != id && self.is_loaded(previous) {
            effects.push(Effect::Hide(previous));
        }
        effects
    }

    fn is_loaded(&self, id: TabId) -> bool {
        self.get(id).is_some_and(|tab| tab.page == Page::Loaded)
    }

    pub fn step(&mut self, forward: bool) -> Vec<Effect> {
        let count = self.list.len();
        let offset = if forward { 1 } else { count - 1 };
        let id = self.list[(self.active_index() + offset) % count].id;
        self.activate(id)
    }

    /// `number` counts from 1. As in other browsers, 9 is the last tab.
    pub fn select_number(&mut self, number: usize) -> Vec<Effect> {
        let tab = match number {
            9 => self.list.last(),
            _ => number.checked_sub(1).and_then(|index| self.list.get(index)),
        };
        match tab.map(|tab| tab.id) {
            Some(id) => self.activate(id),
            None => Vec::new(),
        }
    }

    // Changing

    /// Moves a tab, staying inside its pinned or unpinned group.
    pub fn move_to(&mut self, id: TabId, index: usize) {
        let Some(from) = self.index(id) else { return };
        let tab = self.list.remove(from);
        let pinned = self.pinned_count();
        let index = if tab.pinned {
            index.min(pinned)
        } else {
            index.clamp(pinned, self.list.len())
        };
        self.list.insert(index, tab);
    }

    pub fn move_active(&mut self, forward: bool) {
        let index = self.active_index();
        let target = if forward {
            index + 1
        } else {
            index.saturating_sub(1)
        };
        self.move_to(self.active, target);
    }

    pub fn set_pinned(&mut self, id: TabId, pinned: bool) {
        let boundary = self.pinned_count();
        if let Some(tab) = self.get_mut(id)
            && tab.pinned != pinned
        {
            tab.pinned = pinned;
            self.move_to(id, if pinned { boundary } else { 0 });
        }
    }

    pub fn set_muted(&mut self, id: TabId, muted: bool) -> Vec<Effect> {
        let Some(tab) = self.get_mut(id) else {
            return Vec::new();
        };
        tab.muted = muted;
        if tab.has_view() {
            vec![Effect::SetMuted(id, muted)]
        } else {
            Vec::new()
        }
    }

    /// Opens an address the user chose in the active tab.
    pub fn navigate(&mut self, url: String) -> Vec<Effect> {
        let id = self.active;
        match self.active().page {
            Page::Loaded => vec![Effect::Navigate(id, url)],
            Page::Unloaded | Page::Crashed { .. } => {
                if let Some(tab) = self.get_mut(id) {
                    tab.history.push(url.clone());
                    tab.url = url;
                    tab.title.clear();
                }
                self.recover(id)
            }
        }
    }

    pub fn reload(&mut self) -> Vec<Effect> {
        let id = self.active;
        match self.active().page {
            Page::Loaded => vec![Effect::Reload(id)],
            Page::Unloaded | Page::Crashed { .. } => self.recover(id),
        }
    }

    pub fn can_step(&self, forward: bool) -> bool {
        let tab = self.active();
        tab.page == Page::Loaded && tab.history.can_step(forward)
    }

    /// Goes back or forward in the active tab, also past an unload or restart.
    pub fn step_history(&mut self, forward: bool) -> Vec<Effect> {
        let id = self.active;
        if !self.can_step(forward) {
            return Vec::new();
        }
        let step = self.get_mut(id).and_then(|tab| tab.history.step(forward));
        match step {
            Some(Step::Engine) if forward => vec![Effect::Forward(id)],
            Some(Step::Engine) => vec![Effect::Back(id)],
            Some(Step::Open(url)) => vec![Effect::Navigate(id, url)],
            None => Vec::new(),
        }
    }

    /// Gives the active tab a working page again at its current address.
    fn recover(&mut self, id: TabId) -> Vec<Effect> {
        let mut effects = Vec::new();
        if self.active().page == (Page::Crashed { has_view: true }) {
            effects.push(Effect::Close(id));
        }
        self.load(id, None, &mut effects);
        if self.is_loaded(id) {
            effects.push(Effect::Show(id));
        }
        effects
    }

    // Reports from the engine

    pub fn set_url(&mut self, id: TabId, url: String) {
        if let Some(tab) = self.get_mut(id) {
            tab.url = url;
        }
    }

    pub fn set_title(&mut self, id: TabId, title: String) {
        if let Some(tab) = self.get_mut(id) {
            tab.title = title;
        }
    }

    /// The tab shows this page of dash itself, or something that does not come back.
    pub fn set_own(&mut self, id: TabId, name: Option<&str>) {
        if let Some(tab) = self.get_mut(id) {
            tab.own = name.map(str::to_owned);
        }
    }

    /// The user deleted these addresses from the history. Pages on screen stay,
    /// but closed tabs and other back/forward entries go as well.
    pub fn forget_history(&mut self, gone: impl Fn(&str) -> bool) {
        for tab in &mut self.list {
            tab.history.forget(&gone);
        }
        self.closed.retain(|closed| !gone(&closed.tab.url));
        for closed in &mut self.closed {
            let mut history =
                History::new(std::mem::take(&mut closed.tab.history), closed.tab.position);
            history.forget(&gone);
            (closed.tab.history, closed.tab.position) = history.all();
        }
    }

    /// The engine's own back/forward list, as entry numbers and addresses.
    pub fn set_history(&mut self, id: TabId, entries: Vec<(i64, String)>, at: usize) {
        if let Some(tab) = self.get_mut(id)
            && tab.has_view()
        {
            tab.history.report(entries, at);
        }
    }

    /// The address of a tab without a page was a download.
    pub fn was_only_file(&mut self, id: TabId) {
        if let Some(tab) = self.get_mut(id) {
            tab.only_file = true;
        }
    }

    /// Another document is on screen.
    pub fn content_arrived(&mut self, id: TabId) -> Vec<Effect> {
        self.document_changed(id);
        if let Some(tab) = self.get_mut(id) {
            tab.only_file = false;
        }
        let reopened = self.get_mut(id).is_some_and(|tab| tab.history.arrived());
        if reopened {
            vec![Effect::ResetHistory(id)]
        } else {
            Vec::new()
        }
    }

    pub fn load_finished(&mut self, id: TabId) {
        self.set_loading(id, false);
        if let Some(tab) = self.get_mut(id) {
            tab.history.finished();
        }
    }

    pub fn set_scroll(&mut self, id: TabId, url: &str, scroll: (i32, i32)) {
        if let Some(tab) = self.get_mut(id) {
            tab.history.set_scroll(url, scroll);
        }
    }

    /// Where to scroll a page that was opened again after an unload, a restart
    /// or a step back. Answers once.
    pub fn take_scroll(&mut self, id: TabId) -> Option<(i32, i32)> {
        self.get_mut(id)?.history.take_scroll()
    }

    /// One page stopped. Hiding it uncovers dash's own crash message.
    pub fn page_crashed(&mut self, id: TabId) -> Vec<Effect> {
        match self.get_mut(id) {
            Some(tab) if tab.page == Page::Loaded => {
                tab.page = Page::Crashed { has_view: true };
                vec![Effect::Hide(id)]
            }
            _ => Vec::new(),
        }
    }

    /// Every page stopped. The active tab reports it; others reload when selected.
    pub fn engine_crashed(&mut self) {
        let active = self.active;
        for tab in &mut self.list {
            if tab.page != Page::Unloaded {
                tab.forget_page();
                if tab.id == active {
                    tab.page = Page::Crashed { has_view: false };
                }
            }
        }
    }

    // Session

    /// Blank tabs are not worth saving.
    /// Only a new tab has one: it goes when a page takes its place.
    pub fn set_draft(&mut self, id: TabId, draft: Draft) {
        if let Some(tab) = self.get_mut(id) {
            tab.draft = draft;
        }
    }

    pub fn forget_drafts(&mut self) {
        for tab in &mut self.list {
            tab.draft = Draft::default();
        }
        for closed in &mut self.closed {
            closed.tab.draft = Draft::default();
        }
    }

    pub fn session(&self) -> Session {
        let active = self.active_index();
        let kept = |tab: &&Tab| match tab.url.is_empty() {
            true => tab.own.is_some() || tab.draft().is_some(),
            false => !tab.only_file || tab.pinned,
        };
        let tabs: Vec<SavedTab> = self.list.iter().filter(kept).map(Tab::saved).collect();
        let before = self.list[..active].iter().filter(kept).count();
        Session {
            active: before.min(tabs.len().saturating_sub(1)),
            tabs,
        }
    }

    /// Adds saved tabs after a start. Only the active one loads. A single blank
    /// tab is replaced.
    pub fn restore(&mut self, session: Session) -> Vec<Effect> {
        if session.tabs.is_empty() {
            return Vec::new();
        }
        let blank = match self.list.as_slice() {
            [only] if only.url.is_empty() => Some(only.id),
            _ => None,
        };
        let mut chosen = None;
        for (index, saved) in session.tabs.into_iter().enumerate() {
            let id = self.insert(self.list.len(), saved, None);
            if index <= session.active {
                chosen = Some(id);
            }
        }
        let mut effects = Vec::new();
        if let Some(chosen) = chosen {
            effects.extend(self.activate(chosen));
        }
        if let Some(blank) = blank {
            effects.extend(self.close(blank));
        }
        effects
    }
}

impl Tab {
    pub fn draft(&self) -> Option<&Draft> {
        let is_new = self.url.is_empty() && self.own.is_none();
        (is_new && !self.draft.is_empty()).then_some(&self.draft)
    }

    pub fn has_view(&self) -> bool {
        matches!(self.page, Page::Loaded | Page::Crashed { has_view: true })
    }

    /// An empty new tab.
    fn is_blank(&self) -> bool {
        self.url.is_empty() && self.own.is_none() && self.page == Page::Unloaded
    }

    /// The page view is gone. The history and the last measurement stay.
    fn forget_page(&mut self) {
        self.page = Page::Unloaded;
        self.history.unload();
        self.sleep = Sleep::default();
    }

    /// The page of dash itself that it shows.
    pub fn own(&self) -> Option<&str> {
        self.own.as_deref().filter(|_| self.url.is_empty())
    }

    fn saved(&self) -> SavedTab {
        let (history, position) = self.history.all();
        SavedTab {
            url: self
                .own()
                .map_or_else(|| self.url.clone(), |own| format!("{OWN}{own}")),
            title: self.title.clone(),
            pinned: self.pinned,
            muted: self.muted,
            history,
            position,
            awake_mb: self.awake_mb,
            draft: self.draft().cloned().unwrap_or_default(),
        }
    }
}
