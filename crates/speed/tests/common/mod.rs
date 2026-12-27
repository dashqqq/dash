//! A server with every bad habit, for tests on this PC. `bench speed` uses it as well.
//!
//! The delay and the loss of a long line are a model: how much may be on its way grows with
//! every round trip, and shrinks when something is lost. The real line of a PC cannot be made
//! worse without a driver, which tests must not install.
#![allow(dead_code)]

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// What a file holds at this place. Two versions differ everywhere.
pub fn content(version: u64, from: u64, count: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(count + 16);
    let mut word = from / 8;
    while out.len() < count + 8 {
        let mut mixed = (word ^ (version << 48)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        mixed ^= mixed >> 29;
        out.extend(mixed.wrapping_mul(0xBF58_476D_1CE4_E5B9).to_le_bytes());
        word += 1;
    }
    out.drain(..(from % 8) as usize);
    out.truncate(count);
    out
}

#[derive(Clone, Debug)]
pub struct Habits {
    pub size: u64,
    /// Bytes per second.
    pub each: Option<u64>,
    pub together: Option<u64>,
    /// A round trip.
    pub delay: Duration,
    /// How many of a hundred packets get lost.
    pub loss: f64,
    /// The connection breaks after so many bytes.
    pub breaks: Option<u64>,
    /// More connections than that get "too many requests".
    pub most: Option<usize>,
    /// How many seconds those should wait.
    pub wait: u64,
    /// Every second connection stops sending after this, but stays open.
    pub hangs: Option<u64>,
    pub ranges: bool,
    pub says_size: bool,
    /// "ETag", "weak", "date", "fresh" or "" for nothing.
    pub mark: &'static str,
    /// Hangs up on everyone who does not come from a page of this site.
    pub own_visitors: bool,
    /// Answers every request with this.
    pub refuses: Option<&'static str>,
}

impl Default for Habits {
    fn default() -> Self {
        Self {
            size: 20 << 20,
            each: None,
            together: None,
            delay: Duration::ZERO,
            loss: 0.,
            breaks: None,
            most: None,
            wait: 1,
            hangs: None,
            ranges: true,
            says_size: true,
            mark: "ETag",
            own_visitors: false,
            refuses: None,
        }
    }
}

pub struct Site {
    pub port: u16,
    pub habits: Mutex<Habits>,
    pub version: AtomicU64,
    /// Now, the most at once, and in all.
    pub open: AtomicUsize,
    pub most_open: AtomicUsize,
    pub requests: AtomicUsize,
    pub sent: AtomicU64,
    /// Nobody gets an answer.
    pub gone: AtomicBool,
    /// Until when the shared line is busy.
    busy: Mutex<Instant>,
    /// When a file was first asked for.
    pub begin: Mutex<Option<Instant>>,
    /// The headers of the last request.
    pub heard: Mutex<HashMap<String, String>>,
}

impl Site {
    pub fn start(habits: Habits) -> Arc<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let site = Arc::new(Self {
            port: listener.local_addr().unwrap().port(),
            habits: Mutex::new(habits),
            version: AtomicU64::new(1),
            open: AtomicUsize::new(0),
            most_open: AtomicUsize::new(0),
            requests: AtomicUsize::new(0),
            sent: AtomicU64::new(0),
            gone: AtomicBool::new(false),
            busy: Mutex::new(Instant::now()),
            begin: Mutex::new(None),
            heard: Mutex::new(HashMap::new()),
        });
        let serving = site.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let site = serving.clone();
                thread::spawn(move || {
                    let _ = site.serve(stream);
                });
            }
        });
        site
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/file.bin", self.port)
    }

    pub fn habit(&self, change: impl FnOnce(&mut Habits)) {
        change(&mut self.habits.lock().unwrap());
    }

    fn serve(&self, stream: TcpStream) -> std::io::Result<()> {
        let mut lines = BufReader::new(stream.try_clone()?);
        let mut stream = stream;
        loop {
            let mut heard = HashMap::new();
            let mut path = String::new();
            loop {
                let mut line = String::new();
                if lines.read_line(&mut line)? == 0 {
                    return Ok(());
                }
                let line = line.trim_end();
                if line.is_empty() {
                    break;
                }
                match line.split_once(": ") {
                    Some((name, value)) => {
                        heard.insert(name.to_ascii_lowercase(), value.to_owned());
                    }
                    None => path = line.split(' ').nth(1).unwrap_or_default().to_owned(),
                }
            }
            if self.gone.load(Ordering::SeqCst) {
                return Ok(());
            }
            self.requests.fetch_add(1, Ordering::SeqCst);
            *self.heard.lock().unwrap() = heard.clone();
            if let Some(to) = path.strip_prefix("/to?") {
                write!(
                    stream,
                    "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n"
                )?;
                continue;
            }
            if path == "/favicon.ico" {
                write!(
                    stream,
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n"
                )?;
                continue;
            }
            if path == "/page" {
                // A page that is signed in, and begins the download by itself.
                let page = "<title>page</title><script>setTimeout(() => location = '/file.bin', 300)\
                            </script>";
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
                     Set-Cookie: login=yes; SameSite=Strict; HttpOnly\r\n\r\n{page}",
                    page.len()
                )?;
                continue;
            }
            let open = self.open.fetch_add(1, Ordering::SeqCst) + 1;
            self.most_open.fetch_max(open, Ordering::SeqCst);
            let result = self.answer(&mut stream, &path, &heard, open);
            self.open.fetch_sub(1, Ordering::SeqCst);
            result?;
        }
    }

    fn answer(
        &self,
        stream: &mut TcpStream,
        path: &str,
        heard: &HashMap<String, String>,
        open: usize,
    ) -> std::io::Result<()> {
        self.begin.lock().unwrap().get_or_insert_with(Instant::now);
        let habits = self.habits.lock().unwrap().clone();
        let version = self.version.load(Ordering::SeqCst);
        thread::sleep(habits.delay);
        if let Some(refuses) = habits.refuses {
            return write!(stream, "HTTP/1.1 {refuses}\r\nContent-Length: 0\r\n\r\n");
        }
        if habits.most.is_some_and(|most| open > most) {
            return write!(
                stream,
                "HTTP/1.1 429 Too Many Requests\r\nRetry-After: {}\r\nContent-Length: 0\r\n\r\n",
                habits.wait
            );
        }
        let mark = match habits.mark {
            "ETag" => format!("\"v{version}\""),
            "weak" => format!("W/\"v{version}\""),
            "date" => format!("Mon, 01 Dec 2025 10:00:0{version} GMT"),
            // The same second for every version.
            "fresh" => "Mon, 01 Dec 2025 11:59:30 GMT".to_owned(),
            _ => String::new(),
        };
        let from = format!("http://127.0.0.1:{}/", self.port);
        if habits.own_visitors && heard.get("referer") != Some(&from) {
            return Err(std::io::Error::other("a stranger"));
        }
        let same = heard.get("if-range").is_none_or(|it| *it == mark);
        let range = heard.get("range").filter(|_| habits.ranges && same);
        let range = range.and_then(|it| it.strip_prefix("bytes=")?.split_once('-'));
        let size = habits.size;
        let (from, to) = match range {
            Some((from, to)) => {
                let from: u64 = from.parse().unwrap();
                (from, to.parse().map_or(size, |to: u64| (to + 1).min(size)))
            }
            None => (0, size),
        };
        if from >= size && size > 0 {
            return write!(
                stream,
                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\n\r\n"
            );
        }
        let mut head = match range {
            Some(_) => format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{}/{size}\r\n",
                to - 1
            ),
            None => "HTTP/1.1 200 OK\r\n".to_owned(),
        };
        head += &format!(
            "Content-Type: application/octet-stream\r\n\
             Content-Disposition: attachment; filename={}\r\n",
            path.trim_start_matches('/')
        );
        head += match habits.mark {
            "" => "",
            "date" | "fresh" => "Date: Mon, 01 Dec 2025 12:00:00 GMT\r\nLast-Modified: ",
            _ => "ETag: ",
        };
        if !mark.is_empty() {
            head += &format!("{mark}\r\n");
        }
        if habits.says_size {
            head += &format!("Content-Length: {}\r\n\r\n", to - from);
        } else {
            head += "Connection: close\r\n\r\n";
        }
        stream.write_all(head.as_bytes())?;
        let number = self.requests.load(Ordering::SeqCst) as u64;
        self.send(stream, &habits, version, from, to, number)?;
        match habits.says_size {
            true => Ok(()),
            false => Err(std::io::Error::other("the end")),
        }
    }

    fn send(
        &self,
        stream: &mut TcpStream,
        habits: &Habits,
        version: u64,
        from: u64,
        to: u64,
        number: u64,
    ) -> std::io::Result<()> {
        let mut at = from;
        let begin = Instant::now();
        let mut dice = number.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        // What may be on its way without an answer.
        let (mut window, most) = (64u64 << 10, 2u64 << 20);
        while at < to {
            if self.gone.load(Ordering::SeqCst) {
                return Err(std::io::Error::other("gone"));
            }
            let sent = at - from;
            if habits.breaks.is_some_and(|after| sent >= after) {
                return Err(std::io::Error::other("breaks"));
            }
            if habits
                .hangs
                .is_some_and(|after| sent >= after && number.is_multiple_of(2))
            {
                thread::sleep(Duration::from_secs(30));
                return Err(std::io::Error::other("hangs"));
            }
            let slowest = habits.each.into_iter().chain(habits.together).min();
            let piece = match slowest {
                // About 50 pieces in each second.
                Some(speed) => (speed / 50).clamp(1 << 10, 256 << 10),
                None => 256 << 10,
            };
            let long = !habits.delay.is_zero();
            let piece = if long { window } else { piece }.min(to - at);
            stream.write_all(&content(version, at, piece as usize))?;
            at += piece;
            self.sent.fetch_add(piece, Ordering::SeqCst);
            if long {
                thread::sleep(habits.delay);
                let packets = (piece / 1460).max(1) as f64;
                dice ^= dice << 13;
                dice ^= dice >> 7;
                dice ^= dice << 17;
                let lost =
                    (dice % 1_000_000) as f64 / 1e6 > (1. - habits.loss / 100.).powf(packets);
                window = match lost {
                    true => (window / 2).max(16 << 10),
                    // Doubling at first, then slower.
                    false if habits.loss == 0. || window < 256 << 10 => (window * 2).min(most),
                    false => (window + (64 << 10)).min(most),
                };
            }
            if let Some(speed) = habits.each {
                let due = Duration::from_secs_f64((at - from) as f64 / speed as f64);
                thread::sleep(due.saturating_sub(begin.elapsed()));
            }
            if let Some(speed) = habits.together {
                let until = {
                    let mut busy = self.busy.lock().unwrap();
                    // A sleep takes a little longer than asked. A real line does not lose that
                    // time: what waits at its beginning goes on. Without this, one connection
                    // got only 87 % of what two got.
                    let late = Instant::now() - Duration::from_millis(200);
                    let from = (*busy).max(late);
                    *busy = from + Duration::from_secs_f64(piece as f64 / speed as f64);
                    *busy
                };
                thread::sleep(until.saturating_duration_since(Instant::now()));
            }
        }
        Ok(())
    }
}
