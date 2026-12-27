//! Downloads. WebView2 does the work and all safety checks; this file reports
//! what happens and passes on what the user wants.
//!
//! What WebView2 does, as measured with version 159:
//! - A download object stops working once its view closes, although the file goes
//!   on. So a closed view stays, empty and hidden, until its downloads end.
//! - After a lost connection it continues with a request for the rest of the file,
//!   and reports that as another download. Both are one download for dash.
//! - A program waits, complete, until the user keeps it in WebView2's own dialog.
//!   Without that dialog it would wait forever.

use std::{
    cell::Cell,
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

use webview2_com::{
    BytesReceivedChangedEventHandler, ClearBrowsingDataCompletedHandler,
    Microsoft::Web::WebView2::Win32::*, StateChangedEventHandler,
};
use windows::core::{BOOL, HSTRING, Interface, Result};

use super::{
    Shared, authority,
    faster::{Fast, Stage, Wish},
    read_bool, read_string, saving,
};
use crate::{
    Data, DownloadCommand, DownloadFailure, DownloadId, DownloadState, EngineEvent, HostWindow,
    ViewId, is_document,
};

/// Reports about progress are not sent more often than this.
const PROGRESS: Duration = Duration::from_millis(500);

/// WebView2 can stop trying without a word. After this long without a byte it is over.
const SILENT: Duration = Duration::from_secs(20);

/// How long a closing private window waits until its parts are deleted, and how often it looks.
const GONE_LIMIT: Duration = Duration::from_millis(2500);
const GONE_LOOK: Duration = Duration::from_millis(20);

/// A smaller file is here before more connections could help.
const WORTH_IT: i64 = 8 << 20;

pub(super) struct Active {
    view: ViewId,
    /// The private window that it began in. It must not outlive that.
    private: Option<HostWindow>,
    pub operation: ICoreWebView2DownloadOperation,
    url: String,
    path: String,
    /// False once another download object has taken over.
    pub current: Rc<Cell<bool>>,
    received: i64,
    reported: Instant,
    /// When bytes came last.
    moved: Instant,
    /// It cannot go on by itself.
    failed: bool,
    /// How often WebView2 has stopped with it.
    breaks: u32,
    /// The host of the page it began on, or nothing.
    pub page: String,
    /// dash's own downloader, which tries to take over or has done so.
    pub fast: Option<Fast>,
    /// The last thing it was told is to go on. WebView2 can say "paused" for a moment longer.
    resumed: bool,
    /// The engine may hold it until the user has answered in its own list.
    held: bool,
    /// The user wants another file replaced.
    pub replaces: bool,
}

impl Active {
    /// Whether it would be lost if this view closed.
    pub fn needs(&self, view: ViewId) -> bool {
        self.view == view && !self.failed && !self.is_taken()
    }

    /// Whether the engine's list may come up for it over this view.
    pub fn is_held(&self, view: ViewId) -> bool {
        self.held && self.view == view && !self.is_taken()
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    fn is_taken(&self) -> bool {
        self.fast.as_ref().is_some_and(Fast::is_taken)
    }
}

impl Shared {
    pub(super) fn download_starting(
        self: &Rc<Self>,
        view: ViewId,
        args: &ICoreWebView2DownloadStartingEventArgs,
        writer: u32,
    ) -> Result<()> {
        if self.is_ending(view) {
            // Its window is closing.
            // SAFETY: A plain setter on live event arguments.
            return unsafe { args.SetCancel(true) };
        }
        // SAFETY: Live event arguments and valid out pointers.
        let (operation, reason) = unsafe {
            let operation = args.DownloadOperation()?;
            let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
            operation.InterruptReason(&mut reason)?;
            (operation, reason)
        };
        // SAFETY: `read_string` passes a valid out pointer.
        let url = read_string(|out| unsafe { operation.Uri(out) })?;
        let continues = (reason != COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NONE)
            .then(|| self.interrupted(view, &url))
            .flatten();
        if let Some((_, path)) = &continues {
            // Otherwise the rest would go to a file with another name.
            // SAFETY: Live event arguments. The string outlives the call.
            unsafe { args.SetResultFilePath(&HSTRING::from(path)) }?;
        }
        if continues.is_none() && self.inner.borrow().preferences.sort {
            // SAFETY: `read_string` passes a valid out pointer.
            let path = read_string(|out| unsafe { args.ResultFilePath(out) })?;
            // Not away from where the user wants it.
            if !self.was_chosen(&path) && self.sort(view, args, &path, writer)? {
                return Ok(());
            }
        }
        self.begins(view, args, writer, (operation, url), continues)
    }

    /// Whether this view is in a private window that is closing.
    pub(super) fn is_ending(&self, view: ViewId) -> bool {
        let inner = self.inner.borrow();
        let host = inner.private_host(view);
        host.is_some_and(|host| inner.ending.contains(&host))
    }

    /// Nothing that a private window has begun may go on without it. The engine keeps a
    /// download running after its page has closed, and then nobody can reach it any more.
    pub(super) fn end_downloads(self: &Rc<Self>, host: HostWindow) {
        let (downloads, films) = {
            let mut inner = self.inner.borrow_mut();
            inner.ending.insert(host);
            let downloads = inner
                .downloads
                .extract_if(|_, active| active.private == Some(host));
            let downloads: Vec<_> = downloads.collect();
            (downloads, inner.films_of(host))
        };
        self.drop_sorting(host);
        self.drop_saving(host);
        let mut files = Vec::new();
        for (_, active) in downloads {
            active.current.set(false);
            if let Some(fast) = &active.fast {
                fast.wish(Wish::Drop);
                files.extend(fast.files());
            }
            // One that dash took over has ended before.
            let done = matches!(read(&active.operation), Ok((DownloadState::Done, ..)));
            if active.is_taken() || done {
                continue;
            }
            // SAFETY: A live object on its own thread.
            match unsafe { active.operation.Cancel() } {
                Ok(()) => files.push(active.path.into()),
                Err(error) => tracing::warn!(%error, "a private download did not end"),
            }
        }
        for (id, place) in films {
            self.command_film(id, DownloadCommand::Cancel);
            files.extend(place);
        }
        let events = self.events.clone();
        let wait = move || {
            let end = Instant::now() + GONE_LIMIT;
            while Instant::now() < end && files.iter().any(|file| file.exists()) {
                std::thread::sleep(GONE_LOOK);
            }
            let left = files.iter().filter(|file| file.exists()).count();
            if left > 0 {
                tracing::warn!(left, "a part of a private download is still there");
            }
            let _ = events.unbounded_send(EngineEvent::DownloadsEnded(host));
        };
        let thread = std::thread::Builder::new().name("end of downloads".into());
        if let Err(error) = thread.spawn(wait) {
            tracing::error!(%error, "nobody waits for the end of private downloads");
            self.send(EngineEvent::DownloadsEnded(host));
        }
    }

    /// Its place is known.
    pub(super) fn download_begins(
        self: &Rc<Self>,
        view: ViewId,
        args: &ICoreWebView2DownloadStartingEventArgs,
        writer: u32,
    ) -> Result<()> {
        // SAFETY: Live event arguments.
        let operation = unsafe { args.DownloadOperation() }?;
        // SAFETY: `read_string` passes a valid out pointer.
        let url = read_string(|out| unsafe { operation.Uri(out) })?;
        self.begins(view, args, writer, (operation, url), None)
    }

    fn begins(
        self: &Rc<Self>,
        view: ViewId,
        args: &ICoreWebView2DownloadStartingEventArgs,
        writer: u32,
        (operation, url): (ICoreWebView2DownloadOperation, String),
        continues: Option<(DownloadId, String)>,
    ) -> Result<()> {
        // SAFETY: `read_string` passes a valid out pointer.
        let path = read_string(|out| unsafe { args.ResultFilePath(out) })?;
        let reveal = std::mem::take(&mut self.inner.borrow_mut().reveal_next);
        // Only hides WebView2's own list. Its checks run either way, but what they
        // ask about can only be answered in that list.
        // A program that the user saves with "Save as" stays in that list as well, but the list
        // opens only if the user wants to answer.
        let chosen = self.inner.borrow_mut().chosen.remove(&path.to_lowercase());
        let is_quiet = is_document(&path) || chosen.is_some() && saving::is_shown(&path);
        // SAFETY: A plain setter on live event arguments.
        unsafe { args.SetHandled(is_quiet && !reveal) }?;
        if reveal {
            self.inner.borrow().list_asked.set(true);
        }

        let current = Rc::new(Cell::new(true));
        // The rest of a file that WebView2 had begun before.
        let is_continued = continues.is_some();
        let new = Active {
            view,
            private: self.inner.borrow().private_host(view),
            operation: operation.clone(),
            url: url.clone(),
            path: path.clone(),
            current: current.clone(),
            received: 0,
            reported: Instant::now(),
            moved: Instant::now(),
            failed: false,
            breaks: u32::from(is_continued),
            page: self.page_host(view),
            fast: None,
            resumed: false,
            held: !is_quiet && chosen.is_none(),
            replaces: chosen == Some(true),
        };
        let id = {
            let mut inner = self.inner.borrow_mut();
            let id = continues.map(|(id, _)| id).unwrap_or_else(|| {
                inner.next_number += 1;
                DownloadId(inner.next_number)
            });
            if let Some(old) = inner.downloads.insert(id, new) {
                old.current.set(false);
            } else {
                drop(inner);
                self.send(EngineEvent::DownloadStarted {
                    id,
                    view,
                    url,
                    path,
                    writer,
                });
            }
            id
        };
        watch(Rc::downgrade(self), id, &operation, current)
    }

    /// The unfinished download that a reconnection belongs to.
    fn interrupted(&self, view: ViewId, url: &str) -> Option<(DownloadId, String)> {
        let inner = self.inner.borrow();
        let same = inner
            .downloads
            .iter()
            .filter(|(_, active)| active.needs(view) && active.url == url);
        same.max_by_key(|(id, _)| id.0)
            .map(|(&id, active)| (id, active.path.clone()))
    }

    pub(super) fn command_download(&self, id: DownloadId, command: DownloadCommand) {
        if self.command_film(id, command) || self.command_fast(id, command) {
            return;
        }
        let operation = match self.inner.borrow_mut().downloads.get_mut(&id) {
            Some(active) => {
                active.failed &= command != DownloadCommand::Resume;
                active.resumed = command == DownloadCommand::Resume;
                active.moved = Instant::now();
                active.operation.clone()
            }
            None => return,
        };
        // SAFETY: A live object on its own thread.
        let result = unsafe {
            match command {
                DownloadCommand::Pause => operation.Pause(),
                DownloadCommand::Resume => operation.Resume(),
                DownloadCommand::Cancel => operation.Cancel(),
            }
        };
        if let Err(error) = result {
            tracing::warn!(?command, %error, "a download did not obey");
            // Nothing changed, so no event will say how it is.
            self.report_download(id, true);
        }
    }

    /// Returns whether dash's own downloader was meant.
    fn command_fast(&self, id: DownloadId, command: DownloadCommand) -> bool {
        let taken = match self.inner.borrow().downloads.get(&id) {
            Some(active) => active.is_taken(),
            None => return false,
        };
        if !taken {
            // The try is not worth more than what the user wants now.
            if command != DownloadCommand::Resume {
                self.give_up(id, None);
            }
            return false;
        }
        if command != DownloadCommand::Cancel {
            let inner = self.inner.borrow();
            if let Some(fast) = inner.downloads.get(&id).and_then(|it| it.fast.as_ref()) {
                fast.wish(match command {
                    DownloadCommand::Pause => Wish::Pause,
                    _ => Wish::Run,
                });
            }
            return true;
        }
        let active = self.inner.borrow_mut().downloads.remove(&id);
        if let Some(active) = active
            && let Some(fast) = &active.fast
        {
            fast.wish(Wish::Drop);
            self.send(EngineEvent::DownloadChanged {
                id,
                state: DownloadState::Cancelled,
                received: active.received,
                total: None,
            });
        }
        true
    }

    /// Large enough, and nothing that WebView2 should look after. Returns the address, the
    /// name of the file and its size.
    pub(super) fn can_hurry(&self, id: DownloadId) -> Option<(String, String, u64)> {
        let inner = self.inner.borrow();
        let active = inner.downloads.get(&id).filter(|it| it.fast.is_none())?;
        let web = active.url.starts_with("https://") || active.url.starts_with("http://");
        if !web || !is_document(&active.path) {
            return None;
        }
        let (state, received, total) = read(&active.operation).ok()?;
        let total = total.filter(|total| total - received >= WORTH_IT)?;
        let runs = state == DownloadState::Running;
        let runs = runs || (state == DownloadState::Paused && active.resumed);
        runs.then(|| (active.url.clone(), active.path.clone(), total as u64))
    }

    pub(super) fn report_fast(&self, id: DownloadId, stage: Stage, status: Option<speed::Status>) {
        let failed = |why, can_resume| DownloadState::Failed { why, can_resume };
        let mut name = None;
        let state = match stage {
            Stage::Running => DownloadState::Running,
            Stage::Paused => DownloadState::Paused,
            Stage::Done(path) => {
                name = Some(path.to_string_lossy().into_owned());
                DownloadState::Done
            }
            Stage::Unsafe => failed(DownloadFailure::Unsafe, false),
            Stage::Failed(trouble) => {
                tracing::warn!(?trouble, "a fast download stopped");
                failed(trouble_name(&trouble), trouble.can_resume())
            }
        };
        let over = !matches!(
            state,
            DownloadState::Running
                | DownloadState::Paused
                | DownloadState::Failed {
                    can_resume: true,
                    ..
                }
        );
        let (received, total) = {
            let mut inner = self.inner.borrow_mut();
            let Some(active) = inner.downloads.get_mut(&id) else {
                return;
            };
            let total = active.fast.as_ref().map(|it| it.size() as i64);
            if let Some(status) = &status {
                active.received = status.received as i64;
            }
            if state == DownloadState::Done {
                active.received = total.unwrap_or(active.received);
            }
            let now = (active.received, total);
            if over {
                inner.downloads.remove(&id);
            }
            now
        };
        if let Some(name) = name {
            self.send(EngineEvent::DownloadNamed(id, name));
        }
        if let Some(status) = status {
            self.send(EngineEvent::DownloadFaster(id, status));
        }
        self.send(EngineEvent::DownloadChanged {
            id,
            state,
            received,
            total,
        });
    }

    pub(super) fn page_host(&self, view: ViewId) -> String {
        let core = match self.inner.borrow().views.get(&view) {
            Some(super::View::Ready(view)) => view.core.clone(),
            _ => return String::new(),
        };
        // SAFETY: `read_string` passes a valid out pointer.
        let url = read_string(|out| unsafe { core.Source(out) }).unwrap_or_default();
        authority(&url).to_owned()
    }

    pub(super) fn report_download(&self, id: DownloadId, always: bool) {
        let operation = match self.inner.borrow().downloads.get(&id) {
            Some(active) if active.is_taken() => return,
            Some(active) if always || active.reported.elapsed() >= PROGRESS => {
                active.operation.clone()
            }
            _ => return,
        };
        let (mut state, received, total) = match read(&operation) {
            Ok(now) => now,
            Err(error) => {
                tracing::warn!(%error, "a download could not be read");
                return;
            }
        };
        let number = reason(&operation);
        // It says that it can go on. But then it fetches everything again, under another name,
        // and waits forever for the right one (seen with WebView2 159, `bench downloads`).
        let mut hangs = matches!(
            state,
            DownloadState::Failed {
                why: DownloadFailure::File,
                can_resume: true
            }
        );
        // After a few tries with a server that sends less than it promised, it says that it
        // runs, and also why it does not. Nothing comes any more (`bench attacks`).
        let silent = self.inner.borrow().downloads.get(&id).is_some_and(|it| {
            it.fast.is_none() && it.received == received && it.moved.elapsed() > SILENT
        });
        hangs |= silent && state == DownloadState::Running && (1..=24).contains(&number);
        if hangs {
            state = DownloadState::Failed {
                why: failure(COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON(number)),
                can_resume: false,
            };
        }
        {
            let mut inner = self.inner.borrow_mut();
            let Some(active) = inner.downloads.get_mut(&id) else {
                return;
            };
            if !always && !hangs && active.received == received {
                return;
            }
            if active.received != received {
                active.moved = Instant::now();
            }
            active.received = received;
            active.reported = Instant::now();
            if let DownloadState::Failed { why, can_resume } = state
                && !active.failed
            {
                active.breaks += 1;
                // Nothing about the file or the site. The number is that of WebView2.
                let breaks = active.breaks;
                tracing::warn!(
                    ?why,
                    number,
                    can_resume,
                    breaks,
                    "a download was interrupted"
                );
            }
            if state == DownloadState::Done && active.breaks > 0 {
                let checked = Checked {
                    id,
                    path: active.path.clone().into(),
                    received,
                    total,
                };
                active.current.set(false);
                inner.downloads.remove(&id);
                return checked.send(self.events.clone());
            }
            match state {
                DownloadState::Running | DownloadState::Paused => {}
                DownloadState::Failed {
                    can_resume: true, ..
                } => active.failed = true,
                _ => {
                    active.current.set(false);
                    inner.downloads.remove(&id);
                }
            }
        }
        if hangs {
            // Nobody listens to it any more. This deletes what it has written.
            // SAFETY: A live object on its own thread.
            if let Err(error) = unsafe { operation.Cancel() } {
                tracing::warn!(%error, "an interrupted download could not be cancelled");
            }
        }
        self.send(EngineEvent::DownloadChanged {
            id,
            state,
            received,
            total,
        });
    }

    /// The last report before a pause in the data may have been held back.
    pub(super) fn report_downloads(&self) {
        let ids: Vec<_> = self.inner.borrow().downloads.keys().copied().collect();
        for id in ids {
            self.report_download(id, false);
        }
    }

    pub(super) fn has_downloads(&self, view: ViewId) -> bool {
        let inner = self.inner.borrow();
        let mut downloads = inner.downloads.values();
        downloads.any(|active| active.needs(view))
    }

    /// The view closes, so what is left of it cannot be resumed.
    pub(super) fn forget_downloads(&self, view: ViewId) {
        let left: Vec<_> = {
            let mut inner = self.inner.borrow_mut();
            let left = inner
                .downloads
                .extract_if(|_, active| active.view == view && !active.is_taken());
            left.collect()
        };
        for (_, active) in left {
            active.current.set(false);
        }
    }

    /// Deletes WebView2's own copy of the history, which dash does not use.
    pub(super) fn clear_data(self: &Rc<Self>, data: Data, host: Option<HostWindow>) -> Result<()> {
        let core = self.normal_view();
        // Without a page there is no way to reach the profile.
        let Some(core) = core else {
            self.inner.borrow_mut().clear_later.push(data);
            if let Some(host) = host {
                self.open_hidden(host);
            }
            return Ok(());
        };
        let kinds = match data {
            Data::History => COREWEBVIEW2_BROWSING_DATA_KINDS_BROWSING_HISTORY,
            Data::Downloads => COREWEBVIEW2_BROWSING_DATA_KINDS_DOWNLOAD_HISTORY,
            Data::Cache => COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE,
            Data::Sites => COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_SITE,
            Data::Forms => COREWEBVIEW2_BROWSING_DATA_KINDS(
                COREWEBVIEW2_BROWSING_DATA_KINDS_PASSWORD_AUTOSAVE.0
                    | COREWEBVIEW2_BROWSING_DATA_KINDS_GENERAL_AUTOFILL.0,
            ),
        };
        self.inner.borrow_mut().clearing.push(data);
        let shared = Rc::downgrade(self);
        let done = ClearBrowsingDataCompletedHandler::create(Box::new(move |result| {
            if let Err(error) = &result {
                tracing::error!(%error, "the engine did not delete its data");
            }
            if let Some(shared) = shared.upgrade() {
                shared.cleared(data, result.is_ok());
            }
            Ok(())
        }));
        // SAFETY: Live objects on their own thread. The handler is reference counted.
        unsafe {
            let profile = core.cast::<ICoreWebView2_13>()?.Profile()?;
            let profile = profile.cast::<ICoreWebView2Profile2>()?;
            profile.ClearBrowsingData(kinds, &done)
        }
    }

    pub(super) fn cleared(&self, data: Data, ok: bool) {
        {
            let mut inner = self.inner.borrow_mut();
            let at = inner.clearing.iter().position(|&it| it == data);
            if let Some(at) = at {
                inner.clearing.remove(at);
            }
        }
        self.send(EngineEvent::DataCleared(data, ok));
    }
}

fn watch(
    shared: Weak<Shared>,
    id: DownloadId,
    operation: &ICoreWebView2DownloadOperation,
    current: Rc<Cell<bool>>,
) -> Result<()> {
    let report = |always| {
        let (shared, current) = (shared.clone(), current.clone());
        move || {
            if let Some(shared) = shared.upgrade()
                && current.get()
            {
                shared.report_download(id, always);
            }
            Ok(())
        }
    };
    let (changed, progress) = (report(true), report(false));
    let changed = StateChangedEventHandler::create(Box::new(move |_, _| changed()));
    let progress = BytesReceivedChangedEventHandler::create(Box::new(move |_, _| progress()));
    let mut token = 0;
    // SAFETY: The handlers are reference counted, hold only a weak link and run on
    // this thread. `token` is a valid out pointer.
    unsafe {
        operation.add_StateChanged(&changed, &mut token)?;
        operation.add_BytesReceivedChanged(&progress, &mut token)
    }
}

fn read(operation: &ICoreWebView2DownloadOperation) -> Result<(DownloadState, i64, Option<i64>)> {
    let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
    let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
    let (mut received, mut total) = (0, 0);
    // SAFETY: All are valid out pointers.
    unsafe {
        operation.State(&mut state)?;
        operation.InterruptReason(&mut reason)?;
        operation.BytesReceived(&mut received)?;
        operation.TotalBytesToReceive(&mut total)?;
    }
    // SAFETY: `read_bool` passes a valid out pointer.
    let can_resume = read_bool(|out: *mut BOOL| unsafe { operation.CanResume(out) })?;
    let state = match (state, reason) {
        (COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED, _) => DownloadState::Done,
        (COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS, _) => DownloadState::Running,
        (_, COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED) => DownloadState::Paused,
        (_, COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED) => DownloadState::Cancelled,
        (_, reason) => DownloadState::Failed {
            why: failure(reason),
            can_resume,
        },
    };
    Ok((state, received, (total > 0).then_some(total)))
}

fn reason(operation: &ICoreWebView2DownloadOperation) -> i32 {
    let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
    // SAFETY: A live object on its own thread, and a valid out pointer.
    let read = unsafe { operation.InterruptReason(&mut reason) };
    read.map_or(-1, |()| reason.0)
}

/// A download that went on after a break. WebView2 calls it complete, but dash looks itself
/// before it says so.
struct Checked {
    id: DownloadId,
    path: std::path::PathBuf,
    received: i64,
    total: Option<i64>,
}

impl Checked {
    fn send(self, events: futures::channel::mpsc::UnboundedSender<EngineEvent>) {
        std::thread::spawn(move || {
            let long = std::fs::metadata(&self.path).map(|it| it.len() as i64);
            let whole = is_whole(long.ok(), self.received, self.total);
            tracing::info!(whole, "a download that had been interrupted has ended");
            let _ = events.unbounded_send(EngineEvent::DownloadChanged {
                id: self.id,
                state: match whole {
                    true => DownloadState::Done,
                    false => DownloadState::Failed {
                        why: DownloadFailure::File,
                        can_resume: false,
                    },
                },
                received: self.received,
                total: self.total,
            });
        });
    }
}

fn is_whole(long: Option<i64>, received: i64, total: Option<i64>) -> bool {
    long == Some(received) && total.is_none_or(|total| total == received)
}

pub(super) fn trouble_name(trouble: &speed::Trouble) -> DownloadFailure {
    match trouble {
        speed::Trouble::Network => DownloadFailure::Network,
        speed::Trouble::Certificate => DownloadFailure::Certificate,
        speed::Trouble::Refused(_) => DownloadFailure::Expired,
        speed::Trouble::Changed => DownloadFailure::Changed,
        speed::Trouble::Busy(_) => DownloadFailure::Busy,
        speed::Trouble::NotOurs => DownloadFailure::Server,
        speed::Trouble::DiskFull => DownloadFailure::DiskFull,
        speed::Trouble::File => DownloadFailure::File,
    }
}

fn failure(reason: COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON) -> DownloadFailure {
    match reason {
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NO_SPACE => DownloadFailure::DiskFull,
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_MALICIOUS
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_BLOCKED_BY_POLICY
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_SECURITY_CHECK_FAILED => {
            DownloadFailure::Unsafe
        }
        // The numbers are grouped: files from 1, networks from 12, servers from 17.
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON(1..=11) => DownloadFailure::File,
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON(12..=16) => DownloadFailure::Network,
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON(17..=25) => DownloadFailure::Server,
        _ => DownloadFailure::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::is_whole;

    #[test]
    fn a_file_with_a_gap_is_not_complete() {
        assert!(is_whole(Some(10), 10, Some(10)));
        assert!(is_whole(Some(10), 10, None));
        for (long, received, total) in [
            (None, 10, Some(10)),
            (Some(9), 10, Some(10)),
            (Some(11), 10, None),
            (Some(9), 9, Some(10)),
        ] {
            assert!(!is_whole(long, received, total));
        }
    }
}
