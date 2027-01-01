//! The list of downloads and the queue, as plain logic without interface or clock.

use std::{path::Path, time::Duration};

use storage::{Ended, Fetch, Found, Seen};

use crate::checksum::{Check, Outcome};

use engine::speed::Status;
use engine::{DownloadCommand, DownloadFailure, DownloadId, DownloadState, ViewId, is_document};
use tabs::TabId;

/// How many run at once, unless the user chooses something else.
pub const NORMAL_LIMIT: usize = 3;
const LIMITS: [usize; 5] = [1, 2, 3, 5, 10];

/// A complete file that is not released by then is held by a safety check.
const HELD_AFTER: Duration = Duration::from_secs(2);
/// A virus scanner, or whatever had the file, is done with it by then.
const AGAIN_AFTER: Duration = Duration::from_secs(1);
const TRIES: u8 = 3;
/// A repeated download that has not begun by then never will.
const START_LIMIT: Duration = Duration::from_secs(60);
/// The page has loaded, and it was not a file.
const NO_FILE_AFTER: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// In the queue.
    Waiting,
    Running,
    Paused,
    /// Requested again, and not begun yet.
    Starting,
    Done,
    Failed(DownloadFailure),
    Cancelled,
    /// dash ended first.
    Lost(Left),
}

/// What is left on the disk of a download that ended with dash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    /// Nothing, or a part whose name says so.
    Clear,
    /// A file that may be the part of it, or not.
    Unsure,
    /// The drive or folder is not there.
    Unreachable,
}

impl Phase {
    pub fn is_unfinished(self) -> bool {
        matches!(
            self,
            Self::Waiting | Self::Running | Self::Paused | Self::Starting
        )
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Starting => "starting",
            Self::Done => "done",
            Self::Failed(_) => "failed",
            Self::Cancelled => "cancelled",
            Self::Lost(Left::Clear) => "lost",
            Self::Lost(Left::Unsure) => "lost-unsure",
            Self::Lost(Left::Unreachable) => "lost-unreachable",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: i64,
    engine: Option<DownloadId>,
    /// The page it came from.
    pub tab: Option<TabId>,
    /// A hidden page that only starts it again, and when that began to load.
    helper: Option<(ViewId, Duration, bool)>,
    pub url: String,
    pub path: String,
    pub phase: Phase,
    pub received: i64,
    pub total: Option<i64>,
    pub added: i64,
    pub can_resume: bool,
    /// How often dash went on by itself after a trouble with the file, and since when it
    /// waits to do so.
    tries: u8,
    again: Option<Duration>,
    /// Bytes for each second, and what it was measured from.
    rate: f64,
    sample: Option<(Duration, i64)>,
    /// Since when all of it is here.
    complete: Option<Duration>,
    pub held: bool,
    /// The user wants to open a program and was not asked yet.
    pub asks: bool,
    /// The file is no longer where it was saved.
    pub missing: bool,
    /// The process that writes the file, and what dash last saw of it.
    writer: u32,
    seen: Option<Seen>,
    looking: bool,
    /// Where the part is that dash itself fetches.
    pub fetch: Option<Fetch>,
    /// The page from which the user wanted it. Not written down.
    pub page: String,
    /// How that goes on.
    pub fast: Option<Status>,
    /// The site has another version than the part, and the user has not said what to do.
    pub other: bool,
    /// The row shows everything about it.
    pub open: bool,
    /// It waits for the end of a game.
    for_game: bool,
    /// Its link had run out, and the user looks for a new one on its page.
    pub looks_for_link: bool,
    /// dash has looked whether the user has this file already, and where that is.
    compared: bool,
    pub twin: Option<String>,
    /// Its checksum.
    pub check: Option<Check>,
}

/// A file to look at while it is written.
pub struct Look {
    pub id: i64,
    pub path: String,
    pub total: i64,
    pub writer: u32,
    pub before: Option<Seen>,
}

/// What may be left of a download that will not go on.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub id: i64,
    pub path: String,
    pub ended: Ended,
}

pub type Commands = Vec<(DownloadId, DownloadCommand)>;

pub struct Downloads {
    /// The oldest first.
    list: Vec<Item>,
    limit: usize,
    /// The queue waits, for example for the end of a game.
    held: bool,
    next_helper: u64,
    /// Hidden pages that should open now, and where.
    opens: Vec<(ViewId, String)>,
    /// To be given another name.
    pieces: Vec<Piece>,
    now: Duration,
}

/// What retrying a download needs.
#[derive(Debug, PartialEq)]
pub enum Retry {
    Resume(Commands),
    /// Open this address in a hidden page.
    Open(ViewId, String),
}

impl Downloads {
    /// Hidden pages are numbered from `HELPERS + first_helper` on.
    pub fn new(saved: Vec<storage::Download>, limit: Option<&str>, first_helper: u64) -> Self {
        let item = |saved: storage::Download| {
            let phase = match saved.state {
                storage::DownloadState::Done => Phase::Done,
                storage::DownloadState::Cancelled => Phase::Cancelled,
                storage::DownloadState::Failed => Phase::Failed(DownloadFailure::Other),
                storage::DownloadState::Lost
                | storage::DownloadState::Unfinished
                | storage::DownloadState::Paused
                | storage::DownloadState::Waiting => Phase::Lost(Left::Clear),
                storage::DownloadState::LostUnsure => Phase::Lost(Left::Unsure),
                storage::DownloadState::LostUnreachable => Phase::Lost(Left::Unreachable),
            };
            Item {
                received: saved.received,
                total: saved.total,
                compared: true,
                ..Item::new(saved.id, saved.url, saved.path, phase, saved.added)
            }
        };
        let limit = limit.and_then(|limit| limit.parse().ok());
        Self {
            list: saved.into_iter().rev().map(item).collect(),
            limit: limit
                .filter(|limit| LIMITS.contains(limit))
                .unwrap_or(NORMAL_LIMIT),
            held: false,
            next_helper: first_helper,
            opens: Vec::new(),
            pieces: Vec::new(),
            now: Duration::ZERO,
        }
    }

    /// The newest first.
    pub fn list(&self) -> impl DoubleEndedIterator<Item = &Item> {
        self.list.iter().rev()
    }

    pub fn list_mut(&mut self) -> impl Iterator<Item = &mut Item> {
        self.list.iter_mut()
    }

    pub fn get(&self, id: i64) -> Option<&Item> {
        self.list.iter().find(|item| item.id == id)
    }

    pub fn get_mut(&mut self, id: i64) -> Option<&mut Item> {
        self.list.iter_mut().find(|item| item.id == id)
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    /// How much of everything that is being fetched is here, as far as that is known.
    pub fn part(&self) -> Option<f32> {
        let known = self.list.iter();
        let known = known.filter(|item| matches!(item.phase, Phase::Running | Phase::Paused));
        let known =
            known.filter_map(|item| Some((item.received, item.total.filter(|&it| it > 0)?)));
        let (here, all) = known.fold((0, 0), |sum, it| (sum.0 + it.0, sum.1 + it.1));
        (all > 0).then(|| (here as f32 / all as f32).clamp(0., 1.))
    }

    /// What the small bar in the toolbar shows, in steps that can be seen.
    pub fn seen(&self) -> (usize, Option<u32>) {
        let steps = |part: f32| (part * 100.) as u32;
        (self.unfinished(), self.part().map(steps))
    }

    pub fn unfinished(&self) -> usize {
        let list = self.list.iter();
        list.filter(|item| item.phase.is_unfinished()).count()
    }

    /// The names of those that must begin again from nothing if dash ends now.
    pub fn if_dash_ends(&self) -> Vec<String> {
        let lost = |item: &&Item| item.phase.is_unfinished() && !item.goes_on_later();
        let list = self.list.iter().filter(lost);
        list.map(Item::short_name).collect()
    }

    /// The names of those that stop now if dash ends, and go on at the next start.
    pub fn that_go_on(&self) -> Vec<String> {
        let runs = |item: &&Item| {
            matches!(item.phase, Phase::Running | Phase::Starting) && item.goes_on_later()
        };
        self.list
            .iter()
            .filter(runs)
            .map(Item::short_name)
            .collect()
    }

    /// Puts what the last dash had not finished back into the queue, in its old order.
    pub fn go_on(&mut self, unfinished: &[i64]) {
        for item in &mut self.list {
            if unfinished.contains(&item.id) && item.phase == Phase::Lost(Left::Clear) {
                item.phase = Phase::Waiting;
            }
        }
    }

    /// The number of the download that will run next.
    pub fn next_in_queue(&self) -> Option<i64> {
        let mut list = self.list.iter();
        list.find(|item| item.phase == Phase::Waiting)
            .map(|item| item.id)
    }

    // The queue

    fn has_room(&self) -> bool {
        self.has_room_for(None)
    }

    /// Without counting this one.
    fn has_room_for(&self, id: Option<i64>) -> bool {
        // A held file is complete, so it takes no bandwidth.
        let running = |item: &&Item| match item.phase {
            Phase::Running => !item.held,
            Phase::Starting => Some(item.id) != id,
            _ => false,
        };
        self.list.iter().filter(running).count() < self.limit
    }

    /// Puts an address into the queue. Its file gets this name until the site has said one.
    pub fn add(&mut self, url: String, name: String, now: i64) -> i64 {
        let id = self.next_id();
        self.list
            .push(Item::new(id, url, name, Phase::Waiting, now));
        id
    }

    fn next_id(&self) -> i64 {
        self.list.iter().map(|item| item.id).max().unwrap_or(0) + 1
    }

    /// Call it after everything that lets the queue go on.
    pub fn take_opens(&mut self) -> Vec<(ViewId, String)> {
        std::mem::take(&mut self.opens)
    }

    /// Lets the longest waiting downloads run while there is room.
    pub fn fill(&mut self) -> Commands {
        let mut commands = Vec::new();
        while !self.held && self.has_room() {
            let mut list = self.list.iter_mut();
            let Some(next) = list.find(|item| item.phase == Phase::Waiting) else {
                break;
            };
            if next.engine.is_none() {
                // Nobody has asked the site for it yet.
                let helper = ViewId(HELPERS + self.next_helper);
                self.next_helper += 1;
                next.phase = Phase::Starting;
                next.helper = Some((helper, self.now, false));
                self.opens.push((helper, next.url.clone()));
                continue;
            }
            next.phase = Phase::Running;
            commands.extend(next.command(DownloadCommand::Resume));
        }
        commands
    }

    /// Starts nothing from the queue while it is held. What runs, runs on.
    pub fn hold(&mut self, held: bool) -> Commands {
        self.held = held;
        self.fill()
    }

    /// What dash itself fetches pauses during a game, and goes on after it.
    pub fn pause_for_game(&mut self, playing: bool) -> Commands {
        let mut commands = Vec::new();
        for item in &mut self.list {
            if playing && item.phase == Phase::Running && item.fast.is_some() {
                item.for_game = true;
                item.phase = Phase::Paused;
                commands.extend(item.command(DownloadCommand::Pause));
            } else if !playing && std::mem::take(&mut item.for_game) && item.phase == Phase::Paused
            {
                item.phase = Phase::Waiting;
                item.sample = None;
            }
        }
        commands.extend(self.fill());
        commands
    }

    /// The engine's numbers of what dash itself fetches now.
    pub fn fast_ones(&self) -> Vec<DownloadId> {
        let runs = |item: &&Item| item.phase == Phase::Running && item.fast.is_some();
        self.list
            .iter()
            .filter(runs)
            .filter_map(|item| item.engine)
            .collect()
    }

    pub fn next_limit(&mut self) -> Commands {
        let at = LIMITS.iter().position(|&limit| limit == self.limit);
        self.limit = LIMITS[at.map_or(0, |at| (at + 1) % LIMITS.len())];
        self.fill()
    }

    // What the engine reports

    /// Returns the number of the row, and what the engine should do.
    pub fn started(
        &mut self,
        engine: DownloadId,
        view: ViewId,
        url: String,
        (path, writer): (String, u32),
        now: i64,
    ) -> (i64, Commands) {
        let retried = |item: &Item| item.helper.is_some_and(|(helper, ..)| helper == view);
        let name = whole_name(&path);
        // The same file under a new link. The engine still checks that it is.
        let found = |item: &Item| item.looks_for_link && whole_name(&item.path) == name;
        let mut list = self.list.iter();
        let at = list
            .position(retried)
            .or_else(|| self.list.iter().position(found));
        let id = match at {
            Some(at) => self.list[at].id,
            None => self.next_id(),
        };
        let phase = if self.has_room_for(Some(id)) {
            Phase::Running
        } else {
            Phase::Waiting
        };
        let new = Item {
            engine: Some(engine),
            tab: (!is_helper(view)).then_some(TabId(view.0)),
            writer,
            ..Item::new(id, url, path, phase, now)
        };
        let commands = match phase {
            Phase::Waiting => vec![(engine, DownloadCommand::Pause)],
            _ => Vec::new(),
        };
        match at {
            Some(at) => {
                // It goes on from its part, if the site still has the same file.
                let mut fetch = self.list[at].fetch.take();
                // Only now it is known where the film goes.
                if let Some(fetch) = fetch.as_mut().filter(|it| it.part.is_empty()) {
                    let part = engine::film_part(new.path.as_ref(), fetch.notes.as_ref());
                    fetch.part = part.to_string_lossy().into_owned();
                }
                let tries = self.list[at].tries;
                self.list[at] = Item {
                    fetch,
                    tries,
                    ..new
                };
            }
            None => self.list.push(new),
        }
        (id, commands)
    }

    /// Returns the number of the row if its phase changed, and what to do.
    pub fn changed(
        &mut self,
        engine: DownloadId,
        state: DownloadState,
        received: i64,
        total: Option<i64>,
        now: Duration,
    ) -> (Option<i64>, Commands) {
        let mut list = self.list.iter_mut();
        let Some(item) = list.find(|item| item.engine == Some(engine)) else {
            return (None, Vec::new());
        };
        let before = item.phase;
        item.progress(received, total, now);
        item.phase = match state {
            // Late news. The user has decided meanwhile.
            _ if before == Phase::Cancelled => before,
            // In the queue, only dash decides when it runs.
            DownloadState::Running | DownloadState::Paused if before == Phase::Waiting => before,
            // A program can also be controlled in the engine's own list.
            DownloadState::Running if before == Phase::Paused && is_document(&item.path) => before,
            DownloadState::Running => Phase::Running,
            // Its own downloader pauses only when it is told to. So this is from before.
            DownloadState::Paused if before == Phase::Running && item.fast.is_some() => before,
            DownloadState::Paused => Phase::Paused,
            DownloadState::Done => Phase::Done,
            DownloadState::Cancelled => Phase::Cancelled,
            // It goes on when its turn comes, and that may well work.
            DownloadState::Failed {
                why: DownloadFailure::File,
                can_resume: true,
            } if matches!(before, Phase::Waiting | Phase::Paused) => before,
            // WebView2 cannot go on with it. It is asked for again when its turn comes.
            DownloadState::Failed {
                why: DownloadFailure::File,
                can_resume: false,
            } if matches!(before, Phase::Waiting | Phase::Paused) => {
                item.engine = None;
                before
            }
            DownloadState::Failed {
                why: DownloadFailure::File,
                can_resume: false,
            } if before == Phase::Running && item.tries < TRIES => {
                item.engine = None;
                item.tries += 1;
                self.pieces.extend(item.piece(true));
                item.again = Some(now);
                before
            }
            // It is shown only if it does not pass.
            DownloadState::Failed {
                why: DownloadFailure::File,
                can_resume: true,
            } if before == Phase::Running && (item.again.is_some() || item.tries < TRIES) => {
                if item.again.is_none() {
                    item.tries += 1;
                    item.again = Some(now);
                }
                before
            }
            DownloadState::Failed { why, can_resume } => {
                item.can_resume = can_resume;
                Phase::Failed(why)
            }
        };
        if !item.phase.is_unfinished() {
            item.held = false;
            item.complete = None;
            if !item.can_resume {
                item.engine = None;
            }
        }
        let changed = (item.phase != before).then_some(item.id);
        (changed, self.fill())
    }

    // What dash itself fetches

    pub fn by_engine(&self, engine: DownloadId) -> Option<&Item> {
        self.list.iter().find(|item| item.engine == Some(engine))
    }

    /// The one that this hidden page starts again.
    pub fn by_helper(&mut self, view: ViewId) -> Option<&mut Item> {
        let mine = |item: &&mut Item| item.helper.is_some_and(|(helper, ..)| helper == view);
        self.list.iter_mut().find(mine)
    }

    fn by_engine_mut(&mut self, engine: DownloadId) -> Option<&mut Item> {
        let mut list = self.list.iter_mut();
        list.find(|item| item.engine == Some(engine))
    }

    /// Returns the number of the row if this is new.
    pub fn faster(&mut self, engine: DownloadId, status: Status) -> Option<i64> {
        let item = self.by_engine_mut(engine)?;
        let new = item.fast.is_none();
        // dash takes over only what runs. A pause before that was over already, and WebView2 told
        // of it late. One after that reaches dash's own downloader, which says so itself.
        if new && item.phase == Phase::Paused && !item.for_game && !item.other {
            item.phase = Phase::Running;
        }
        // From now on it does not depend on its page.
        item.fast = Some(status);
        new.then_some(item.id)
    }

    /// The engine goes on alone. `other` if the part is of another version of the file.
    pub fn not_faster(&mut self, engine: DownloadId, other: bool) -> Commands {
        let Some(item) = self.by_engine_mut(engine) else {
            return Vec::new();
        };
        item.fast = None;
        if !other {
            item.fetch = None;
            return Vec::new();
        }
        // Nothing is thrown away before the user has agreed.
        item.other = true;
        if item.phase == Phase::Running {
            item.phase = Phase::Paused;
        }
        let mut commands: Commands = item.command(DownloadCommand::Pause).into_iter().collect();
        commands.extend(self.fill());
        commands
    }

    pub fn named(&mut self, engine: DownloadId, path: String) {
        if let Some(item) = self.by_engine_mut(engine) {
            item.path = path;
        }
    }

    /// Downloads for which there is a finished one that seems to be the same file: their
    /// rows, where that is, and how large it was. Each only once.
    pub fn twins(&mut self) -> Vec<(i64, String, i64)> {
        let mut twins = Vec::new();
        for at in 0..self.list.len() {
            let item = &self.list[at];
            // The size is known when it runs.
            let Some(total) = item.total.filter(|_| !item.compared) else {
                continue;
            };
            let same = |other: &&Item| {
                let alike =
                    other.url == item.url || whole_name(&other.path) == whole_name(&item.path);
                let done = other.phase == Phase::Done && !other.missing;
                other.id != item.id && done && alike && other.total == Some(total)
            };
            if let Some(other) = self.list.iter().rev().find(same) {
                twins.push((item.id, other.path.clone(), total));
            }
            self.list[at].compared = true;
        }
        twins
    }

    // The files on the disk

    /// Which files to look at now. Without `all`, only those not looked at yet. `unsized_too`: also
    /// if the server did not say how large they will be.
    pub fn looks(&mut self, all: bool, unsized_too: bool) -> Vec<Look> {
        let look = |item: &mut Item| {
            let engines = item.engine.is_some() && item.fast.is_none();
            let ready = engines && item.phase.is_unfinished() && !item.looking;
            let total = item.total.or(unsized_too.then_some(i64::MAX));
            let total = total.filter(|&total| ready && item.received < total)?;
            item.looking = true;
            Some(Look {
                id: item.id,
                path: item.path.clone(),
                total,
                writer: item.writer,
                before: item.seen,
            })
        };
        let list = self.list.iter_mut();
        let wanted = list.filter(|item| all || item.seen.is_none());
        wanted.filter_map(look).collect()
    }

    /// Returns whether dash saw anything new.
    pub fn looked(&mut self, id: i64, path: &str, seen: Option<Seen>) -> bool {
        let Some(item) = self.get_mut(id).filter(|item| item.path == path) else {
            return false;
        };
        item.looking = false;
        let new = seen.is_some() && seen != item.seen && item.phase.is_unfinished();
        if new {
            item.seen = seen;
        }
        new
    }

    /// What became of a file whose download ended with dash. Returns whether the row is
    /// still about that.
    pub fn settled(&mut self, id: i64, path: &str, found: Found) -> bool {
        let Some(item) = self.get_mut(id) else {
            return false;
        };
        if item.phase != Phase::Lost(Left::Clear) || item.path != path || item.fetch.is_some() {
            return false;
        }
        match found {
            Found::Nothing => {}
            Found::Renamed(path) => item.path = path,
            Found::Unsure => item.phase = Phase::Lost(Left::Unsure),
            Found::Unreachable => item.phase = Phase::Lost(Left::Unreachable),
        }
        true
    }

    /// What to look at after a download that will not go on.
    pub fn leaves(&self, id: i64) -> Option<Piece> {
        let item = self.get(id)?;
        let Phase::Failed(why) = item.phase else {
            return None;
        };
        let piece = item.piece(why == DownloadFailure::File);
        piece.filter(|_| !item.can_resume && item.fast.is_none())
    }

    /// What a download has left whose end is missing, before it begins again in the same row.
    pub fn take_pieces(&mut self) -> Vec<Piece> {
        std::mem::take(&mut self.pieces)
    }

    /// The part has a name of its own now, so that nobody takes it for the whole file.
    pub fn named_as_part(&mut self, id: i64, path: &str, part: String) {
        if let Some(item) = self.get_mut(id)
            && matches!(item.phase, Phase::Failed(_))
            && item.path == path
        {
            item.path = part;
        }
    }

    /// Every page is gone, and the downloads with them. Returns their rows.
    pub fn engine_failed(&mut self) -> Vec<i64> {
        let mut lost = Vec::new();
        for item in &mut self.list {
            item.engine = None;
            item.can_resume = false;
            item.helper = None;
            if item.phase.is_unfinished() {
                item.phase = Phase::Failed(DownloadFailure::Other);
                lost.push(item.id);
            }
        }
        lost
    }

    /// A page closed, so what failed there cannot be resumed.
    pub fn tab_closed(&mut self, tab: TabId) {
        for item in &mut self.list {
            if item.tab == Some(tab) && matches!(item.phase, Phase::Failed(_)) {
                item.engine = None;
                item.can_resume = false;
            }
        }
    }

    /// Call every few seconds. Returns rows that failed to start again with their
    /// hidden pages, whether anything looks different, and what to do.
    pub fn tick(&mut self, now: Duration) -> (Vec<(i64, ViewId)>, bool, Commands) {
        self.now = now;
        let (mut given_up, mut changed) = (Vec::new(), false);
        let mut commands = Vec::new();
        for item in &mut self.list {
            if let Some(since) = item.again
                && now.saturating_sub(since) >= AGAIN_AFTER
            {
                item.again = None;
                if item.phase == Phase::Running {
                    let (number, tries) = (item.id, item.tries);
                    tracing::info!(
                        number,
                        tries,
                        "a download goes on by itself after a trouble with its file"
                    );
                    match item.engine {
                        Some(_) => commands.extend(item.command(DownloadCommand::Resume)),
                        // From the beginning, in the same row.
                        None => item.phase = Phase::Waiting,
                    }
                }
            }
            if item.phase == Phase::Running && !item.held {
                // The size of a film is a guess until the end.
                let complete =
                    !item.is_film() && item.total.is_some_and(|total| item.received >= total);
                if !complete {
                    item.complete = None;
                } else if now.saturating_sub(*item.complete.get_or_insert(now)) >= HELD_AFTER {
                    item.held = true;
                    changed = true;
                }
            }
            if let Some((helper, since, loaded)) = item.helper {
                let limit = if loaded { NO_FILE_AFTER } else { START_LIMIT };
                if now.saturating_sub(since) >= limit {
                    item.helper = None;
                    item.phase = Phase::Failed(DownloadFailure::Server);
                    given_up.push((item.id, helper));
                }
            }
        }
        commands.extend(self.fill());
        (given_up, changed, commands)
    }

    /// A hidden page has loaded something, and perhaps not a file.
    pub fn helper_loaded(&mut self, view: ViewId, now: Duration) {
        for item in &mut self.list {
            if let Some((helper, since, loaded)) = &mut item.helper
                && *helper == view
                && !*loaded
            {
                (*since, *loaded) = (now, true);
            }
        }
    }

    // What the user wants

    pub fn pause(&mut self, id: i64) -> Commands {
        let Some(item) = self.get_mut(id) else {
            return Vec::new();
        };
        if item.phase != Phase::Running {
            return Vec::new();
        }
        item.phase = Phase::Paused;
        let mut commands: Commands = item.command(DownloadCommand::Pause).into_iter().collect();
        commands.extend(self.fill());
        commands
    }

    /// Everything about it, or only the usual.
    pub fn toggle(&mut self, id: i64) {
        for item in &mut self.list {
            item.open = item.id == id && !item.open;
        }
    }

    /// It runs again now, or as soon as there is room.
    pub fn resume(&mut self, id: i64) -> Commands {
        if let Some(item) = self.get_mut(id)
            && item.phase == Phase::Paused
        {
            item.phase = Phase::Waiting;
            item.sample = None;
            item.other = false;
            item.for_game = false;
        }
        self.fill()
    }

    pub fn cancel(&mut self, id: i64) -> (Commands, Option<ViewId>) {
        let Some(item) = self.get_mut(id) else {
            return (Vec::new(), None);
        };
        let command = item.command(DownloadCommand::Cancel);
        let helper = item.helper.take().map(|(helper, ..)| helper);
        if item.phase.is_unfinished() {
            item.phase = Phase::Cancelled;
        }
        let mut commands: Commands = command.into_iter().collect();
        commands.extend(self.fill());
        (commands, helper)
    }

    /// Goes on where it stopped if the engine can, and starts over otherwise.
    pub fn retry(&mut self, id: i64, now: Duration) -> Option<Retry> {
        let helper = ViewId(HELPERS + self.next_helper);
        let item = self.get_mut(id)?;
        if item.phase.is_unfinished() && !item.held {
            return None;
        }
        if item.can_resume && item.engine.is_some() {
            item.phase = Phase::Waiting;
            item.can_resume = false;
            item.sample = None;
            return Some(Retry::Resume(self.fill()));
        }
        item.engine = None;
        item.held = false;
        item.tries = 0;
        item.phase = Phase::Starting;
        item.helper = Some((helper, now, false));
        let url = item.url.clone();
        self.next_helper += 1;
        Some(Retry::Open(helper, url))
    }

    /// Takes what has ended off the list. The files stay. Returns the rows.
    pub fn clear(&mut self) -> Vec<i64> {
        let ended = |item: &mut Item| !item.phase.is_unfinished();
        let ended = self.list.extract_if(.., ended);
        ended.map(|item| item.id).collect()
    }

    pub fn remove(&mut self, id: i64) {
        self.list
            .retain(|item| item.id != id || item.phase.is_unfinished());
    }
}

/// The name of a file without the number that a second one gets.
fn whole_name(path: &str) -> String {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let (stem, kind) = name.rsplit_once('.').unwrap_or((name, ""));
    let number = |text: &str| text.bytes().all(|it| it.is_ascii_digit());
    let stem = match stem.strip_suffix(')').and_then(|it| it.rsplit_once(" (")) {
        Some((first, last)) if number(last) => first,
        _ => stem,
    };
    format!("{stem}.{kind}").to_lowercase()
}

/// Numbers from here on are hidden pages, not tabs.
pub const HELPERS: u64 = 1 << 48;

pub fn is_helper(view: ViewId) -> bool {
    view.0 >= HELPERS
}

/// Longer ones do not fit into the list.
const LONG_NAME: usize = 32;

impl Item {
    /// A row about which nothing is known yet.
    fn new(id: i64, url: String, path: String, phase: Phase, added: i64) -> Self {
        Self {
            id,
            engine: None,
            tab: None,
            helper: None,
            url,
            path,
            phase,
            received: 0,
            total: None,
            added,
            can_resume: false,
            tries: 0,
            again: None,
            rate: 0.,
            sample: None,
            complete: None,
            held: false,
            asks: false,
            missing: false,
            writer: 0,
            seen: None,
            looking: false,
            fetch: None,
            page: String::new(),
            fast: None,
            other: false,
            open: false,
            for_game: false,
            looks_for_link: false,
            compared: false,
            twin: None,
            check: None,
        }
    }

    fn command(&self, command: DownloadCommand) -> Option<(DownloadId, DownloadCommand)> {
        self.engine.map(|engine| (engine, command))
    }

    /// Nothing if the server did not say how large it is: then nobody knows whether it is whole.
    fn piece(&self, is_marked: bool) -> Option<Piece> {
        Some(Piece {
            id: self.id,
            path: self.path.clone(),
            ended: Ended {
                began: self.added,
                received: self.received,
                total: self.total?,
                is_marked,
                seen: self.seen,
            },
        })
    }

    fn progress(&mut self, received: i64, total: Option<i64>, now: Duration) {
        self.received = received;
        self.total = total;
        match self.sample {
            Some((at, before)) if received >= before => {
                let time = now.saturating_sub(at).as_secs_f64();
                if time >= 1. {
                    let rate = (received - before) as f64 / time;
                    self.rate = if self.rate == 0. {
                        rate
                    } else {
                        self.rate * 0.7 + rate * 0.3
                    };
                    self.sample = Some((now, received));
                }
            }
            _ => {
                self.rate = 0.;
                self.sample = Some((now, received));
            }
        }
    }

    pub fn engine(&self) -> Option<DownloadId> {
        self.engine
    }

    pub fn name(&self) -> &str {
        self.path.rsplit(['\\', '/']).next().unwrap_or(&self.path)
    }

    /// The name for the list. Its end says what kind of file it is, so it is always seen, also
    /// behind many spaces or letters.
    pub fn short_name(&self) -> String {
        let words: Vec<_> = self.name().split_whitespace().collect();
        let name = words.join(" ");
        let letters: Vec<_> = name.chars().collect();
        if letters.len() <= LONG_NAME {
            return name;
        }
        let (first, last) = (LONG_NAME - 13, letters.len() - 12);
        let part = |letters: &[char]| letters.iter().collect::<String>();
        format!("{}…{}", part(&letters[..first]), part(&letters[last..]))
    }

    /// The next dash can go on with it: it has a part that only dash writes to, or it has not
    /// begun.
    fn goes_on_later(&self) -> bool {
        !self.held && (self.fetch.is_some() || self.engine.is_none())
    }

    /// dash makes it from pieces.
    pub fn is_film(&self) -> bool {
        engine::film_in(&self.url).is_some()
    }

    fn is_joining(&self) -> bool {
        self.fast.as_ref().is_some_and(|status| status.joining)
    }

    pub fn is_document(&self) -> bool {
        is_document(&self.path)
    }

    /// Whether something of a lost download may be in the folder.
    pub fn left_something(&self) -> bool {
        match self.phase {
            Phase::Lost(Left::Unsure) => true,
            Phase::Lost(Left::Clear) | Phase::Failed(_) => self.path.ends_with(storage::UNFINISHED),
            _ => false,
        }
    }

    fn is_wrong(&self) -> bool {
        let result = self.check.as_ref().and_then(|check| check.result.as_ref());
        result == Some(&Outcome::Different)
    }

    /// The lines about a finished file that the user wants to know more about.
    pub fn about_file(&self) -> Vec<String> {
        let Some(check) = &self.check else {
            return vec![
                "Some sites give a checksum, a long code, to prove that a file is unchanged. \
                 Copy it there first."
                    .into(),
            ];
        };
        match &check.result {
            None => {
                let read = check.read.load(std::sync::atomic::Ordering::Relaxed);
                let part = self
                    .total
                    .map_or(0., |total| read as f64 / total.max(1) as f64);
                vec![format!("Reading the file, {:.0} %", part.min(1.) * 100.)]
            }
            Some(Outcome::Same) => vec!["The file is unchanged: it fits what you copied.".into()],
            Some(Outcome::Different) => vec![
                "Careful: this is not the file that the checksum you copied belongs to. Do not \
                 open it. Download it again from the site itself."
                    .into(),
            ],
            Some(Outcome::Unreadable) => {
                vec!["dash could not read the file. It may be open in another program.".into()]
            }
            Some(Outcome::Alone(sum)) => {
                let bytes = sum.as_bytes().chunks(8);
                let parts: Vec<_> = bytes.map(String::from_utf8_lossy).collect();
                vec![
                    format!("SHA-256: {}", parts.join(" ")),
                    "You had copied no checksum to compare it with.".into(),
                ]
            }
        }
    }

    /// How much of it is here, from 0 to 1.
    pub fn part(&self) -> Option<f32> {
        let total = self.total?;
        Some((self.received as f64 / total as f64).clamp(0., 1.) as f32)
    }

    /// Which pieces of it are here, each from 0 to 1.
    pub fn pieces(&self) -> Vec<(f32, f32)> {
        let part = |status: &Status| {
            let size = status.size.filter(|&size| size > 0)? as f64;
            let place = |at: u64| (at as f64 / size).clamp(0., 1.) as f32;
            // Everything up to where each connection is.
            let now = status.parts.iter().map(|part| (part.from, part.at));
            let all = status.done.iter().copied().chain(now);
            let mut all: Vec<_> = all.filter(|(from, to)| to > from).collect();
            all.sort_unstable();
            let mut joined: Vec<(u64, u64)> = Vec::new();
            for (from, to) in all {
                match joined.last_mut() {
                    Some(last) if from <= last.1 => last.1 = last.1.max(to),
                    _ => joined.push((from, to)),
                }
            }
            let pieces = joined
                .into_iter()
                .map(|(from, to)| (place(from), place(to)));
            Some(pieces.collect::<Vec<_>>())
        };
        let known = self.fast.as_ref().and_then(part);
        known.unwrap_or_else(|| vec![(0., self.part().unwrap_or(0.))])
    }

    /// The lines below an open row: how fast, over how many connections, and why.
    pub fn about(&self, slower: Option<&str>) -> Vec<String> {
        let Some(status) = self.fast.as_ref().filter(|_| self.open) else {
            return Vec::new();
        };
        if self.phase != Phase::Running {
            return Vec::new();
        }
        let count = status.parts.len();
        // The same figure as in the row above.
        let speed = if self.rate >= 1. {
            self.rate
        } else {
            status.speed
        };
        let speed = format!("{} a second", size(speed as i64));
        let mut lines = vec![match count {
            0 | 1 => format!("{speed}, over one connection"),
            _ => format!("{speed}, over {count} connections"),
        }];
        if status.joining {
            return vec!["Picture and sound are here. dash puts them into one file.".into()];
        }
        lines.push(match status.why {
            None if slower.is_none() && self.is_film() => {
                "A video like this comes in many small pieces, several at a time.".into()
            }
            _ if let Some(slower) = slower => slower.into(),
            Some(why) => why.says().into(),
            None => "dash is finding out what is fastest here.".into(),
        });
        lines
    }

    pub fn detail(&self, next_in_queue: bool) -> String {
        let amount = || match self.total {
            Some(total) => {
                let about = if self.is_film() { "about " } else { "" };
                let here = match (unit(self.received), unit(total)) {
                    // The first 50 MB of a large file would be "0.0 GB".
                    (own, whole) if own != whole && self.received > 0 => size(self.received),
                    (_, (whole, _)) => in_unit(self.received, whole),
                };
                format!("{here} of {about}{}", size(total))
            }
            None => size(self.received),
        };
        match self.phase {
            _ if self.asks => "This can run as a program. Open it?".into(),
            Phase::Waiting if next_in_queue => "Next in queue".into(),
            Phase::Waiting => "In the queue".into(),
            Phase::Running if self.held && self.is_document() => {
                "Held back by a safety check".into()
            }
            Phase::Running if self.held => "Waiting: keep this file?".into(),
            Phase::Running if self.fast.as_ref().is_some_and(|it| it.waiting) => {
                "The site asked to wait a moment".into()
            }
            Phase::Running if self.is_joining() => "Putting picture and sound together".into(),
            Phase::Running => {
                let mut words = amount();
                if self.rate >= 1. {
                    words += &format!(", {}/s", size(self.rate as i64));
                }
                if let Some(left) = self.time_left() {
                    words += &format!(", {left} left");
                }
                words
            }
            Phase::Paused if self.for_game => format!("Waits for your game, {}", amount()),
            Phase::Paused if self.other => "The site has another version now".into(),
            Phase::Paused => format!("Paused, {}", amount()),
            Phase::Starting => "Asking the site for it".into(),
            Phase::Done if self.missing => "Moved or deleted".into(),
            Phase::Done if self.is_wrong() => "Not the file that its checksum is for".into(),
            Phase::Done => {
                let folder = Path::new(&self.path).parent().and_then(Path::file_name);
                match folder {
                    Some(folder) => format!("Done, in {}", folder.to_string_lossy()),
                    None => "Done".into(),
                }
            }
            Phase::Cancelled => "Cancelled".into(),
            Phase::Lost(_) if self.fetch.is_some() => {
                format!("Stopped when dash closed, {}", amount())
            }
            Phase::Lost(Left::Clear) => "Stopped when dash closed".into(),
            Phase::Lost(Left::Unsure) => "Left alone: may be incomplete".into(),
            Phase::Lost(Left::Unreachable) => "Stopped. dash could not reach its folder".into(),
            Phase::Failed(why) => match why {
                DownloadFailure::Network => "Connection lost",
                DownloadFailure::Server => "The site did not send the file",
                DownloadFailure::DiskFull => "Not enough free space",
                DownloadFailure::File => "The file could not be saved",
                DownloadFailure::Unsafe => "Blocked, because it is not safe",
                DownloadFailure::Expired => "The link does not work any more",
                DownloadFailure::Changed => "The site has another version now",
                DownloadFailure::Certificate => "The site could not prove who it is",
                DownloadFailure::Busy => "The site asks to try again later",
                DownloadFailure::Protected => "Protected against copying, so not saved",
                DownloadFailure::Film => "This video does not fit into one file",
                DownloadFailure::NoTools => "Needs the Media Feature Pack of Windows",
                DownloadFailure::Other => "Stopped unexpectedly",
            }
            .into(),
        }
    }

    fn time_left(&self) -> Option<String> {
        let left = self.total?.checked_sub(self.received)?;
        if self.rate < 1. || left <= 0 {
            return None;
        }
        let seconds = (left as f64 / self.rate).ceil() as u64;
        Some(match seconds {
            0..60 => format!("{seconds} s"),
            60..3600 => format!("{} min", seconds.div_ceil(60)),
            _ => format!("{} h", seconds.div_ceil(3600)),
        })
    }

    pub fn saved(&self) -> storage::Download {
        storage::Download {
            id: self.id,
            url: self.url.clone(),
            path: self.path.clone(),
            state: match self.phase {
                Phase::Done => storage::DownloadState::Done,
                Phase::Cancelled => storage::DownloadState::Cancelled,
                Phase::Failed(_) => storage::DownloadState::Failed,
                Phase::Lost(Left::Clear) => storage::DownloadState::Lost,
                Phase::Lost(Left::Unsure) => storage::DownloadState::LostUnsure,
                Phase::Lost(Left::Unreachable) => storage::DownloadState::LostUnreachable,
                // There is no file yet to look for.
                Phase::Waiting | Phase::Starting if self.engine.is_none() => {
                    storage::DownloadState::Waiting
                }
                Phase::Paused if self.goes_on_later() && !self.for_game => {
                    storage::DownloadState::Paused
                }
                _ => storage::DownloadState::Unfinished,
            },
            received: self.received,
            total: self.total,
            added: self.added,
        }
    }
}

/// The unit that suits this many bytes.
/// Counted as in the Explorer of Windows, where 1 GB has 1024 MB. Otherwise the same file has
/// two sizes. What would be shown as 1024 of one unit is 1 of the next.
fn unit(bytes: i64) -> (f64, &'static str) {
    const KB: i64 = 1 << 10;
    const MB: i64 = 1 << 20;
    const GB: i64 = 1 << 30;
    match bytes {
        _ if bytes >= GB - MB / 2 => (GB as f64, "GB"),
        _ if bytes >= MB - KB / 2 => (MB as f64, "MB"),
        _ => (KB as f64, "KB"),
    }
}

fn in_unit(bytes: i64, unit: f64) -> String {
    let value = bytes as f64 / unit;
    let tenths = format!("{value:.1}");
    if value < 9.95 && unit > 1024. && !tenths.ends_with(".0") {
        tenths
    } else {
        format!("{value:.0}")
    }
}

pub fn size(bytes: i64) -> String {
    let (size, name) = unit(bytes);
    format!("{} {name}", in_unit(bytes, size))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUNNING: DownloadState = DownloadState::Running;

    fn start(downloads: &mut Downloads, number: u64) -> (i64, Commands) {
        let path = format!("C:\\Users\\me\\Downloads\\{number}.zip");
        let url = format!("https://a.example/{number}");
        downloads.started(DownloadId(number), ViewId(1), url, (path, 7), 0)
    }

    /// WebView2 told of the pause only after the user had gone on, and dash took over before it
    /// told of that.
    #[test]
    fn late_news_of_a_pause_does_not_stick() {
        let mut downloads = Downloads::new(Vec::new(), None, 0);
        start(&mut downloads, 1);
        let one = DownloadId(1);
        downloads.pause(1);
        downloads.resume(1);
        let now = Duration::from_secs(1);
        downloads.changed(one, DownloadState::Paused, 0, Some(100), now);
        downloads.faster(one, Status::default());
        assert_eq!(phases(&downloads), "running");
        assert_eq!(downloads.pause(1), [(one, DownloadCommand::Pause)]);
        // Only the first time. Later the user may have paused it.
        downloads.faster(one, Status::default());
        assert_eq!(phases(&downloads), "paused");
    }

    /// The same from dash's own downloader. It pauses only when it is told to.
    #[test]
    fn its_own_late_news_does_not_stick_either() {
        let mut downloads = Downloads::new(Vec::new(), None, 0);
        start(&mut downloads, 1);
        let one = DownloadId(1);
        let now = Duration::from_secs(1);
        downloads.faster(one, Status::default());
        downloads.pause(1);
        downloads.changed(one, DownloadState::Paused, 40, Some(100), now);
        assert_eq!(phases(&downloads), "paused");
        downloads.resume(1);
        downloads.changed(one, DownloadState::Paused, 40, Some(100), now);
        assert_eq!(phases(&downloads), "running");
        assert_eq!(downloads.pause(1), [(one, DownloadCommand::Pause)]);
    }

    #[test]
    fn what_dash_fetches_waits_for_a_game() {
        let mut downloads = Downloads::new(Vec::new(), None, 0);
        start(&mut downloads, 1);
        start(&mut downloads, 2);
        downloads.faster(DownloadId(1), Status::default());
        downloads.get_mut(1).unwrap().fetch = Some(Fetch::default());
        assert_eq!(downloads.if_dash_ends(), ["2.zip"]);
        let pause = vec![(DownloadId(1), DownloadCommand::Pause)];
        assert_eq!(downloads.pause_for_game(true), pause);
        assert_eq!(phases(&downloads), "paused running");
        let resume = vec![(DownloadId(1), DownloadCommand::Resume)];
        assert_eq!(downloads.pause_for_game(false), resume);
        // One that the user paused stays so.
        downloads.pause(1);
        downloads.pause_for_game(true);
        assert_eq!(downloads.pause_for_game(false), Vec::new());
    }

    #[test]
    fn what_was_not_finished_goes_on_in_the_next_dash() {
        let mut downloads = Downloads::new(Vec::new(), None, 0);
        for number in 1..=4 {
            start(&mut downloads, number);
        }
        for id in [1, 2, 4] {
            downloads.get_mut(id).unwrap().fetch = Some(Fetch::default());
        }
        downloads.pause(2);
        downloads.add("https://a.example/5".into(), "5".into(), 0);
        // The third runs in WebView2, which begins again from nothing.
        assert_eq!(downloads.if_dash_ends(), ["3.zip"]);
        let mut saved: Vec<_> = downloads.list().map(Item::saved).collect();
        use storage::DownloadState::{Paused, Unfinished, Waiting};
        let states: Vec<_> = saved.iter().rev().map(|it| it.state).collect();
        assert_eq!(states[..3], [Unfinished, Paused, Unfinished]);
        assert_eq!(states[4], Waiting);
        saved.retain(|it| it.id != 4);
        let mut downloads = Downloads::new(saved, None, 0);
        downloads.go_on(&[1, 5]);
        assert_eq!(phases(&downloads), "waiting lost lost waiting");
        downloads.fill();
        let opens = downloads.take_opens();
        let opens: Vec<_> = opens.iter().map(|it| it.1.as_str()).collect();
        assert_eq!(opens, ["https://a.example/1", "https://a.example/5"]);
    }

    #[test]
    fn chosen_links_wait_for_their_turn() {
        let mut downloads = Downloads::new(Vec::new(), Some("1"), 0);
        for name in ["a.png", "b.png"] {
            downloads.add(format!("https://a.example/{name}"), name.into(), 0);
        }
        assert!(downloads.hold(false).is_empty());
        let opens = downloads.take_opens();
        assert_eq!(
            opens,
            [(ViewId(HELPERS), "https://a.example/a.png".to_owned())]
        );
        assert_eq!(phases(&downloads), "starting waiting");
        // Its own place in the queue is not in its way.
        let path = ("C:\\d\\a.png".to_owned(), 7);
        let (id, commands) = downloads.started(
            DownloadId(1),
            ViewId(HELPERS),
            "https://a.example/a.png".into(),
            path,
            0,
        );
        assert_eq!((id, commands), (1, Vec::new()));
        assert_eq!(phases(&downloads), "running waiting");
        downloads.changed(DownloadId(1), DownloadState::Done, 5, Some(5), secs(1));
        assert_eq!(phases(&downloads), "done starting");
        assert_eq!(downloads.take_opens().len(), 1);
    }

    #[test]
    fn a_file_that_is_there_already_is_noticed_once() {
        let mut downloads = Downloads::new(Vec::new(), None, 0);
        start(&mut downloads, 1);
        downloads.changed(DownloadId(1), DownloadState::Done, 9, Some(9), secs(1));
        let again = |downloads: &mut Downloads, number, size| {
            let path = ("C:\\d\\1 (1).zip".to_owned(), 7);
            let url = "https://b.example/other".to_owned();
            downloads.started(DownloadId(number), ViewId(1), url, path, 0);
            downloads.changed(DownloadId(number), RUNNING, 1, Some(size), secs(2));
            downloads.twins().len()
        };
        assert_eq!(again(&mut downloads, 2, 9), 1);
        assert_eq!(downloads.twins(), []);
        // The site has a newer one.
        assert_eq!(again(&mut downloads, 3, 10), 0);
    }

    #[test]
    fn a_second_file_with_the_same_name_is_known() {
        assert_eq!(
            whole_name("C:\\d\\Film (2).MP4"),
            whole_name("D:\\film.mp4")
        );
        assert_ne!(
            whole_name("C:\\d\\Film (new).mp4"),
            whole_name("C:\\d\\Film.mp4")
        );
    }

    fn phases(downloads: &Downloads) -> String {
        let names = downloads.list.iter().map(|item| item.phase.name());
        names.collect::<Vec<_>>().join(" ")
    }

    fn secs(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn only_a_few_run_at_once_and_the_rest_follow_in_order() {
        let mut downloads = Downloads::new(Vec::new(), Some("2"), 0);
        assert!(start(&mut downloads, 1).1.is_empty());
        assert!(start(&mut downloads, 2).1.is_empty());
        let pause = |number| vec![(DownloadId(number), DownloadCommand::Pause)];
        let resume = |number| vec![(DownloadId(number), DownloadCommand::Resume)];
        assert_eq!(start(&mut downloads, 3).1, pause(3));
        assert_eq!(start(&mut downloads, 4).1, pause(4));
        // Late news from the engine does not let it out of the queue.
        for state in [RUNNING, DownloadState::Paused] {
            downloads.changed(DownloadId(3), state, 5, None, secs(1));
        }
        assert_eq!(phases(&downloads), "running running waiting waiting");
        assert_eq!(downloads.next_in_queue(), Some(3));

        let done = downloads.changed(DownloadId(1), DownloadState::Done, 9, Some(9), secs(1));
        assert_eq!(done, (Some(1), resume(3)));
        // Pausing one lets the next one run, and it then waits for its turn.
        let mut both = pause(2);
        both.extend(resume(4));
        assert_eq!(downloads.pause(2), both);
        assert_eq!(downloads.resume(2), []);
        assert_eq!(phases(&downloads), "done waiting running running");
        assert_eq!(downloads.cancel(3).0.len(), 2);
        assert_eq!(phases(&downloads), "done running cancelled running");
        assert_eq!(downloads.unfinished(), 2);
        assert_eq!(downloads.clear(), [1, 3]);
    }

    #[test]
    fn a_held_queue_waits_and_then_goes_on() {
        let mut downloads = Downloads::new(Vec::new(), Some("1"), 0);
        start(&mut downloads, 1);
        start(&mut downloads, 2);
        assert_eq!(downloads.hold(true), []);
        let done = downloads.changed(DownloadId(1), DownloadState::Done, 9, Some(9), secs(1));
        assert_eq!(done, (Some(1), Vec::new()));
        assert_eq!(phases(&downloads), "done waiting");
        let resume = vec![(DownloadId(2), DownloadCommand::Resume)];
        assert_eq!(downloads.hold(false), resume);
    }

    #[test]
    fn a_higher_limit_starts_more() {
        let mut downloads = Downloads::new(Vec::new(), Some("999"), 0);
        assert_eq!(downloads.limit(), NORMAL_LIMIT);
        for number in 1..=5 {
            start(&mut downloads, number);
        }
        assert_eq!(downloads.next_limit().len(), 2);
        assert_eq!(downloads.limit(), 5);
    }

    #[test]
    fn a_held_file_is_noticed_and_does_not_block_the_queue() {
        let mut downloads = Downloads::new(Vec::new(), Some("1"), 0);
        start(&mut downloads, 1);
        start(&mut downloads, 2);
        downloads.changed(DownloadId(1), RUNNING, 10, Some(10), secs(1));
        assert!(!downloads.tick(secs(2)).1);
        let (_, changed, commands) = downloads.tick(secs(4));
        assert!(changed && downloads.get(1).unwrap().held);
        assert_eq!(commands.len(), 1);
        // Once the user has kept it, it is simply done.
        downloads.changed(DownloadId(1), DownloadState::Done, 10, Some(10), secs(9));
        assert!(!downloads.get(1).unwrap().held);
    }

    #[test]
    fn retrying_resumes_or_starts_over_in_the_same_row() {
        let mut downloads = Downloads::new(Vec::new(), None, 0);
        start(&mut downloads, 1);
        let failed = |can_resume| DownloadState::Failed {
            why: DownloadFailure::Network,
            can_resume,
        };
        downloads.changed(DownloadId(1), failed(true), 4, Some(9), secs(1));
        assert_eq!(downloads.get(1).unwrap().detail(false), "Connection lost");
        let resume = vec![(DownloadId(1), DownloadCommand::Resume)];
        assert_eq!(downloads.retry(1, secs(2)), Some(Retry::Resume(resume)));
        assert_eq!(downloads.retry(1, secs(2)), None);

        downloads.changed(DownloadId(1), failed(true), 4, Some(9), secs(3));
        downloads.tab_closed(TabId(1));
        let Some(Retry::Open(helper, url)) = downloads.retry(1, secs(4)) else {
            panic!("it cannot be resumed without its page");
        };
        assert!(is_helper(helper) && !is_helper(ViewId(9)));
        assert_eq!(url, "https://a.example/1");
        let (row, _) = downloads.started(DownloadId(7), helper, url, ("C:\\1.zip".into(), 7), 0);
        assert_eq!((row, phases(&downloads)), (1, "running".into()));

        // This time the site answers with a page.
        downloads.changed(DownloadId(7), failed(false), 0, None, secs(5));
        let Some(Retry::Open(helper, _)) = downloads.retry(1, secs(5)) else {
            panic!("nothing left to resume");
        };
        downloads.helper_loaded(helper, secs(6));
        assert!(downloads.tick(secs(7)).0.is_empty());
        assert_eq!(downloads.tick(secs(10)).0, [(1, helper)]);
        assert_eq!(phases(&downloads), "failed");
    }

    /// Something had the file for a moment, such as a virus scanner.
    #[test]
    fn a_short_trouble_with_the_file_is_not_shown() {
        let mut downloads = Downloads::new(Vec::new(), None, 0);
        start(&mut downloads, 1);
        let failed = |can_resume| DownloadState::Failed {
            why: DownloadFailure::File,
            can_resume,
        };
        let resume = vec![(DownloadId(1), DownloadCommand::Resume)];
        for round in 1..=3 {
            let (changed, commands) =
                downloads.changed(DownloadId(1), failed(true), 4, Some(9), secs(round * 10));
            assert_eq!((changed, commands), (None, Vec::new()));
            assert_eq!(phases(&downloads), "running");
            // The engine says it again whenever it is asked. That is no new trouble.
            downloads.changed(DownloadId(1), failed(true), 4, Some(9), secs(round * 10));
            assert_eq!(downloads.tick(secs(round * 10 + 2)).2, resume);
            assert!(downloads.tick(secs(round * 10 + 4)).2.is_empty());
        }
        // It is not short.
        downloads.changed(DownloadId(1), failed(true), 4, Some(9), secs(40));
        assert_eq!(phases(&downloads), "failed");
        // The user decides in between.
        start(&mut downloads, 2);
        downloads.changed(DownloadId(2), failed(true), 4, Some(9), secs(50));
        downloads.pause(2);
        assert!(downloads.tick(secs(52)).2.is_empty());
        // WebView2 can only begin again, in the same row, and not forever.
        start(&mut downloads, 3);
        let mut engine = 3;
        for round in 6..9 {
            downloads.changed(
                DownloadId(engine),
                failed(false),
                4,
                Some(9),
                secs(round * 10),
            );
            assert_eq!(phases(&downloads), "failed paused running");
            assert!(downloads.tick(secs(round * 10 + 2)).2.is_empty());
            let opens = downloads.take_opens();
            assert_eq!(opens.len(), 1);
            engine += 1;
            let place = ("C:\\3.zip".into(), 7);
            let new = DownloadId(engine);
            assert_eq!(
                downloads
                    .started(new, opens[0].0, opens[0].1.clone(), place, 0)
                    .0,
                3
            );
        }
        downloads.changed(DownloadId(engine), failed(false), 4, Some(9), secs(90));
        assert_eq!(phases(&downloads), "failed paused failed");

        // One that waits for its turn, or for the user, goes on waiting.
        let mut downloads = Downloads::new(Vec::new(), Some("1"), 0);
        start(&mut downloads, 1);
        start(&mut downloads, 2);
        for _ in 0..9 {
            downloads.changed(DownloadId(2), failed(true), 0, Some(9), secs(1));
        }
        assert_eq!(phases(&downloads), "running waiting");
        downloads.pause(1);
        downloads.changed(DownloadId(1), failed(true), 0, Some(9), secs(1));
        assert_eq!(phases(&downloads), "paused running");
        assert_eq!(downloads.get(2).unwrap().tries, 0);
    }

    #[test]
    fn what_was_running_when_dash_ended_is_shown_as_lost() {
        let saved = |id, state| storage::Download {
            id,
            url: "https://a.example/".into(),
            path: "C:\\Users\\me\\Pictures\\dunes.png".into(),
            state,
            received: 5,
            total: Some(9),
            added: 0,
        };
        let lost = saved(2, storage::DownloadState::Lost);
        let done = saved(1, storage::DownloadState::Done);
        let mut downloads = Downloads::new(vec![lost, done], None, 0);
        let details: Vec<_> = downloads.list().map(|item| item.detail(false)).collect();
        assert_eq!(details, ["Stopped when dash closed", "Done, in Pictures"]);
        assert_eq!(start(&mut downloads, 1).0, 3);
        assert_eq!(downloads.engine_failed(), [3]);
    }

    #[test]
    fn what_was_found_is_shown_only_in_the_row_it_belongs_to() {
        let saved = storage::Download {
            id: 1,
            url: "https://a.example/".into(),
            path: "C:\\a.zip".into(),
            state: storage::DownloadState::Unfinished,
            received: 0,
            total: None,
            added: 0,
        };
        let new = || Downloads::new(vec![saved.clone()], None, 0);
        let shown = |downloads: &Downloads| {
            let item = downloads.get(1).unwrap();
            (item.path.clone(), item.detail(false), item.saved().state)
        };
        let mut downloads = new();
        assert!(!downloads.settled(1, "C:\\other.zip", Found::Unsure));
        assert!(!downloads.settled(2, "C:\\a.zip", Found::Unsure));
        assert!(downloads.settled(1, "C:\\a.zip", Found::Unsure));
        assert_eq!(shown(&downloads).2, storage::DownloadState::LostUnsure);
        assert!(shown(&downloads).1.contains("Left alone"));

        let mut downloads = new();
        let name = "C:\\a.zip.unfinished".to_owned();
        assert!(downloads.settled(1, "C:\\a.zip", Found::Renamed(name.clone())));
        assert_eq!(shown(&downloads).0, name);
        assert!(downloads.get(1).unwrap().left_something());

        // Fetched again before the answer came.
        let mut downloads = new();
        downloads.retry(1, secs(1)).unwrap();
        assert!(!downloads.settled(1, "C:\\a.zip", Found::Renamed(name)));
        assert_eq!(shown(&downloads).0, "C:\\a.zip");
    }

    #[test]
    fn a_file_is_looked_at_only_while_the_engine_writes_it() {
        let mut downloads = Downloads::new(Vec::new(), None, 0);
        let (id, _) = start(&mut downloads, 1);
        assert!(
            downloads.looks(true, false).is_empty(),
            "its size is not known"
        );
        downloads.changed(DownloadId(1), RUNNING, 4, Some(9), secs(1));
        let look = downloads.looks(false, false).pop().unwrap();
        assert_eq!((look.total, look.writer, look.before), (9, 7, None));
        assert!(downloads.looks(true, false).is_empty(), "already looking");
        let seen = Seen {
            volume: 1,
            file: 2,
            changed: 3,
            at: 4,
            total: 9,
        };
        assert!(!downloads.looked(id, "C:\\other", Some(seen)));
        assert!(downloads.looked(id, &look.path, Some(seen)));
        assert!(downloads.looks(false, false).is_empty());
        assert_eq!(downloads.looks(true, false)[0].before, Some(seen));
        assert!(!downloads.looked(id, &look.path, Some(seen)), "nothing new");
        downloads.changed(DownloadId(1), DownloadState::Done, 9, Some(9), secs(2));
        assert!(downloads.looks(true, false).is_empty());
    }

    /// It begins again in the same row, but its piece is still in the folder.
    #[test]
    fn a_piece_is_known_before_it_begins_again() {
        let mut downloads = Downloads::new(Vec::new(), None, 0);
        start(&mut downloads, 1);
        let ended = |why| DownloadState::Failed {
            why,
            can_resume: false,
        };
        let path = downloads.get(1).unwrap().path.clone();
        downloads.changed(
            DownloadId(1),
            ended(DownloadFailure::File),
            4,
            Some(9),
            secs(1),
        );
        assert_eq!(phases(&downloads), "running");
        assert_eq!(downloads.leaves(1), None);
        let [piece] = downloads.take_pieces().try_into().unwrap();
        assert_eq!((piece.id, piece.path), (1, path));
        assert_eq!((piece.ended.received, piece.ended.total), (4, 9));
        assert!(piece.ended.is_marked);
        assert!(downloads.take_pieces().is_empty());
        // One that is over is looked at by itself.
        start(&mut downloads, 2);
        downloads.changed(
            DownloadId(2),
            ended(DownloadFailure::Network),
            4,
            Some(9),
            secs(1),
        );
        assert!(downloads.take_pieces().is_empty());
        assert!(!downloads.leaves(2).unwrap().ended.is_marked);
        // Nobody knows how large it should be.
        start(&mut downloads, 3);
        downloads.changed(
            DownloadId(3),
            ended(DownloadFailure::Network),
            4,
            None,
            secs(1),
        );
        assert_eq!(downloads.leaves(3), None);
    }

    #[test]
    fn progress_is_easy_to_read() {
        let mut downloads = Downloads::new(Vec::new(), None, 0);
        start(&mut downloads, 1);
        let mut detail = |received, total, at| {
            downloads.changed(DownloadId(1), RUNNING, received, total, secs(at));
            downloads.get(1).unwrap().detail(false)
        };
        const MB: i64 = 1 << 20;
        let total = Some(300 * MB);
        assert_eq!(detail(150 * MB, total, 0), "150 of 300 MB");
        assert_eq!(
            detail(186 * MB, total, 12),
            "186 of 300 MB, 3 MB/s, 38 s left"
        );
        assert_eq!(
            detail(1536 * MB, Some(2048 * MB), 12),
            "1.5 of 2 GB, 3 MB/s, 3 min left"
        );
        assert!(detail(1537 * MB, Some(10_240 * MB), 13).starts_with("1.5 of 10 GB, "));
        // Two different units.
        start(&mut downloads, 2);
        downloads.changed(DownloadId(2), RUNNING, 48 * MB, Some(1024 * MB), secs(0));
        assert_eq!(downloads.get(2).unwrap().detail(false), "48 MB of 1 GB");
        start(&mut downloads, 3);
        downloads.changed(DownloadId(3), RUNNING, 5_120, None, secs(0));
        assert_eq!(downloads.get(3).unwrap().detail(false), "5 KB");
    }

    #[test]
    fn sizes_are_those_of_the_explorer() {
        for (bytes, words) in [
            (1 << 30, "1 GB"),
            ((1 << 30) - 1, "1 GB"),
            (1000 << 20, "1000 MB"),
            (5 << 19, "2.5 MB"),
            (1 << 20, "1 MB"),
            (10 << 20, "10 MB"),
            (3 << 10, "3 KB"),
        ] {
            assert_eq!(size(bytes), words);
        }
    }
}
