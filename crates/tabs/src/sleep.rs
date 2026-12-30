//! When a background tab sleeps, and what keeps it awake.
//!
//! A tab first goes through `Check`, a question to its page, then `Suspend`, and
//! only later is it unloaded. Unloading needs both a clean answer and a suspend
//! that worked. Everything unknown counts as a reason not to unload.

use std::time::Duration;

use crate::{Effect, Page, Tab, TabId, Tabs};

/// Sound often returns: the next song, or a reply in a call.
const AFTER_AUDIO: Duration = Duration::from_secs(60);
/// After the engine refused to suspend a page, or the page is in a call.
const RETRY: Duration = Duration::from_secs(60);
/// A page that does not answer by then is stuck.
const CHECK_LIMIT: Duration = Duration::from_secs(10);
const SUSPEND_LIMIT: Duration = Duration::from_secs(30);
/// Some pages never finish loading.
const LOAD_LIMIT: Duration = Duration::from_secs(300);
/// Even with little memory left, do not touch a tab that was just in use.
const LOW_MEMORY_GRACE: Duration = Duration::from_secs(30);
/// Tabs that are put away at the same time for a game.
const AT_ONCE: usize = 3;

/// What the user chose, and the state of the computer. Times count from leaving
/// the tab.
pub struct Rules<'a> {
    pub suspend_after: Option<Duration>,
    pub unload_after: Option<Duration>,
    pub low_memory: bool,
    /// dash uses more memory than the user wants. The tab that was not used for longest
    /// is unloaded, and only then the next one.
    pub over_budget: bool,
    /// Another program has the whole screen: unload all that may be unloaded.
    pub game: bool,
    /// Whether the user wants this address never to sleep.
    pub never_sleeps: &'a dyn Fn(&str) -> bool,
}

/// What a page said about itself just before suspending.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Check {
    /// It may hold something the user typed that would be lost.
    pub unsaved: bool,
    pub pdf: bool,
    /// It can still reach the page that opened it.
    pub linked: bool,
    /// A connection for a call is open.
    pub call: bool,
}

/// Why a tab may not even be suspended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeepAwake {
    Audio,
    /// Camera, microphone or screen, used since the page loaded.
    Capture,
    Call,
    Download,
    DevTools,
    Pinned,
    Site,
    /// Keys that work in other programs belong to its video.
    Steered,
}

/// What the user must know before "Sleep now" does what they asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Sleeping ends it.
    Call,
    /// Sleeping ends it.
    Capture,
    /// It stays in the page while that sleeps.
    Unsaved,
    /// A call or a recording could only be ended by closing the page, and that would lose text.
    /// So it cannot sleep.
    Both,
}

/// Why a background tab keeps its memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    Awake(KeepAwake),
    Unsaved,
    Pdf,
    /// It and another tab can reach each other.
    Linked,
    /// It would ask before it is left, or did not say.
    MayAsk,
    JustUsed,
    Loading,
    /// The engine would not suspend it, and is asked again later.
    Refused,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Awake,
    Checking(Duration),
    Suspending(Duration),
    Suspended,
    /// Suspended, and asked whether it would warn before being left.
    Leaving(Duration),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Audio {
    #[default]
    Silent,
    Playing,
    StoppedAt(Duration),
}

/// What a page listens to or looks at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capture {
    pub camera: bool,
    pub microphone: bool,
    pub screen: bool,
}

impl Capture {
    pub fn is_any(self) -> bool {
        self.camera || self.microphone || self.screen
    }
}

/// Reset whenever the tab gets a new page view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sleep {
    stage: Stage,
    /// `None` while the tab is selected.
    hidden_at: Option<Duration>,
    retry_at: Duration,
    /// The user chose "Sleep now".
    asked: bool,
    /// They were told what it ends or keeps, and still want it.
    agreed: bool,
    /// `None` if the page could not tell.
    check: Option<Check>,
    loading: bool,
    audio: Audio,
    capture: Capture,
    call: bool,
    downloads: u32,
    devtools: bool,
    steered: bool,
    /// For a window opened by a page: whether they can still reach each other.
    linked: Option<bool>,
}

impl Sleep {
    /// `popup` if a page asked for this one, and may still be tied to it.
    pub fn for_new_page(popup: bool) -> Self {
        Self {
            loading: true,
            linked: if popup { None } else { Some(false) },
            ..Default::default()
        }
    }

    /// The engine or the page has to answer first.
    fn is_busy(&self) -> bool {
        matches!(
            self.stage,
            Stage::Checking(_) | Stage::Suspending(_) | Stage::Leaving(_)
        )
    }

    fn is_suspended(&self) -> bool {
        matches!(self.stage, Stage::Suspended | Stage::Leaving(_))
    }

    /// The user looks at the tab, which also wakes its page.
    pub fn selected(&mut self) {
        self.stage = Stage::Awake;
        self.hidden_at = None;
        self.retry_at = Duration::ZERO;
        self.asked = false;
        self.agreed = false;
        self.check = None;
        self.call = false;
    }
}

impl Tab {
    /// What it uses of the camera, the microphone and the screen.
    pub fn capture(&self) -> Capture {
        self.sleep.capture
    }

    /// Whether it is known to hold a call, also one without a camera and a microphone.
    pub fn has_call(&self) -> bool {
        self.sleep.call || self.sleep.capture.is_any()
    }

    /// Uses no processor time: suspended, or not loaded.
    pub fn is_asleep(&self) -> bool {
        match self.page {
            Page::Unloaded => !self.url.is_empty(),
            Page::Loaded => self.sleep.is_suspended(),
            Page::Crashed { .. } => false,
        }
    }

    /// A page that can be shown without waking it, and that is not about to sleep.
    pub(crate) fn is_awake(&self) -> bool {
        self.page == Page::Loaded
            && !self.sleep.asked
            && matches!(self.sleep.stage, Stage::Awake | Stage::Checking(_))
    }

    /// Estimated MB that sleeping frees, if this tab was ever measured.
    pub fn saved_mb(&self) -> Option<u32> {
        let awake = self.awake_mb?;
        match self.page {
            Page::Unloaded => Some(awake),
            _ => Some(awake.saturating_sub(self.asleep_mb?)),
        }
    }
}

impl Tabs {
    /// Why a tab must stay awake. The user's own "Sleep now" overrules the choices they made
    /// earlier. It also ends sound, and a download goes on while its page sleeps.
    fn keep_awake(&self, tab: &Tab, rules: &Rules) -> Option<KeepAwake> {
        let sleep = &tab.sleep;
        let sounding = match sleep.audio {
            Audio::Silent => false,
            Audio::Playing => true,
            Audio::StoppedAt(at) => self.now.saturating_sub(at) < AFTER_AUDIO,
        };
        // This is what the user did, and it stays when the sound ends.
        if sleep.steered && !sleep.asked {
            Some(KeepAwake::Steered)
        } else if sounding && !sleep.asked {
            Some(KeepAwake::Audio)
        } else if sleep.capture.is_any() && !sleep.agreed {
            Some(KeepAwake::Capture)
        } else if sleep.downloads > 0 && !sleep.asked {
            Some(KeepAwake::Download)
        } else if sleep.devtools {
            Some(KeepAwake::DevTools)
        } else if sleep.asked {
            None
        } else if tab.pinned {
            Some(KeepAwake::Pinned)
        } else if (rules.never_sleeps)(&tab.url) {
            Some(KeepAwake::Site)
        } else {
            None
        }
    }

    /// What stops "Sleep now" for this tab.
    pub fn sleep_blocker(&self, id: TabId) -> Option<KeepAwake> {
        let tab = self.get(id)?;
        tab.sleep.devtools.then_some(KeepAwake::DevTools)
    }

    /// What to ask before "Sleep now", as far as it is known without the page.
    pub fn sleep_question(&self, id: TabId) -> Option<Ask> {
        let sleep = &self.get(id)?.sleep;
        if sleep.capture.is_any() {
            Some(Ask::Capture)
        } else {
            sleep.call.then_some(Ask::Call)
        }
    }

    /// What the page is doing that keeps it awake by itself.
    pub fn busy(&self, id: TabId) -> Option<KeepAwake> {
        let mut tab = self.get(id)?.clone();
        (tab.pinned, tab.sleep.asked) = (false, false);
        let rules = Rules {
            suspend_after: None,
            unload_after: None,
            low_memory: false,
            over_budget: false,
            game: false,
            never_sleeps: &|_| false,
        };
        self.keep_awake(&tab, &rules)
            .or(tab.sleep.call.then_some(KeepAwake::Call))
    }

    /// Whether closing the page would lose nothing that dash knows of.
    fn can_unload(&self, tab: &Tab) -> bool {
        let agreed = tab.sleep.agreed;
        let clean = tab.sleep.downloads == 0
            && tab.sleep.check.is_some_and(|check| {
                !check.unsaved && !check.pdf && !check.linked && (!check.call || agreed)
            });
        let opened_linked = self.list.iter().any(|other| {
            other.opener == Some(tab.id) && other.has_view() && other.sleep.linked != Some(false)
        });
        clean && !opened_linked
    }

    /// Moves every background tab along. Call regularly.
    pub fn tick(&mut self, now: Duration, rules: &Rules) -> Vec<Effect> {
        self.now = now;
        let mut effects = Vec::new();
        // The user has agreed that a call or a recording ends, which only closing the page does.
        let mut ended = Vec::new();
        // The tab to unload for memory: the one not used for longest.
        let mut oldest: Option<(Duration, TabId)> = None;
        // The same for the budget, where it may still be awake.
        let mut spare: Option<(Duration, TabId)> = None;
        let mut busy = self.list.iter().filter(|tab| tab.sleep.is_busy()).count();
        for index in 0..self.list.len() {
            let tab = &self.list[index];
            let id = tab.id;
            if id == self.active || tab.page != Page::Loaded {
                continue;
            }
            let keep = self.keep_awake(tab, rules);
            let can_unload = self.can_unload(tab);
            let sleep = &mut self.list[index].sleep;
            let hidden_at = *sleep.hidden_at.get_or_insert(now);
            if keep.is_some() {
                sleep.asked = false;
                sleep.agreed = false;
                if sleep.is_suspended() {
                    sleep.stage = Stage::Awake;
                    effects.push(Effect::Resume(id));
                }
                continue;
            }
            let idle = now.saturating_sub(hidden_at);
            let due = |after: Option<Duration>| after.is_some_and(|after| idle >= after);
            let low = rules.low_memory && idle >= LOW_MEMORY_GRACE;
            let unload_due = sleep.asked || due(rules.unload_after);
            // Not all at once: this must not disturb the game itself.
            let game = rules.game && busy < AT_ONCE;
            let loaded = !sleep.loading || idle >= LOAD_LIMIT || sleep.asked;
            let ready = now >= sleep.retry_at && loaded;
            let may_go = match sleep.stage {
                Stage::Awake => ready,
                Stage::Suspended => can_unload,
                _ => false,
            };
            if may_go
                && idle >= LOW_MEMORY_GRACE
                && spare.is_none_or(|(since, _)| hidden_at < since)
            {
                spare = Some((hidden_at, id));
            }
            match sleep.stage {
                Stage::Awake => {
                    let wanted = unload_due || low || game || due(rules.suspend_after);
                    if wanted && ready {
                        busy += 1;
                        sleep.stage = Stage::Checking(now);
                        sleep.check = None;
                        effects.push(Effect::Check(id));
                    }
                }
                Stage::Checking(since) if now.saturating_sub(since) >= CHECK_LIMIT => {
                    // Suspending it is still safe. Without an answer it will
                    // never be unloaded.
                    sleep.stage = Stage::Suspending(now);
                    effects.push(Effect::Suspend(id));
                }
                Stage::Suspending(since) if now.saturating_sub(since) >= SUSPEND_LIMIT => {
                    sleep.stage = Stage::Awake;
                    sleep.retry_at = now + RETRY;
                }
                // It cannot say, so it stays.
                Stage::Leaving(since) if now.saturating_sub(since) >= CHECK_LIMIT => {
                    sleep.stage = Stage::Suspended;
                    sleep.check = None;
                }
                Stage::Checking(_) | Stage::Suspending(_) | Stage::Leaving(_) => {}
                Stage::Suspended if !can_unload => {}
                Stage::Suspended if sleep.agreed && (sleep.call || sleep.capture.is_any()) => {
                    ended.push(id);
                }
                Stage::Suspended if unload_due || game => {
                    busy += 1;
                    sleep.stage = Stage::Leaving(now);
                    effects.push(Effect::AskLeave(id));
                }
                Stage::Suspended if low => {
                    if oldest.is_none_or(|(since, _)| hidden_at < since) {
                        oldest = Some((hidden_at, id));
                    }
                }
                Stage::Suspended => {}
            }
        }
        for id in ended {
            if let Some(tab) = self.get_mut(id) {
                tab.forget_page();
                effects.push(Effect::Unload(id));
            }
        }
        // One at a time, to see whether that was enough.
        if let Some((_, id)) = oldest {
            self.update_sleep(id, |sleep| sleep.stage = Stage::Leaving(now));
            effects.push(Effect::AskLeave(id));
            busy += 1;
        }
        if rules.over_budget
            && busy == 0
            && let Some((_, id)) = spare
        {
            self.update_sleep(id, |sleep| {
                if sleep.is_suspended() {
                    sleep.stage = Stage::Leaving(now);
                    effects.push(Effect::AskLeave(id));
                } else {
                    sleep.stage = Stage::Checking(now);
                    sleep.check = None;
                    effects.push(Effect::Check(id));
                }
            });
        }
        effects
    }

    /// The background tabs that keep their memory for now, and why. A tab that is about
    /// to sleep is not among them.
    pub fn held(&self, rules: &Rules) -> Vec<(TabId, Held)> {
        let list = self.list.iter();
        let list = list.filter(|tab| tab.id != self.active && tab.page == Page::Loaded);
        list.filter_map(|tab| Some((tab.id, self.why_held(tab, rules)?)))
            .collect()
    }

    fn why_held(&self, tab: &Tab, rules: &Rules) -> Option<Held> {
        let sleep = &tab.sleep;
        if let Some(keep) = self.keep_awake(tab, rules) {
            return Some(Held::Awake(keep));
        }
        if sleep.call {
            return Some(Held::Awake(KeepAwake::Call));
        }
        let since = sleep.hidden_at.unwrap_or(self.now);
        let idle = self.now.saturating_sub(since);
        match sleep.stage {
            Stage::Suspended if self.can_unload(tab) => None,
            Stage::Suspended => Some(match sleep.check {
                None => Held::MayAsk,
                Some(check) if check.unsaved => Held::Unsaved,
                Some(check) if check.pdf => Held::Pdf,
                Some(_) => Held::Linked,
            }),
            Stage::Awake if idle < LOW_MEMORY_GRACE => Some(Held::JustUsed),
            Stage::Awake if sleep.loading && idle < LOAD_LIMIT => Some(Held::Loading),
            Stage::Awake if self.now < sleep.retry_at => Some(Held::Refused),
            _ => None,
        }
    }

    /// The answer to [`Effect::AskLeave`]. `None` if the page could not tell.
    /// Only a page that has nothing to say is unloaded.
    pub fn leave_answered(&mut self, id: TabId, asks: Option<bool>) -> Vec<Effect> {
        let Some(tab) = self.get_mut(id) else {
            return Vec::new();
        };
        if !matches!(tab.sleep.stage, Stage::Leaving(_)) {
            return Vec::new();
        }
        if asks == Some(false) {
            tab.forget_page();
            return vec![Effect::Unload(id)];
        }
        tab.sleep.stage = Stage::Suspended;
        tab.sleep.check = None;
        Vec::new()
    }

    /// The answer to [`Effect::Check`]. `None` if the page could not tell.
    pub fn checked(&mut self, id: TabId, check: Option<Check>, rules: &Rules) -> Vec<Effect> {
        let now = self.now;
        let Some(tab) = self.get(id) else {
            return Vec::new();
        };
        let keep = self.keep_awake(tab, rules).is_some();
        let hidden = self.active != id;
        let Some(tab) = self.get_mut(id) else {
            return Vec::new();
        };
        let sleep = &mut tab.sleep;
        sleep.linked = check.map(|check| check.linked);
        // Asked for another reason, or the tab was selected meanwhile.
        if !matches!(sleep.stage, Stage::Checking(_)) || !hidden {
            return Vec::new();
        }
        sleep.check = check;
        sleep.call = check.is_some_and(|check| check.call);
        if sleep.asked {
            let ends = match sleep.call {
                true => Some(Ask::Call),
                false => sleep.capture.is_any().then_some(Ask::Capture),
            };
            let unsaved = check.is_some_and(|check| check.unsaved);
            let ask = match (ends, sleep.agreed) {
                // It could not be closed, and would keep the camera while it sleeps.
                (Some(_), _) if check.is_none_or(|it| it.unsaved || it.pdf || it.linked) => {
                    Some(Ask::Both)
                }
                (Some(ask), false) => Some(ask),
                (None, false) if unsaved => Some(Ask::Unsaved),
                _ => None,
            };
            if let Some(ask) = ask {
                sleep.stage = Stage::Awake;
                sleep.asked = false;
                sleep.agreed = false;
                return vec![Effect::AskSleep(id, ask)];
            }
        }
        if keep || sleep.call && !sleep.agreed {
            sleep.stage = Stage::Awake;
            sleep.retry_at = now + RETRY;
            sleep.asked = false;
            return Vec::new();
        }
        sleep.stage = Stage::Suspending(now);
        vec![Effect::Suspend(id)]
    }

    /// The answer to [`Effect::Suspend`].
    pub fn suspend_finished(&mut self, id: TabId, ok: bool) {
        let now = self.now;
        if let Some(tab) = self.get_mut(id)
            && matches!(tab.sleep.stage, Stage::Suspending(_))
        {
            if ok {
                tab.sleep.stage = Stage::Suspended;
            } else {
                tab.sleep.stage = Stage::Awake;
                tab.sleep.retry_at = now + RETRY;
                tab.sleep.asked = false;
                tab.sleep.agreed = false;
            }
        }
    }

    /// Puts a tab to sleep as far as is safe. If it is selected, another one is first.
    pub fn sleep_now(&mut self, id: TabId) -> Vec<Effect> {
        if self.get(id).is_none_or(|tab| tab.page != Page::Loaded) {
            return Vec::new();
        }
        let mut effects = Vec::new();
        if self.active == id {
            effects = self.leave(id);
        }
        if let Some(tab) = self.get_mut(id) {
            tab.sleep.asked = true;
            tab.sleep.retry_at = Duration::ZERO;
        }
        effects
    }

    /// The answer to [`Effect::AskSleep`] was yes.
    pub fn sleep_anyway(&mut self, id: TabId) -> Vec<Effect> {
        let effects = self.sleep_now(id);
        self.update_sleep(id, |sleep| sleep.agreed = true);
        effects
    }

    // Reports about what a page is doing

    fn update_sleep(&mut self, id: TabId, change: impl FnOnce(&mut Sleep)) {
        if let Some(tab) = self.get_mut(id)
            && tab.has_view()
        {
            change(&mut tab.sleep);
        }
    }

    pub fn set_loading(&mut self, id: TabId, loading: bool) {
        self.update_sleep(id, |sleep| sleep.loading = loading);
    }

    pub fn set_playing(&mut self, id: TabId, playing: bool) {
        let now = self.now;
        self.update_sleep(id, |sleep| {
            sleep.audio = match (playing, sleep.audio) {
                (true, _) => Audio::Playing,
                (false, Audio::Playing) => Audio::StoppedAt(now),
                (false, before) => before,
            };
        });
    }

    /// Whether some page may be in a call.
    pub fn in_call(&self) -> bool {
        let calls = |tab: &Tab| tab.has_view() && (tab.sleep.call || tab.sleep.capture.is_any());
        self.list.iter().any(calls)
    }

    /// The page began to use the camera, the microphone or the screen.
    pub fn capture_started(&mut self, id: TabId, more: Capture) {
        self.update_sleep(id, |sleep| {
            sleep.capture = Capture {
                camera: sleep.capture.camera || more.camera,
                microphone: sleep.capture.microphone || more.microphone,
                screen: sleep.capture.screen || more.screen,
            };
        });
    }

    /// What it still uses. With nothing left, the tab may sleep like any other.
    pub fn set_capture(&mut self, id: TabId, uses: Capture) {
        self.update_sleep(id, |sleep| sleep.capture = uses);
    }

    pub fn download_started(&mut self, id: TabId) {
        self.update_sleep(id, |sleep| sleep.downloads += 1);
    }

    pub fn download_ended(&mut self, id: TabId) {
        self.update_sleep(id, |sleep| {
            sleep.downloads = sleep.downloads.saturating_sub(1);
        });
    }

    pub fn devtools_opened(&mut self, id: TabId) {
        self.update_sleep(id, |sleep| sleep.devtools = true);
    }

    /// The tab with the video that the user steers from another program. Never more than one.
    pub fn set_steered(&mut self, id: Option<TabId>) {
        for tab in &mut self.list {
            tab.sleep.steered = Some(tab.id) == id;
        }
    }

    /// No developer tools are open for any tab.
    pub fn devtools_all_closed(&mut self) {
        for tab in &mut self.list {
            tab.sleep.devtools = false;
        }
    }

    /// Another document replaced the page, so what the old one did is over.
    pub(crate) fn document_changed(&mut self, id: TabId) {
        self.update_sleep(id, |sleep| {
            sleep.capture = Capture::default();
            sleep.call = false;
        });
    }

    /// Estimated memory of a page, in MB.
    pub fn set_memory(&mut self, id: TabId, mb: u32) {
        if let Some(tab) = self.get_mut(id) {
            match (tab.page, tab.sleep.stage) {
                (Page::Loaded, Stage::Suspended | Stage::Leaving(_)) => tab.asleep_mb = Some(mb),
                (Page::Loaded, _) => {
                    tab.awake_mb = Some(mb);
                    tab.asleep_mb = None;
                }
                _ => {}
            }
        }
    }
}
