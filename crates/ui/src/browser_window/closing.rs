//! Closing tabs and the window without losing anything the page still holds.

use std::{
    collections::{HashSet, hash_map::Entry},
    time::Duration,
};

use engine::ViewCommand;
use gpui::{Context, Window};
use tabs::{Page, TabId};

use engine::PageCheck;

use super::{BrowserEvent, BrowserWindow};
use crate::{Action, until_free};

/// A page that neither closes nor asks by then is stuck, and is closed anyway.
const ANSWER_LIMIT: Duration = Duration::from_secs(5);
/// After this time, dash says what it is waiting for.
const SLOW: Duration = Duration::from_millis(700);
/// How long the window waits for the scroll position before it goes.
const SCROLL_LIMIT: Duration = Duration::from_millis(200);

/// A tab that was asked to close.
pub(super) struct Closing {
    /// `None` until the next tick.
    since: Option<Duration>,
    /// The page shows "Leave this page?", so the user decides when.
    asking: bool,
}

impl Closing {
    pub fn is_asking(&self) -> bool {
        self.asking
    }
}

/// How far closing the window has come.
#[derive(Debug, Default)]
pub(super) enum Leaving {
    #[default]
    No,
    /// Pages are being asked whether they would warn.
    Asking {
        waiting: HashSet<TabId>,
        /// Asked what they hold, because Windows is ending the session.
        checking: HashSet<TabId>,
        asking: Vec<TabId>,
        /// It takes so long that the user should know why.
        slow: bool,
    },
    /// These tabs may lose something, or did not answer. The user decides.
    Question {
        asking: Vec<TabId>,
        silent: Vec<TabId>,
    },
    Saving,
    /// A private window waits until nothing is left of its downloads.
    Ending,
    Ready,
}

/// Names the first of them.
fn lost_text(names: &[String]) -> String {
    let what = match names {
        [] => return String::new(),
        [name] => format!("“{name}” is"),
        [name, _] => format!("“{name}” and 1 other download are"),
        [name, more @ ..] => format!("“{name}” and {} other downloads are", more.len()),
    };
    format!("{what} not finished and would be lost. ")
}

/// Which pages may lose something, for the bar that asks before closing.
fn question_text(changed: &str, changes: usize, stuck: &str, silent: usize) -> String {
    let changes = match changes {
        0 => String::new(),
        1 => format!("Changes in “{changed}” may not be saved. "),
        2 => format!("Changes in “{changed}” and 1 other tab may not be saved. "),
        count => format!(
            "Changes in “{changed}” and {} other tabs may not be saved. ",
            count - 1
        ),
    };
    let silence = match silent {
        0 => String::new(),
        1 => format!("“{stuck}” is not answering. Text typed there may be lost."),
        count => format!("{count} pages are not answering. Text typed there may be lost."),
    };
    (changes + &silence).trim_end().into()
}

impl BrowserWindow {
    /// Closes a tab, unless its page has a question and the user decides to stay.
    pub(super) fn close_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(id) else { return };
        if tab.page != Page::Loaded {
            self.close_now(id, window, cx);
            return;
        }
        let asleep = tab.is_asleep();
        match self.closing.entry(id) {
            Entry::Vacant(slot) => {
                slot.insert(Closing {
                    since: None,
                    asking: false,
                });
                if asleep {
                    self.command_page(id, ViewCommand::Resume);
                }
                self.command_page(id, ViewCommand::TryClose);
            }
            // The question is still open, so show it again.
            Entry::Occupied(slot) if slot.get().asking => self.select_tab(id, window, cx),
            Entry::Occupied(_) => {}
        }
    }

    pub(super) fn close_others(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.select_tab(id, window, cx);
        let others = self.tabs.list().iter();
        let others: Vec<TabId> = others
            .filter(|tab| tab.id != id && !tab.pinned)
            .map(|tab| tab.id)
            .collect();
        for other in others {
            self.close_tab(other, window, cx);
        }
    }

    /// Pinned tabs stay, as with the others.
    pub(super) fn tabs_after(&self, id: TabId) -> Vec<TabId> {
        let tabs = self.tabs.list().iter().skip_while(|tab| tab.id != id);
        let after = tabs.skip(1).filter(|tab| !tab.pinned);
        after.map(|tab| tab.id).collect()
    }

    pub(super) fn close_after(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let after = self.tabs_after(id);
        if after.contains(&self.tabs.active().id) {
            self.select_tab(id, window, cx);
        }
        for tab in after {
            self.close_tab(tab, window, cx);
        }
    }

    /// The page agreed, or cannot be asked.
    pub(super) fn close_now(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.closing.remove(&id);
        self.change_tabs(window, cx, |tabs| tabs.close(id));
    }

    pub(super) fn close_prompt(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(closing) = self.closing.get_mut(&id) {
            closing.asking = true;
            self.select_tab(id, window, cx);
        }
    }

    pub(super) fn close_refused(&mut self, id: TabId) {
        self.closing.remove(&id);
    }

    pub(super) fn give_up_closing(
        &mut self,
        now: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut stuck = Vec::new();
        for (&id, closing) in &mut self.closing {
            let since = *closing.since.get_or_insert(now);
            if !closing.asking && now.saturating_sub(since) >= ANSWER_LIMIT {
                stuck.push(id);
            }
        }
        for id in stuck {
            tracing::warn!(tab = id.0, "a page did not answer and was closed");
            self.close_now(id, window, cx);
        }
    }

    // The window

    /// Whether the window may close now. The first time, it asks every page, also
    /// the suspended ones, whether it would warn. Nothing is closed before the
    /// user has agreed, so "Cancel" keeps every tab as it is.
    pub(super) fn may_leave(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match &self.leaving {
            Leaving::Ready => return true,
            Leaving::Asking { .. } | Leaving::Saving | Leaving::Ending => return false,
            Leaving::Question { asking, silent } => {
                let tabs = [asking.as_slice(), silent].concat();
                self.show_question(tabs, window, cx);
                return false;
            }
            Leaving::No => {}
        }
        let (mut waiting, mut asking) = (HashSet::new(), Vec::new());
        let mut checking = HashSet::new();
        for tab in self.tabs.list() {
            if tab.page != Page::Loaded {
                continue;
            }
            // This one already shows its own question, and cannot answer another.
            if self.closing.get(&tab.id).is_some_and(|tab| tab.asking) {
                asking.push(tab.id);
            } else {
                waiting.insert(tab.id);
                self.command_page(tab.id, ViewCommand::AskLeave);
                if self.session_ends || self.graphics.restarts {
                    checking.insert(tab.id);
                    self.command_page(tab.id, ViewCommand::Check);
                }
            }
        }
        self.round += 1;
        self.leaving = Leaving::Asking {
            waiting,
            checking,
            asking,
            slow: false,
        };
        self.decide_leaving(Vec::new(), window, cx);
        self.after(SLOW, window, cx, |this, window, cx| {
            if let Leaving::Asking { slow, .. } = &mut this.leaving {
                *slow = true;
                this.place_page(window, cx);
            }
        });
        self.after(ANSWER_LIMIT, window, cx, |this, window, cx| {
            if let Leaving::Asking {
                waiting,
                checking,
                asking,
                ..
            } = &mut this.leaving
            {
                waiting.extend(checking.drain());
                waiting.retain(|id| !asking.contains(id));
                // Silence does not mean that nothing would be lost.
                tracing::warn!(tabs = waiting.len(), "pages did not answer before closing");
                let silent = std::mem::take(waiting);
                let list = this.tabs.list().iter().map(|tab| tab.id);
                let silent = list.filter(|id| silent.contains(id)).collect();
                this.decide_leaving(silent, window, cx);
            }
        });
        false
    }

    /// Runs `then` later, unless the user has cancelled this attempt meanwhile.
    pub(super) fn after(
        &self,
        time: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let round = self.round;
        let timer = cx.background_executor().timer(time);
        cx.spawn_in(window, async move |this, cx| {
            timer.await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.round == round {
                    then(this, window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn leave_answered(
        &mut self,
        id: TabId,
        asks: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Leaving::Asking {
            waiting, asking, ..
        } = &mut self.leaving
            && waiting.remove(&id)
        {
            if asks == Some(true) && !asking.contains(&id) {
                asking.push(id);
            }
            self.decide_leaving(Vec::new(), window, cx);
        }
        // The same question is asked before a sleeping tab is unloaded.
        let effects = self.tabs.leave_answered(id, asks);
        if !effects.is_empty() {
            self.apply(effects, window, cx);
        }
    }

    /// Windows is shutting down, restarting or signing the user out. It asks fewer
    /// questions than a closing window should: text without "Leave this page?" would
    /// be gone, so every page is also asked what it holds.
    pub fn session_ends(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.session_ends = true;
        self.quit(window, cx);
    }

    /// What a page holds, for the end of the session.
    pub(super) fn held(
        &mut self,
        id: TabId,
        check: Option<PageCheck>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Leaving::Asking {
            checking, asking, ..
        } = &mut self.leaving
            && checking.remove(&id)
        {
            // Unclear counts as something to lose.
            let holds = check.is_none_or(|check| check.unsaved);
            if holds && !asking.contains(&id) {
                asking.push(id);
            }
            self.decide_leaving(Vec::new(), window, cx);
        }
    }

    fn decide_leaving(&mut self, silent: Vec<TabId>, window: &mut Window, cx: &mut Context<Self>) {
        let Leaving::Asking {
            waiting,
            checking,
            asking,
            ..
        } = &self.leaving
        else {
            return;
        };
        if !waiting.is_empty() || !checking.is_empty() {
            return;
        }
        let restart = self.restart_ends();
        if asking.is_empty()
            && silent.is_empty()
            && self.lost_downloads().is_empty()
            && restart.is_empty()
            && self.guide_ends().is_empty()
        {
            self.save_and_leave(window, cx);
            return;
        }
        let asking = asking.clone();
        let tabs = [asking.as_slice(), &silent].concat();
        cx.emit(BrowserEvent::CloseQuestion { tabs: tabs.len() });
        self.leaving = Leaving::Question { asking, silent };
        self.show_question(tabs, window, cx);
    }

    /// Only what cannot go on next time is worth a question.
    fn lost_downloads(&self) -> Vec<String> {
        match self.private {
            // Its windows leave nothing behind, so the next one cannot go on with anything.
            true => {
                let list = self.downloads.list();
                let list = list.filter(|item| item.phase.is_unfinished());
                list.map(crate::downloads::Item::short_name).collect()
            }
            false => self.downloads.if_dash_ends(),
        }
    }

    /// Closing waited only for downloads, and there are none left.
    pub(super) fn downloads_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let waits = matches!(&self.leaving, Leaving::Question { asking, silent }
            if asking.is_empty() && silent.is_empty());
        if waits && self.lost_downloads().is_empty() && self.restart_ends().is_empty() {
            // The steps of the companion may be all that is left to ask about.
            if self.guide_ends().is_empty() {
                self.save_and_leave(window, cx);
            }
        }
    }

    /// The user went on with the steps while the window asked about them, and there is nothing
    /// else to ask about: the window stays.
    pub(super) fn guide_is_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let waits = matches!(self.leaving, Leaving::Question { .. });
        if waits && self.leaving_text().is_some_and(|text| text.is_empty()) {
            self.answer_leaving(false, window, cx);
        }
    }

    /// The window may have been closed from the taskbar while it was minimized.
    fn show_question(&mut self, tabs: Vec<TabId>, window: &mut Window, cx: &mut Context<Self>) {
        if !tabs.contains(&self.tabs.active().id)
            && let Some(&first) = tabs.first()
        {
            self.select_tab(first, window, cx);
        }
        // An open menu or list would cover the answers.
        self.hide_popup(cx);
        self.place_page(window, cx);
        self.send(Action::ComeToFront(self.host));
        // Enter must not lose anything.
        self.take_focus(window, cx);
        window.focus(&self.stay, cx);
    }

    /// What the bar says while the window waits to close.
    pub(super) fn leaving_text(&self) -> Option<String> {
        match &self.leaving {
            Leaving::Asking { slow: true, .. } => {
                Some("Waiting for a page that is not answering.".into())
            }
            Leaving::Question { asking, silent } => {
                let active = self.tabs.active();
                let title = |tabs: &[TabId]| {
                    let shown = tabs.iter().find(|&&id| id == active.id).or(tabs.first());
                    let tab = shown.and_then(|&id| self.tabs.get(id));
                    tab.map(super::tab_label).unwrap_or_default()
                };
                let text = lost_text(&self.lost_downloads())
                    + &self.restart_ends()
                    + &self.guide_ends()
                    + &question_text(title(asking), asking.len(), title(silent), silent.len());
                Some(text.trim_end().into())
            }
            _ => None,
        }
    }

    pub(super) fn answer_leaving(
        &mut self,
        leave: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(
            self.leaving,
            Leaving::Asking { .. } | Leaving::Question { .. }
        ) {
            return;
        }
        if leave {
            self.save_and_leave(window, cx);
        } else {
            self.round += 1;
            self.leaving = Leaving::No;
            self.guide_was_asked();
            self.graphics.restarts = false;
            self.updates.installs = false;
            if std::mem::take(&mut self.session_ends) {
                self.send(Action::ReleaseSession(self.host));
            }
            self.place_page(window, cx);
            self.focus_page(window, cx);
        }
    }

    /// Waits a moment to save where the user was in the page.
    fn save_and_leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.round += 1;
        self.leaving = Leaving::Saving;
        self.will_start_again();
        self.command_active(ViewCommand::ReadScroll);
        self.after(SCROLL_LIMIT, window, cx, |this, window, cx| {
            this.leave(window, cx);
        });
    }

    pub(super) fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.leaving, Leaving::Saving) {
            // Its own timer must not end the wait.
            self.round += 1;
            self.leaving = Leaving::Ending;
            if !self.end_private_downloads(window, cx) {
                self.leave_now(window);
            }
        }
    }

    pub(super) fn leave_now(&mut self, window: &mut Window) {
        self.leaving = Leaving::Ready;
        window.remove_window();
    }

    /// It closes in a moment, and can open nothing more.
    pub fn is_ending(&self) -> bool {
        matches!(
            self.leaving,
            Leaving::Saving | Leaving::Ending | Leaving::Ready
        )
    }

    /// Closes the window like its close button does.
    pub fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.lock_logins();
        if self.may_leave(window, cx) {
            window.remove_window();
        }
    }
}
