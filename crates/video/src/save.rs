//! Fetches a film piece by piece, and remembers how far it is. The pieces of each track are
//! put into one file, in order. `join` makes the film from these files.

use std::{
    collections::{BTreeMap, VecDeque},
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use speed::{Answer, Ask, Cookies, No, Protocol, Version};

use crate::{
    Trouble,
    list::{self, List, Part, Piece, Place, Quality, Track},
};

/// As many as a browser opens to one site.
const WORKERS: usize = 6;
/// How many pieces may wait for one that is slower.
const AHEAD: usize = 12;
/// A single large file is fetched in pieces of this size.
const CUT: u64 = 4 << 20;
/// Longer lists than this are not films.
const LIST: usize = 8 << 20;
const PIECE: u64 = 1 << 30;
/// No film is larger. A server could say anything, and dash plans with it.
const LARGEST: u64 = 1 << 40;
const TRIES: u32 = 6;
const LONGEST_WAIT: u64 = 120;
/// A power cut costs at most about this much.
const NOTE: Duration = Duration::from_secs(2);
const TICK: Duration = Duration::from_millis(100);
/// How many lists of a page are looked at.
const LISTS: usize = 6;

/// How dash asks sites for something.
#[derive(Clone)]
pub struct Web {
    pub agent: String,
    /// For a private window.
    pub private: bool,
    pub cookies: Cookies,
    /// Whether the page may make dash ask this address. Not for the user's own network, if
    /// the page is not in it itself.
    pub allows: Arc<dyn Fn(&str) -> bool + Send + Sync>,
}

/// One quality that can be saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offer {
    /// 0 if the site does not say it. Then there is only this one.
    pub height: u32,
    /// In bytes. 0 if nothing is known.
    pub size: u64,
    pub sure: Sure,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sure {
    Exact,
    About,
    /// It will be smaller than this.
    AtMost,
}

/// Lets others see how far it is, and stop it.
#[derive(Default)]
pub struct Control {
    pub stop: AtomicBool,
    /// Bytes per second, or 0 for no limit.
    pub limit: AtomicU64,
    /// The site asked to wait.
    waiting: AtomicBool,
    received: AtomicU64,
    total: AtomicU64,
    working: AtomicU64,
    /// When the next bytes may be read, with a limit.
    turn: Mutex<Option<Instant>>,
    /// For the speed of the last seconds.
    seen: Mutex<VecDeque<(Instant, u64)>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Now {
    pub received: u64,
    /// Estimated as long as sizes are missing.
    pub total: Option<u64>,
    pub speed: f64,
    pub connections: usize,
    pub waiting: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Control {
    pub fn now(&self) -> Now {
        let received = self.received.load(Ordering::Relaxed);
        let mut seen = lock(&self.seen);
        let time = Instant::now();
        // Begins again after a pause.
        if seen.back().is_some_and(|it| it.1 > received) {
            seen.clear();
        }
        seen.push_back((time, received));
        while seen.len() > 2 && time - seen[0].0 > Duration::from_secs(4) {
            seen.pop_front();
        }
        let (since, before) = seen[0];
        let long = (time - since).as_secs_f64();
        let total = self.total.load(Ordering::Relaxed);
        Now {
            received,
            total: (total > 0).then_some(total.max(received)),
            speed: match long > 0.2 {
                true => (received - before) as f64 / long,
                false => 0.,
            },
            connections: self.working.load(Ordering::Relaxed) as usize,
            waiting: self.waiting.load(Ordering::Relaxed),
        }
    }

    fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn go_on(&self) -> Result<(), Trouble> {
        match self.is_stopped() {
            true => Err(Trouble::Stopped),
            false => Ok(()),
        }
    }

    fn wait(&self, time: Duration) -> Result<(), Trouble> {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.go_on()?;
            thread::sleep(TICK.min(end.saturating_duration_since(Instant::now())));
        }
        self.go_on()
    }

    /// Counts these bytes, and waits if they came too fast.
    fn pace(&self, bytes: usize) -> Result<(), Trouble> {
        self.received.fetch_add(bytes as u64, Ordering::Relaxed);
        let limit = self.limit.load(Ordering::Relaxed);
        if limit == 0 {
            return self.go_on();
        }
        let now = Instant::now();
        let until = {
            let mut turn = lock(&self.turn);
            let from = turn.filter(|&turn| turn > now).unwrap_or(now);
            let until = from + Duration::from_secs_f64(bytes as f64 / limit as f64);
            *turn = Some(until);
            until
        };
        self.wait(until.saturating_duration_since(now))
    }
}

/// Whether trying again soon may help, and after how many seconds.
fn again(no: &No, tries: u32) -> Option<Duration> {
    let usual = Duration::from_millis(500 << tries.min(5));
    let more = tries + 1 < TRIES;
    match no {
        No::Slower(wait) => {
            let wait = Duration::from_secs(wait.unwrap_or(0)).max(usual);
            (more && wait.as_secs() <= LONGEST_WAIT).then_some(wait)
        }
        No::Trouble(speed::Trouble::Network) => more.then_some(usual),
        // A server that has lost its head for a moment, or not yet copied a piece.
        No::Trouble(speed::Trouble::Refused(404 | 500..)) => (tries < 2).then_some(usual),
        No::Trouble(_) => None,
    }
}

fn trouble(no: No) -> Trouble {
    match no {
        No::Trouble(trouble) => Trouble::Web(trouble),
        No::Slower(wait) => Trouble::Web(speed::Trouble::Busy(wait.unwrap_or(60))),
    }
}

/// Asks for these bytes. `then` reads them, and is called again if the connection breaks.
fn ask<T>(
    web: &Web,
    piece: &Piece,
    control: &Control,
    mut then: impl FnMut(&mut Answer, Option<u64>) -> Result<T, Failed>,
) -> Result<T, Trouble> {
    let mut tries = 0;
    loop {
        control.go_on()?;
        let (from, to) = piece.range.map_or((0, None), |(from, to)| (from, Some(to)));
        let ask = Ask {
            url: &piece.url,
            agent: &web.agent,
            referrer: "",
            cookies: &*web.cookies,
            allows: &*web.allows,
            from,
            to,
            same: piece.same.as_ref(),
            best: Protocol::Two,
            private: web.private,
        };
        let no = match speed::get(&ask) {
            Ok(mut answer) => {
                // A server that knows no ranges sends everything, which is more than asked for.
                let here = answer.size.map(|size| size - from.min(size));
                let want = match (to, here) {
                    (Some(to), Some(here)) if here < to - from => {
                        return Err(Trouble::Web(speed::Trouble::Changed));
                    }
                    (Some(to), _) => Some(to - from),
                    (None, here) => here,
                };
                match then(&mut answer, want) {
                    Ok(done) => return Ok(done),
                    Err(Failed::For(trouble)) => return Err(trouble),
                    Err(Failed::Now(trouble)) => No::Trouble(trouble),
                }
            }
            Err(no) => no,
        };
        let Some(wait) = again(&no, tries) else {
            return Err(trouble(no));
        };
        tries += 1;
        control
            .waiting
            .store(matches!(no, No::Slower(_)), Ordering::Relaxed);
        let waited = control.wait(wait);
        control.waiting.store(false, Ordering::Relaxed);
        waited?;
    }
}

enum Failed {
    /// The connection. It may work the next time.
    Now(speed::Trouble),
    /// Trying again changes nothing.
    For(Trouble),
}

/// Reads all of it, at most this much.
fn read(
    answer: &mut Answer,
    want: Option<u64>,
    most: u64,
    mut take: impl FnMut(&[u8]) -> Result<(), Trouble>,
) -> Result<u64, Failed> {
    if want.is_some_and(|want| want > most) {
        return Err(Failed::For(Trouble::Broken));
    }
    let mut buffer = vec![0; 64 << 10];
    let mut there = 0;
    loop {
        let room = want
            .map_or(u64::MAX, |want| want - there)
            .min(buffer.len() as u64);
        if room == 0 {
            return Ok(there);
        }
        let count = answer
            .read(&mut buffer[..room as usize], false)
            .map_err(Failed::Now)?;
        if count == 0 {
            // Half a piece must not pass as a whole one.
            return match want {
                Some(_) => Err(Failed::Now(speed::Trouble::Network)),
                None => Ok(there),
            };
        }
        there += count as u64;
        if there > most {
            return Err(Failed::For(Trouble::Broken));
        }
        take(&buffer[..count]).map_err(Failed::For)?;
    }
}

fn plain(url: &str) -> Piece {
    Piece {
        url: url.to_owned(),
        range: None,
        same: None,
        seconds: 0.,
    }
}

fn get_list(web: &Web, url: &str, control: &Control) -> Result<List, Trouble> {
    let (text, from) = ask(web, &plain(url), control, |answer, want| {
        let mut text = Vec::new();
        read(answer, want, LIST as u64, |bytes| {
            text.extend(bytes);
            control.go_on()
        })?;
        Ok((text, answer.url.clone()))
    })?;
    list::read(&String::from_utf8_lossy(&text), &from)
}

/// The size of a file, and its version if it can be fetched in pieces.
fn measure(
    web: &Web,
    piece: &Piece,
    control: &Control,
) -> Result<(Option<u64>, Option<Version>), Trouble> {
    let first = Piece {
        range: Some((0, 1)),
        ..piece.clone()
    };
    ask(web, &first, control, |answer, _| {
        if answer.size.is_some_and(|size| size > LARGEST) {
            return Err(Failed::For(Trouble::Broken));
        }
        let version = answer
            .size
            .zip(answer.mark.clone())
            .filter(|_| answer.partial);
        let version = version.map(|(size, mark)| Version { mark, size });
        Ok((answer.size, version))
    })
}

fn load(web: &Web, quality: &Quality, control: &Control) -> Result<Vec<Part>, Trouble> {
    let (picture, sound) = match &quality.place {
        Place::Here(parts) => return Ok(parts.clone()),
        Place::Lists { picture, sound } => (picture, sound),
    };
    let one = |url: &str| match get_list(web, url, control)? {
        List::Pieces(tracks) => Ok(tracks),
        // A list of lists of lists.
        List::Qualities(_) => Err(Trouble::Broken),
    };
    let sound = sound.as_ref().map(|url| one(url.as_str())).transpose()?;
    list::pair(one(picture.as_str())?, sound)
}

/// A direct file.
pub fn look_at_file(web: &Web, url: &str, control: &Control) -> Result<Offer, Trouble> {
    let (size, _) = measure(web, &plain(url), control)?;
    Ok(Offer {
        height: 0,
        size: size.unwrap_or(0),
        sure: Sure::Exact,
    })
}

/// Finds the list that belongs to a film of this many seconds, or 0 if the page does not say
/// it, and what it offers.
pub fn look(
    web: &Web,
    lists: &[String],
    seconds: f64,
    control: &Control,
) -> Result<(String, Vec<Offer>), Trouble> {
    let fits = |parts: &[Part]| {
        let off = (list::seconds(parts) - seconds).abs();
        seconds <= 0. || off <= (seconds * 0.02).max(2.)
    };
    let mut why = None;
    let mut one = None;
    for url in lists.iter().take(LISTS) {
        let found = get_list(web, url, control).and_then(|list| match list {
            List::Qualities(all) => {
                let best = all.first().ok_or(Trouble::Broken)?;
                let parts = load(web, best, control)?;
                Ok((parts, Some(all)))
            }
            List::Pieces(tracks) => Ok((list::pair(tracks, None)?, None)),
        });
        match found {
            Ok((parts, _)) if !fits(&parts) => {}
            Ok((parts, Some(all))) => {
                let long = list::seconds(&parts);
                return Ok((url.clone(), offers(web, &all, long, control)?));
            }
            // A page often asks for a list of qualities and then for one of them. The first
            // says more, so it is worth looking further.
            Ok((parts, None)) => one = one.or(Some((url.clone(), parts))),
            Err(Trouble::Stopped) => return Err(Trouble::Stopped),
            Err(Trouble::Protected) => why = Some(Trouble::Protected),
            Err(trouble) => why = why.or(Some(trouble)),
        }
    }
    if let (Some((url, parts)), true) = (one, why != Some(Trouble::Protected)) {
        let size = sample(web, &parts, control)?;
        let offer = Offer {
            height: 0,
            size,
            sure: Sure::About,
        };
        return Ok((url, vec![offer]));
    }
    Err(why.unwrap_or(Trouble::Unknown))
}

fn offers(
    web: &Web,
    all: &[Quality],
    seconds: f64,
    control: &Control,
) -> Result<Vec<Offer>, Trouble> {
    let mut offers = Vec::new();
    for quality in all {
        let mut offer = Offer {
            height: quality.height,
            size: (quality.bits as f64 / 8. * seconds) as u64,
            sure: match quality.is_average {
                true => Sure::About,
                false => Sure::AtMost,
            },
        };
        if let Place::Here(parts) = &quality.place {
            let tracks = tracks(parts);
            if tracks.iter().all(|it| it.1.is_whole) {
                let sizes = tracks
                    .iter()
                    .map(|it| measure(web, &it.1.pieces[0], control));
                let sizes = sizes
                    .map(|it| Ok(it?.0))
                    .collect::<Result<Vec<_>, Trouble>>()?;
                if let Some(sizes) = sizes.into_iter().collect::<Option<Vec<_>>>() {
                    offer.size = sizes.iter().sum();
                    offer.sure = Sure::About;
                }
            }
        }
        offers.push(offer);
    }
    Ok(offers)
}

/// Estimates the size from three pieces: near the beginning, in the middle, near the end.
fn sample(web: &Web, parts: &[Part], control: &Control) -> Result<u64, Trouble> {
    let pieces = parts.iter().flat_map(|part| &part.picture.pieces);
    let pieces: Vec<_> = pieces.filter(|piece| piece.seconds > 0.).collect();
    let ranges = pieces.iter().map(|it| it.range.map(|(from, to)| to - from));
    if let Some(sizes) = ranges.collect::<Option<Vec<_>>>() {
        return Ok(sizes.iter().sum());
    }
    let count = pieces.len();
    let (mut bytes, mut seconds) = (0, 0.);
    for at in [count / 10, count / 2, count * 9 / 10] {
        let Some(piece) = pieces.get(at) else {
            continue;
        };
        if let Some(size) = measure(web, piece, control)?.0 {
            bytes += size;
            seconds += piece.seconds;
        }
    }
    Ok(match seconds > 0. {
        true => (bytes as f64 / seconds * list::seconds(parts)) as u64,
        false => 0,
    })
}

/// The name of each track's file, as `join::sections` looks for them.
fn tracks(parts: &[Part]) -> Vec<(String, &Track)> {
    let mut all = Vec::new();
    for (number, part) in parts.iter().enumerate() {
        all.push((format!("{number}.picture"), &part.picture));
        all.extend(part.sound.iter().map(|it| (format!("{number}.sound"), it)));
    }
    all
}

/// Cuts what is one large file into pieces, if the server can give them.
fn cut(web: &Web, track: &Track, control: &Control) -> Result<Track, Trouble> {
    let [whole] = &track.pieces[..] else {
        return Ok(track.clone());
    };
    if !track.is_whole {
        return Ok(track.clone());
    }
    let (Some(_), Some(version)) = measure(web, whole, control)? else {
        return Ok(track.clone());
    };
    let size = version.size;
    let mut pieces = Vec::new();
    let mut from = 0;
    while from < size {
        let to = (from + CUT).min(size);
        pieces.push(Piece {
            url: whole.url.clone(),
            range: Some((from, to)),
            same: Some(version.clone()),
            seconds: whole.seconds * (to - from) as f64 / size as f64,
        });
        from = to;
    }
    Ok(Track {
        pieces,
        is_whole: true,
    })
}

/// Says whether these are the same pieces. What follows a question mark is often a permission
/// that changes every hour.
fn mark(tracks: &[(String, Track)]) -> u64 {
    let mut sum = 0xcbf2_9ce4_8422_2325_u64;
    let mut add = |text: &str| {
        for byte in text.bytes().chain([0]) {
            sum = (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    };
    for (name, track) in tracks {
        add(name);
        for piece in &track.pieces {
            add(piece.url.split('?').next().unwrap_or_default());
            add(&format!(
                "{:?} {:?} {}",
                piece.range, piece.same, piece.seconds
            ));
        }
    }
    sum
}

/// What is safely on the disk: for each track, so many pieces with so many bytes.
#[derive(Debug, Default, PartialEq, Eq)]
struct Notes {
    mark: u64,
    done: BTreeMap<String, (usize, u64)>,
}

impl Notes {
    fn read(path: &Path) -> Option<Self> {
        let mut text = String::new();
        File::open(path)
            .ok()?
            .take(1 << 20)
            .read_to_string(&mut text)
            .ok()?;
        let mut lines = text.lines();
        let mark = lines.next()?.strip_prefix("film 1 ")?.parse().ok()?;
        let mut done = BTreeMap::new();
        loop {
            // The last line proves that the others are there.
            let line = lines.next()?;
            if line == "end" {
                return Some(Self { mark, done });
            }
            let mut words = line.split(' ');
            let name = words.next()?.to_owned();
            let (count, bytes) = (words.next()?.parse().ok()?, words.next()?.parse().ok()?);
            done.insert(name, (count, bytes));
        }
    }

    /// The old notes stay until the new ones are complete.
    fn write(&self, path: &Path) -> io::Result<()> {
        let mut text = format!("film 1 {}\n", self.mark);
        for (name, (count, bytes)) in &self.done {
            text += &format!("{name} {count} {bytes}\n");
        }
        text += "end\n";
        let new = path.with_extension("new");
        let mut file = File::create(&new)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(new, path)
    }

    fn bytes(&self) -> u64 {
        self.done.values().map(|it| it.1).sum()
    }
}

/// How many bytes are there of a film that was cut off. `None` if these notes are not about one.
pub fn kept(notes: &Path) -> Option<u64> {
    Notes::read(notes).map(|notes| notes.bytes())
}

/// Fetches everything that is not there yet. Returns how many seconds the film has.
pub fn fetch(
    web: &Web,
    url: &str,
    height: u32,
    (folder, notes_at): (&Path, &Path),
    control: &Control,
) -> Result<f64, Trouble> {
    let parts = match get_list(web, url, control)? {
        List::Pieces(tracks) => list::pair(tracks, None)?,
        List::Qualities(all) => {
            let wanted = all.iter().find(|it| it.height == height);
            load(
                web,
                wanted.ok_or(Trouble::Web(speed::Trouble::Changed))?,
                control,
            )?
        }
    };
    let tracks = tracks(&parts).into_iter();
    let tracks = tracks.map(|(name, track)| Ok((name, cut(web, track, control)?)));
    let tracks = tracks.collect::<Result<Vec<_>, Trouble>>()?;
    let mark = mark(&tracks);
    fs::create_dir_all(folder)?;
    if let Some(folder) = notes_at.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut notes = match Notes::read(notes_at) {
        // Two versions in one film would be worse than none.
        Some(notes) if notes.mark != mark && notes.bytes() > 0 => {
            return Err(Trouble::Web(speed::Trouble::Changed));
        }
        Some(notes) if notes.mark == mark => notes,
        _ => Notes {
            mark,
            ..Notes::default()
        },
    };
    // Single pieces of an earlier try, whose end nobody noted.
    for file in fs::read_dir(folder)?.flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".picture") && !name.ends_with(".sound") {
            let _ = fs::remove_file(file.path());
        }
    }
    for (name, _) in &tracks {
        // The notes may be older than the file, but never the other way round.
        let long = fs::metadata(folder.join(name)).map_or(0, |it| it.len());
        if notes.done.get(name).is_some_and(|it| it.1 > long) {
            notes.done.remove(name);
        }
    }
    control.received.store(notes.bytes(), Ordering::Relaxed);
    for at in 0..tracks.len() {
        let guess = |notes: &Notes| guess(&tracks, notes);
        control.total.store(guess(&notes), Ordering::Relaxed);
        let track = Fetch {
            web,
            control,
            folder,
            notes_at,
            name: &tracks[at].0,
            pieces: &tracks[at].1.pieces,
        };
        track.run(&mut notes, &|notes| {
            control.total.store(guess(notes), Ordering::Relaxed);
        })?;
    }
    Ok(list::seconds(&parts))
}

/// How large everything will be, as far as the pieces that are here tell.
fn guess(tracks: &[(String, Track)], notes: &Notes) -> u64 {
    let size = |(name, track): &(String, Track)| {
        let ranges = track
            .pieces
            .iter()
            .map(|it| it.range.map(|(from, to)| to - from));
        if let Some(sizes) = ranges.collect::<Option<Vec<_>>>() {
            return sizes.iter().sum();
        }
        let (count, bytes) = notes.done.get(name).copied().unwrap_or_default();
        let seconds = |pieces: &[Piece]| pieces.iter().map(|it| it.seconds).sum::<f64>();
        let (here, all) = (
            seconds(&track.pieces[..count.min(track.pieces.len())]),
            seconds(&track.pieces),
        );
        match (here > 0., name.ends_with(".sound")) {
            (true, _) => (bytes as f64 / here * all) as u64,
            // Usual for sound.
            (_, true) => (all * 16_000.) as u64,
            _ => 0,
        }
    };
    tracks.iter().map(size).sum()
}

/// One track.
struct Fetch<'a> {
    web: &'a Web,
    control: &'a Control,
    folder: &'a Path,
    notes_at: &'a Path,
    name: &'a str,
    pieces: &'a [Piece],
}

#[derive(Default)]
struct Desk {
    /// The next piece that nobody works on.
    next: usize,
    /// The next piece that belongs into the file.
    due: usize,
    ready: BTreeMap<usize, u64>,
    failed: Option<Trouble>,
    over: bool,
}

impl Fetch<'_> {
    fn run(&self, notes: &mut Notes, tell: &dyn Fn(&Notes)) -> Result<(), Trouble> {
        let (due, mut bytes) = notes.done.get(self.name).copied().unwrap_or_default();
        if due >= self.pieces.len() {
            return Ok(());
        }
        let path = self.folder.join(self.name);
        let mut options = OpenOptions::new();
        let mut file = options
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        // What came after the last note may be half a piece.
        file.set_len(bytes)?;
        file.seek(SeekFrom::End(0))?;
        let desk = Mutex::new(Desk {
            next: due,
            due,
            ..Desk::default()
        });
        let changed = Condvar::new();
        thread::scope(|scope| {
            let left = self.pieces.len() - due;
            for _ in 0..WORKERS.min(left) {
                scope.spawn(|| self.work(&desk, &changed));
            }
            let result = self.collect(&desk, &changed, &mut file, notes, &mut bytes, tell);
            let mut state = lock(&desk);
            state.over = true;
            drop(state);
            changed.notify_all();
            // What is complete stays, also if the rest failed.
            let noted = self.note(&file, notes);
            result.and(noted)
        })
    }

    fn piece(&self, at: usize) -> std::path::PathBuf {
        self.folder.join(format!("{}.{at}", self.name))
    }

    /// Fetches one piece after the other into files of their own.
    fn work(&self, desk: &Mutex<Desk>, changed: &Condvar) {
        loop {
            let at = {
                let full = |desk: &mut Desk| !desk.over && desk.next >= desk.due + AHEAD;
                let desk = changed.wait_while(lock(desk), full);
                let mut desk = desk.unwrap_or_else(PoisonError::into_inner);
                if desk.over || desk.failed.is_some() || desk.next >= self.pieces.len() {
                    return;
                }
                desk.next += 1;
                desk.next - 1
            };
            self.control.working.fetch_add(1, Ordering::Relaxed);
            let result = self.one(at, desk);
            self.control.working.fetch_sub(1, Ordering::Relaxed);
            let mut desk = lock(desk);
            match result {
                Ok(size) => _ = desk.ready.insert(at, size),
                Err(trouble) => desk.failed = desk.failed.take().or(Some(trouble)),
            }
            drop(desk);
            changed.notify_all();
        }
    }

    fn one(&self, at: usize, desk: &Mutex<Desk>) -> Result<u64, Trouble> {
        ask(self.web, &self.pieces[at], self.control, |answer, want| {
            let file = File::create(self.piece(at));
            let mut file = file.map_err(|error| Failed::For(error.into()))?;
            let mut mine = 0;
            let result = read(answer, want, PIECE, |bytes| {
                file.write_all(bytes)?;
                mine += bytes.len() as u64;
                // Nobody waits for it any more.
                if lock(desk).over {
                    return Err(Trouble::Stopped);
                }
                self.control.pace(bytes.len())
            });
            if result.is_err() {
                // They will be counted again.
                self.control.received.fetch_sub(mine, Ordering::Relaxed);
            }
            result
        })
    }

    /// Puts the pieces into the file, in order.
    fn collect(
        &self,
        desk: &Mutex<Desk>,
        changed: &Condvar,
        file: &mut File,
        notes: &mut Notes,
        bytes: &mut u64,
        tell: &dyn Fn(&Notes),
    ) -> Result<(), Trouble> {
        let mut noted = Instant::now();
        loop {
            let (at, size) = {
                let mut desk = lock(desk);
                loop {
                    self.control.go_on()?;
                    let due = desk.due;
                    if due == self.pieces.len() {
                        return Ok(());
                    }
                    if let Some(size) = desk.ready.remove(&due) {
                        break (due, size);
                    }
                    if let Some(trouble) = desk.failed.clone() {
                        return Err(trouble);
                    }
                    let waited = changed.wait_timeout(desk, TICK);
                    desk = waited.unwrap_or_else(PoisonError::into_inner).0;
                }
            };
            let path = self.piece(at);
            let copied = io::copy(&mut File::open(&path)?, file)?;
            if copied != size {
                return Err(Trouble::File);
            }
            let _ = fs::remove_file(path);
            if at == 0 || self.pieces[..at].iter().all(|it| it.seconds == 0.) {
                // Better now than after an hour.
                self.taste()?;
            }
            *bytes += size;
            notes.done.insert(self.name.to_owned(), (at + 1, *bytes));
            tell(notes);
            if noted.elapsed() >= NOTE {
                self.note(file, notes)?;
                noted = Instant::now();
            }
            lock(desk).due = at + 1;
            changed.notify_all();
        }
    }

    /// Refuses what cannot become a film as soon as its beginning is here.
    fn taste(&self) -> Result<(), Trouble> {
        let picture = self.name.ends_with(".picture");
        match crate::join::taste(&self.folder.join(self.name), picture) {
            // More may be needed to tell.
            Ok(()) | Err(crate::Fault::Broken | crate::Fault::Unknown) => Ok(()),
            Err(fault) => Err(fault.into()),
        }
    }

    /// First the bytes, then the note about them.
    fn note(&self, file: &File, notes: &Notes) -> Result<(), Trouble> {
        file.sync_data()?;
        Ok(notes.write(self.notes_at)?)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
    };

    use super::*;

    #[test]
    fn a_server_cannot_make_dash_plan_a_film_without_end() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/film.mp4", listener.local_addr().unwrap());
        thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let head = lines.map_while(Result::ok).take_while(|it| !it.is_empty());
                assert!(head.count() > 1);
                let _ = stream.write_all(
                    b"HTTP/1.1 206 Partial Content\r\nETag: \"a\"\r\nContent-Length: 1\r\n\
                      Content-Range: bytes 0-0/2199023255552\r\nConnection: close\r\n\r\nx",
                );
            }
        });
        let web = Web {
            agent: "test".into(),
            private: false,
            cookies: Arc::new(|_| String::new()),
            allows: Arc::new(|_| true),
        };
        let track = Track {
            pieces: vec![plain(&url)],
            is_whole: true,
        };
        let cut = cut(&web, &track, &Control::default());
        assert!(cut == Err(Trouble::Broken));
    }
}
