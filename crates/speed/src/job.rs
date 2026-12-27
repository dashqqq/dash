//! One download, from the first request to the last byte.
//!
//! One thread leads: it opens and ends connections, as the tuner says. Each connection has a
//! thread that reads and writes. Another one brings the bytes to the disk and notes them.

use std::{
    collections::HashMap,
    io,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock},
    thread,
    time::{Duration, Instant},
};

use crate::{
    Trouble, Version,
    http::{self, Answer, Ask, No, Protocol},
    journal::{Journal, Store},
    plan::{Pieces, Plan},
    tune::{Learned, Tuner},
    why::{Evidence, Why, why},
};

/// The cookies that the browser itself would send to an address, for one request.
pub type Cookies = Arc<dyn Fn(&str) -> String + Send + Sync>;

const TICK: Duration = Duration::from_millis(100);
/// How often the bytes are brought to the disk. A power cut costs at most about this much.
const NOTE: Duration = Duration::from_secs(2);
/// Or already after so many bytes, on a fast line. Otherwise all of them would wait for the end.
const NOTE_BYTES: u64 = 32 << 20;
/// A part that gets nothing for so long, while others do, is given to a new connection.
const STALLED: Duration = Duration::from_secs(4);
/// Without a single byte for so long, the download ends and can go on later.
const PATIENCE: Duration = Duration::from_secs(60);
/// More than this is not waited for.
const LONGEST_WAIT: u64 = 300;
/// Nor more than this, if only some of the connections were too many.
const SHORT_WAIT: u64 = 30;
const BUFFER: usize = 256 << 10;
/// A full buffer in this time means about 25 MB/s or more.
const QUICK: Duration = Duration::from_millis(10);

pub struct Order {
    pub url: String,
    /// The same name that dash's pages give themselves.
    pub agent: String,
    pub referrer: String,
    pub cookies: Cookies,
    /// Always there. `start` takes it out.
    pub store: Option<Arc<dyn Store>>,
    /// What is there from before.
    pub known: Option<Journal>,
    /// The size that the browser was told. Another one means another file.
    pub size: Option<u64>,
    /// The file itself may be a web page.
    pub page: bool,
    /// What worked for this site before.
    pub connections: Option<usize>,
    pub most: usize,
    /// The most that this network has reached lately, in bytes per second.
    pub line: Option<f64>,
    pub wifi: bool,
    pub best: Protocol,
    /// For a private window.
    pub private: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ending {
    /// Every byte is on the disk.
    Whole,
    /// The user stopped it. What is there is noted.
    Stopped,
    Failed(Trouble),
}

/// A piece that a connection works on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PartNow {
    pub from: u64,
    pub at: u64,
    pub end: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub size: Option<u64>,
    pub received: u64,
    /// Bytes per second.
    pub speed: f64,
    /// Everything that is there, and what is being fetched.
    pub done: Vec<(u64, u64)>,
    pub parts: Vec<PartNow>,
    pub why: Option<Why>,
    pub protocol: Protocol,
    pub learned: Learned,
    /// It can be continued after a pause.
    pub can_resume: bool,
    /// The site asked to wait.
    pub waiting: bool,
    /// Only for films: everything is here, and becomes one file.
    pub joining: bool,
}

struct Line {
    /// Since when it got nothing, or since it was opened.
    quiet: Instant,
    received: u64,
    /// For its speed: when, and how much it had then.
    mark: (Instant, u64),
}

struct State {
    plan: Plan,
    /// `None` as long as the size is unknown. Then the plan has only one endless part.
    size: Option<u64>,
    version: Option<Version>,
    stop: bool,
    /// How each ended connection ended.
    ended: Vec<(u64, Result<(), Fault>)>,
    lines: HashMap<u64, Line>,
    /// Bytes that arrived in this run, and the time all connections spent on writing them.
    arrived: u64,
    writing: Duration,
    status: Status,
    /// For a speed limit: what may still come, and since when that is counted.
    limit: Option<u64>,
    allowance: f64,
    counted: Instant,
}

enum Fault {
    No(No),
    Disk(io::Error),
}

struct Shared {
    order: Order,
    /// Taken away at the end. A connection that waits for a silent server may stay for some
    /// seconds, and must not keep the file open for so long.
    store: RwLock<Option<Arc<dyn Store>>>,
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    /// Does something with the file, as long as it is there.
    fn with_store(&self, work: impl FnOnce(&dyn Store) -> io::Result<()>) -> io::Result<()> {
        let store = self.store.read().unwrap_or_else(PoisonError::into_inner);
        match &*store {
            Some(store) => work(&**store),
            None => Ok(()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A running download. It goes on without this value.
#[derive(Clone)]
pub struct Job(Arc<Shared>);

impl Job {
    /// Returns at once. `Ending::Stopped` follows when everything is noted.
    pub fn stop(&self) {
        self.0.lock().stop = true;
        self.0.changed.notify_all();
    }

    pub fn status(&self) -> Status {
        self.0.lock().status.clone()
    }

    /// Bytes per second for all connections together, or no limit.
    pub fn limit(&self, limit: Option<u64>) {
        let mut state = self.0.lock();
        state.limit = limit;
        state.allowance = 0.;
        state.counted = Instant::now();
    }
}

/// Begins at once. `done` is called once, on another thread, when no byte will be written any
/// more.
pub fn start(mut order: Order, done: impl FnOnce(Ending) + Send + 'static) -> Job {
    let known = order.known.clone();
    let pieces = known.as_ref().map(|it| it.pieces.clone());
    let size = known.as_ref().map(|it| it.version.size);
    let now = Instant::now();
    let shared = Arc::new(Shared {
        state: Mutex::new(State {
            plan: Plan::new(size.unwrap_or(0), pieces.unwrap_or_default()),
            size,
            version: known.map(|it| it.version),
            stop: false,
            ended: Vec::new(),
            lines: HashMap::new(),
            arrived: 0,
            writing: Duration::ZERO,
            status: Status {
                size,
                ..Status::default()
            },
            limit: None,
            allowance: 0.,
            counted: now,
        }),
        changed: Condvar::new(),
        store: RwLock::new(order.store.take()),
        order,
    });
    let job = Job(shared.clone());
    thread::spawn(move || {
        let ending = lead(&shared);
        // Waits for a write that is just happening.
        drop(
            shared
                .store
                .write()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        );
        done(ending);
    });
    job
}

fn lead(shared: &Arc<Shared>) -> Ending {
    let failed = Ending::Failed;
    let first = match first(shared) {
        Ok(Some(answer)) => answer,
        Ok(None) => return Ending::Stopped,
        Err(trouble) => return failed(trouble),
    };
    // Another connection may only bring pieces if they are surely of the same file.
    let shares = first.partial && first.mark.is_some() && first.size.is_some();
    let protocol = first.protocol;
    let url = first.url.clone();
    let part = {
        let mut state = shared.lock();
        if state.version.is_none() {
            state.size = first.size;
            state.plan = Plan::new(first.size.unwrap_or(u64::MAX), Pieces::default());
            let mark = first.mark.clone().filter(|_| shares);
            state.version = mark
                .zip(first.size)
                .map(|(mark, size)| Version { mark, size });
            if let Err(error) = shared.with_store(|store| store.prepare(first.size)) {
                return failed(disk(&error));
            }
        }
        state.status.size = state.size;
        state.status.protocol = protocol;
        state.status.can_resume = shares;
        state.plan.give()
    };
    let Some(part) = part else {
        // An empty file, or everything was there already.
        return settle(shared, Ending::Whole);
    };
    open(shared, part.id, url.clone(), Some(first));

    let (noted, note_ends) = (
        shared.clone(),
        Arc::new((Mutex::new(false), Condvar::new())),
    );
    let ends = note_ends.clone();
    let notes = thread::spawn(move || keep_notes(&noted, &ends));
    let ending = watch(shared, url, shares);
    // From here on nobody writes any more: a thread asks before each write.
    shared.lock().stop = true;
    shared.changed.notify_all();
    *note_ends.0.lock().unwrap_or_else(PoisonError::into_inner) = true;
    note_ends.1.notify_all();
    let _ = notes.join();
    settle(shared, ending)
}

/// The first answer decides what is possible. A lost connection is tried again.
fn first(shared: &Shared) -> Result<Option<Answer>, Trouble> {
    let order = &shared.order;
    let (known, from) = {
        let state = shared.lock();
        let gap = Plan::new(state.plan.size(), state.plan.done().clone()).give();
        (state.version.clone(), gap.map_or(0, |part| part.from))
    };
    let begin = Instant::now();
    let mut pause = Duration::from_millis(500);
    loop {
        if shared.lock().stop {
            return Ok(None);
        }
        let ask = Ask {
            url: &order.url,
            agent: &order.agent,
            referrer: &order.referrer,
            cookies: &*order.cookies,
            allows: &|_| true,
            from,
            to: None,
            same: known.as_ref(),
            best: order.best,
            private: order.private,
        };
        let wait = match http::get(&ask) {
            Ok(answer) => {
                let other = order.size.is_some_and(|size| answer.size != Some(size));
                return match other || answer.is_page && !order.page {
                    true => Err(Trouble::NotOurs),
                    false => Ok(Some(answer)),
                };
            }
            Err(No::Slower(wait)) => {
                let seconds = wait.unwrap_or(pause.as_secs() * 2 + 1);
                if seconds > LONGEST_WAIT || begin.elapsed() > PATIENCE * 5 {
                    return Err(Trouble::Busy(seconds));
                }
                shared.lock().status.waiting = true;
                Duration::from_secs(seconds)
            }
            Err(No::Trouble(Trouble::Network)) if begin.elapsed() < PATIENCE => pause,
            Err(No::Trouble(trouble)) => return Err(trouble),
        };
        // Never the address or the name of the file.
        let (waiting, wait_ms) = (shared.lock().status.waiting, wait.as_millis() as u64);
        tracing::info!(waiting, wait_ms, "asks the site for a file again");
        pause = (pause * 2).min(Duration::from_secs(10));
        let state = shared.lock();
        let waited = shared
            .changed
            .wait_timeout_while(state, wait, |state| !state.stop);
        waited
            .unwrap_or_else(PoisonError::into_inner)
            .0
            .status
            .waiting = false;
    }
}

fn open(shared: &Arc<Shared>, id: u64, url: String, answer: Option<Answer>) {
    let now = Instant::now();
    let line = Line {
        quiet: now,
        received: 0,
        mark: (now, 0),
    };
    shared.lock().lines.insert(id, line);
    let shared = shared.clone();
    thread::spawn(move || {
        let result = fetch(&shared, id, &url, answer);
        shared.lock().ended.push((id, result));
        shared.changed.notify_all();
    });
}

/// The work of one connection.
fn fetch(shared: &Shared, id: u64, url: &str, answer: Option<Answer>) -> Result<(), Fault> {
    let mut answer = match answer {
        Some(answer) => answer,
        None => {
            let (at, end, version) = {
                let state = shared.lock();
                let Some((at, left)) = state.plan.room(id) else {
                    return Ok(());
                };
                (at, at + left, state.version.clone())
            };
            let order = &shared.order;
            let ask = Ask {
                url,
                agent: &order.agent,
                referrer: &order.referrer,
                cookies: &*order.cookies,
                allows: &|_| true,
                from: at,
                to: Some(end),
                same: version.as_ref(),
                best: order.best,
                private: order.private,
            };
            http::get(&ask).map_err(Fault::No)?
        }
    };
    let mut buffer = vec![0u8; BUFFER];
    let mut quick = false;
    loop {
        // Small pieces are collected, but not for so long that nothing seems to happen.
        let (mut there, begin) = (0, Instant::now());
        let mut end = false;
        while there < buffer.len() && begin.elapsed() < TICK {
            let count = answer.read(&mut buffer[there..], quick);
            match count {
                Ok(0) => end = true,
                Ok(count) => there += count,
                // What arrived before it is good.
                Err(_) if there > 0 => end = true,
                Err(trouble) => return Err(Fault::No(trouble.into())),
            }
            if end {
                break;
            }
        }
        // Many small steps would hold up a fast line, and large ones a slow one.
        quick = there == buffer.len() && begin.elapsed() < QUICK;
        let (at, left) = {
            let state = shared.lock();
            match state.plan.room(id) {
                Some(room) if !state.stop => room,
                _ => return Ok(()),
            }
        };
        let count = there.min(usize::try_from(left).unwrap_or(usize::MAX));
        let begin = Instant::now();
        let written = shared.with_store(|store| store.write(at, &buffer[..count]));
        written.map_err(Fault::Disk)?;
        let wait = {
            let mut state = shared.lock();
            state.writing += begin.elapsed();
            if state.stop {
                return Ok(());
            }
            let more = state.plan.wrote(id, at, count as u64);
            state.arrived += count as u64;
            if let Some(line) = state.lines.get_mut(&id) {
                line.received += count as u64;
                if count > 0 {
                    line.quiet = Instant::now();
                }
            }
            if end && more && state.size.is_none() {
                // Only the end of the connection says how large it was.
                let size = at + count as u64;
                state.size = Some(size);
                state.plan = Plan::new(size, state.plan.done().clone());
                return Ok(());
            }
            if !more {
                return Ok(());
            }
            state.owes(count)
        };
        if end {
            return Err(Fault::No(Trouble::Network.into()));
        }
        if !wait.is_zero() {
            let state = shared.lock();
            let _ = shared
                .changed
                .wait_timeout_while(state, wait, |it| !it.stop);
        }
    }
}

impl State {
    /// How long a connection waits after so many bytes, to keep to the limit.
    fn owes(&mut self, count: usize) -> Duration {
        let Some(limit) = self.limit else {
            return Duration::ZERO;
        };
        let (now, limit) = (Instant::now(), limit.max(1) as f64);
        let since = (now - self.counted).as_secs_f64();
        self.counted = now;
        self.allowance = (self.allowance + since * limit).min(limit / 4.) - count as f64;
        Duration::from_secs_f64((-self.allowance / limit).clamp(0., 5.))
    }
}

/// Until every byte is there, or it cannot go on.
fn watch(shared: &Arc<Shared>, url: String, shares: bool) -> Ending {
    let order = &shared.order;
    let most = if shares { order.most } else { 1 };
    let mut tuner = Tuner::new(order.connections, most);
    let begin = Instant::now();
    let mut last_byte = (begin, 0);
    // Not before this, after a trouble.
    let mut not_before = begin;
    // The site wants fewer connections than there were, but not none.
    let mut crowded = false;
    let mut soon = 0;
    let mut pause = Duration::from_millis(500);
    let mut url = url;
    let mut troubles = 0;
    let mut state = shared.lock();
    loop {
        let waited = shared.changed.wait_timeout(state, TICK);
        state = waited.unwrap_or_else(PoisonError::into_inner).0;
        if state.stop {
            return Ending::Stopped;
        }
        let now = Instant::now();
        if state.arrived > last_byte.1 {
            last_byte = (now, state.arrived);
            pause = Duration::from_millis(500);
            state.status.waiting = false;
        }
        for (id, result) in std::mem::take(&mut state.ended) {
            // One that was given up before does not say anything new.
            let current = state.lines.remove(&id).is_some();
            state.plan.drop_part(id);
            let Err(fault) = result else {
                continue;
            };
            if !current {
                continue;
            }
            let others = state
                .lines
                .values()
                .filter(|line| line.received > 0)
                .count();
            let no = match fault {
                Fault::Disk(error) => return Ending::Failed(disk(&error)),
                Fault::No(no) => no,
            };
            // A bad line could fill the log.
            troubles += 1;
            if troubles <= 100 {
                tracing::info!(reason = ?no, others, troubles, "a connection of a download ended early");
            }
            match no {
                No::Trouble(Trouble::Certificate) => {
                    return Ending::Failed(Trouble::Certificate);
                }
                No::Trouble(Trouble::Network) => not_before = now + pause,
                // The site takes fewer connections than that, or one of its servers has
                // another version. The ones that work go on.
                No::Trouble(_) if others > 0 => tuner.slow_down(now - begin, others),
                // Links that lead further can run out. The one from the page may still work.
                No::Trouble(Trouble::Refused(_)) if url != order.url => {
                    url.clone_from(&order.url);
                }
                No::Trouble(trouble) => return Ending::Failed(trouble),
                No::Slower(wait) => {
                    tuner.slow_down(now - begin, others.max(1));
                    let wait = wait.unwrap_or(pause.as_secs() * 2 + 1);
                    // The site may need a moment to see that the last one has gone.
                    if others == 0 && soon > 0 {
                        soon -= 1;
                        not_before = now + pause;
                        pause = (pause * 2).min(Duration::from_secs(10));
                        continue;
                    }
                    if others == 0 && wait > LONGEST_WAIT {
                        return Ending::Failed(Trouble::Busy(wait));
                    }
                    // Any number may come from a server, also one that no clock can hold. While
                    // others work, their end must not find dash waiting for long.
                    let most = if others == 0 {
                        LONGEST_WAIT
                    } else {
                        SHORT_WAIT
                    };
                    not_before = now + Duration::from_secs(wait.min(most));
                    crowded = others > 0;
                    state.status.waiting = others == 0;
                }
            }
            pause = (pause * 2).min(Duration::from_secs(10));
        }
        // The place of the last one that worked is free now.
        if state.lines.is_empty() && std::mem::take(&mut crowded) {
            not_before = now;
            soon = 4;
        }
        if state.size.is_some() && state.plan.is_whole() {
            return Ending::Whole;
        }
        if !shares && state.lines.is_empty() {
            // It cannot go on where it was.
            return Ending::Failed(Trouble::Network);
        }
        if now.max(not_before) - last_byte.0 > PATIENCE.max(not_before - last_byte.0)
            && now - last_byte.0 > PATIENCE
        {
            return Ending::Failed(Trouble::Network);
        }
        // A connection that hangs while others work.
        let alive = |line: &Line| now - line.quiet < Duration::from_secs(1);
        if state.lines.values().any(alive) {
            let hanging = |line: &Line| now - line.quiet > STALLED;
            let hung: Vec<_> = state.lines.iter().filter(|it| hanging(it.1)).collect();
            let hung: Vec<_> = hung.into_iter().map(|(id, _)| *id).collect();
            for id in hung {
                state.lines.remove(&id);
                state.plan.drop_part(id);
            }
        }
        let speeds: Vec<_> = state
            .lines
            .iter_mut()
            .filter(|(_, line)| now - line.mark.0 >= Duration::from_secs(1))
            .map(|(id, line)| {
                let time = (now - line.mark.0).as_secs_f64();
                let speed = (line.received - line.mark.1) as f64 / time;
                line.mark = (now, line.received);
                (*id, speed)
            })
            .collect();
        for (id, speed) in speeds {
            state.plan.set_speed(id, speed);
        }

        let open_now = state
            .lines
            .values()
            .filter(|line| line.received > 0)
            .count();
        let left = match state.size {
            Some(size) => size - state.plan.done().sum(),
            None => u64::MAX,
        };
        // With a limit there is nothing to find out.
        let (time, arrived) = (now - begin, state.arrived);
        let want = match state.limit {
            Some(_) => tuner.want(),
            None => tuner.tick(time, arrived, left, open_now),
        };
        while state.lines.len() > want {
            // The one with the least to lose: a new one has the freshest connection.
            let Some(newest) = state.lines.keys().max().copied() else {
                break;
            };
            state.lines.remove(&newest);
            state.plan.drop_part(newest);
        }
        let mut new = Vec::new();
        while shares && now >= not_before && state.lines.len() + new.len() < want {
            match state.plan.give() {
                Some(part) => new.push(part.id),
                None => break,
            }
        }
        tell(&mut state, &tuner, order, now - begin);
        if !new.is_empty() {
            drop(state);
            for id in new {
                open(shared, id, url.clone(), None);
            }
            state = shared.lock();
        }
    }
}

fn tell(state: &mut State, tuner: &Tuner, order: &Order, time: Duration) {
    let parts = state.plan.parts().iter().map(|part| PartNow {
        from: part.from,
        at: part.at,
        end: part.end,
    });
    let parts = parts.collect();
    let status = &mut state.status;
    status.parts = parts;
    status.size = state.size;
    status.received = state.plan.done().sum();
    status.done = state.plan.done().list().to_vec();
    status.speed = tuner.speed().unwrap_or(0.);
    status.learned = tuner.learned();
    let lines = state.lines.len().max(1) as f64;
    let evidence = Evidence {
        speed: status.speed,
        line: order.line,
        writing: state.writing.as_secs_f64() / (time.as_secs_f64() * lines).max(0.1),
        lost: None,
        wifi: order.wifi,
    };
    status.why = match state.limit {
        Some(_) => None,
        None => why(status.learned, evidence),
    };
}

fn keep_notes(shared: &Shared, ends: &(Mutex<bool>, Condvar)) {
    let mut noted = 0;
    loop {
        let since = Instant::now();
        while since.elapsed() < NOTE && shared.lock().arrived - noted < NOTE_BYTES {
            let end = ends.0.lock().unwrap_or_else(PoisonError::into_inner);
            let waited = ends.1.wait_timeout_while(end, TICK / 4, |end| !*end);
            if *waited.unwrap_or_else(PoisonError::into_inner).0 {
                return;
            }
        }
        noted = shared.lock().arrived;
        // If the disk has a problem, the next write says so.
        if let Err(error) = note(shared)
            && error.kind() == io::ErrorKind::StorageFull
        {
            return;
        }
    }
}

/// Brings what is there to the disk, and then notes it.
fn note(shared: &Shared) -> io::Result<()> {
    let journal = {
        let state = shared.lock();
        let Some(version) = state.version.clone() else {
            return Ok(());
        };
        Journal {
            version,
            pieces: state.plan.done().clone(),
        }
    };
    shared.with_store(|store| {
        store.settle()?;
        store.note(&journal)
    })
}

fn settle(shared: &Shared, ending: Ending) -> Ending {
    // Without a version there is nothing to note, but the file must be on the disk.
    let noted = note(shared).and_then(|()| shared.with_store(|store| store.settle()));
    let mut state = shared.lock();
    state.status.received = state.plan.done().sum();
    state.status.done = state.plan.done().list().to_vec();
    state.status.parts.clear();
    state.status.speed = 0.;
    state.status.size = state.size;
    match noted {
        Err(error) if ending == Ending::Whole => Ending::Failed(disk(&error)),
        _ => ending,
    }
}

fn disk(error: &io::Error) -> Trouble {
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Trouble::DiskFull,
        _ => Trouble::File,
    }
}
