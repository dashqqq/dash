//! Whole downloads against a server with bad habits. Every file is compared byte by byte.

mod common;

use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use common::{Habits, Site, content};
use speed::{Disk, Ending, Job, Journal, Order, Protocol, Store, Trouble, start};

const MB: u64 = 1 << 20;

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("dash-speed-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn file(&self) -> PathBuf {
        self.0.join("file.part")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn order(url: String, store: Arc<dyn Store>, known: Option<Journal>) -> Order {
    Order {
        url,
        agent: "dash test".into(),
        private: false,
        referrer: String::new(),
        cookies: Arc::new(|_| String::new()),
        store: Some(store),
        known,
        size: None,
        page: false,
        connections: None,
        most: 16,
        line: None,
        wifi: false,
        best: Protocol::Two,
    }
}

struct Run {
    job: Job,
    ending: mpsc::Receiver<Ending>,
}

impl Run {
    fn of(order: Order) -> Self {
        let (sender, ending) = mpsc::channel();
        let job = start(order, move |ending| sender.send(ending).unwrap());
        Self { job, ending }
    }

    /// Begins or goes on with the file in this folder.
    fn at(site: &Site, folder: &Folder) -> Self {
        Self::with(site, folder, |_| {})
    }

    fn with(site: &Site, folder: &Folder, change: impl FnOnce(&mut Order)) -> Self {
        let notes = folder.0.join("notes");
        let (disk, known) = Disk::open(&folder.file(), &notes).unwrap();
        let mut order = order(site.url(), Arc::new(disk), known);
        change(&mut order);
        Self::of(order)
    }

    fn end(self) -> Ending {
        self.ending.recv_timeout(Duration::from_secs(100)).unwrap()
    }

    /// Waits until so much is there.
    fn until(&self, bytes: u64) {
        let begin = Instant::now();
        while self.job.status().received < bytes {
            assert!(
                begin.elapsed() < Duration::from_secs(30),
                "{:?}",
                self.job.status()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[track_caller]
fn is_whole(path: &Path, version: u64, size: u64) {
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(bytes.len() as u64, size);
    assert!(bytes == content(version, 0, size as usize), "other bytes");
}

#[test]
fn a_file_arrives_whole() {
    for (size, mark, ranges, says_size) in [
        (20 * MB + 3, "ETag", true, true),
        (3, "ETag", true, true),
        (0, "ETag", false, true),
        (5 * MB, "date", true, true),
        (5 * MB, "weak", true, true),
        (5 * MB, "", true, true),
        (5 * MB, "ETag", false, true),
        (5 * MB, "", false, false),
    ] {
        let site = Site::start(Habits {
            size,
            mark,
            ranges,
            says_size,
            ..Habits::default()
        });
        let folder = Folder::new();
        let run = Run::at(&site, &folder);
        let job = run.job.clone();
        assert_eq!(run.end(), Ending::Whole, "{size} {mark} {ranges}");
        is_whole(&folder.file(), 1, size);
        assert_eq!(job.status().received, size);
        // Nobody holds it any more, so other programs can have it.
        let mut alone = std::fs::OpenOptions::new();
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut alone, 0);
        alone.write(true).open(folder.file()).unwrap();
    }
}

#[test]
fn a_limit_for_each_connection_is_met_with_more_of_them() {
    let site = Site::start(Habits {
        size: 60 * MB,
        each: Some(2 * MB),
        ..Habits::default()
    });
    let folder = Folder::new();
    let begin = Instant::now();
    let run = Run::at(&site, &folder);
    let job = run.job.clone();
    assert_eq!(run.end(), Ending::Whole);
    is_whole(&folder.file(), 1, 60 * MB);
    // One connection would take 30 seconds.
    let took = begin.elapsed().as_secs_f64();
    println!("{took:.1} s, {:?}", job.status().learned);
    assert!(took < 20., "{took}");
    assert!(site.most_open.load(Ordering::SeqCst) <= 17);
}

#[test]
fn a_limit_for_all_leaves_one_connection() {
    let site = Site::start(Habits {
        size: 40 * MB,
        together: Some(4 * MB),
        ..Habits::default()
    });
    let folder = Folder::new();
    let run = Run::at(&site, &folder);
    run.until(30 * MB);
    let status = run.job.status();
    assert_eq!(status.parts.len(), 1, "{status:?}");
    assert!(status.learned.no_more);
    assert_eq!(run.end(), Ending::Whole);
    is_whole(&folder.file(), 1, 40 * MB);
    assert!(site.most_open.load(Ordering::SeqCst) <= 3);
}

#[test]
fn connections_that_break_or_hang_cost_no_byte() {
    for (breaks, hangs) in [(Some(3 * MB), None), (None, Some(2 * MB))] {
        let site = Site::start(Habits {
            size: 40 * MB,
            each: Some(4 * MB),
            breaks,
            hangs,
            ..Habits::default()
        });
        let folder = Folder::new();
        assert_eq!(Run::at(&site, &folder).end(), Ending::Whole);
        is_whole(&folder.file(), 1, 40 * MB);
    }
}

#[test]
fn a_site_that_wants_fewer_gets_fewer() {
    let site = Site::start(Habits {
        size: 80 * MB,
        each: Some(4 * MB),
        most: Some(2),
        ..Habits::default()
    });
    let folder = Folder::new();
    let run = Run::at(&site, &folder);
    let job = run.job.clone();
    assert_eq!(run.end(), Ending::Whole);
    is_whole(&folder.file(), 1, 80 * MB);
    assert!(job.status().learned.asked);
    // The first try, and not again and again.
    let requests = site.requests.load(Ordering::SeqCst);
    assert!(requests < 12, "{requests}");
}

#[test]
fn it_goes_on_after_a_stop() {
    let site = Site::start(Habits {
        size: 30 * MB,
        each: Some(10 * MB),
        ..Habits::default()
    });
    let folder = Folder::new();
    for part in 1..3 {
        let run = Run::at(&site, &folder);
        run.until(part * 8 * MB);
        run.job.stop();
        assert_eq!(run.end(), Ending::Stopped);
    }
    let sent = site.sent.load(Ordering::SeqCst);
    assert_eq!(Run::at(&site, &folder).end(), Ending::Whole);
    is_whole(&folder.file(), 1, 30 * MB);
    let rest = site.sent.load(Ordering::SeqCst) - sent;
    assert!(rest < 16 * MB, "fetched {rest} again");
}

#[test]
fn two_versions_are_never_put_together() {
    for mark in ["ETag", "date"] {
        let site = Site::start(Habits {
            size: 20 * MB,
            each: Some(8 * MB),
            mark,
            ..Habits::default()
        });
        let folder = Folder::new();
        let run = Run::at(&site, &folder);
        run.until(4 * MB);
        run.job.stop();
        assert_eq!(run.end(), Ending::Stopped);
        site.version.store(2, Ordering::SeqCst);
        let changed = Ending::Failed(Trouble::Changed);
        assert_eq!(Run::at(&site, &folder).end(), changed, "{mark}");
        // Also if only the size is another one.
        site.version.store(1, Ordering::SeqCst);
        site.habit(|habits| habits.size += 1);
        assert_eq!(Run::at(&site, &folder).end(), changed, "{mark}");
    }
    // It changes while it is being fetched, and connections break.
    let site = Site::start(Habits {
        size: 40 * MB,
        each: Some(4 * MB),
        breaks: Some(9 * MB),
        ..Habits::default()
    });
    let folder = Folder::new();
    let run = Run::at(&site, &folder);
    run.until(3 * MB);
    site.version.store(2, Ordering::SeqCst);
    assert_eq!(run.end(), Ending::Failed(Trouble::Changed));
}

/// Without anything that surely names the version there is one connection, and no resuming.
#[test]
fn an_unsure_version_is_never_continued() {
    for mark in ["fresh", "weak", ""] {
        let site = Site::start(Habits {
            size: 20 * MB,
            each: Some(4 * MB),
            mark,
            ..Habits::default()
        });
        let folder = Folder::new();
        let run = Run::at(&site, &folder);
        run.until(10 * MB);
        assert!(!run.job.status().can_resume, "{mark}");
        assert_eq!(site.most_open.load(Ordering::SeqCst), 1, "{mark}");
        run.job.stop();
        assert_eq!(run.end(), Ending::Stopped);
        site.version.store(2, Ordering::SeqCst);
        assert_eq!(Run::at(&site, &folder).end(), Ending::Whole);
        is_whole(&folder.file(), 2, 20 * MB);
    }
}

#[test]
fn a_network_that_comes_back_is_enough() {
    let site = Site::start(Habits {
        size: 30 * MB,
        each: Some(10 * MB),
        ..Habits::default()
    });
    let folder = Folder::new();
    let run = Run::at(&site, &folder);
    run.until(5 * MB);
    site.gone.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_secs(6));
    site.gone.store(false, Ordering::SeqCst);
    assert_eq!(run.end(), Ending::Whole);
    is_whole(&folder.file(), 1, 30 * MB);
}

#[test]
fn what_a_server_refuses_is_not_a_file() {
    for (answer, trouble) in [
        ("404 Not Found", Trouble::Refused(404)),
        ("403 Forbidden", Trouble::Refused(403)),
        ("429 Slow\r\nRetry-After: 9999", Trouble::Busy(9999)),
        ("206 Part\r\nContent-Range: bytes 5-9/10", Trouble::NotOurs),
        ("200 OK\r\nContent-Encoding: gzip", Trouble::NotOurs),
    ] {
        let site = Site::start(Habits {
            refuses: Some(answer),
            ..Habits::default()
        });
        let folder = Folder::new();
        let ending = Run::at(&site, &folder).end();
        assert_eq!(ending, Ending::Failed(trouble), "{answer}");
    }
    let site = Site::start(Habits::default());
    let folder = Folder::new();
    let run = Run::with(&site, &folder, |order| order.size = Some(5));
    assert_eq!(run.end(), Ending::Failed(Trouble::NotOurs));
}

/// Such a number once ended the thread that leads, and left another one running forever.
#[test]
fn a_mad_waiting_time_does_not_matter_while_one_connection_works() {
    for wait in [u64::MAX, 1_000_000] {
        let site = Site::start(Habits {
            size: 30 * MB,
            each: Some(6 * MB),
            most: Some(1),
            wait,
            ..Habits::default()
        });
        let folder = Folder::new();
        let begin = std::time::Instant::now();
        assert_eq!(Run::at(&site, &folder).end(), Ending::Whole, "{wait}");
        // Five seconds at this speed. The free place is used at once.
        let took = begin.elapsed();
        assert!(took < Duration::from_secs(12), "{wait}: {took:?}");
        is_whole(&folder.file(), 1, 30 * MB);
    }
}

/// The one that worked breaks. Then nobody waits for weeks.
#[test]
fn a_mad_waiting_time_is_not_waited_for() {
    let site = Site::start(Habits {
        size: 30 * MB,
        each: Some(6 * MB),
        most: Some(1),
        wait: 1_000_000,
        breaks: Some(20 * MB),
        ..Habits::default()
    });
    let folder = Folder::new();
    assert_eq!(Run::at(&site, &folder).end(), Ending::Whole);
    is_whole(&folder.file(), 1, 30 * MB);
}

#[test]
fn a_site_learns_that_the_user_comes_from_its_own_page_and_no_other_site_does() {
    let site = Site::start(Habits {
        own_visitors: true,
        ..Habits::default()
    });
    let folder = Folder::new();
    let page = format!("http://127.0.0.1:{}/private/page?name=me", site.port);
    let run = Run::with(&site, &folder, |order| order.referrer = page);
    assert_eq!(run.end(), Ending::Whole);

    let site = Site::start(Habits::default());
    for page in ["http://127.0.0.1:1/", "https://bank.example/account", "odd"] {
        let folder = Folder::new();
        let run = Run::with(&site, &folder, |order| order.referrer = page.to_owned());
        assert_eq!(run.end(), Ending::Whole);
        assert_eq!(site.heard.lock().unwrap().get("referer"), None, "{page}");
    }
}

#[test]
fn cookies_go_only_where_they_belong() {
    let (one, other) = (
        Site::start(Habits::default()),
        Site::start(Habits::default()),
    );
    let folder = Folder::new();
    let own = format!("http://127.0.0.1:{}/", one.port);
    let run = Run::with(&one, &folder, |order| {
        order.url = format!("{own}to?{}", other.url());
        order.cookies = Arc::new(move |url| match url.starts_with(&own) {
            true => "who=me".into(),
            false => String::new(),
        });
    });
    assert_eq!(run.end(), Ending::Whole);
    assert_eq!(one.heard.lock().unwrap()["cookie"], "who=me");
    assert!(!other.heard.lock().unwrap().contains_key("cookie"));
}

#[test]
fn a_limit_of_the_user_holds() {
    let site = Site::start(Habits {
        size: 12 * MB,
        ..Habits::default()
    });
    let folder = Folder::new();
    let begin = Instant::now();
    let run = Run::at(&site, &folder);
    run.job.limit(Some(4 * MB));
    assert_eq!(run.end(), Ending::Whole);
    let took = begin.elapsed().as_secs_f64();
    assert!((2. ..5.).contains(&took), "{took}");
}

/// A disk that forgets what was not yet safe when the power goes: each write that Windows had
/// only in memory arrives, arrives in part, or not at all.
struct Shaky {
    now: Mutex<Memory>,
    /// The power goes after so many writes.
    left: AtomicU64,
}

#[derive(Default)]
struct Memory {
    safe: Vec<u8>,
    waiting: Vec<(u64, Vec<u8>)>,
    note: Option<Journal>,
}

impl Shaky {
    fn dead(&self) -> io::Result<()> {
        let left = self.left.load(Ordering::SeqCst);
        if left == 0 {
            return Err(io::Error::other("no power"));
        }
        self.left.store(left - 1, Ordering::SeqCst);
        Ok(())
    }
}

fn put(safe: &mut [u8], at: u64, bytes: &[u8]) {
    safe[at as usize..at as usize + bytes.len()].copy_from_slice(bytes);
}

impl Store for Shaky {
    fn prepare(&self, size: Option<u64>) -> io::Result<()> {
        self.now.lock().unwrap().safe = vec![0; size.unwrap() as usize];
        Ok(())
    }

    fn write(&self, at: u64, bytes: &[u8]) -> io::Result<()> {
        let mut now = self.now.lock().unwrap();
        self.dead()?;
        now.waiting.push((at, bytes.to_vec()));
        Ok(())
    }

    fn settle(&self) -> io::Result<()> {
        let mut now = self.now.lock().unwrap();
        self.dead()?;
        let Memory { safe, waiting, .. } = &mut *now;
        for (at, bytes) in waiting.drain(..) {
            put(safe, at, &bytes);
        }
        Ok(())
    }

    fn note(&self, journal: &Journal) -> io::Result<()> {
        let mut now = self.now.lock().unwrap();
        self.dead()?;
        now.note = Some(journal.clone());
        Ok(())
    }
}

/// 50 downloads, and in each the power goes at up to 12 random moments.
#[test]
fn power_cuts_never_leave_a_wrong_byte() {
    let some = [1, 2, 3, 4, 5].map(|seed| std::thread::spawn(move || cut_power(seed, 10)));
    let all = some.map(|it| it.join().unwrap());
    let (cuts, kept) = all
        .iter()
        .fold((0, 0), |sum, it| (sum.0 + it.0, sum.1 + it.1));
    println!("{cuts} power cuts, {} MB kept over them", kept >> 20);
    assert!(cuts >= 50 && kept > 0);
}

fn cut_power(seed: u64, rounds: usize) -> (usize, usize) {
    const SIZE: u64 = 9 * MB + 77;
    let mut seed = seed * 0x5EED_u64;
    let mut random = move |below: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % below
    };
    let (mut cuts, mut kept) = (0, 0);
    for round in 0..rounds {
        let site = Site::start(Habits {
            size: SIZE,
            each: Some(20 * MB),
            ..Habits::default()
        });
        let (mut safe, mut note): (Vec<u8>, Option<Journal>) = (Vec::new(), None);
        for cut in 0.. {
            let left = if cut < 12 { 1 + random(40) } else { u64::MAX };
            let shaky = Arc::new(Shaky {
                now: Mutex::new(Memory {
                    safe: std::mem::take(&mut safe),
                    waiting: Vec::new(),
                    note: note.clone(),
                }),
                left: AtomicU64::new(left),
            });
            let run = Run::of({
                let mut order = order(site.url(), shaky.clone(), note.clone());
                order.connections = Some(4);
                order
            });
            let ending = run.end();
            let mut now = shaky.now.lock().unwrap();
            if ending == Ending::Whole {
                assert!(now.waiting.is_empty(), "not everything is on the disk");
                assert!(now.safe == content(1, 0, SIZE as usize), "round {round}");
                break;
            }
            cuts += 1;
            // What Windows had in memory is lost, in any mixture.
            let Memory {
                safe: disk,
                waiting,
                ..
            } = &mut *now;
            for (at, bytes) in waiting.drain(..) {
                let there = match random(3) {
                    0 => 0,
                    1 => bytes.len(),
                    _ => random(bytes.len() as u64 + 1) as usize,
                };
                put(disk, at, &bytes[..there]);
            }
            if let Some(note) = &now.note {
                for &(from, to) in note.pieces() {
                    let (from, count) = (from as usize, (to - from) as usize);
                    let real = content(1, from as u64, count);
                    assert!(
                        now.safe[from..from + count] == real,
                        "the note promises too much"
                    );
                    kept += count;
                }
            }
            note = now.note.clone();
            safe = std::mem::take(&mut now.safe);
        }
    }
    (cuts, kept)
}
