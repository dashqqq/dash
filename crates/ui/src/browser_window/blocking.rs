//! Ad blocking as the window sees it: the user's choices, and what they led to.

use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use engine::{BlockState, Blocking, EngineCommand};
use futures::{StreamExt, channel::mpsc};
use gpui::{AnyElement, Context, PathPromptOptions, Window, prelude::*};
use tabs::TabId;

use super::{BrowserEvent, BrowserWindow, popup::Anchor, sleep::site};
use crate::{
    Action,
    blocker::{self, BlockerFiles},
    commands::Command,
    icons,
    popup::{Choice, Row},
    theme::Theme,
    until_free,
};

const ON_SETTING: &str = "ad-blocking";
const SITES_SETTING: &str = "ad-blocking-off-sites";

pub(super) struct Blocker {
    files: BlockerFiles,
    /// What the user wants.
    on: bool,
    /// Where the user wants nothing blocked.
    sites: BTreeSet<String>,
    state: State,
    /// The tab to load again once the engine has the new list of sites.
    reload: Option<TabId>,
    /// Ends the download.
    stop: Arc<AtomicBool>,
    /// Where the file is. Tests have their own.
    address: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Off,
    /// How much of the file is there, from 0 to 1.
    Fetching(Option<f32>),
    /// The engine has not confirmed the last choice yet.
    Working,
    On,
    Failed,
    Problem(blocker::Problem),
}

impl Blocker {
    pub fn new(files: BlockerFiles, setting: impl Fn(&str) -> Option<String>) -> Self {
        let sites = setting(SITES_SETTING).unwrap_or_default();
        let on = files.there && setting(ON_SETTING).as_deref() == Some("on");
        Self {
            files,
            on,
            sites: sites.lines().map(str::to_owned).collect(),
            state: if on { State::Working } else { State::Off },
            reload: None,
            stop: Arc::default(),
            address: blocker::ADDRESS.into(),
        }
    }

    pub fn has_files(&self) -> bool {
        self.files.there
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Whether nothing is blocked on this site. uBlock counts a.example.com as a part
    /// of example.com.
    fn is_exception(&self, url: &str) -> bool {
        let mut name = site(url);
        loop {
            if self.sites.contains(name) {
                return true;
            }
            match name.split_once('.') {
                Some((_, rest)) => name = rest,
                None => return false,
            }
        }
    }

    pub fn status(&self) -> String {
        match self.state {
            State::Off if self.files.there => "Off".into(),
            State::Off => "Not installed".into(),
            // The server has not answered yet, or did not say how much it is.
            State::Fetching(None) => "Downloading…".into(),
            State::Fetching(Some(part)) => format!("Downloading… {:.0} %", part * 100.),
            State::Working if self.on => "Turning on…".into(),
            State::Working => "Turning off…".into(),
            State::On => match self.sites.len() {
                0 => "On for every site".into(),
                1 => "On, except for 1 site".into(),
                count => format!("On, except for {count} sites"),
            },
            State::Failed => "Not working. Turn it off and on again.".into(),
            State::Problem(problem) => problem.text().into(),
        }
    }

    pub fn is_fetching(&self) -> bool {
        matches!(self.state, State::Fetching(_))
    }

    /// How much of the download that runs is there. Nothing until that is known.
    pub fn fetching(&self) -> Option<Option<f32>> {
        match self.state {
            State::Fetching(part) => Some(part),
            _ => None,
        }
    }

    /// Why the last try did not work.
    pub fn trouble(&self) -> Option<&'static str> {
        match self.state {
            State::Problem(problem) => Some(problem.text()),
            _ => None,
        }
    }

    fn wanted(&self) -> Blocking {
        Blocking {
            folder: self.on.then(|| self.files.folder.clone()),
            again: false,
            sites: None,
            host: None,
        }
    }
}

impl BrowserWindow {
    /// At the start, and after the engine started again.
    pub(super) fn start_blocking(&mut self) {
        // Someone who never used it does not pay for a look.
        if self.private || !self.settings.contains_key(ON_SETTING) {
            return;
        }
        let wanted = self.blocker.wanted();
        self.send(Action::Engine(EngineCommand::Block(wanted)));
    }

    /// The user is waiting for this one.
    fn change_blocking(&mut self, again: bool) {
        self.blocker.state = State::Working;
        let sites = self
            .blocker
            .on
            .then(|| self.blocker.sites.iter().cloned().collect());
        let wanted = Blocking {
            again,
            sites,
            host: Some(self.host),
            ..self.blocker.wanted()
        };
        self.send(Action::Engine(EngineCommand::Block(wanted)));
    }

    pub(super) fn blocking_changed(&mut self, state: BlockState, cx: &mut Context<Self>) {
        self.blocker.state = match state {
            BlockState::Off => State::Off,
            BlockState::On => State::On,
            BlockState::Failed => State::Failed,
        };
        if let Some(id) = self.blocker.reload.take()
            && self.live.contains_key(&id)
        {
            self.command_page(id, engine::ViewCommand::Reload);
        }
        cx.emit(BrowserEvent::Blocking(state));
    }

    pub(super) fn switch_blocking(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.private || (on && !self.blocker.files.there) {
            return;
        }
        self.blocker.on = on;
        self.save_setting(ON_SETTING, if on { "on" } else { "off" });
        self.change_blocking(false);
        cx.notify();
    }

    /// Blocks on the site of the selected tab, or stops that, and loads it again.
    pub(super) fn switch_blocking_here(&mut self, on: bool, cx: &mut Context<Self>) {
        let tab = self.tabs.active();
        let (id, name) = (tab.id, site(&tab.url).to_owned());
        if name.is_empty() || self.private {
            return;
        }
        if on {
            // Also the site above it, or this one would stay an exception.
            let covers = |other: &String| {
                name == *other || name.strip_suffix(other).is_some_and(|it| it.ends_with('.'))
            };
            self.blocker.sites.retain(|other| !covers(other));
        } else {
            self.blocker.sites.insert(name);
        }
        self.blocker.reload = Some(id);
        self.sites_changed(cx);
    }

    pub(super) fn block_site_again(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.blocker.sites.remove(name) {
            self.sites_changed(cx);
        }
    }

    fn sites_changed(&mut self, cx: &mut Context<Self>) {
        let sites: Vec<&str> = self.blocker.sites.iter().map(String::as_str).collect();
        self.save_setting(SITES_SETTING, sites.join("\n"));
        if self.blocker.on {
            self.change_blocking(false);
        }
        cx.notify();
    }

    pub(super) fn blocking_exceptions(&self) -> Vec<String> {
        self.blocker.sites.iter().cloned().collect()
    }

    // Files

    pub(super) fn choose_blocker_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Use this file".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            until_free(cx.window_handle(), cx).await;
            let _ = this.update(cx, |this, cx| this.install_blocker(path, cx));
        })
        .detach();
    }

    /// Unpacks the file of the release, and turns blocking on.
    pub(super) fn install_blocker(&mut self, zip: PathBuf, cx: &mut Context<Self>) {
        if self.private {
            return;
        }
        let files = self.blocker.files.clone();
        let done = cx.background_spawn(async move { files.install(&zip) });
        self.after_install(done, cx);
    }

    pub(super) fn set_blocker_address(&mut self, address: String) {
        self.blocker.address = address;
    }

    /// Turns blocking on, and gets the files first if they are not there.
    pub(super) fn want_blocking(&mut self, cx: &mut Context<Self>) {
        if self.blocker.files.there {
            self.switch_blocking(true, cx);
        } else {
            self.fetch_blocker(self.blocker.address.clone(), cx);
        }
    }

    /// The answer in the first steps. The user may come back and change it.
    pub(super) fn answer_ads(&mut self, cx: &mut Context<Self>) {
        let on = self.blocker.on || self.blocker.is_fetching();
        self.choices.ads_answered = self.choices.ads || on;
        match (self.choices.ads, on) {
            (true, false) => self.want_blocking(cx),
            (false, true) => {
                self.stop_fetching();
                self.switch_blocking(false, cx);
            }
            _ => {}
        }
    }

    /// Only after a click: downloads the release from `url`, unpacks it and turns blocking
    /// on.
    pub(super) fn fetch_blocker(&mut self, url: String, cx: &mut Context<Self>) {
        if self.private || self.blocker.is_fetching() {
            return;
        }
        self.blocker.state = State::Fetching(None);
        let stop = Arc::new(AtomicBool::new(false));
        self.blocker.stop = stop.clone();
        let files = self.blocker.files.clone();
        let (sender, mut parts) = mpsc::unbounded();
        let done = cx.background_spawn(async move {
            let mut shown = 0;
            files.download(&url, |part| {
                let percent = (part * 100.) as u32;
                if percent > shown {
                    shown = percent;
                    let _ = sender.unbounded_send(part);
                }
                !stop.load(Ordering::Relaxed)
            })
        });
        let main = self.handle;
        cx.spawn(async move |this, cx| {
            while let Some(part) = parts.next().await {
                until_free(main, cx).await;
                let _ = this.update(cx, |this, cx| {
                    if this.blocker.is_fetching() {
                        this.blocker.state = State::Fetching(Some(part));
                        cx.notify();
                    }
                });
            }
        })
        .detach();
        self.after_install(done, cx);
        cx.notify();
    }

    pub(super) fn stop_fetching(&self) {
        self.blocker.stop.store(true, Ordering::Relaxed);
    }

    fn after_install(
        &self,
        done: gpui::Task<Result<(), blocker::Problem>>,
        cx: &mut Context<Self>,
    ) {
        let main = self.handle;
        cx.spawn(async move |this, cx| {
            let done = done.await;
            until_free(main, cx).await;
            let _ = this.update(cx, |this, cx| {
                match done {
                    Ok(()) => {
                        this.blocker.files.there = true;
                        this.blocker.on = true;
                        this.save_setting(ON_SETTING, "on");
                        this.change_blocking(true);
                    }
                    Err(problem) => {
                        this.blocker.state = State::Problem(problem);
                        cx.emit(BrowserEvent::Blocking(BlockState::Failed));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // Drawing

    /// Shows whether ads are blocked on this site, while blocking is on at all.
    pub(super) fn shield_button(
        &self,
        theme: &'static Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let url = &self.tabs.active().url;
        if self.private || !self.blocker.on || !crate::bookmark_file::is_web(url) {
            return None;
        }
        let (name, label) = match (self.blocker.state, self.blocker.is_exception(url)) {
            (State::On, false) => (icons::SHIELD, "Ads are blocked here"),
            (State::On, true) => (icons::SHIELD_OFF, "Ads are not blocked here"),
            _ => (icons::SHIELD_OFF, "Ad blocking is not ready"),
        };
        let button = crate::controls::small_button("shield", name, label, theme);
        let button = button.on_click(Self::on_click(cx, |this, window, cx| {
            if this.popup.just_closed != Some(Anchor::Shield) {
                this.show_blocking_menu(window, cx);
            }
        }));
        Some(button.into_any_element())
    }

    pub(super) fn show_blocking_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = &self.tabs.active().url;
        let (name, exception) = (site(url), self.blocker.is_exception(url));
        let (state, change) = match exception {
            true => ("Off", "Block ads on this site"),
            false => ("On", "Stop blocking on this site"),
        };
        let rows = vec![
            Row::Title(format!("Ad blocking: {state} on {name}").into()),
            Row::Note(self.blocker.status().into()),
            Row::Separator,
            Row::new(change, "Reloads", Choice::BlockHere(exception)),
            Row::new("Settings", "", Choice::Run(Command::Settings)),
        ];
        self.focus_for_menu(window, cx);
        self.show_popup(Anchor::Shield, rows, None, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocker(sites: &str) -> Blocker {
        let there = BlockerFiles {
            there: true,
            ..Default::default()
        };
        Blocker::new(there, |name| match name {
            ON_SETTING => Some("on".into()),
            _ => Some(sites.into()),
        })
    }

    #[test]
    fn an_exception_covers_the_sites_below_it() {
        let blocker = blocker("news.example\nb.example");
        assert!(blocker.is_exception("https://www.news.example/a"));
        assert!(blocker.is_exception("https://live.news.example:8080/a"));
        assert!(!blocker.is_exception("https://badnews.example/"));
        assert!(!blocker.is_exception("https://example/"));
        assert!(!blocker.is_exception(""));
    }

    #[test]
    fn it_is_off_without_its_files_and_until_the_user_wants_it() {
        let wants = |_: &str| Some("on".to_owned());
        assert!(!Blocker::new(BlockerFiles::default(), wants).on);
        let files = blocker("").files;
        assert!(!Blocker::new(files, |_| None).on);
        assert_eq!(blocker("").wanted().sites, None);
        assert_eq!(blocker("").state, State::Working);
    }
}
