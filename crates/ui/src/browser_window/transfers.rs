//! Connects the list of downloads with the engine, the disk, the panel and the companion.

use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use engine::{
    Data, DownloadCommand, DownloadFailure, DownloadId, DownloadState, EngineCommand, Faster,
    ViewCommand, ViewId, ViewRect,
    speed::{Status, Trouble},
};
use futures::future::{Either, select};
use gpui::{AppContext, Context, Window};
use tabs::{Page, TabId};

use super::{BrowserEvent, BrowserWindow, popup::Anchor};
use crate::companion::News;
use crate::{
    Action,
    checksum::{self, Check},
    downloads::{Commands, Item, Phase, Piece, Retry, is_helper},
    icons,
    popup::{Choice, DownloadRow, Row, RowButton},
    speeds::{Pace, Yields},
    until_free,
};

pub(super) const PACE_SETTING: &str = "downloads-pace";
pub(super) const NIGHT_SETTING: &str = "downloads-pace-at-night";
pub(super) const LIMIT_SETTING: &str = "downloads-at-once";

/// Bytes per second from which on the companion runs with the file.
const QUICK: f64 = 5e6;
/// The panel lists no more than this. It scrolls if the window is small.
const SHOWN: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadAction {
    Pause,
    Resume,
    Cancel,
    Retry,
    Open,
    /// The user has been asked about opening a program.
    OpenProgram(bool),
    ShowInFolder,
    /// Answer the engine's safety warning.
    Review,
    Remove,
    /// Shows or hides everything about it.
    Details,
    /// Its link has run out. A new one may be on the page it came from.
    OpenPage,
    /// Compares it with the checksum that the user copied. Again to stop.
    Check,
}

/// How often dash tries to give a part another name, once a second.
const PART_TRIES: u32 = 10;

impl BrowserWindow {
    // What the engine reports

    pub(super) fn download_started(
        &mut self,
        engine: DownloadId,
        view: ViewId,
        (url, path, writer): (String, String, u32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (id, commands) =
            self.downloads
                .started(engine, view, url, (path, writer), storage::now());
        self.command_downloads(commands);
        self.save_download(id);
        if let Some(live) = self.live.get(&TabId(view.0))
            && let Some(item) = self.downloads.get_mut(id)
        {
            item.page.clone_from(&live.arrived);
        }
        // One that dash itself fetches from the beginning, such as a film.
        self.note_own_part(id, None);
        self.hurry(id);
        let tab = TabId(view.0);
        if is_helper(view) {
            // The engine keeps the empty page until the download ends.
            self.send(Action::Engine(EngineCommand::Destroy(view)));
        } else {
            self.tabs.download_started(tab);
            if self
                .live
                .get(&tab)
                .is_some_and(|live| live.arrived.is_empty())
            {
                self.tabs.was_only_file(tab);
                self.tabs_changed(window, cx);
            }
            // A link opened a tab only for this file.
            let empty = |live: &super::Live| live.popup && live.arrived.is_empty();
            if self.live.get(&tab).is_some_and(empty) {
                self.close_now(tab, window, cx);
            }
        }
        cx.emit(BrowserEvent::DownloadStarted(tab));
        self.download_changed(id, cx);
        self.show_downloads_again(window, cx);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn download_progress(
        &mut self,
        engine: DownloadId,
        state: DownloadState,
        received: i64,
        total: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.started.elapsed();
        let before = self.downloads.seen();
        let (changed, commands) = self.downloads.changed(engine, state, received, total, now);
        if self.downloads.seen() != before {
            // Nothing else may move just now, not even the pointer.
            cx.notify();
        }
        self.look_at_parts(false, window, cx);
        for piece in self.downloads.take_pieces() {
            self.name_part(piece, window, cx);
        }
        self.look_for_twins(window, cx);
        let more = changed.is_some() || !commands.is_empty();
        self.command_downloads(commands);
        if let Some(id) = changed {
            self.save_download(id);
            self.download_changed(id, cx);
            if let Some(item) = self.downloads.get(id)
                && !item.phase.is_unfinished()
            {
                let (ok, tab) = (item.phase == Phase::Done, item.tab);
                if ok {
                    self.forget_part(id, cx);
                    self.learn_speed(id);
                }
                self.download_ended(tab, ok, cx);
                if !ok && let Some(piece) = self.downloads.leaves(id) {
                    self.name_part(piece, window, cx);
                }
            }
        }
        if more {
            self.downloads_over(window, cx);
            cx.notify();
        }
        self.show_downloads_again(window, cx);
    }

    /// Lets dash fetch it, if it runs and is worth it. The engine decides the rest.
    fn hurry(&mut self, id: i64) {
        if self.speeds.is_off {
            return;
        }
        let Some(item) = self.downloads.get(id) else {
            return;
        };
        let Some(engine) = item
            .engine()
            .filter(|_| item.phase == Phase::Running && item.fast.is_none() && !item.other)
            .filter(|_| engine::film_in(&item.url).is_none())
        else {
            return;
        };
        let by_user = item.tab.is_none();
        let kept = item.fetch.as_ref().map(|fetch| fetch.page.clone());
        let page = match item.page.is_empty() {
            true => kept.unwrap_or_default(),
            false => item.page.clone(),
        };
        let host = crate::address::host_in(&item.url).to_owned();
        let fetch = match &item.fetch {
            Some(fetch) => fetch.clone(),
            None => {
                let mut fetch = self.speeds.place(&item.path);
                // What a private window did is written nowhere.
                if !self.private
                    && let Some(live) = item.tab.and_then(|tab| self.live.get(&tab))
                {
                    // Empty if the user typed the address of the file.
                    fetch.page = live.arrived.clone();
                }
                fetch
            }
        };
        let how = Faster {
            part: fetch.part.clone().into(),
            notes: fetch.notes.clone().into(),
            connections: self.speeds.of(&host),
            most: engine::speed::MOST,
            limit: self.pace_limit(),
            line: self.speeds.line(self.started.elapsed()),
            private: self.private,
            by_user,
            page,
        };
        if let Some(item) = self.downloads.get_mut(id) {
            item.fetch = Some(fetch);
        }
        let hurry = Action::Engine(EngineCommand::Hurry(engine, how));
        self.note_own_part(id, Some(hurry));
    }

    pub(super) fn download_pulse(&self, engine: DownloadId) {
        if self.downloads.by_engine(engine).is_some() {
            self.send(Action::Engine(EngineCommand::LookAtDownload(engine)));
        }
    }

    pub(super) fn download_faster(
        &mut self,
        engine: DownloadId,
        status: Status,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.started.elapsed();
        self.speeds.saw(status.speed, now);
        let quick = status.learned.count > 1 && status.speed > QUICK;
        if self.is_quick != quick {
            self.is_quick = quick;
            self.tell_news(News::Quick(quick), window, cx);
        }
        if let Some(id) = self.downloads.faster(engine, status)
            && let Some(fetch) = self.downloads.get(id).and_then(|it| it.fetch.clone())
        {
            // From here on there is a part that can be continued.
            self.speeds.told = None;
            self.tell_pace();
            self.store.save_fetch(id, fetch);
        }
    }

    pub(super) fn download_not_faster(
        &mut self,
        engine: DownloadId,
        why: Option<Trouble>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let other = why == Some(Trouble::Changed);
        let commands = self.downloads.not_faster(engine, other);
        self.command_downloads(commands);
        if other {
            if let Some(id) = self.downloads.by_engine(engine).map(|item| item.id) {
                self.save_download(id);
                self.download_changed(id, cx);
            }
            self.show_downloads_again(window, cx);
        }
    }

    /// What was best for this site is where to begin next time.
    fn learn_speed(&mut self, id: i64) {
        let Some(item) = self.downloads.get(id) else {
            return;
        };
        let Some(learned) = item.fast.as_ref().map(|status| status.learned) else {
            return;
        };
        let host = crate::address::host_in(&item.url).to_owned();
        if !self.private && (learned.no_more || learned.count > 1) && !host.is_empty() {
            self.speeds.learn(&host, learned.count);
            self.store.save_speed(host, learned.count);
        }
    }

    fn download_ended(&mut self, tab: Option<TabId>, ok: bool, cx: &mut Context<Self>) {
        if let Some(tab) = tab {
            self.tabs.download_ended(tab);
        }
        let tab = tab.unwrap_or(TabId(0));
        cx.emit(BrowserEvent::DownloadFinished { tab, ok });
    }

    pub(super) fn downloads_failed(&mut self) {
        for id in self.downloads.engine_failed() {
            self.save_download(id);
        }
    }

    /// Every two seconds.
    pub(super) fn tick_downloads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.look_at_parts(true, window, cx);
        let (given_up, changed, commands) = self.downloads.tick(self.started.elapsed());
        self.command_downloads(commands);
        for &(id, helper) in &given_up {
            self.send(Action::Engine(EngineCommand::Destroy(helper)));
            self.save_download(id);
            self.download_changed(id, cx);
        }
        if changed || !given_up.is_empty() {
            self.show_downloads_again(window, cx);
            cx.notify();
        }
        if self.clear_downloads_later && self.downloads.unfinished() == 0 {
            self.clear_downloads_later = false;
            self.send(Action::Engine(EngineCommand::Clear(
                Data::Downloads,
                Some(self.host),
            )));
        }
    }

    /// Remembers which files are being written, for the case that dash ends first.
    fn look_at_parts(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        for look in self.downloads.looks(all, self.private) {
            let (id, path) = (look.id, look.path.clone());
            let seen = cx.background_spawn(async move {
                storage::look(&look.path, look.total, look.writer, look.before)
            });
            cx.spawn_in(window, async move |this, cx| {
                let seen = seen.await;
                until_free(cx.window_handle(), cx).await;
                let _ = this.update(cx, |this, cx| {
                    if this.downloads.looked(id, &path, seen)
                        && let Some(seen) = seen
                    {
                        match this.private {
                            true => this.note_seen_part(id, seen, cx),
                            false => this.store.save_part(id, seen),
                        }
                    }
                });
            })
            .detach();
        }
    }

    /// The engine can leave a part under the name of the whole file. Nobody may take it for that.
    fn name_part(&self, piece: Piece, window: &mut Window, cx: &mut Context<Self>) {
        let Piece { id, path, ended } = piece;
        let (file, private) = (path.clone(), self.private);
        let timer = cx.background_executor().clone();
        let found = cx.background_spawn(async move {
            let mut first = storage::First::default();
            let mut found = storage::Found::Unsure;
            // The engine still has it open for a moment, and then perhaps a virus scanner.
            for _ in 0..PART_TRIES {
                timer.timer(Duration::from_secs(1)).await;
                found = storage::settle_failed(&file, &ended, &mut first);
                if found != storage::Found::Unsure || !first.is_known() {
                    break;
                }
            }
            if found == storage::Found::Unsure {
                let is_known = first.is_known();
                tracing::warn!(is_known, "what a failed download left keeps its name");
            }
            // Nobody can go on with it, and the window leaves nothing.
            if let storage::Found::Renamed(part) = &found
                && private
            {
                let _ = std::fs::remove_file(part);
                return storage::Found::Nothing;
            }
            found
        });
        cx.spawn_in(window, async move |this, cx| {
            let storage::Found::Renamed(part) = found.await else {
                return;
            };
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.downloads.named_as_part(id, &path, part);
                this.save_download(id);
                this.show_downloads_again(window, cx);
            });
        })
        .detach();
    }

    /// Finds out what the downloads left that were not over when dash ended.
    pub(super) fn settle_downloads(
        &mut self,
        unfinished: Vec<(i64, String, Option<storage::Seen>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (id, path, seen) in unfinished {
            let file = path.clone();
            // Each by itself: a drive that is gone can take long to say so.
            let found = cx.background_spawn(async move { storage::settle(&file, seen) });
            cx.spawn_in(window, async move |this, cx| {
                let found = found.await;
                until_free(cx.window_handle(), cx).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    if this.downloads.settled(id, &path, found) {
                        this.save_download(id);
                        this.download_changed(id, cx);
                        this.show_downloads_again(window, cx);
                    }
                });
            })
            .detach();
        }
    }

    pub(super) fn download_changed(&self, id: i64, cx: &mut Context<Self>) {
        if let Some(item) = self.downloads.get(id) {
            cx.emit(BrowserEvent::DownloadChanged {
                id,
                phase: item.phase.name(),
                received: item.received,
            });
        }
    }

    pub(super) fn command_downloads(&mut self, commands: Commands) {
        for (engine, command) in commands {
            self.send(Action::Engine(EngineCommand::Download(engine, command)));
            // One that came out of the queue.
            if command == DownloadCommand::Resume
                && let Some(id) = self.downloads.by_engine(engine).map(|item| item.id)
            {
                self.hurry(id);
            }
        }
        self.open_helpers();
    }

    /// Asks sites for the files whose turn it is.
    fn open_helpers(&mut self) {
        for (helper, url) in self.downloads.take_opens() {
            self.open_helper(helper, url);
        }
    }

    /// A hidden page that only gets a file.
    fn open_helper(&mut self, helper: ViewId, url: String) {
        if !self.open_film(helper, &url) {
            self.open_page_for(helper, url);
        }
    }

    pub(super) fn open_page_for(&mut self, helper: ViewId, url: String) {
        let page = self.downloads.by_helper(helper).map(|item| {
            let kept = item.fetch.as_ref().map(|fetch| fetch.page.as_str());
            match item.page.as_str() {
                "" => kept.unwrap_or_default().to_owned(),
                page => page.to_owned(),
            }
        });
        let page = page.unwrap_or_default();
        self.send(Action::Engine(EngineCommand::Create {
            id: helper,
            host: self.host,
            url,
            rect: ViewRect {
                left: 0,
                top: 0,
                right: 1,
                bottom: 1,
            },
            visible: false,
            popup: None,
            private: self.private,
        }));
        for command in [
            ViewCommand::SaveEverything(page),
            ViewCommand::SetMuted(true),
        ] {
            self.send(Action::Engine(EngineCommand::View(helper, command)));
        }
    }

    /// Puts addresses into the queue, each with the name that its file may get.
    pub(super) fn queue_downloads(
        &mut self,
        wanted: Vec<(String, String)>,
        page: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (url, name) in wanted {
            let id = self.downloads.add(url, name, storage::now());
            if let Some(item) = self.downloads.get_mut(id) {
                item.page = page.to_owned();
            }
            self.save_download(id);
            self.download_changed(id, cx);
        }
        self.fill_queue();
        self.show_downloads_again(window, cx);
        self.update_companion(window, cx);
    }

    fn fill_queue(&mut self) {
        let commands = self.downloads.fill();
        self.command_downloads(commands);
    }

    pub(super) fn save_download(&self, id: i64) {
        if let Some(item) = self.downloads.get(id) {
            self.store.save_download(item.saved());
        }
    }

    // What the user does

    pub(super) fn change_download(
        &mut self,
        id: i64,
        action: DownloadAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.started.elapsed();
        match action {
            DownloadAction::Details => self.downloads.toggle(id),
            DownloadAction::OpenPage => {
                let mut page = None;
                if let Some(item) = self.downloads.get_mut(id) {
                    item.looks_for_link = true;
                    page = item.fetch.as_ref().map(|fetch| fetch.page.clone());
                }
                if let Some(page) = page.filter(|page| !page.is_empty()) {
                    self.hide_popup(cx);
                    self.open_tab(page, false, window, cx);
                }
            }
            DownloadAction::Pause => {
                let commands = self.downloads.pause(id);
                self.command_downloads(commands);
            }
            DownloadAction::Resume => {
                // The user has agreed to begin again with the new version.
                if self.downloads.get(id).is_some_and(|item| item.other) {
                    self.drop_part(id, cx);
                }
                let commands = self.downloads.resume(id);
                self.command_downloads(commands);
            }
            DownloadAction::Cancel => self.cancel_download(id, cx),
            DownloadAction::Retry => self.retry_download(id, now),
            DownloadAction::Check => {
                let copied = cx.read_from_clipboard().and_then(|it| it.text());
                self.check_file(id, copied, window, cx);
                return;
            }
            DownloadAction::Open => {
                if let Some(item) = self.downloads.get_mut(id)
                    && item.phase == Phase::Done
                {
                    if item.is_document() {
                        let path = item.path.clone().into();
                        self.send(Action::OpenFile(path));
                        self.hide_popup(cx);
                    } else {
                        item.asks = true;
                    }
                }
            }
            DownloadAction::OpenProgram(open) => {
                if let Some(item) = self.downloads.get_mut(id)
                    && std::mem::take(&mut item.asks)
                    && open
                    && item.phase == Phase::Done
                {
                    let path = item.path.clone().into();
                    self.send(Action::OpenFile(path));
                    self.hide_popup(cx);
                }
            }
            DownloadAction::ShowInFolder => {
                if let Some(item) = self.downloads.get(id) {
                    self.send(Action::ShowInFolder(item.path.clone().into()));
                    self.hide_popup(cx);
                }
            }
            DownloadAction::Review => self.review_download(id, now, window, cx),
            DownloadAction::Remove => {
                self.drop_part(id, cx);
                self.downloads.remove(id);
                self.forget_downloads(vec![id]);
            }
        }
        self.save_download(id);
        self.download_changed(id, cx);
        self.show_downloads_again(window, cx);
        self.update_companion(window, cx);
    }

    fn cancel_download(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(item) = self.downloads.get(id) else {
            return;
        };
        let (tab, running) = (item.tab, item.phase.is_unfinished());
        // Without a page behind it, nobody would report the end.
        let starting = item.phase == Phase::Starting;
        let (commands, helper) = self.downloads.cancel(id);
        self.command_downloads(commands);
        if let Some(helper) = helper {
            self.send(Action::Engine(EngineCommand::Destroy(helper)));
        }
        if running && !starting {
            self.download_ended(tab, false, cx);
        }
    }

    fn retry_download(&mut self, id: i64, now: std::time::Duration) {
        let tab = self.downloads.get(id).and_then(|item| item.tab);
        match self.downloads.retry(id, now) {
            Some(Retry::Resume(commands)) => {
                if let Some(tab) = tab {
                    self.tabs.download_started(tab);
                }
                self.command_downloads(commands);
            }
            Some(Retry::Open(helper, url)) => self.open_helper(helper, url),
            None => {}
        }
    }

    /// WebView2 shows its warning only in its own list, above a page.
    fn review_download(
        &mut self,
        id: i64,
        now: std::time::Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.downloads.get(id) else {
            return;
        };
        if !item.is_document() {
            // It is in that list already.
            let keyboard = !self.popup.clicked && window.last_input_was_keyboard();
            if self.tabs.active().page == Page::Loaded {
                self.hide_popup(cx);
                self.command_active(ViewCommand::ShowDownloadWarnings { keyboard });
            } else if let Some(tab) = self.tabs.list().iter().find(|tab| tab.page == Page::Loaded) {
                let tab = tab.id;
                self.select_tab(tab, window, cx);
                self.command_page(tab, ViewCommand::ShowDownloadWarnings { keyboard });
            }
            return;
        }
        // dash kept it out of that list, because such files are rarely held.
        self.cancel_download(id, cx);
        self.send(Action::Engine(EngineCommand::RevealNextDownload));
        self.retry_download(id, now);
    }

    /// Why downloads are slower than possible, if that is dash's doing.
    fn slower(&self) -> Option<&'static str> {
        match (self.speeds.yields, self.speeds.pace()) {
            (_, Pace::Full) => None,
            (Some(why), _) => Some(why.says()),
            (None, Pace::Balanced) => Some("Balanced: dash leaves some of your line free."),
            (None, Pace::Background) => Some("Background: dash uses only a little of your line."),
        }
    }

    pub(super) fn change_pace(&mut self, night: bool, window: &mut Window, cx: &mut Context<Self>) {
        if night {
            self.speeds.next_night();
            let name = self.speeds.night.map_or("as-by-day", Pace::setting);
            self.save_setting(NIGHT_SETTING, name);
        } else {
            self.speeds.day = self.speeds.day.next();
            self.save_setting(PACE_SETTING, self.speeds.day.setting());
        }
        self.tell_pace();
        self.show_downloads_again(window, cx);
        cx.notify();
    }

    /// Looks who else needs the line. Runs every two seconds.
    pub(super) fn look_at_pace(&mut self, hour: u32) {
        self.speeds.is_night = !(7..23).contains(&hour);
        self.speeds.yields = if self.tabs.in_call() {
            Some(Yields::Call)
        } else if self.live.values().any(|live| live.playing) {
            Some(Yields::Sound)
        } else {
            None
        };
        self.tell_pace();
    }

    pub(super) fn pace_limit(&self) -> Option<u64> {
        let count = self.downloads.fast_ones().len();
        self.speeds
            .pace()
            .limit(self.speeds.line(self.started.elapsed()), count)
    }

    fn tell_pace(&mut self) {
        let limit = self.pace_limit();
        // Small changes of what dash knows about the line are not worth a word.
        let same = match (limit, self.speeds.told) {
            (Some(new), Some(old)) => new.abs_diff(old) < old / 10,
            (new, old) => new == old,
        };
        if same {
            return;
        }
        self.speeds.told = limit;
        for id in self.downloads.fast_ones() {
            self.send(Action::Engine(EngineCommand::LimitDownload(id, limit)));
        }
    }

    pub(super) fn change_download_limit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let commands = self.downloads.next_limit();
        self.command_downloads(commands);
        let limit = self.downloads.limit().to_string();
        self.save_setting(LIMIT_SETTING, limit);
        self.show_downloads_again(window, cx);
    }

    /// Takes finished downloads off the list. The files stay.
    pub(super) fn clear_downloads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ended = |item: &&Item| !item.phase.is_unfinished();
        let ended = self.downloads.list().filter(ended).map(|item| item.id);
        for id in ended.collect::<Vec<_>>() {
            self.drop_part(id, cx);
        }
        let ids = self.downloads.clear();
        self.forget_downloads(ids);
        self.show_downloads_again(window, cx);
    }

    /// Deletes the part of a download, which only dash has written.
    fn drop_part(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(item) = self.downloads.get_mut(id) else {
            return;
        };
        let Some(fetch) = item.fetch.take().filter(|_| item.phase != Phase::Done) else {
            return;
        };
        cx.background_spawn(async move {
            // Without the notes nobody can say that the file is dash's.
            if std::path::Path::new(&fetch.notes).exists() {
                remove_part(std::path::Path::new(&fetch.part));
                let _ = std::fs::remove_file(&fetch.notes);
            }
        })
        .detach();
    }

    /// How much is there of what was cut off. Its row was saved long before.
    pub(super) fn count_parts(&self, window: &mut Window, cx: &mut Context<Self>) {
        let parts = self
            .downloads
            .list()
            .filter_map(|it| Some((it.id, it.fetch.clone()?.notes)));
        let parts: Vec<_> = parts.collect();
        if parts.is_empty() {
            return;
        }
        let kept = cx.background_spawn(async move {
            let kept = |(id, notes): (i64, String)| {
                let notes = std::path::Path::new(&notes);
                let film = || engine::video::save::kept(notes);
                Some((id, engine::speed::kept(notes).or_else(film)?))
            };
            parts.into_iter().filter_map(kept).collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let kept = kept.await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update(cx, |this, _| {
                for (id, bytes) in kept {
                    if let Some(item) = this.downloads.get_mut(id) {
                        item.received = bytes as i64;
                    }
                }
            });
        })
        .detach();
    }

    /// Deletes notes that belong to nothing any more, after a crash. `storage::drop_private`
    /// looks after those of private windows.
    pub(super) fn tidy_notes(&self, folder: std::path::PathBuf, cx: &mut Context<Self>) {
        let kept: Vec<_> = self
            .downloads
            .list()
            .filter_map(|it| it.fetch.clone())
            .collect();
        let lost = self.downloads.list().filter(|it| it.fetch.is_none());
        let lost: Vec<_> = lost.map(|it| it.path.clone()).collect();
        cx.background_spawn(async move {
            for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = file.path();
                let used = kept
                    .iter()
                    .any(|it| path == std::path::Path::new(&it.notes));
                let Some(number) = path.file_stem().and_then(|it| it.to_str()) else {
                    continue;
                };
                if used || path.extension().is_none_or(|kind| kind != "notes") {
                    continue;
                }
                // dash ended in the moment in which it tried to take over. The number is in
                // the name of the part, so this is dash's own file.
                for whole in &lost {
                    let part = crate::speeds::part_of(whole, number);
                    remove_part(std::path::Path::new(&part));
                }
                let _ = std::fs::remove_file(&path);
            }
        })
        .detach();
    }

    fn forget_downloads(&mut self, ids: Vec<i64>) {
        self.store.forget_downloads(ids);
        // The engine has a list too. Clearing it could disturb running downloads.
        self.clear_downloads_later = true;
    }

    // The panel

    pub(super) fn toggle_downloads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.is_at(Anchor::Downloads) {
            self.hide_popup(cx);
            return;
        }
        for item in self.downloads.list_mut() {
            item.asks = false;
        }
        self.show_downloads(window, cx);
        self.look_for_files(window, cx);
    }

    fn show_downloads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.downloads.next_in_queue();
        let slower = self.slower();
        let mut rows = vec![Row::Title("Downloads".into())];
        for item in self.downloads.list().take(SHOWN) {
            if rows.len() > 1 {
                rows.push(Row::Separator);
            }
            rows.push(Row::Download(download_row(item, next == Some(item.id))));
            if let Some(twin) = &item.twin {
                let twin = std::path::Path::new(twin);
                let name = |part: Option<&std::ffi::OsStr>| {
                    part.unwrap_or_default().to_string_lossy().into_owned()
                };
                let (file, folder) = (
                    name(twin.file_name()),
                    name(twin.parent().and_then(|it| it.file_name())),
                );
                rows.push(Row::Note(
                    format!("You already have this file: {file}, in {folder}.").into(),
                ));
            }
            if item.open && item.phase == Phase::Done && !item.missing {
                rows.extend(
                    item.about_file()
                        .into_iter()
                        .map(|text| Row::Note(text.into())),
                );
                let runs = item
                    .check
                    .as_ref()
                    .is_some_and(|check| check.result.is_none());
                let label = match (runs, item.check.is_some()) {
                    (true, _) => "Stop",
                    (_, true) => "Check again",
                    _ => "Compare with the checksum I copied",
                };
                let check = Choice::Download(item.id, DownloadAction::Check);
                rows.push(Row::new(label, "", check).icon(icons::SHIELD));
            }
            rows.extend(
                item.about(slower)
                    .into_iter()
                    .map(|text| Row::Note(text.into())),
            );
        }
        if rows.len() == 1 {
            rows.push(Row::Note("Files you download appear here.".into()));
        }
        rows.push(Row::Separator);
        // The one that counts now.
        let night = self.speeds.is_night && self.speeds.night.is_some();
        rows.push(Row::new(
            if night { "Speed at night" } else { "Speed" },
            self.speeds.chosen().name(),
            Choice::DownloadPace(night),
        ));
        rows.push(Row::new(
            "Downloads at once",
            self.downloads.limit().to_string(),
            Choice::DownloadLimit,
        ));
        if self
            .downloads
            .list()
            .any(|item| !item.phase.is_unfinished())
        {
            rows.push(Row::new(
                "Clear finished",
                "Files stay",
                Choice::ClearDownloads,
            ));
        }
        self.show_popup(Anchor::Downloads, rows, None, window, cx);
    }

    /// Updates the panel if it is open.
    fn show_downloads_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.is_at(Anchor::Downloads) {
            self.show_downloads(window, cx);
        }
    }

    /// Says so if the user has the same file already. The download goes on.
    fn look_for_twins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (id, path, size) in self.downloads.twins() {
            let file = path.clone();
            let there = cx.background_spawn(async move {
                std::fs::metadata(file).is_ok_and(|file| file.len() == size as u64)
            });
            cx.spawn_in(window, async move |this, cx| {
                let there = there.await;
                until_free(cx.window_handle(), cx).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    let Some(item) = this.downloads.get_mut(id).filter(|_| there) else {
                        return;
                    };
                    item.twin = Some(path);
                    cx.emit(BrowserEvent::HasAlready(id));
                    if !this.popup.is_open() {
                        this.say_done("You already have this file. See Downloads.", window, cx);
                    }
                    this.show_downloads_again(window, cx);
                });
            })
            .detach();
        }
    }

    /// Reads the whole file, and compares it with the checksum in this text if there is one.
    pub(super) fn check_file(
        &mut self,
        id: i64,
        copied: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        const LOOK: Duration = Duration::from_millis(250);
        let Some(item) = self.downloads.get_mut(id) else {
            return;
        };
        if let Some(running) = item.check.take_if(|check| check.result.is_none()) {
            running.stop.store(true, Ordering::Relaxed);
            self.show_downloads_again(window, cx);
            return;
        }
        if item.phase != Phase::Done {
            return;
        }
        let check = Check::default();
        item.check = Some(check.clone());
        let (path, asked) = (item.path.clone(), check.clone());
        let wanted = copied.as_deref().and_then(checksum::wanted);
        let mut result = cx.background_spawn(async move {
            checksum::compare(std::path::Path::new(&path), wanted.as_deref(), &asked)
        });
        self.show_downloads_again(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let tick = cx.background_executor().timer(LOOK);
                let result = match select(&mut result, tick).await {
                    Either::Left((result, _)) => Some(result),
                    Either::Right(_) => None,
                };
                until_free(cx.window_handle(), cx).await;
                let goes_on = this.update_in(cx, |this, window, cx| {
                    let Some(item) = this.downloads.get_mut(id) else {
                        check.stop.store(true, Ordering::Relaxed);
                        return false;
                    };
                    let own = |it: &&mut Check| Arc::ptr_eq(&it.stop, &check.stop);
                    let Some(shown) = item.check.as_mut().filter(own) else {
                        return false;
                    };
                    let over = result.is_some();
                    shown.result = result.flatten();
                    if let Some(outcome) = &shown.result {
                        cx.emit(BrowserEvent::Checked(id, outcome.name()));
                    }
                    this.show_downloads_again(window, cx);
                    !over
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    /// Finds out in the background which files are gone.
    fn look_for_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let list = self.downloads.list().take(SHOWN);
        let done = list.filter(|item| item.phase == Phase::Done);
        let files: Vec<_> = done.map(|item| (item.id, item.path.clone())).collect();
        if files.is_empty() {
            return;
        }
        let missing = cx.background_spawn(async move {
            let missing = files
                .into_iter()
                .map(|(id, path)| (id, !std::path::Path::new(&path).exists()));
            missing.collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let missing = missing.await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                for (id, missing) in missing {
                    if let Some(item) = this.downloads.get_mut(id) {
                        item.missing = missing;
                    }
                }
                this.show_downloads_again(window, cx);
            });
        })
        .detach();
    }
}

/// Deletes a part that only dash has written. That of a film is a folder.
fn remove_part(part: &std::path::Path) {
    let ours = part
        .extension()
        .is_some_and(|kind| storage::UNFINISHED.strip_prefix('.') == kind.to_str());
    if !ours {
        return;
    }
    let _ = match part.is_dir() {
        true => std::fs::remove_dir_all(part),
        false => std::fs::remove_file(part),
    };
}

fn download_row(item: &Item, next_in_queue: bool) -> DownloadRow {
    let button = |icon, label, action| RowButton {
        icon,
        label,
        choice: Choice::Download(item.id, action),
    };
    let cancel = button(icons::CLOSE, "Cancel download", DownloadAction::Cancel);
    let buttons = match item.phase {
        _ if item.asks => vec![
            button(icons::CHECK, "Open", DownloadAction::OpenProgram(true)),
            button(
                icons::CLOSE,
                "Do not open",
                DownloadAction::OpenProgram(false),
            ),
        ],
        Phase::Running if item.held => vec![
            button(
                icons::WARNING,
                "Show the safety warning",
                DownloadAction::Review,
            ),
            cancel,
        ],
        Phase::Running => vec![
            button(icons::PAUSE, "Pause download", DownloadAction::Pause),
            cancel,
        ],
        Phase::Paused if item.other => vec![
            button(icons::RELOAD, "Start over", DownloadAction::Resume),
            cancel,
        ],
        Phase::Paused => vec![
            button(icons::RESUME, "Resume download", DownloadAction::Resume),
            cancel,
        ],
        Phase::Waiting | Phase::Starting => vec![cancel],
        Phase::Done if item.missing => vec![
            button(icons::RELOAD, "Download again", DownloadAction::Retry),
            button(icons::CLOSE, "Remove from list", DownloadAction::Remove),
        ],
        Phase::Done => vec![
            button(
                icons::FOLDER,
                "Show in folder",
                DownloadAction::ShowInFolder,
            ),
            match item.open {
                true => button(icons::UP, "Show less", DownloadAction::Details),
                false => button(icons::DOWN, "Check this file", DownloadAction::Details),
            },
        ],
        Phase::Failed(_) | Phase::Cancelled | Phase::Lost(_) => {
            let mut buttons = vec![
                match item.fetch.is_some() {
                    true => button(icons::RESUME, "Go on", DownloadAction::Retry),
                    false => button(icons::RELOAD, "Download again", DownloadAction::Retry),
                },
                button(icons::CLOSE, "Remove from list", DownloadAction::Remove),
            ];
            let page = item
                .fetch
                .as_ref()
                .is_some_and(|fetch| !fetch.page.is_empty());
            // A link that has run out often leads to a page or to nothing.
            let gone = matches!(
                item.phase,
                Phase::Failed(DownloadFailure::Expired | DownloadFailure::Server)
            );
            if gone && page {
                let open = DownloadAction::OpenPage;
                buttons[0] = button(
                    icons::OPEN,
                    "Open its page and download it there again",
                    open,
                );
            }
            if item.left_something() {
                let folder = DownloadAction::ShowInFolder;
                buttons.insert(0, button(icons::FOLDER, "Show in folder", folder));
            }
            buttons
        }
    };
    let shows_progress = matches!(item.phase, Phase::Running | Phase::Paused);
    DownloadRow {
        id: item.id as u64,
        name: item.short_name().into(),
        detail: item.detail(next_in_queue).into(),
        progress: shows_progress.then(|| item.pieces()),
        wide: item.open && item.fast.is_some(),
        more: shows_progress && item.fast.is_some(),
        buttons,
        open: match item.phase {
            _ if item.asks || item.missing => None,
            Phase::Done => Some(Choice::Download(item.id, DownloadAction::Open)),
            // The row can say more only about what dash itself fetches.
            Phase::Running | Phase::Paused if item.fast.is_some() => {
                Some(Choice::Download(item.id, DownloadAction::Details))
            }
            _ => None,
        },
    }
}
