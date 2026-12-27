//! Saves the film that a page plays. The crate `video` does the work, on threads of its own.
//! As in `faster.rs`, these never see WebView2: they ask for cookies, and get an answer when
//! the interface looks.

use std::{
    collections::HashMap,
    net::ToSocketAddrs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use futures::channel::mpsc::UnboundedSender;
use serde_json::Value;
use speed::Status;
use video::{
    Trouble,
    apart::join_apart,
    save::{Control, Web},
};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::core::{Interface, Result};

use super::{
    Shared, authority,
    faster::{Stage, Wish, finish, is_near},
    glow, read_string,
};
use crate::{
    DownloadCommand, DownloadFailure, DownloadId, DownloadState, EngineEvent, Film, FilmSource,
    HostWindow, ViewId, is_local,
};

const PULSE: Duration = Duration::from_millis(250);
const COOKIES: Duration = Duration::from_secs(5);

/// Finds what the page plays. It can put anything into the answer.
pub fn find(core: &ICoreWebView2, done: impl FnOnce(Option<FilmSource>) + 'static) {
    let page = core.clone();
    glow::isolated(core, "dash", move |world| {
        let Some(world) = world else {
            return done(None);
        };
        glow::run(&page, world, include_str!("film.js"), move |found| {
            done(found.as_ref().and_then(source));
        });
    });
}

fn source(found: &Value) -> Option<FilmSource> {
    let web = |url: &Value| {
        let url = url.as_str()?;
        let web = url.starts_with("https://") || url.starts_with("http://");
        (web && url.len() < 20_000).then(|| url.to_owned())
    };
    let lists = found.get("lists")?.as_array()?;
    let is = |name: &str| found[name].as_bool().unwrap_or(true);
    let source = FilmSource {
        file: web(&found["file"]),
        lists: lists.iter().filter_map(web).take(12).collect(),
        seconds: found["seconds"].as_f64().filter(|it| it.is_finite())?,
    };
    let there = source.file.is_some() || !source.lists.is_empty();
    (there && !is("live") && !is("locked")).then_some(source)
}

struct State {
    wish: Wish,
    stage: Stage,
    /// The pieces are here.
    joining: bool,
    /// The thread has ended.
    over: bool,
    trouble: Option<Trouble>,
    questions: Vec<(String, mpsc::Sender<String>)>,
    /// In memory only, for the case that no page is open that could be asked.
    cookies: Jar,
}

struct Talk {
    state: Mutex<State>,
    control: Control,
}

impl Talk {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What to save, and where.
#[derive(Clone)]
struct Work {
    film: Film,
    /// The name of the whole file.
    path: PathBuf,
}

pub(super) struct Running {
    talk: Arc<Talk>,
    id: DownloadId,
    web: Web,
    private: bool,
    /// The private window that it belongs to.
    host: Option<HostWindow>,
    /// The host of the page that plays it.
    page: String,
    /// `None` if dash only looks what there is.
    work: Option<Work>,
    events: UnboundedSender<EngineEvent>,
    /// The page that waits for what dash finds.
    view: ViewId,
}

impl Drop for Running {
    /// What is there can be continued later.
    fn drop(&mut self) {
        self.talk.control.stop.store(true, Ordering::Relaxed);
    }
}

/// Tells the interface to look.
fn pulse(events: &UnboundedSender<EngineEvent>, view: ViewId, id: DownloadId) {
    let _ = events.unbounded_send(EngineEvent::FilmPulse(view, id));
}

/// Whether the page may make dash ask this address. A site on the internet may not reach into
/// the user's own network, whatever its lists say. Runs on a thread that may wait.
fn may_ask(page: &str, known: &Mutex<HashMap<String, bool>>, url: &str) -> bool {
    let bare = |authority: &str| match authority.rsplit_once(':') {
        Some((host, port)) if !port.ends_with(']') => host.to_owned(),
        _ => authority.to_owned(),
    };
    // An unknown page is not a local one, although its name has no dot.
    if !page.is_empty() && is_local(&bare(page)) {
        return true;
    }
    let host = bare(authority(url));
    if is_local(&host) {
        return false;
    }
    let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
    // Behind a proxy, only the proxy may know the name. Then it also makes the connection.
    *known.entry(host.clone()).or_insert_with(|| {
        let places = (host.as_str(), 443).to_socket_addrs();
        places.map_or(true, |mut places| {
            !places.any(|place| is_local(&place.ip().to_string()))
        })
    })
}

impl Running {
    fn begin(&self) {
        let (talk, web, events) = (self.talk.clone(), self.web.clone(), self.events.clone());
        let (view, id, private) = (self.view, self.id, self.private);
        let Some(work) = self.work.clone() else {
            return;
        };
        {
            let mut state = talk.lock();
            state.over = false;
            state.stage = Stage::Running;
            state.joining = false;
            state.trouble = None;
        }
        talk.control.stop.store(false, Ordering::Relaxed);
        let ended = Arc::new(AtomicBool::new(false));
        let ticks = (events.clone(), ended.clone());
        thread::spawn(move || {
            while !ticks.1.load(Ordering::Relaxed) {
                pulse(&ticks.0, view, id);
                thread::sleep(PULSE);
            }
        });
        thread::spawn(move || {
            // Films come from anywhere. A mistake in dash must end only this one.
            let whole = std::panic::AssertUnwindSafe(|| save(&talk, &web, &work, private));
            let result = std::panic::catch_unwind(whole).unwrap_or(Err(Trouble::Broken));
            let mut state = talk.lock();
            state.joining = false;
            let stage = match result {
                Ok(stage) => stage,
                Err(Trouble::Stopped) => Stage::Paused,
                Err(trouble) => {
                    tracing::warn!(?trouble, "a film could not be saved");
                    let web = match &trouble {
                        Trouble::Web(web) => web.clone(),
                        Trouble::DiskFull => speed::Trouble::DiskFull,
                        _ => speed::Trouble::File,
                    };
                    state.trouble = Some(trouble);
                    Stage::Failed(web)
                }
            };
            // Went on before the pause had begun.
            state.stage = stage;
            state.over = true;
            drop(state);
            ended.store(true, Ordering::Relaxed);
            pulse(&events, view, id);
        });
    }

    fn wish(&self, wish: Wish) {
        let over = {
            let mut state = self.talk.lock();
            state.wish = wish;
            state.over
        };
        if wish != Wish::Run {
            self.talk.control.stop.store(true, Ordering::Relaxed);
        } else if over {
            self.begin();
        }
    }
}

fn save(talk: &Talk, web: &Web, work: &Work, private: bool) -> std::result::Result<Stage, Trouble> {
    let (film, how) = (&work.film, &work.film.how);
    video::save::fetch(
        web,
        &film.url,
        film.height,
        (&how.part, &how.notes),
        &talk.control,
    )?;
    talk.lock().joining = true;
    let stopped = || talk.control.stop.load(Ordering::Relaxed);
    let program = std::env::current_exe()?;
    let Some(made) = join_apart(&program, &how.part, stopped)? else {
        return Err(Trouble::Stopped);
    };
    let stage = finish(&made, &work.path, &film.url, private);
    if matches!(stage, Stage::Done(_) | Stage::Unsafe) {
        clean(&how.part, &how.notes);
    }
    Ok(stage)
}

/// Deletes what dash itself has written. Both names are its own.
fn clean(folder: &Path, notes: &Path) {
    let gone = match folder.exists() {
        true => std::fs::remove_dir_all(folder),
        false => Ok(()),
    };
    if let Err(error) = gone.and_then(|()| std::fs::remove_file(notes)) {
        tracing::warn!(kind = ?error.kind(), "a part of a film could not be deleted");
    }
}

/// A name that Windows takes, for a title that a page has chosen.
fn file_name(title: &str) -> String {
    let good = |letter: char| match letter {
        '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
        letter if letter.is_control() => ' ',
        letter => letter,
    };
    let hidden = |letter: &char| matches!(letter, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    let name: String = title.chars().filter(|it| !hidden(it)).map(good).collect();
    let words: Vec<_> = name.split_whitespace().collect();
    let name: String = words.join(" ").chars().take(100).collect();
    let name = name.trim_matches(['.', ' ']);
    // Names of devices from the time of DOS, also with something after a dot.
    let first = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim()
        .to_uppercase();
    let numbered = |it: &str| {
        let rest = first.strip_prefix(it);
        rest.is_some_and(|rest| rest.chars().count() == 1)
    };
    let device = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&first.as_str())
        || numbered("COM")
        || numbered("LPT");
    match name.is_empty() || device {
        true => "Video.mp4".into(),
        false => format!("{name}.mp4"),
    }
}

/// The folder with the pieces of a film that will be `path`. Its number is that of the notes.
pub fn film_part(path: &Path, notes: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".");
    name.push(notes.file_stem().unwrap_or_default());
    name.push(".unfinished");
    name.into()
}

impl super::Inner {
    /// The films that this private window saves, each with its files.
    pub(super) fn films_of(&self, host: HostWindow) -> Vec<(DownloadId, Vec<PathBuf>)> {
        let films = self.films.iter().filter(|(_, it)| it.host == Some(host));
        let files = |it: &Running| {
            let how = it.work.as_ref().map(|work| &work.film.how);
            how.map(|how| vec![how.part.clone(), how.notes.clone()])
        };
        films
            .map(|(&id, it)| (id, files(it).unwrap_or_default()))
            .collect()
    }
}

impl Shared {
    fn film(
        &self,
        view: ViewId,
        page: String,
        private: bool,
        work: Option<Work>,
    ) -> Option<Running> {
        let core = self.a_view(private)?;
        // SAFETY: A live object on its own thread, and a valid out pointer.
        let agent = unsafe {
            let settings = core
                .Settings()
                .ok()?
                .cast::<ICoreWebView2Settings2>()
                .ok()?;
            read_string(|out| settings.UserAgent(out)).ok()?
        };
        let id = {
            let mut inner = self.inner.borrow_mut();
            inner.next_number += 1;
            DownloadId(inner.next_number)
        };
        let talk = Arc::new(Talk {
            state: Mutex::new(State {
                wish: Wish::Run,
                stage: Stage::Running,
                joining: false,
                over: true,
                trouble: None,
                questions: Vec::new(),
                cookies: Jar::default(),
            }),
            control: Control::default(),
        });
        let asks = (Arc::downgrade(&talk), self.events.clone());
        let cookies = move |url: &str| {
            let Some(talk) = asks.0.upgrade() else {
                return String::new();
            };
            let (sender, answer) = mpsc::channel();
            talk.lock().questions.push((url.to_owned(), sender));
            pulse(&asks.1, view, id);
            let answer = answer.recv_timeout(COOKIES);
            let mut state = talk.lock();
            match answer {
                Ok(cookies) => {
                    state.cookies.keep(url, &cookies);
                    cookies
                }
                Err(_) => state.cookies.of(url),
            }
        };
        let (known, from) = (Mutex::new(HashMap::new()), page.clone());
        let web = Web {
            agent,
            private,
            cookies: Arc::new(cookies),
            allows: Arc::new(move |url| may_ask(&from, &known, url)),
        };
        Some(Running {
            talk,
            id,
            web,
            private,
            host: self.inner.borrow().private_host(view),
            page,
            work,
            events: self.events.clone(),
            view,
        })
    }

    /// Answered by `FilmRead`.
    pub(super) fn look_at_film(&self, view: ViewId, source: FilmSource, private: bool) {
        let Some(running) = self.film(view, self.page_host(view), private, None) else {
            let none = Err(Trouble::Web(speed::Trouble::Network));
            return self.send(EngineEvent::FilmRead(view, none));
        };
        let (talk, web) = (running.talk.clone(), running.web.clone());
        let (id, events) = (running.id, running.events.clone());
        // Otherwise the first pulse would end it.
        talk.lock().over = false;
        // Only the last question counts.
        let mut inner = self.inner.borrow_mut();
        inner
            .films
            .retain(|_, it| it.work.is_some() || it.view != view);
        inner.films.insert(id, running);
        drop(inner);
        thread::spawn(move || {
            let look = std::panic::AssertUnwindSafe(|| {
                let control = &talk.control;
                match &source.file {
                    Some(url) => video::save::look_at_file(&web, url, control)
                        .map(|offer| (url.clone(), true, vec![offer])),
                    None => video::save::look(&web, &source.lists, source.seconds, control)
                        .map(|(url, offers)| (url, false, offers)),
                }
            });
            let found = std::panic::catch_unwind(look).unwrap_or(Err(Trouble::Broken));
            talk.lock().over = true;
            if found != Err(Trouble::Stopped) {
                let _ = events.unbounded_send(EngineEvent::FilmRead(view, found));
            }
            pulse(&events, view, id);
        });
    }

    /// The user does not wait for the answer any more.
    pub(super) fn stop_looking(&self, view: ViewId) {
        let mut inner = self.inner.borrow_mut();
        inner
            .films
            .retain(|_, it| it.work.is_some() || it.view != view);
    }

    pub(super) fn save_film(&self, view: ViewId, mut film: Film) {
        if self.is_ending(view) {
            return;
        }
        let path = self.films_folder(film.how.private).map(|folder| {
            let folder = match self.inner.borrow().preferences.sort {
                true => folder.join(crate::FileKind::Video.name()),
                false => folder,
            };
            folder.join(file_name(&film.name))
        });
        if let Some(path) = path
            .as_ref()
            .filter(|_| film.how.part.as_os_str().is_empty())
        {
            film.how.part = film_part(path, &film.how.notes);
        }
        let work = path.map(|path| Work {
            film: film.clone(),
            path,
        });
        let private = film.how.private;
        let running = work.and_then(|work| self.film(view, film.page.clone(), private, Some(work)));
        let Some(running) = running else {
            // The row waits for it, and says after a while that nothing came.
            return self.send(EngineEvent::FilmRefused(view));
        };
        let limit = film.how.limit.unwrap_or(0);
        running.talk.control.limit.store(limit, Ordering::Relaxed);
        let id = running.id;
        let path = running.work.as_ref().map(|it| it.path.clone());
        self.send(EngineEvent::DownloadStarted {
            id,
            view,
            url: film.saved_as(),
            path: path.unwrap_or_default().to_string_lossy().into_owned(),
            writer: 0,
        });
        running.begin();
        self.inner.borrow_mut().films.insert(id, running);
    }

    /// Where downloads of this profile go.
    fn films_folder(&self, private: bool) -> Option<PathBuf> {
        let core = self.a_view(private)?;
        // SAFETY: A live object on its own thread, and a valid out pointer.
        let folder: Result<String> = unsafe {
            core.cast::<ICoreWebView2_13>()
                .and_then(|core| core.Profile())
                .and_then(|profile| read_string(|out| profile.DefaultDownloadFolderPath(out)))
        };
        folder.ok().map(PathBuf::from)
    }

    /// Returns whether the download is a film.
    pub(super) fn command_film(&self, id: DownloadId, command: DownloadCommand) -> bool {
        let mut inner = self.inner.borrow_mut();
        let Some(running) = inner.films.get(&id) else {
            return false;
        };
        if command != DownloadCommand::Cancel {
            running.wish(match command {
                DownloadCommand::Pause => Wish::Pause,
                _ => Wish::Run,
            });
            return true;
        }
        running.wish(Wish::Drop);
        let received = running.talk.control.now().received as i64;
        let running = inner.films.remove(&id);
        drop(inner);
        if let Some(running) = running
            && let Some(work) = running.work.clone()
        {
            let talk = running.talk.clone();
            thread::spawn(move || {
                // Until nothing of it writes any more.
                while !talk.lock().over {
                    thread::sleep(PULSE / 5);
                }
                clean(&work.film.how.part, &work.film.how.notes);
            });
        }
        self.send(EngineEvent::DownloadChanged {
            id,
            state: DownloadState::Cancelled,
            received,
            total: None,
        });
        true
    }

    /// Returns whether the download is a film.
    pub(super) fn limit_film(&self, id: DownloadId, limit: Option<u64>) -> bool {
        let inner = self.inner.borrow();
        let running = inner.films.get(&id);
        if let Some(running) = running {
            let limit = limit.unwrap_or(0);
            running.talk.control.limit.store(limit, Ordering::Relaxed);
        }
        running.is_some()
    }

    /// Answers `FilmPulse`: hands out cookies, and says how it is.
    pub(super) fn look_after_film(&self, id: DownloadId) {
        let (questions, private, page) = {
            let inner = self.inner.borrow();
            let Some(running) = inner.films.get(&id) else {
                return;
            };
            let questions = std::mem::take(&mut running.talk.lock().questions);
            (questions, running.private, running.page.clone())
        };
        for (url, answer) in questions {
            let near = is_near(&page, authority(&url));
            if let Err(error) = self.ask_cookies(private, near, &url, answer) {
                tracing::warn!(%error, "the cookies for a film could not be read");
            }
        }
        self.report_film(id);
    }

    fn report_film(&self, id: DownloadId) {
        let (state, now, joining, name, over) = {
            let inner = self.inner.borrow();
            let Some(running) = inner.films.get(&id) else {
                return;
            };
            let talk = running.talk.lock();
            if running.work.is_none() {
                let over = talk.over;
                drop(talk);
                drop(inner);
                if over {
                    self.inner.borrow_mut().films.remove(&id);
                }
                return;
            }
            // The user went on before the thread had stopped.
            let again = talk.over && talk.stage == Stage::Paused && talk.wish == Wish::Run;
            if again {
                drop(talk);
                return running.begin();
            }
            let failed = |why, can_resume| DownloadState::Failed { why, can_resume };
            let mut name = None;
            let state = match &talk.stage {
                Stage::Running if talk.wish == Wish::Run => DownloadState::Running,
                Stage::Running | Stage::Paused => DownloadState::Paused,
                Stage::Done(path) => {
                    name = Some(path.to_string_lossy().into_owned());
                    DownloadState::Done
                }
                Stage::Unsafe => failed(DownloadFailure::Unsafe, false),
                Stage::Failed(web) => match &talk.trouble {
                    Some(Trouble::Protected) => failed(DownloadFailure::Protected, false),
                    Some(Trouble::NoTools) => failed(DownloadFailure::NoTools, false),
                    Some(Trouble::Unknown | Trouble::Broken | Trouble::Live) => {
                        failed(DownloadFailure::Film, false)
                    }
                    _ => failed(super::downloads::trouble_name(web), web.can_resume()),
                },
            };
            let now = running.talk.control.now();
            (state, now, talk.joining, name, talk.over)
        };
        let done = state == DownloadState::Done;
        let mut received = now.received as i64;
        let mut total = now.total.map(|total| total as i64);
        if let Some(name) = name {
            // The file is a little smaller than its pieces.
            received = std::fs::metadata(&name).map_or(received, |it| it.len() as i64);
            total = Some(received);
            self.send(EngineEvent::DownloadNamed(id, name));
        }
        if !done {
            let status = Status {
                received: now.received,
                speed: now.speed,
                parts: vec![Default::default(); now.connections],
                can_resume: true,
                waiting: now.waiting,
                joining,
                ..Status::default()
            };
            self.send(EngineEvent::DownloadFaster(id, status));
        }
        let ends = !matches!(
            state,
            DownloadState::Running
                | DownloadState::Paused
                | DownloadState::Failed {
                    can_resume: true,
                    ..
                }
        );
        if over && ends {
            self.inner.borrow_mut().films.remove(&id);
        }
        self.send(EngineEvent::DownloadChanged {
            id,
            state,
            received,
            total,
        });
    }
}

/// The last cookies for each folder of a site, for when the engine is too busy to answer. A film
/// has thousands of pieces in few folders.
#[derive(Default)]
struct Jar(HashMap<String, String>);

impl Jar {
    const MOST: usize = 64;

    /// Cookies may be only for one folder, for one site, or for encrypted connections.
    fn folder(url: &str) -> &str {
        let plain = url.split(['?', '#']).next().unwrap_or_default();
        let from = plain.find("://").map_or(0, |at| at + 3);
        match plain[from..].rfind('/') {
            Some(at) => &plain[..=from + at],
            None => plain,
        }
    }

    fn keep(&mut self, url: &str, cookies: &str) {
        if self.0.len() >= Self::MOST {
            self.0.clear();
        }
        self.0.insert(Self::folder(url).into(), cookies.into());
    }

    fn of(&self, url: &str) -> String {
        self.0.get(Self::folder(url)).cloned().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn kept_cookies_go_only_where_they_came_from() {
        let mut jar = Jar::default();
        jar.keep("https://a.example/film/1.ts?x=/y/", "secret=1");
        assert_eq!(jar.of("https://a.example/film/2.ts"), "secret=1");
        for other in [
            // A cookie that is only for encrypted connections.
            "http://a.example/film/2.ts",
            "https://a.example:8443/film/2.ts",
            "https://b.example/film/2.ts",
            "https://a.example.b.example/film/2.ts",
            "https://me@a.example/film/2.ts",
            "https://a.example/other/2.ts",
            "https://a.example/2.ts",
            "https://a.example",
        ] {
            assert_eq!(jar.of(other), "", "{other}");
        }
        // The site has signed the user out.
        jar.keep("https://a.example/film/3.ts", "");
        assert_eq!(jar.of("https://a.example/film/2.ts"), "");
        for number in 0..1000 {
            jar.keep(&format!("https://a.example/{number}/a"), "b");
        }
        assert!(jar.0.len() <= Jar::MOST);
    }

    #[test]
    fn a_title_becomes_a_name() {
        for (title, name) in [
            ("A film: one/two?", "A film one two.mp4"),
            ("..\\..\\Startup\\a", "Startup a.mp4"),
            ("  \u{202e}gpj.exe ", "gpj.exe.mp4"),
            ("", "Video.mp4"),
            ("...", "Video.mp4"),
            ("con", "Video.mp4"),
            ("Aux.txt", "Video.mp4"),
            ("COM1", "Video.mp4"),
            ("lpt².x", "Video.mp4"),
            ("Computer", "Computer.mp4"),
            ("a\r\nb\0c", "a b c.mp4"),
        ] {
            assert_eq!(file_name(title), name, "{title:?}");
        }
        assert_eq!(file_name(&"ä".repeat(900)).chars().count(), 104);
    }

    #[test]
    fn only_ordinary_videos_are_found() {
        let found = json!({
            "file": "https://a.example/a.mp4", "lists": [], "seconds": 5.5, "live": false,
            "locked": false,
        });
        assert!(source(&found).is_some());
        for (name, value) in [
            ("locked", json!(true)),
            ("locked", json!(null)),
            ("live", json!(true)),
            ("file", json!("file:///c:/a.mp4")),
            ("file", json!(null)),
            ("lists", json!(null)),
            ("seconds", json!("x")),
        ] {
            let mut bad = found.clone();
            bad[name] = value;
            assert_eq!(source(&bad), None, "{name}");
        }
    }

    #[test]
    fn a_site_does_not_reach_into_the_own_network() {
        let known = Mutex::new(HashMap::new());
        let ask = |page: &str, url: &str| may_ask(page, &known, url);
        assert!(!ask("a.example", "http://192.168.1.1/x.ts"));
        assert!(!ask("a.example:8443", "https://router/x.ts"));
        assert!(!ask("a.example", "http://[::1]:80/x.ts"));
        assert!(!ask("", "http://127.0.0.1/x.ts"));
        assert!(ask("127.0.0.1:80", "http://127.0.0.1:81/x.ts"));
        assert!(ask("[::1]", "http://192.168.1.1/x.ts"));
    }
}
