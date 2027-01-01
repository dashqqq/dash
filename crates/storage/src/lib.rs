//! dash's own data in one SQLite file. Only the storage thread touches it.
//!
//! Changes are grouped for a moment and then written in one transaction, so a
//! crash or power cut leaves either the old session or the new one, never a mix.

mod bring;
mod copy;
mod database;
mod library;
mod moves;
mod parts;
mod passing;
mod private;
mod recall;

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
pub use bring::Brought;
use database::Database;
use futures::channel::oneshot;
pub use moves::{Move, OldPage};
pub use parts::{Ended, First, Found, Seen, look, settle, settle_failed};
pub use passing::is_check;
pub use private::{
    Known, drop_private, forget_private, has_private_note, note_private, private_notes,
};
use tabs::Session;

/// The most that a crash can lose.
const SAVE_DELAY: Duration = Duration::from_secs(1);

/// What dash knew when it last ran.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Saved {
    pub session: Session,
    pub settings: HashMap<String, String>,
    pub permissions: Vec<Permission>,
    /// The newest first.
    pub downloads: Vec<Download>,
    /// What dash saw of the files of unfinished downloads, by their numbers.
    pub parts: HashMap<i64, Seen>,
    /// The parts of downloads that dash itself fetches, by their numbers.
    pub fetches: HashMap<i64, Fetch>,
    /// How many connections were best for a site, by its host.
    pub speeds: HashMap<String, usize>,
    /// Starts in a row that ended in a crash before dash called itself stable.
    pub crashes: u32,
    pub mishap: Option<Mishap>,
}

/// `dash.db` was damaged or gone, and dash began a new one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mishap {
    /// Bookmarks, tabs and settings are back, as they were at this time: "24 December, 21:40".
    Restored(String),
    Lost,
}

/// Where the part of a download is, and what is needed to go on with it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Fetch {
    pub part: String,
    /// Which bytes are there. A file in dash's own folder.
    pub notes: String,
    /// The page it began on, if the address of the file runs out.
    pub page: String,
}

/// Whether a site may use a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Permission {
    pub origin: String,
    /// For example "camera".
    pub device: String,
    pub allowed: bool,
}

/// A visited page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub visits: u32,
    /// Seconds since 1970, like every time here.
    pub last: i64,
    /// The day and the time of the last visit on this PC's clock, for people.
    /// Empty in suggestions.
    pub day: String,
    pub time: String,
}

/// The most pages that a search of the history returns.
pub const LISTED: usize = 1000;

/// What to delete from the history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Span {
    Page(i64),
    /// A name without "www.".
    Site(String),
    /// Everything from this time on.
    Since(i64),
    /// Also deletes copies of the profile from before an upgrade.
    Everything,
}

/// A site on the page of a new tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    /// Without "www.".
    pub host: String,
    pub url: String,
    pub pinned: bool,
    /// Of its pages, the most visited first. They often contain its real name.
    pub titles: Vec<String>,
    /// The title of its first page, which is often nothing but its name.
    pub home: Option<String>,
    /// A PNG image.
    pub icon: Option<Arc<[u8]>>,
}

/// The end of the name of a file that dash knows to be only a part.
pub const UNFINISHED: &str = ".unfinished";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sites {
    pub list: Vec<Site>,
    /// The user removed at least one.
    pub hidden: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BookmarkId(pub i64);

/// A bookmark, or a folder if it has no address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bookmark {
    pub id: BookmarkId,
    pub folder: Option<BookmarkId>,
    pub title: String,
    pub url: Option<String>,
    pub added: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadState {
    /// Running, paused or waiting. If dash finds this when it starts, dash ended first.
    Unfinished = 0,
    Done = 1,
    Failed = 2,
    Cancelled = 3,
    /// dash ended before the download did.
    Lost = 4,
    /// The same, and a file is there that may be the part of it, or not.
    LostUnsure = 5,
    /// The same, and the drive or folder is not there.
    LostUnreachable = 6,
    /// As `Unfinished`, but the user had paused it.
    Paused = 7,
    /// It had not begun, so there is no file.
    Waiting = 8,
}

impl DownloadState {
    fn from_number(number: i64) -> Self {
        match number {
            0 => Self::Unfinished,
            1 => Self::Done,
            3 => Self::Cancelled,
            4 => Self::Lost,
            5 => Self::LostUnsure,
            6 => Self::LostUnreachable,
            7 => Self::Paused,
            8 => Self::Waiting,
            _ => Self::Failed,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Download {
    pub id: i64,
    pub url: String,
    pub path: String,
    pub state: DownloadState,
    pub received: i64,
    /// `None` if the server did not say.
    pub total: Option<i64>,
    pub added: i64,
}

/// The `host[:port]` of an address.
fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or("", |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host)
}

/// Seconds since 1970.
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64)
}

type Work = Box<dyn FnOnce(&mut Database) -> Result<()> + Send>;

enum Request {
    Work(Work),
    /// The same, but after the latest tabs are saved.
    Settled(Work),
    Session(Session),
    Close,
}

/// Arrives later. It is empty if the data could not be read, and the reason is
/// in the log. Dropping it before then skips the work.
pub type Answer<T> = oneshot::Receiver<T>;

/// Sends data to the storage thread. Never waits.
#[derive(Clone)]
pub struct Store {
    /// `None` keeps nothing and knows nothing.
    requests: Option<Sender<Request>>,
}

impl Store {
    /// For private windows: everything sent to it is dropped at once.
    pub fn nothing() -> Self {
        Self { requests: None }
    }

    pub fn save_session(&self, session: Session) {
        self.send(Request::Session(session));
    }

    pub fn save_setting(&self, name: &'static str, value: impl Into<String>) {
        let value = value.into();
        self.work(move |database| database.save_setting(name, &value));
    }

    pub fn save_permission(&self, permission: Permission) {
        self.work(move |database| database.save_permission(&permission));
    }

    pub fn forget_permission(&self, origin: String, device: &'static str) {
        self.work(move |database| database.forget_permission(&origin, device));
    }

    pub fn forget_permissions(&self) {
        self.work(Database::forget_permissions);
    }

    /// After the tabs without them were saved.
    pub fn forget_drafts(&self) {
        self.send(Request::Settled(Box::new(Database::forget_drafts)));
    }

    /// dash has run long enough that restoring the session is not what crashes it.
    pub fn mark_stable(&self) {
        self.work(Database::mark_stable);
    }

    pub fn add_visit(&self, url: String, title: String) {
        self.work(move |database| database.add_visit(&url, &title, now()));
    }

    pub fn set_title(&self, url: String, title: String) {
        self.work(move |database| database.set_title(&url, &title));
    }

    /// The page was only on the way to another one.
    pub fn drop_visit(&self, url: String) {
        self.work(move |database| database.drop_visit(&url));
    }

    /// The user is about to type.
    pub fn prepare_suggestions(&self) {
        self.work(|database| database.recall().map(|_| ()));
    }

    pub fn suggest(&self, text: String, limit: u32) -> Answer<Vec<Page>> {
        self.ask(move |database| database.suggest(&text, limit, now()))
    }

    pub fn search_history(&self, text: String) -> Answer<Vec<Page>> {
        self.ask(move |database| database.search_history(&text))
    }

    /// Answers once it is gone from the disk. Runs even if nobody waits.
    pub fn delete_history(&self, span: Span) -> Answer<()> {
        let (answer, wait) = oneshot::channel();
        // The tabs on the disk still know where they have been, and would get into the copy.
        let work = move |database: &mut Database| {
            database.delete_history(&span)?;
            if span == Span::Everything {
                database.delete_backups()?;
            }
            database.renew_copy()?;
            let _ = answer.send(());
            Ok(())
        };
        self.send(Request::Settled(Box::new(work)));
        wait
    }

    pub fn top_sites(&self, limit: usize) -> Answer<Sites> {
        self.ask(move |database| database.top_sites(limit))
    }

    pub fn save_icon(&self, url: String, png: Vec<u8>) {
        self.work(move |database| database.save_icon(&url, &png));
    }

    /// The icons there are for these sites, which are named without "www.".
    pub fn icons(&self, sites: Vec<String>) -> Answer<Vec<(String, Vec<u8>)>> {
        self.ask(move |database| database.icons(sites))
    }

    pub fn pin_site(&self, site: Site, pinned: bool) {
        self.work(move |database| database.pin_site(&site, pinned));
    }

    pub fn hide_site(&self, site: Site) {
        self.work(move |database| database.hide_site(&site));
    }

    pub fn show_hidden_sites(&self) {
        self.work(Database::show_hidden_sites);
    }

    pub fn bookmarks(&self) -> Answer<Vec<Bookmark>> {
        self.ask(|database| database.bookmarks())
    }

    /// Numbers in `new` only say which of them belongs in which.
    pub fn bring_bookmarks(&self, folder: String, bookmarks: Vec<Bookmark>) -> Answer<Brought> {
        self.ask(move |database| database.bring_bookmarks(&folder, now(), &bookmarks))
    }

    pub fn add_bookmarks(&self, new: Vec<Bookmark>) {
        self.work(move |database| database.add_bookmarks(&new));
    }

    /// See [`Move`]. The answers arrive one after the other, in this order.
    pub fn last_move(&self) -> Answer<Option<Move>> {
        self.ask(|database| database.last_move())
    }

    pub fn begin_move(&self, name: String) -> Answer<i64> {
        self.ask(move |database| database.begin_move(&name))
    }

    pub fn note_move(&self, done: Move) {
        self.work(move |database| database.note_move(&done));
    }

    pub fn move_history(&self, number: i64, pages: Vec<OldPage>) -> Answer<usize> {
        self.ask(move |database| database.move_history(number, &pages))
    }

    pub fn move_bookmarks(
        &self,
        number: i64,
        folder: String,
        bookmarks: Vec<Bookmark>,
    ) -> Answer<Brought> {
        self.ask(move |database| database.move_bookmarks(number, &folder, now(), &bookmarks))
    }

    pub fn undo_move(&self, number: i64) -> Answer<()> {
        self.ask(move |database| database.undo_move(number))
    }

    pub fn change_bookmark(&self, bookmark: Bookmark) {
        self.work(move |database| database.change_bookmark(&bookmark));
    }

    pub fn delete_bookmark(&self, id: BookmarkId) {
        self.work(move |database| database.delete_bookmark(id));
    }

    pub fn save_download(&self, download: Download) {
        self.work(move |database| database.save_download(&download));
    }

    /// Remembers what the file of an unfinished download looks like.
    pub fn save_part(&self, download: i64, seen: Seen) {
        self.work(move |database| database.save_part(download, seen));
    }

    pub fn save_fetch(&self, download: i64, fetch: Fetch) {
        self.work(move |database| database.save_fetch(download, &fetch));
    }

    pub fn save_speed(&self, host: String, connections: usize) {
        self.work(move |database| database.save_speed(&host, connections, now()));
    }

    pub fn forget_downloads(&self, ids: Vec<i64>) {
        self.work(move |database| database.forget_downloads(&ids));
    }

    /// Makes up a history of this many pages.
    pub fn fill_for_test(&self, pages: u32) {
        self.work(move |database| database.fill_for_test(pages));
    }

    fn work(&self, work: impl FnOnce(&mut Database) -> Result<()> + Send + 'static) {
        self.send(Request::Work(Box::new(work)));
    }

    fn ask<T: Send + 'static>(
        &self,
        question: impl FnOnce(&mut Database) -> Result<T> + Send + 'static,
    ) -> Answer<T> {
        let (answer, wait) = oneshot::channel();
        self.work(move |database| {
            // For example, the user has typed another letter meanwhile.
            if !answer.is_canceled() {
                let _ = answer.send(question(database)?);
            }
            Ok(())
        });
        wait
    }

    fn send(&self, request: Request) {
        let Some(requests) = &self.requests else {
            return;
        };
        // The thread is gone only after `Storage::close`, or if it panicked.
        if requests.send(request).is_err() {
            tracing::warn!("a change arrived after storage closed");
        }
    }
}

/// Owns the thread. Closing it records that dash ended normally.
pub struct Storage {
    store: Store,
    thread: JoinHandle<()>,
}

impl Storage {
    /// Waits for the saved data, so call it before the interface starts.
    pub fn open(path: PathBuf) -> Result<(Self, Saved)> {
        let (requests, inbox) = mpsc::channel();
        let (loaded, wait) = mpsc::sync_channel(1);
        let thread = std::thread::Builder::new()
            .name("storage".into())
            .spawn(move || match Database::open(&path) {
                Ok((mut database, saved)) => {
                    let _ = loaded.send(Ok(saved));
                    if let Err(error) = database.drop_checks() {
                        tracing::error!(%error, "the history was not cleaned");
                    }
                    run(database, &inbox);
                }
                Err(error) => {
                    let _ = loaded.send(Err(error));
                }
            })?;
        let saved = wait.recv().context("the storage thread stopped")??;
        let store = Store {
            requests: Some(requests),
        };
        Ok((Self { store, thread }, saved))
    }

    pub fn store(&self) -> Store {
        self.store.clone()
    }

    /// Writes everything that is waiting, then marks a normal exit.
    pub fn close(self) {
        self.store.send(Request::Close);
        if self.thread.join().is_err() {
            tracing::error!("the storage thread panicked");
        }
    }
}

fn run(mut database: Database, inbox: &Receiver<Request>) {
    let mut waiting: Option<(Session, Instant)> = None;
    // When to make the next copy. Nothing wakes up if nothing has changed.
    let mut copy: Option<Instant> = None;
    loop {
        if database.has_changed() {
            copy.get_or_insert_with(|| Instant::now() + copy::LATER);
        }
        let due = waiting.iter().map(|(_, due)| *due).chain(copy).min();
        let request = match due {
            Some(due) => inbox.recv_timeout(due.saturating_duration_since(Instant::now())),
            None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let mut closing = false;
        let result = match request {
            Ok(Request::Session(session)) => {
                // Keep the first deadline, or constant changes would never be saved.
                let due = waiting.take().map(|(_, due)| due);
                waiting = Some((session, due.unwrap_or_else(|| Instant::now() + SAVE_DELAY)));
                Ok(())
            }
            Ok(Request::Work(work)) => work(&mut database),
            Ok(Request::Settled(work)) => {
                save_waiting(&mut database, &mut waiting).and_then(|()| work(&mut database))
            }
            Err(RecvTimeoutError::Timeout) if copy.is_some_and(|due| due <= Instant::now()) => {
                copy = None;
                make_copy(&mut database);
                Ok(())
            }
            Err(RecvTimeoutError::Timeout) => save_waiting(&mut database, &mut waiting),
            Ok(Request::Close) => {
                closing = true;
                let saved = save_waiting(&mut database, &mut waiting);
                make_copy(&mut database);
                saved.and_then(|()| database.mark_closed())
            }
            // The app went away without closing, so do not call it a normal exit.
            Err(RecvTimeoutError::Disconnected) => {
                closing = true;
                save_waiting(&mut database, &mut waiting)
            }
        };
        if let Err(error) = result {
            tracing::error!(%error, "saving failed");
        }
        if closing {
            return;
        }
    }
}

fn make_copy(database: &mut Database) {
    if let Err(error) = database.copy() {
        tracing::error!(%error, "no new safe copy; the old one stays");
    }
}

fn save_waiting(database: &mut Database, waiting: &mut Option<(Session, Instant)>) -> Result<()> {
    match waiting.take() {
        Some((session, _)) => database.save_session(&session),
        None => Ok(()),
    }
}

/// For the fuzzer, see `fuzz/README.md`. Not in any normal build.
#[cfg(fuzzing)]
pub fn fuzz(path: &std::path::Path) {
    let Ok((mut database, saved)) = Database::open(path) else {
        return;
    };
    let _ = database.save_session(&saved.session);
    let _ = database.save_setting("a", "b");
    let _ = database.search_history("a");
    let _ = database.bookmarks();
    let _ = database.mark_closed();
}

#[cfg(test)]
mod tests {
    use tabs::{Entry, SavedTab};

    use super::*;

    /// A folder that is removed afterwards.
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            let name = format!("dash-storage-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        pub fn file(&self) -> PathBuf {
            self.0.join("dash.db")
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub fn session(urls: &[&str]) -> Session {
        let tab = |url: &&str| SavedTab {
            url: url.to_string(),
            title: format!("Title of {url}"),
            pinned: *url == "a",
            muted: *url == "b",
            history: ["before", url, "after"]
                .map(|url| Entry {
                    url: url.into(),
                    scroll: (3, 700),
                })
                .into(),
            position: 1,
            awake_mb: (*url == "a").then_some(80),
            draft: Default::default(),
        };
        Session {
            tabs: urls.iter().map(tab).collect(),
            active: urls.len() - 1,
        }
    }

    #[test]
    fn a_private_store_keeps_and_knows_nothing() {
        let store = Store::nothing();
        store.save_session(session(&["a"]));
        store.add_visit("https://a.example/".into(), "A".into());
        let mut answer = store.suggest("a".into(), 5);
        assert!(answer.try_recv().is_err());
    }

    #[test]
    fn a_normal_exit_keeps_everything() {
        let folder = Folder::new("normal");
        let (storage, saved) = Storage::open(folder.file()).unwrap();
        assert_eq!(saved, Saved::default());
        storage.store().save_session(session(&["x"]));
        storage.store().save_session(session(&["a", "b"]));
        storage.store().save_setting("layout", "horizontal");
        let mut camera = Permission {
            origin: "https://a.example".into(),
            device: "camera".into(),
            allowed: false,
        };
        storage.store().save_permission(camera.clone());
        camera.allowed = true;
        storage.store().save_permission(camera.clone());
        storage.close();

        let (storage, saved) = Storage::open(folder.file()).unwrap();
        assert_eq!(saved.session, session(&["a", "b"]));
        assert_eq!(saved.settings["layout"], "horizontal");
        assert_eq!(saved.permissions, [camera]);
        assert_eq!(saved.crashes, 0);
        storage.close();
    }

    #[test]
    fn changes_are_saved_without_closing() {
        let folder = Folder::new("delay");
        let (storage, _) = Storage::open(folder.file()).unwrap();
        storage.store().save_session(session(&["a"]));
        let start = Instant::now();
        // A second connection sees only what was really committed.
        let reader = rusqlite::Connection::open(folder.file()).unwrap();
        let count = || {
            reader
                .query_row("SELECT count(*) FROM tabs", [], |row| row.get::<_, u32>(0))
                .unwrap()
        };
        while count() == 0 {
            assert!(start.elapsed() < Duration::from_secs(5), "never saved");
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(reader);
        storage.close();
    }
}
