//! Lets dash's own downloader (`speed`) take over a download that WebView2 has begun.
//!
//! WebView2 begins every download as usual. For a large file dash asks the same server for
//! the same file. Only when that has brought bytes of a file with the same size, and the
//! server can give single pieces, WebView2's own download is ended. If anything is different,
//! dash's try ends instead, and nobody notices.
//!
//! A thread of its own does everything that touches the disk or the network. It never sees
//! WebView2: it asks for cookies through `Talk`, and `pulse` makes the interface look.

use std::{
    collections::HashMap,
    fs::OpenOptions,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};

use futures::channel::mpsc::UnboundedSender;
use speed::{Disk, Ending, Job, Order, Protocol, Status, Trouble};
use webview2_com::{GetCookiesCompletedHandler, Microsoft::Web::WebView2::Win32::*};
use windows::{
    Networking::Connectivity::NetworkInformation,
    Win32::{
        Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
        UI::Shell::{AttachmentServices, IAttachmentExecute},
    },
    core::{HSTRING, Interface, Result},
};

use super::{Shared, authority, read_string};
use crate::{DownloadId, EngineEvent, Faster};

/// How often the interface hears about it.
const PULSE: Duration = Duration::from_millis(250);
/// A page that is busy answers later than this only if something is wrong.
const COOKIES: Duration = Duration::from_secs(5);

/// What the interface wants from the thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Wish {
    Run,
    /// Stop, and keep what is there.
    Pause,
    /// Stop, and delete what is there.
    Drop,
}

/// How far the thread is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    Running,
    Paused,
    /// All of it is here and has its name.
    Done(PathBuf),
    /// A safety check of Windows did not let it pass.
    Unsafe,
    Failed(Trouble),
}

struct State {
    wish: Wish,
    stage: Stage,
    job: Option<Job>,
    /// WebView2's own download has been ended.
    taken: bool,
    questions: Vec<(String, mpsc::Sender<String>)>,
    /// In memory only, for the case that no page is open that could be asked.
    cookies: HashMap<String, String>,
}

struct Talk {
    state: Mutex<State>,
    changed: Condvar,
}

impl Talk {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Everything the thread needs besides `Talk`.
#[derive(Clone)]
struct Work {
    id: DownloadId,
    url: String,
    agent: String,
    size: u64,
    /// The name of the whole file, as WebView2 chose it.
    path: PathBuf,
    how: Faster,
    events: UnboundedSender<EngineEvent>,
}

pub(super) struct Fast {
    talk: Arc<Talk>,
    work: Work,
}

impl Drop for Fast {
    /// The engine or dash ends. What is there can be continued later.
    fn drop(&mut self) {
        let mut state = self.talk.lock();
        if state.wish == Wish::Run {
            // Nothing is worth keeping as long as WebView2 does the work.
            // And nobody can go on with a private one.
            let keeps = state.taken && !self.work.how.private;
            state.wish = if keeps { Wish::Pause } else { Wish::Drop };
        }
        drop(state);
        self.talk.changed.notify_all();
    }
}

impl Fast {
    fn begin(work: Work) -> Self {
        let state = State {
            wish: Wish::Run,
            stage: Stage::Running,
            job: None,
            taken: false,
            questions: Vec::new(),
            cookies: HashMap::new(),
        };
        let talk = Arc::new(Talk {
            state: Mutex::new(state),
            changed: Condvar::new(),
        });
        let fast = Self { talk, work };
        fast.spawn();
        fast
    }

    fn spawn(&self) {
        let (talk, work) = (self.talk.clone(), self.work.clone());
        thread::spawn(move || run(&talk, &work));
    }

    pub fn size(&self) -> u64 {
        self.work.size
    }

    /// What dash itself writes for it.
    pub fn files(&self) -> [PathBuf; 2] {
        [self.work.how.part.clone(), self.work.how.notes.clone()]
    }

    pub fn is_taken(&self) -> bool {
        self.talk.lock().taken
    }

    pub fn take(&self) {
        self.talk.lock().taken = true;
        self.talk.changed.notify_all();
    }

    pub fn wish(&self, wish: Wish) {
        let mut state = self.talk.lock();
        state.wish = wish;
        // Nobody is there to hear it.
        let again = wish == Wish::Run && !matches!(state.stage, Stage::Running | Stage::Done(_));
        if again {
            state.stage = Stage::Running;
        }
        let over = !matches!(state.stage, Stage::Running | Stage::Done(_));
        drop(state);
        self.talk.changed.notify_all();
        if again || (wish == Wish::Drop && over) {
            self.spawn();
        }
    }

    pub fn limit(&mut self, limit: Option<u64>) {
        self.work.how.limit = limit;
        if let Some(job) = &self.talk.lock().job {
            job.limit(limit);
        }
    }

    pub fn now(&self) -> (Stage, Option<Status>) {
        let (stage, job) = {
            let state = self.talk.lock();
            (state.stage.clone(), state.job.clone())
        };
        (stage, job.map(|job| job.status()))
    }
}

fn run(talk: &Arc<Talk>, work: &Work) {
    loop {
        // Not in the `match` itself, which would keep the lock until its end.
        let wish = talk.lock().wish;
        let stage = match wish {
            Wish::Drop => {
                clean(work);
                return;
            }
            Wish::Pause => Stage::Paused,
            Wish::Run => fetch(talk, work),
        };
        let mut state = talk.lock();
        state.job = None;
        let again = match state.wish {
            Wish::Drop => !matches!(stage, Stage::Done(_)),
            // The user went on before the pause had begun.
            Wish::Run => stage == Stage::Paused,
            Wish::Pause => false,
        };
        if !again {
            state.stage = stage;
            drop(state);
            pulse(work);
            return;
        }
    }
}

/// Whether this PC is on the internet over Wi-Fi. Not on the UI thread: it can take a moment.
fn is_wifi() -> bool {
    let profile = NetworkInformation::GetInternetConnectionProfile();
    profile
        .and_then(|profile| profile.IsWlanConnectionProfile())
        .unwrap_or(false)
}

fn pulse(work: &Work) {
    let _ = work
        .events
        .unbounded_send(EngineEvent::DownloadPulse(work.id));
}

/// Deletes what dash itself has written. Both names are its own.
fn clean(work: &Work) {
    for file in [&work.how.part, &work.how.notes] {
        if let Err(error) = std::fs::remove_file(file)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(kind = ?error.kind(), "a part could not be deleted");
        }
    }
}

fn fetch(talk: &Arc<Talk>, work: &Work) -> Stage {
    let failed = |error: &io::Error| {
        tracing::warn!(kind = ?error.kind(), "a part could not be opened");
        Stage::Failed(Trouble::File)
    };
    if !work.how.part.exists() {
        if let Some(folder) = work.how.notes.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        // Whatever the notes say, it is about another file.
        let _ = std::fs::remove_file(&work.how.notes);
        // Fails if the name is taken meanwhile.
        let mut options = OpenOptions::new();
        if let Err(error) = options.write(true).create_new(true).open(&work.how.part) {
            return failed(&error);
        }
    }
    let (disk, known) = match Disk::open(&work.how.part, &work.how.notes) {
        Ok(opened) => opened,
        Err(error) => return failed(&error),
    };
    let asked = (talk.clone(), work.clone());
    let order = Order {
        url: work.url.clone(),
        agent: work.agent.clone(),
        referrer: work.how.page.clone(),
        cookies: Arc::new(move |url| cookies(&asked.0, &asked.1, url)),
        store: Some(Arc::new(disk)),
        known,
        size: Some(work.size),
        page: work
            .path
            .extension()
            .is_some_and(|it| it.eq_ignore_ascii_case("html") || it.eq_ignore_ascii_case("htm")),
        connections: work.how.connections,
        most: work.how.most,
        line: work.how.line,
        wifi: is_wifi(),
        best: Protocol::Two,
        private: work.how.private,
    };
    let (sender, over) = mpsc::channel();
    let job = speed::start(order, move |ending| {
        let _ = sender.send(ending);
    });
    job.limit(work.how.limit);
    talk.lock().job = Some(job.clone());
    let ending = loop {
        match over.recv_timeout(PULSE) {
            Ok(ending) => break ending,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if talk.lock().wish != Wish::Run {
                    job.stop();
                }
                pulse(work);
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break Ending::Failed(Trouble::File),
        }
    };
    match ending {
        Ending::Stopped => Stage::Paused,
        Ending::Failed(trouble) => Stage::Failed(trouble),
        Ending::Whole => {
            pulse(work);
            // The interface first ends WebView2's download, which frees the name.
            let state = talk.lock();
            let waits = |state: &mut State| !state.taken && state.wish == Wish::Run;
            let state = talk.changed.wait_while(state, waits);
            let state = state.unwrap_or_else(PoisonError::into_inner);
            // Paused or not, there is nothing left to wait for.
            if !state.taken || state.wish == Wish::Drop {
                return Stage::Paused;
            }
            drop(state);
            let stage = finish(&work.how.part, &work.path, &work.url, work.how.private);
            match stage {
                Stage::Done(_) => _ = std::fs::remove_file(&work.how.notes),
                Stage::Unsafe => clean(work),
                _ => {}
            }
            stage
        }
    }
}

/// Asks the interface, which asks the browser. Only for this request and never written down.
fn cookies(talk: &Talk, work: &Work, url: &str) -> String {
    let (sender, answer) = mpsc::channel();
    talk.lock().questions.push((url.to_owned(), sender));
    pulse(work);
    let answer = answer.recv_timeout(COOKIES);
    let mut state = talk.lock();
    match answer {
        Ok(cookies) => {
            state.cookies.insert(url.to_owned(), cookies.clone());
            cookies
        }
        Err(_) => state.cookies.get(url).cloned().unwrap_or_default(),
    }
}

/// Lets Windows check the file and mark it as "from the internet", and gives it its name.
pub(super) fn finish(part: &Path, path: &Path, url: &str, private: bool) -> Stage {
    // First the check: a file with its real name has always been checked.
    match check(part, url, private) {
        Ok(true) => {}
        Ok(false) => return Stage::Unsafe,
        Err(error) => {
            tracing::warn!(%error, "Windows could not check a file");
            // At least the mark, so that Windows asks before it opens anything dangerous.
            let mut mark = part.to_owned().into_os_string();
            mark.push(":Zone.Identifier");
            if let Err(error) = std::fs::write(mark, "[ZoneTransfer]\r\nZoneId=3\r\n") {
                // Some disks cannot keep a mark. Chromium accepts that too.
                tracing::warn!(kind = ?error.kind(), "a file could not be marked");
            }
        }
    }
    give_name(part, path)
}

/// The engine keeps the name with an empty file until its own download has ended. On a busy PC
/// that can be after dash has the whole file, which would then be called "… (1)".
fn give_name(part: &Path, path: &Path) -> Stage {
    const PATIENCE: Duration = Duration::from_secs(3);
    let since = Instant::now();
    let mut number = 0;
    while number < 100 {
        let name = numbered(path, number);
        match rename(part, &name) {
            Ok(()) => return Stage::Done(name),
            Err(_) if number == 0 && is_empty(&name) && since.elapsed() < PATIENCE => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) if name.exists() => number += 1,
            // It has just gone.
            Err(_) if number == 0 && since.elapsed() < PATIENCE && part.exists() => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => {
                tracing::warn!(%error, "a finished file could not get its name");
                break;
            }
        }
    }
    Stage::Failed(Trouble::File)
}

fn is_empty(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|it| it.is_file() && it.len() == 0)
}

/// "a (2).zip" for the second one, and so on.
pub(super) fn numbered(path: &Path, number: u32) -> PathBuf {
    if number == 0 {
        return path.to_owned();
    }
    let text =
        |part: Option<&std::ffi::OsStr>| part.unwrap_or_default().to_string_lossy().into_owned();
    let (stem, kind) = (text(path.file_stem()), text(path.extension()));
    path.with_file_name(match kind.is_empty() {
        true => format!("{stem} ({number})"),
        false => format!("{stem} ({number}).{kind}"),
    })
}

/// Never replaces a file.
fn rename(from: &Path, to: &Path) -> Result<()> {
    let (from, to) = (HSTRING::from(from), HSTRING::from(to));
    // SAFETY: Both strings outlive the call.
    unsafe { MoveFileExW(&from, &to, MOVE_FILE_FLAGS(0)) }
}

/// Returns whether the file may stay. An error means that nobody could check it.
fn check(part: &Path, url: &str, private: bool) -> Result<bool> {
    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: Belongs to the successful `CoInitializeEx` of this thread.
            unsafe { CoUninitialize() };
        }
    }
    // SAFETY: This thread is dash's own, and has not used COM before or has ended it.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
    let _com = Com;
    let source = match private {
        // Chromium writes the same for files from private windows.
        true => "about:internet",
        false => url,
    };
    // SAFETY: A live object on this thread. All strings outlive their calls.
    unsafe {
        let service: IAttachmentExecute =
            CoCreateInstance(&AttachmentServices, None, CLSCTX_INPROC_SERVER)?;
        service.SetSource(&HSTRING::from(source))?;
        service.SetLocalPath(&HSTRING::from(part))?;
        Ok(match service.Save() {
            Ok(()) => part.exists(),
            Err(error) => {
                tracing::warn!(code = error.code().0, "Windows refused a file");
                false
            }
        })
    }
}

impl Shared {
    /// Tries to take over a download that WebView2 has begun.
    pub(super) fn hurry(&self, id: DownloadId, how: Faster) {
        let Some((url, path, size)) = self.can_hurry(id) else {
            return self.send(EngineEvent::DownloadNotFaster(id, None));
        };
        let agent = self
            .a_view(how.private)
            .ok_or_else(windows::core::Error::empty)
            .and_then(|core| {
                // SAFETY: A live object on its own thread, and a valid out pointer.
                unsafe {
                    let settings = core.Settings()?.cast::<ICoreWebView2Settings2>()?;
                    read_string(|out| settings.UserAgent(out))
                }
            });
        let Ok(agent) = agent else {
            return self.send(EngineEvent::DownloadNotFaster(id, None));
        };
        // The user wants the old file replaced, and dash itself never does that.
        if self
            .inner
            .borrow()
            .downloads
            .get(&id)
            .is_some_and(|it| it.replaces)
        {
            return self.send(EngineEvent::DownloadNotFaster(id, None));
        }
        let work = Work {
            id,
            url,
            agent,
            size,
            path: path.into(),
            how,
            events: self.events.clone(),
        };
        let fast = Fast::begin(work);
        if let Some(active) = self.inner.borrow_mut().downloads.get_mut(&id) {
            active.fast = Some(fast);
        }
    }

    pub(super) fn limit_download(&self, id: DownloadId, limit: Option<u64>) {
        if self.limit_film(id, limit) {
            return;
        }
        let mut inner = self.inner.borrow_mut();
        if let Some(fast) = inner.downloads.get_mut(&id).and_then(|it| it.fast.as_mut()) {
            fast.limit(limit);
        }
    }

    /// Something may have changed. Runs often.
    pub(super) fn look_at_download(&self, id: DownloadId) {
        self.answer_cookies(id);
        let (stage, status, taken) = {
            let inner = self.inner.borrow();
            let Some(fast) = inner.downloads.get(&id).and_then(|it| it.fast.as_ref()) else {
                return;
            };
            let (stage, status) = fast.now();
            (stage, status, fast.is_taken())
        };
        if taken {
            return self.report_fast(id, stage, status);
        }
        match (&stage, &status) {
            // The same size, and every piece can be asked for.
            (Stage::Running, Some(status)) if status.received > 0 && status.can_resume => {
                self.take_over(id);
            }
            // Without pieces dash cannot be faster than WebView2.
            (Stage::Running, Some(status)) if status.received > 0 => self.give_up(id, None),
            (Stage::Failed(trouble), _) => self.give_up(id, Some(trouble.clone())),
            _ => {}
        }
    }

    /// WebView2 goes on alone.
    pub(super) fn give_up(&self, id: DownloadId, why: Option<Trouble>) {
        let fast = match self.inner.borrow_mut().downloads.get_mut(&id) {
            Some(active) => active.fast.take(),
            None => None,
        };
        let Some(fast) = fast else { return };
        // What was there from before stays if the user has to be asked about it.
        if why != Some(Trouble::Changed) {
            fast.wish(Wish::Drop);
        } else {
            fast.wish(Wish::Pause);
        }
        self.send(EngineEvent::DownloadNotFaster(id, why));
    }

    fn take_over(&self, id: DownloadId) {
        let operation = {
            let mut inner = self.inner.borrow_mut();
            let Some(active) = inner.downloads.get_mut(&id) else {
                return;
            };
            // From here on nobody listens to WebView2 about it.
            active.current.set(false);
            active.operation.clone()
        };
        // SAFETY: A live object on its own thread.
        if let Err(error) = unsafe { operation.Cancel() } {
            tracing::warn!(%error, "the engine's own download did not end");
        }
        if let Some(active) = self.inner.borrow().downloads.get(&id)
            && let Some(fast) = &active.fast
        {
            fast.take();
        }
        self.send(EngineEvent::DownloadFaster(id, Status::default()));
    }

    /// Answers the threads that want to send a request.
    fn answer_cookies(&self, id: DownloadId) {
        let (questions, private, page) = {
            let inner = self.inner.borrow();
            let Some(active) = inner.downloads.get(&id) else {
                return;
            };
            let Some(fast) = &active.fast else { return };
            let questions = std::mem::take(&mut fast.talk.lock().questions);
            // dash asks for the user, not for a page. The browser sends all of them then.
            let page = (!fast.work.how.by_user).then(|| active.page.clone());
            (questions, fast.work.how.private, page)
        };
        for (url, answer) in questions {
            let near = page
                .as_ref()
                .is_none_or(|page| is_near(page, authority(&url)));
            if let Err(error) = self.ask_cookies(private, near, &url, answer) {
                // The sender is gone with the question, so the thread goes on at once.
                tracing::warn!(%error, "the cookies for a download could not be read");
            }
        }
    }

    pub(super) fn ask_cookies(
        &self,
        private: bool,
        near: bool,
        url: &str,
        answer: mpsc::Sender<String>,
    ) -> Result<()> {
        let Some(core) = self.a_view(private) else {
            return Ok(());
        };
        let done = GetCookiesCompletedHandler::create(Box::new(move |result, list| {
            result?;
            let list = list.ok_or_else(windows::core::Error::empty)?;
            let _ = answer.send(join(&list, near)?);
            Ok(())
        }));
        // SAFETY: A live object on its own thread. The string outlives the call, and the
        // handler is reference counted.
        unsafe {
            let manager = core.cast::<ICoreWebView2_2>()?.CookieManager()?;
            manager.GetCookies(&HSTRING::from(url), &done)
        }
    }
}

/// Whether both surely belong to one site. If in doubt, no: then a cookie is missing, the
/// server sends something else, and WebView2 keeps the download.
pub(super) fn is_near(page: &str, host: &str) -> bool {
    let name = |host: &str| {
        let host = host.rsplit_once(':').map_or(host, |(name, port)| {
            match port.bytes().all(|it| it.is_ascii_digit()) {
                true => name,
                false => host,
            }
        });
        let host = host.to_ascii_lowercase();
        host.strip_prefix("www.").map(str::to_owned).unwrap_or(host)
    };
    let (page, host) = (name(page), name(host));
    let under = |a: &str, b: &str| {
        b.contains('.') && a.strip_suffix(b).is_some_and(|rest| rest.ends_with('.'))
    };
    !page.is_empty() && (page == host || under(&page, &host) || under(&host, &page))
}

/// WebView2 has already chosen by address, path and encryption. What it does not know is
/// whether the request comes from the same site.
fn join(list: &ICoreWebView2CookieList, near: bool) -> Result<String> {
    let mut text = String::new();
    let mut count = 0;
    // SAFETY: Live objects on their own thread, and valid out pointers.
    unsafe { list.Count(&mut count) }?;
    for index in 0..count {
        // SAFETY: As above.
        unsafe {
            let cookie = list.GetValueAtIndex(index)?;
            let mut kind = COREWEBVIEW2_COOKIE_SAME_SITE_KIND::default();
            cookie.SameSite(&mut kind)?;
            if kind != COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE && !near {
                continue;
            }
            let name = read_string(|out| cookie.Name(out))?;
            let value = read_string(|out| cookie.Value(out))?;
            // Nothing that could begin another header.
            if name.chars().chain(value.chars()).any(char::is_control) {
                continue;
            }
            if !text.is_empty() {
                text += "; ";
            }
            text += &name;
            text += "=";
            text += &value;
        }
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookies_of_the_site_go_only_to_the_site() {
        for (page, host) in [
            ("a.example", "a.example"),
            ("www.a.example", "files.a.example"),
            ("files.a.example:8443", "a.example"),
            ("127.0.0.1:80", "127.0.0.1:81"),
        ] {
            assert!(is_near(page, host), "{page} {host}");
        }
        for (page, host) in [
            ("", "a.example"),
            ("a.example", "b.example"),
            ("a.example", "bada.example"),
            ("example", "a.example"),
            ("one.pages.example", "two.pages.example"),
        ] {
            assert!(!is_near(page, host), "{page} {host}");
        }
    }

    /// Seen on 26 December, with four tests at once: "large-name" got the name "large-name (1)".
    #[test]
    fn the_empty_file_of_the_engine_is_waited_for() {
        let folder = std::env::temp_dir().join(format!("dash-names-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (part, path) = (folder.join("it.part"), folder.join("it.zip"));
        std::fs::write(&part, "all of it").unwrap();
        std::fs::write(&path, "").unwrap();
        let engine = path.clone();
        let engine = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            std::fs::remove_file(engine).unwrap();
        });
        assert_eq!(give_name(&part, &path), Stage::Done(path.clone()));
        engine.join().unwrap();

        // A file of the user is neither waited for nor replaced.
        std::fs::write(&part, "another").unwrap();
        let since = Instant::now();
        assert_eq!(
            give_name(&part, &path),
            Stage::Done(folder.join("it (1).zip"))
        );
        assert!(since.elapsed() < Duration::from_millis(300));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "all of it");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_second_file_gets_a_number() {
        let path = Path::new("C:\\a\\b.tar.gz");
        assert_eq!(numbered(path, 0), path);
        assert_eq!(numbered(path, 2), Path::new("C:\\a\\b.tar (2).gz"));
        assert_eq!(
            numbered(Path::new("C:\\a\\b"), 1),
            Path::new("C:\\a\\b (1)")
        );
    }
}
