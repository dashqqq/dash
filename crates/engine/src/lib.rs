//! The page engine, behind a small interface so that it could be replaced.
//!
//! Everything is "send a command now, receive an event later". No other crate
//! may use WebView2 directly.

mod gate;
mod kinds;
mod local;
mod programs;
mod webview2;

pub use kinds::FileKind;
pub use local::is_local;
pub use programs::scheme as program_scheme;
pub use webview2::WebView2Engine;
pub use webview2::film_part;
pub use webview2::graphics::wait_for_end;

/// Identifies one page view. Never reused while the app runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ViewId(pub u64);

/// A new window that a page asked for. The engine waits for a view to be created
/// for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PopupId(pub u64);

/// A page's request to use a device. The page waits for the answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PermissionId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Device {
    Camera,
    Microphone,
    Location,
    Notifications,
    /// Reading what was copied. Writing needs no question.
    Clipboard,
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

impl Device {
    pub const ALL: [Self; 5] = [
        Self::Camera,
        Self::Microphone,
        Self::Location,
        Self::Notifications,
        Self::Clipboard,
    ];
}

/// Something the engine stores by itself, and can delete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Data {
    /// Its own copy of the history. Open pages also lose the engine's back/forward
    /// list.
    History,
    /// Its own list of downloads, not the files.
    Downloads,
    /// Copies of pages and images, with their addresses. Sign-ins stay.
    Cache,
    /// Cookies and everything else that sites keep. Signs the user out everywhere.
    Sites,
    /// Passwords, names and addresses that the engine saved.
    Forms,
}

/// What the user prefers, for every page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preferences {
    /// Ask sites for their dark or light look. `None` follows Windows.
    pub dark: Option<bool>,
    /// Offer to save passwords. Never in private windows.
    pub passwords: bool,
    /// Fill in names and addresses. Never in private windows.
    pub autofill: bool,
    /// Where downloads go. `None` leaves the folder as it is.
    pub download_dir: Option<std::path::PathBuf>,
    /// Put them into folders in there, by their kind.
    pub sort: bool,
}

/// One of the `Preferences`, to say which one the engine did not take.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Preference {
    Dark,
    Passwords,
    Autofill,
    DownloadFolder,
}

/// A link of a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageLink {
    pub url: String,
    pub words: String,
    /// The site says that it is a file.
    pub is_file: bool,
}

/// Why a page did not load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadProblem {
    /// This PC is not connected to a network.
    Offline,
    /// No server has this name, or it could not be looked up.
    NotFound,
    /// The server refused the connection, or cannot be reached.
    Refused,
    /// The server took too long, or the connection broke.
    Interrupted,
    /// The site could not prove who it is.
    Certificate,
    /// The site says that there is an error, with this number, and sends no page.
    Answer(u16),
    /// The site sends the browser from one address to the next without an end.
    Circles,
    /// The site answered with something that is no page, or with nothing.
    Nonsense,
    /// The ad blocker stopped it.
    Blocked,
    /// The engine shows a page of its own for something else.
    Other,
}

/// What a page or a part of the engine uses.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    pub mb: u32,
    /// Percent of the whole PC since the last measurement, if there was one.
    pub cpu: Option<f32>,
}

/// The processes that belong to no page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    /// dash's own window.
    Dash,
    Engine,
    Graphics,
    /// Network, sound and other helpers.
    Helpers,
    /// Pages without a tab, for example of the ad blocker.
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DownloadId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadCommand {
    Pause,
    /// Also continues a failed download that can be resumed.
    Resume,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadState {
    /// Also while the engine checks a file that has arrived completely.
    Running,
    Paused,
    Done,
    Cancelled,
    Failed {
        why: DownloadFailure,
        can_resume: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadFailure {
    Network,
    Server,
    DiskFull,
    /// The file could not be written.
    File,
    /// A safety check stopped it.
    Unsafe,
    /// The site does not give the file under this address any more.
    Expired,
    /// The site has another version of the file than the part that is here.
    Changed,
    /// The server could not prove who it is.
    Certificate,
    /// The site asks to come back much later.
    Busy,
    /// A film that is protected against copying.
    Protected,
    /// A film of a kind that dash cannot put together.
    Film,
    /// This Windows has no media tools, which films need.
    NoTools,
    Other,
}

pub use speed;
pub use video;

/// What a page plays, as far as it says so.
#[derive(Clone, Debug, PartialEq)]
pub struct FilmSource {
    /// The address of the whole file, if it is one.
    pub file: Option<String>,
    /// Lists of pieces that the page has asked for, the newest first.
    pub lists: Vec<String>,
    /// 0 if the page does not know.
    pub seconds: f64,
}

/// What `LookAtFilm` found: the address, whether it is one file, and what there is.
pub type FilmOffers = (String, bool, Vec<video::save::Offer>);

/// For the one video that the user has chosen to steer from another program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgainCommand {
    /// Takes the only video that the page has begun.
    Arm,
    /// The last ten seconds once more. If it is paused, it pauses again where it was.
    Again,
    /// Pause, or play.
    Toggle,
    Stop,
}

/// What comes of it later.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Again {
    /// It has paused again, so many seconds behind the place.
    Shown { from: f64, to: f64, over: f64 },
    /// The page may not play it by itself. It stands where it was.
    Denied,
    /// This video is over, or another one has taken its place.
    Gone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgainTrouble {
    /// Nothing of it is touched.
    Ad,
    Loading,
    /// It stands at its start.
    Start,
    None,
    /// It is not clear which one is meant.
    Several,
    Protected,
    /// It cannot go back.
    Live,
    Gone,
}

/// A film that is made from pieces.
#[derive(Clone, Debug, PartialEq)]
pub struct Film {
    /// Of the list of its pieces.
    pub url: String,
    pub height: u32,
    /// The host of the page. Decides which cookies go along, and what may be asked.
    pub page: String,
    /// What the page calls it.
    pub name: String,
    pub how: Faster,
}

/// No address of the web begins like this, so no page can pretend to be a film.
const FILM: &str = "dash-film:";

/// The height, the page and the address in what `Film::saved_as` has written.
pub fn film_in(saved: &str) -> Option<(u32, &str, &str)> {
    let (height, rest) = saved.strip_prefix(FILM)?.split_once(' ')?;
    let (page, url) = rest.split_once(' ')?;
    Some((height.parse().ok()?, page, url))
}

/// How a film is written into the list of downloads, so that it can go on later.
pub fn film_as(height: u32, page: &str, url: &str) -> String {
    format!("{FILM}{height} {page} {url}")
}

impl Film {
    pub fn saved_as(&self) -> String {
        film_as(self.height, &self.page, &self.url)
    }
}

/// How dash should fetch a file itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Faster {
    /// The unfinished file, and the notes about it. If both are there, it goes on from them.
    pub part: std::path::PathBuf,
    pub notes: std::path::PathBuf,
    /// What worked for this site before.
    pub connections: Option<usize>,
    pub most: usize,
    /// Bytes per second.
    pub limit: Option<u64>,
    /// The most that this network has reached lately.
    pub line: Option<f64>,
    pub private: bool,
    /// Asked for by the user in dash, not by a page.
    pub by_user: bool,
    /// The page that asked, or empty.
    pub page: String,
}

/// Whether dash may tell the engine to open this address. The engine trusts what dash
/// asks for, so an address that came from a page must not lead to files on this PC or
/// to the engine's own pages, which it would refuse to the page itself.
pub fn may_open(url: &str) -> bool {
    let web = ["http://", "https://", "blob:http://", "blob:https://"];
    let starts = |start: &&str| {
        url.get(..start.len())
            .is_some_and(|begin| begin.eq_ignore_ascii_case(start))
    };
    url == "about:blank" || web.iter().any(starts)
}

/// The answer to "Save as".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chosen {
    pub path: std::path::PathBuf,
    /// Of a page: complete, only its text, or all of it in a single file.
    pub kind: u32,
    /// When the file that is there now was last changed. The user has agreed to replace it.
    pub before: Option<std::time::SystemTime>,
}

/// Whether a file is only something to look at or listen to, judged by its name.
/// Everything else might run as a program.
pub fn is_document(path: &str) -> bool {
    const KINDS: &[&str] = &[
        "7z", "aac", "avi", "avif", "bmp", "bz2", "csv", "docx", "epub", "flac", "gif", "gz",
        "heic", "ics", "jpeg", "jpg", "json", "log", "m4a", "m4v", "md", "mkv", "mov", "mp3",
        "mp4", "mpeg", "mpg", "odp", "ods", "odt", "ogg", "opus", "otf", "pdf", "png", "pptx",
        "rar", "rtf", "srt", "tar", "tif", "tiff", "torrent", "tsv", "ttf", "txt", "vcf", "wav",
        "webm", "webp", "woff", "woff2", "xlsx", "xml", "xz", "yaml", "yml", "zip", "zst", "bin",
    ];
    let name = path.rsplit(['\\', '/']).next().unwrap_or_default();
    // Windows ignores dots and spaces at the end of a name.
    let name = name.trim_end_matches(['.', ' ']);
    name.rsplit_once('.')
        .is_some_and(|(_, kind)| KINDS.contains(&kind.to_ascii_lowercase().as_str()))
}

/// What the ad blocker should do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blocking {
    /// The unpacked extension, or `None` to turn it off.
    pub folder: Option<std::path::PathBuf>,
    /// The files are new, although the engine may know the extension.
    pub again: bool,
    /// Names of sites where nothing is blocked. `None` leaves the list alone.
    pub sites: Option<Vec<String>>,
    /// Where the engine may put a hidden page to work with. Without one, it waits for
    /// the first tab, and `sites` must be `None`.
    pub host: Option<HostWindow>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockState {
    Off,
    On,
    Failed,
}

/// What a page said about itself, all its frames included.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageCheck {
    /// It may hold something the user typed.
    pub unsaved: bool,
    pub pdf: bool,
    /// It can still reach the page that opened it.
    pub linked: bool,
    /// A connection for a call is open.
    pub call: bool,
}

/// What an agent wants to know or do. It decides nothing: whoever sends it has asked the user
/// where that is needed.
#[derive(Clone, Debug, PartialEq)]
pub enum AgentAsk {
    /// The readable text, as a tree for the `markdown` crate.
    Read,
    /// Links, buttons and fields whose name has all of these words.
    Find(String),
    Target(u32),
    /// Puts the cursor into this field.
    Focus(u32),
    /// Chooses an entry of a list.
    Choose(u32, String),
    /// What this field holds. Never a password.
    Held(u32),
    /// What the Enter key would do now.
    Enter,
    /// In heights of the window.
    Scroll(f32),
    Has(String),
    Picture,
    /// A frame around this place: left, top, width, height.
    Mark(Option<[f64; 4]>),
}

/// The page can put anything into the texts.
#[derive(Clone, Debug, PartialEq)]
pub enum AgentSays {
    Nothing,
    Done(bool),
    Tree(Option<String>),
    Items {
        items: Vec<Item>,
        more: u64,
    },
    Target(Box<Target>),
    Enter(Box<Enter>),
    Held(String),
    Scrolled {
        top: f64,
        view: f64,
        height: f64,
    },
    /// A JPEG in base64.
    Picture(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub number: u32,
    pub kind: String,
    pub name: String,
    pub value: String,
    pub off: bool,
    /// In view, without scrolling.
    pub near: bool,
}

/// What pressing something would do, judged by everything around the place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Enter {
    pub url: String,
    pub name: String,
    pub kind: String,
    /// A password, a code or a card number.
    pub secret: bool,
    /// Everything that is written on it, or said about it to screen readers.
    pub words: String,
    pub submit: bool,
    pub download: bool,
    /// It chooses a file to upload.
    pub file: bool,
    /// It is part of another page inside this one.
    pub frame: bool,
    pub href: String,
    /// Where the form goes.
    pub form: String,
    /// Names and values of what is filled in. Passwords are not in it.
    pub fields: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Target {
    pub meaning: Enter,
    pub x: i32,
    pub y: i32,
    /// Left, top, width, height.
    pub place: [f64; 4],
    pub text: bool,
    pub off: bool,
    /// Nothing lies above it.
    pub free: bool,
    pub over: String,
}

/// What pages may do by themselves in an agent's window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Guard {
    /// Nothing that sends, except after a question.
    #[default]
    Closed,
    /// The user has said yes to one step on this page, which sends to this host and port. For
    /// a few seconds.
    Step(ViewId, String),
    /// The user is at it.
    Open,
}

/// Something that waits for the user's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HoldId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Held {
    /// A form or anything else that is sent and opens a page.
    Send,
    /// A file with this name.
    Download(String),
}

/// A native window handle that views are placed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HostWindow(pub isize);

/// Position inside the host window, in physical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// A key press offered to dash before the page sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyChord {
    pub virtual_key: u32,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

#[derive(Debug, PartialEq)]
pub enum EngineCommand {
    Create {
        id: ViewId,
        host: HostWindow,
        url: String,
        rect: ViewRect,
        visible: bool,
        /// Makes this view the window a page asked for, keeping its link to that
        /// page. The engine then opens the address itself.
        popup: Option<PopupId>,
        /// In the profile that exists only in memory. All such views share it, and it
        /// is gone when the last of them closes.
        private: bool,
    },
    View(ViewId, ViewCommand),
    /// Who takes selected steps in the menu of a page, by name. At first nobody does.
    Helper(Option<String>),
    /// Only with `EngineOptions::guarded`.
    Guard(Guard),
    /// The user has agreed to this site on their own network.
    AllowLocal(String),
    /// Answers `EngineEvent::Held`.
    AnswerHold(HoldId, bool),
    Destroy(ViewId),
    /// Stops every download that a private window has begun and deletes what is there of it.
    /// Send this before the window closes. Answered by `DownloadsEnded`.
    EndDownloads(HostWindow),
    /// The pages in it have gone with it.
    WindowClosed(HostWindow),
    /// Answers `EngineEvent::PermissionRequested`.
    AnswerPermission(PermissionId, bool),
    /// Answered by `MemoryMeasured`.
    MeasureMemory,
    Download(DownloadId, DownloadCommand),
    /// Answers `DownloadPlaced`, with the same.
    PlaceDownload(u64, Option<std::path::PathBuf>),
    /// Answers `SaveChosen`, with the same.
    FinishSave(u64, Option<Chosen>),
    /// Tries to get a download faster than the engine does. Answered by `DownloadFaster` or
    /// `DownloadNotFaster`.
    Hurry(DownloadId, Faster),
    /// Asks the site what there is of this film. Answered by `FilmRead`.
    LookAtFilm {
        view: ViewId,
        source: FilmSource,
        private: bool,
    },
    /// Nobody waits for `FilmRead` any more.
    StopLooking(ViewId),
    /// Answers `FilmPulse`.
    LookAfterFilm(DownloadId),
    /// Saves a film. From then on it is a download that dash itself fetches, and the number
    /// stands for the page that it seems to come from.
    SaveFilm(ViewId, Film),
    /// Answers `DownloadPulse`.
    LookAtDownload(DownloadId),
    /// Bytes per second. Only for one that dash itself fetches.
    LimitDownload(DownloadId, Option<u64>),
    /// The next download appears in the engine's own list, where the user can
    /// answer a safety warning.
    RevealNextDownload,
    /// Answered by `DataCleared`. Without a page, the engine needs a window for a hidden one.
    Clear(Data, Option<HostWindow>),
    Prefer(Preferences),
    /// From now on the engine shows its own warning for this host and port, where the
    /// user can go on. Until dash ends.
    ShowCertificateWarning(String),
    /// Answered by `BlockingChanged`.
    Block(Blocking),
    /// Forget what the engine itself saved about sites that wanted something.
    ResetPermissions,
    /// Answers `EngineEvent::lets_pages_go`.
    LetPagesGo,
    /// Send this every few seconds, to finish closing views.
    Tidy,
    /// Drops every view and the engine itself, after `EngineEvent::EngineFailed`.
    /// The next `Create` starts a new one.
    Reset,
}

/// A name and password for a site, such as "https://example.com".
#[derive(Clone, PartialEq)]
pub struct Login {
    pub site: String,
    pub name: String,
    pub password: String,
    /// Other sites that the user lets the form send it to, as `Filled::Elsewhere` named them.
    pub agreed: String,
}

impl Drop for Login {
    fn drop(&mut self) {
        wipe(&mut std::mem::take(&mut self.password).into_bytes());
    }
}

/// Writes zeros that the compiler may not leave out.
fn wipe<T: Default>(items: &mut [T]) {
    for item in items.iter_mut() {
        // SAFETY: A valid reference. What was there is only a number.
        unsafe { std::ptr::write_volatile(item, T::default()) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Neither the name nor the password may end up in a log.
impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Login")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Filled {
    Password,
    /// The page asks for the name first.
    Name,
    /// There is no place for it.
    Nothing,
    /// The page is of another site by now. Nothing was filled in.
    Moved,
    /// The form would send it without encryption. Nothing was filled in.
    Readable,
    /// The form would send it to these other sites. Nothing was filled in.
    Elsewhere(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ViewCommand {
    /// Only for tests: the process of the page fails, or with `true` the one that draws.
    Fail(bool),
    /// What it uses of the camera, the microphone and the screen.
    AskCapture,
    Navigate(String),
    /// This view only fetches a file: also one that the engine would rather show.
    /// The page from which the user wants it, or nothing.
    SaveEverything(String),
    Reload,
    /// Fetches everything again, also what is kept from the last time.
    ReloadFresh,
    /// The engine asks where to, and in which form.
    SavePage,
    Stop,
    Back,
    Forward,
    SetMuted(bool),
    /// 1.0 is normal size.
    SetZoom(f64),
    Print,
    OpenDevTools,
    /// The engine's own list, with safety warnings to answer.
    ShowDownloadWarnings {
        /// Whether the list gets the keyboard, for somebody who works without a mouse.
        keyboard: bool,
    },
    /// Starts a new search. Answered by `FindResult`.
    Find(String),
    FindStep {
        forward: bool,
    },
    StopFind,
    SetRect(ViewRect),
    SetVisible(bool),
    SetLowMemory(bool),
    /// Best effort. The view must be hidden. Answered by `SuspendFinished`.
    Suspend,
    Resume,
    /// Closes the page unless the user decides to stay. Answered by
    /// `CloseRequested`, or by `ClosePrompt` and perhaps `CloseRefused`.
    TryClose,
    /// Would the page ask "Leave this page?" now? Closes nothing and shows nothing.
    /// Answered by `LeaveAnswered`.
    AskLeave,
    /// Answered by `Checked`.
    Check,
    /// Answered by `ScrollRead`.
    ReadScroll,
    /// The few words that are selected, for a search in the page. Answered by `WordsRead`.
    ReadWords,
    /// What the page shows, or only what is selected. Answered by `PageRead`.
    ReadPage {
        selected: bool,
    },
    /// Looks for a video that can be saved. Answered by `FilmFound`.
    FindFilm,
    /// The addresses that the page links to. Answered by `LinksRead`.
    ReadLinks,
    /// Fills in a login if the page is exactly of its site. Answered by `LoginFilled`.
    Fill(Login),
    /// Was the last click one that opens links in the background? Answered by
    /// `ClickWas`.
    AskClick,
    /// Moves the keyboard into the page, to its first or last control.
    FocusEnd {
        forward: bool,
    },
    /// Behave as if this PC had no network. For tests.
    PretendOffline(bool),
    RestoreScroll(i32, i32),
    /// Report videos that play in the current document. Answered by `VideoChanged`,
    /// now and at every change.
    WatchVideo,
    /// Answered by `ColorsRead`.
    ReadColors,
    /// Answered by `AgainDone`, and later perhaps by `AgainTold`.
    Again(AgainCommand),
    /// How the video stands, answered by `AgainStands`. For tests.
    AskAgain,
    /// Answers the page's "Leave this page?" like a button in it. For tests.
    AnswerLeave(bool),
    /// Presses one key: a character, "Backspace" or "Enter". For agents and tests.
    PressKey(String),
    /// Types into the page like the keyboard does. For agents and tests.
    InsertText(String),
    /// Clicks at this place in the page. For tests.
    ClickAt {
        x: i32,
        y: i32,
        middle: bool,
    },
    /// Answered by `AgentSays`, with the same number.
    Agent(u64, AgentAsk),
    /// Clicks there like the mouse does.
    Press(i32, i32),
    /// Forget every back/forward entry except the current one.
    ResetHistory,
    Focus,
    HostMoved,
    /// Compares where the page is drawn with where it should be. See `EngineEvent::may_be_astray`.
    CorrectPlace,
}

/// Average red, green and blue at the left, the top and the right of a video.
pub type Colors = [[u8; 3]; 3];

/// What the user chose in the menu of a page. The addresses come from the page.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuChoice {
    OpenLink(String),
    OpenPrivately(String),
    OpenPicture(String),
    /// Searches for the words that are selected.
    Search(String),
    /// The selected text for the companion, line by line, or nothing if it is far too much.
    Give(Option<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum EngineEvent {
    /// The engine could not start, or stopped. No view works any more.
    EngineFailed(String),
    Created(ViewId),
    CreateFailed(ViewId, String),
    TitleChanged(ViewId, String),
    UrlChanged(ViewId, String),
    /// `true` if the page went on by itself, without the user or dash.
    LoadStarted(ViewId, bool),
    /// The address whose content the view now shows. Empty for an error page.
    ContentArrived(ViewId, String),
    /// The page is complete enough to be scrolled.
    DomReady(ViewId),
    LoadFinished {
        id: ViewId,
        ok: bool,
        /// Only with `ok: false`, and not for pages that a server sent with an error.
        problem: Option<LoadProblem>,
    },
    SuspendFinished {
        id: ViewId,
        ok: bool,
    },
    GotFocus(ViewId),
    /// The engine shows its own list with a warning about a file, and has taken the keyboard for
    /// it. Not if the user opened the list with the keyboard.
    WarningCame(ViewId),
    /// The user pressed Tab past the last (or first) item in the page.
    FocusLeft {
        id: ViewId,
        forward: bool,
    },
    Shortcut(ViewId, KeyChord),
    /// One of the rows that dash adds to the menu of a page.
    MenuChosen(ViewId, MenuChoice),
    /// The page wants to give this address to another program. The engine has not done it.
    ProgramWanted {
        id: ViewId,
        url: String,
        /// The site that asks, or nothing.
        origin: String,
        /// After a click or key of the user.
        by_user: bool,
    },
    /// The process showing this page stopped. Its view stays, but is empty.
    PageCrashed(ViewId),
    /// The process that draws all pages ended by itself. The engine starts another one.
    GraphicsFailed,
    /// The whole back/forward list, as entry numbers and addresses.
    HistoryChanged {
        id: ViewId,
        entries: Vec<(i64, String)>,
        at: usize,
    },
    /// A PNG image, or `None` if the page has no icon.
    IconChanged(ViewId, Option<Vec<u8>>),
    AudioChanged {
        id: ViewId,
        playing: bool,
    },
    ZoomChanged(ViewId, f64),
    /// The page entered or left fullscreen, for example a video.
    FullscreenChanged {
        id: ViewId,
        fullscreen: bool,
    },
    /// The user clicked something that opens a new window.
    PopupRequested {
        opener: ViewId,
        popup: PopupId,
        url: String,
        background: bool,
    },
    /// A page tried to open a window by itself. The engine refused.
    PopupBlocked {
        opener: ViewId,
        url: String,
    },
    /// The page closed itself, or agreed to be closed.
    CloseRequested(ViewId),
    /// The page asks "Leave this page?". The user must see it to answer.
    ClosePrompt(ViewId),
    /// The user chose to stay.
    CloseRefused(ViewId),
    /// `None` if the page could not answer.
    LeaveAnswered(ViewId, Option<bool>),
    /// `None` if any part of the page could not answer.
    Checked(ViewId, Option<PageCheck>),
    /// A large video plays in view, or no longer does.
    VideoChanged(ViewId, bool),
    /// Any video of some size began to play, also one that nobody watches.
    VideoBegan(ViewId),
    /// Nothing, or why it did not work.
    AgainDone(ViewId, AgainCommand, Option<AgainTrouble>),
    AgainTold(ViewId, Again),
    AgainStands(ViewId, String),
    /// `None` if there is no video that can be read.
    ColorsRead(ViewId, Option<Colors>),
    /// Nothing if there are none, too many, or they are in a field.
    /// With the spaces around them, because the engine begins to search elsewhere then.
    WordsRead(ViewId, Option<String>),
    /// The page as a tree, for the `markdown` crate. `None` if there is nothing, or the
    /// page does not answer. The page can put anything in it.
    PageRead {
        id: ViewId,
        selected: bool,
        tree: Option<String>,
    },
    LoginFilled(ViewId, Filled),
    /// `None` if the page does not answer. It can put anything in the words.
    LinksRead(ViewId, Option<Vec<PageLink>>),
    /// What the page plays, if it can be saved.
    FilmFound(ViewId, Option<FilmSource>),
    FilmRead(ViewId, Result<FilmOffers, video::Trouble>),
    /// Must be answered by `LookAfterFilm`, because it comes from another thread.
    FilmPulse(ViewId, DownloadId),
    /// `SaveFilm` could not even begin.
    FilmRefused(ViewId),
    /// Where a download can go. Answer with `PlaceDownload`.
    DownloadPlaced(u64, Option<std::path::PathBuf>),
    /// Where the user wants something saved. Answer with `FinishSave`.
    SaveChosen(u64, Option<Chosen>),
    ScrollRead {
        id: ViewId,
        url: String,
        scroll: (i32, i32),
    },
    PermissionRequested {
        id: ViewId,
        permission: PermissionId,
        origin: String,
        device: Device,
    },
    /// An older profile held this answer. dash keeps it from now on.
    PermissionFound {
        origin: String,
        device: Device,
        allowed: bool,
    },
    /// Only with `EngineOptions::guarded`: a name that looks like one on the internet leads to
    /// this place on the user's network. There was no connection.
    LeadsInside {
        site: String,
        place: std::net::IpAddr,
    },
    /// The page may use the camera, the microphone or the screen from now on.
    CaptureStarted(ViewId, Capture),
    /// Answers `ViewCommand::AskCapture`: what it uses now. `None` if dash cannot tell.
    CaptureSeen(ViewId, Option<Capture>),
    DownloadStarted {
        id: DownloadId,
        view: ViewId,
        url: String,
        path: String,
        /// The process that writes the file.
        writer: u32,
    },
    DownloadChanged {
        id: DownloadId,
        state: DownloadState,
        received: i64,
        /// `None` if the server did not say.
        total: Option<i64>,
    },
    /// Something happened to a download that dash itself fetches. Must be answered by
    /// `LookAtDownload`, because it comes from another thread.
    DownloadPulse(DownloadId),
    /// dash itself fetches it, and this is how it is.
    DownloadFaster(DownloadId, speed::Status),
    /// The engine goes on alone. With `Trouble::Changed`, the part that was there is of
    /// another version.
    DownloadNotFaster(DownloadId, Option<speed::Trouble>),
    /// The file has this name in the end.
    DownloadNamed(DownloadId, String),
    MemoryMeasured {
        /// Estimated, because pages can share a process.
        pages: Vec<(ViewId, Usage)>,
        parts: Vec<(Part, Usage)>,
        /// Developer tools are open for at least one page.
        devtools: bool,
        /// Whether pages are drawn by the graphics card. `None` if that is not known.
        card: Option<bool>,
    },
    AgentSays(ViewId, u64, AgentSays),
    /// Waits for `AnswerHold`. The address is where it goes, or where a file is from.
    Held {
        id: ViewId,
        hold: HoldId,
        what: Held,
        url: String,
    },
    /// A page wanted to send something by itself, and could not.
    HeldBack(ViewId, String),
    /// A page wanted to go to this site on the user's own network, and could not.
    LocalRefused(ViewId, String),
    BlockingChanged(BlockState),
    /// What the engine does not take of `Preferences`, of all that it was last told. Empty if
    /// everything is in force again.
    PreferencesRefused(Vec<Preference>),
    /// Nothing is left of the downloads of this window, or the engine could not delete it yet.
    DownloadsEnded(HostWindow),
    DataCleared(Data, bool),
    /// The user clicked with the middle button, or held Ctrl, just now.
    ClickWas {
        id: ViewId,
        aside: bool,
    },
    /// The certificate of this address is not valid.
    CertificateError(ViewId, String),
    /// `active` counts from 1, and is 0 if nothing is selected.
    FindResult {
        id: ViewId,
        active: u32,
        count: u32,
    },
}

impl EngineEvent {
    /// The view it is about, if it is about one.
    pub fn view(&self) -> Option<ViewId> {
        match self {
            Self::EngineFailed(_)
            | Self::PermissionFound { .. }
            | Self::LeadsInside { .. }
            | Self::DownloadChanged { .. }
            | Self::DownloadPulse(_)
            | Self::DownloadFaster(..)
            | Self::DownloadNotFaster(..)
            | Self::DownloadNamed(..)
            | Self::DownloadPlaced(..)
            | Self::SaveChosen(..)
            | Self::BlockingChanged(_)
            | Self::PreferencesRefused(_)
            | Self::DownloadsEnded(_)
            | Self::DataCleared(..)
            | Self::GraphicsFailed
            | Self::MemoryMeasured { .. } => None,
            Self::Created(id)
            | Self::CreateFailed(id, _)
            | Self::TitleChanged(id, _)
            | Self::UrlChanged(id, _)
            | Self::LoadStarted(id, _)
            | Self::ContentArrived(id, _)
            | Self::DomReady(id)
            | Self::LoadFinished { id, .. }
            | Self::SuspendFinished { id, .. }
            | Self::GotFocus(id)
            | Self::WarningCame(id)
            | Self::FocusLeft { id, .. }
            | Self::Shortcut(id, _)
            | Self::MenuChosen(id, _)
            | Self::ProgramWanted { id, .. }
            | Self::PageCrashed(id)
            | Self::HistoryChanged { id, .. }
            | Self::IconChanged(id, _)
            | Self::AudioChanged { id, .. }
            | Self::ZoomChanged(id, _)
            | Self::FullscreenChanged { id, .. }
            | Self::PopupRequested { opener: id, .. }
            | Self::PopupBlocked { opener: id, .. }
            | Self::CloseRequested(id)
            | Self::ClosePrompt(id)
            | Self::CloseRefused(id)
            | Self::LeaveAnswered(id, _)
            | Self::Checked(id, _)
            | Self::VideoChanged(id, _)
            | Self::VideoBegan(id)
            | Self::AgainDone(id, ..)
            | Self::AgainTold(id, _)
            | Self::AgainStands(id, _)
            | Self::ColorsRead(id, _)
            | Self::WordsRead(id, _)
            | Self::PageRead { id, .. }
            | Self::LoginFilled(id, _)
            | Self::LinksRead(id, _)
            | Self::FilmFound(id, _)
            | Self::FilmRead(id, _)
            | Self::FilmPulse(id, _)
            | Self::FilmRefused(id)
            | Self::AgentSays(id, ..)
            | Self::Held { id, .. }
            | Self::HeldBack(id, _)
            | Self::LocalRefused(id, _)
            | Self::ScrollRead { id, .. }
            | Self::PermissionRequested { id, .. }
            | Self::CaptureStarted(id, _)
            | Self::CaptureSeen(id, _)
            | Self::DownloadStarted { view: id, .. }
            | Self::CertificateError(id, _)
            | Self::ClickWas { id, .. }
            | Self::FindResult { id, .. } => Some(*id),
        }
    }

    /// A page may have waited for this. Answer it with `EngineCommand::LetPagesGo`.
    pub fn lets_pages_go(&self) -> bool {
        matches!(self, Self::BlockingChanged(_) | Self::DataCleared(..))
    }

    /// After these, the engine may have left a page beside its place. Answer them with
    /// `ViewCommand::CorrectPlace`.
    pub fn may_be_astray(&self) -> Option<ViewId> {
        match self {
            Self::Created(id)
            | Self::ContentArrived(id, _)
            | Self::DomReady(id)
            | Self::LoadFinished { id, .. }
            | Self::SuspendFinished { id, .. }
            | Self::GotFocus(id) => Some(*id),
            _ => None,
        }
    }
}

pub struct EngineOptions {
    pub profile_dir: std::path::PathBuf,
    /// Inspect every request without changing it, to time the cost of blocking.
    pub probe_requests: bool,
    /// Let the graphics card draw pages. The user can turn it off if it fails.
    pub graphics_card: bool,
    /// Give pages a made-up camera and microphone, for tests.
    pub fake_devices: bool,
    /// Play no sound, for tests.
    pub mute: bool,
    /// Where downloads go, if not to the user's usual folder. For tests.
    pub download_dir: Option<std::path::PathBuf>,
    /// Returns true for keys that belong to dash and not to the page. This runs
    /// while the browser process waits, so it must be quick.
    pub claims_key: fn(KeyChord) -> bool,
    /// For an agent: pages can send, download and use devices only as `Guard` says.
    pub guarded: bool,
    /// For tests of a guarded window: where some names lead.
    pub names: std::collections::HashMap<String, std::net::IpAddr>,
    /// A test beside someone who works: no page may take the keyboard.
    pub quiet: bool,
}

/// Must be used on the UI thread, and never from inside a UI framework update:
/// the engine can call back into the window procedure during a command.
pub trait BrowserEngine {
    fn execute(&self, command: EngineCommand);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_of_the_web_are_opened() {
        for good in ["http://a/", "HTTPS://a/", "about:blank", "blob:https://a/1"] {
            assert!(may_open(good), "{good}");
        }
        for bad in [
            "",
            "file:///C:/Windows/win.ini",
            "blob:file:///C:/",
            "javascript:alert(1)",
            "data:text/html,x",
            "edge://settings",
            "about:flags",
            "chrome-extension://x/",
            "view-source:https://a/",
            " file:///C:/",
            "\\\\server\\share",
            "ms-settings:",
            "é",
        ] {
            assert!(!may_open(bad), "{bad}");
        }
    }

    #[test]
    fn only_harmless_files_are_documents() {
        for name in ["C:\\a b\\x.PDF", "photo.tar.gz", "a.exe.txt"] {
            assert!(is_document(name), "{name}");
        }
        // Pages and drawings can contain scripts, and shortcuts can start anything.
        for name in [
            "x.exe",
            "x.pdf.exe",
            "x.exe.",
            "x.exe ",
            "x",
            "x.lnk",
            "x.html",
            "x.svg",
            "x.docm",
            "x.iso",
            "C:\\a.pdf\\x",
            "",
        ] {
            assert!(!is_document(name), "{name}");
        }
    }
}

/// For the fuzzer, see `fuzz/README.md`. Not in any normal build.
#[cfg(fuzzing)]
pub use gate::fuzz as fuzz_gate;
