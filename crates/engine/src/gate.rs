//! The way out for an agent's window: every connection of its page engine goes through here.
//!
//! The address of a page says nothing about where its name leads. A name on the internet can
//! lead to the user's router, and can do so only from the second time on. So the engine is told
//! to use this as its proxy. It looks a name up itself, and connects to exactly the address
//! that it has checked, for every connection anew.
//!
//! What goes over https stays closed to dash: it only passes the bytes on.

use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Read, Write},
    net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use crate::is_local;

const CONNECT: Duration = Duration::from_secs(8);
/// How long someone may take to say what they want.
const PATIENCE: Duration = Duration::from_secs(30);
const HEAD: u64 = 256 << 10;
const MOST: usize = 512;

/// Told about a site, as in its address, that leads to this place on the user's network.
type Told = Box<dyn Fn(&str, IpAddr) + Send + Sync>;
type Look = Box<dyn Fn(&str, u16) -> io::Result<Vec<SocketAddr>> + Send + Sync>;

pub struct Gate {
    port: u16,
    look: Look,
    told: Told,
    allowed: Mutex<Allowed>,
    running: AtomicUsize,
}

#[derive(Default)]
struct Allowed {
    /// The user is using the page.
    everything: bool,
    /// Sites that the user agreed to, and the one place each of them may lead to. It is known
    /// from the first connection on.
    sites: HashMap<String, Option<IpAddr>>,
    /// Where sites that were refused have led.
    refused: HashMap<String, IpAddr>,
}

/// Why there is no connection.
#[derive(Debug)]
enum Closed {
    Inside,
    Failed,
}

impl Gate {
    /// Listens on this PC only, until dash ends. `names` lead where a test says.
    pub fn open(
        names: HashMap<String, IpAddr>,
        told: impl Fn(&str, IpAddr) + Send + Sync + 'static,
    ) -> io::Result<Arc<Self>> {
        let look = move |host: &str, port| match names.get(host) {
            Some(&place) => Ok(vec![SocketAddr::new(place, port)]),
            None => look_up(host, port),
        };
        Self::with(Box::new(look), Box::new(told))
    }

    fn with(look: Look, told: Told) -> io::Result<Arc<Self>> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let gate = Arc::new(Self {
            port: listener.local_addr()?.port(),
            look,
            told,
            allowed: Mutex::default(),
            running: AtomicUsize::new(0),
        });
        let gates = gate.clone();
        thread::Builder::new()
            .name("gate".into())
            .spawn(move || gates.listen(&listener))?;
        Ok(gate)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn allow(&self, site: &str) {
        let site = site.to_ascii_lowercase();
        let mut allowed = self.allowed();
        let place = allowed.refused.get(&site).copied();
        allowed.sites.insert(site, place);
    }

    pub fn allow_everything(&self, on: bool) {
        self.allowed().everything = on;
    }

    fn allowed(&self) -> MutexGuard<'_, Allowed> {
        self.allowed.lock().unwrap_or_else(|lock| lock.into_inner())
    }

    fn listen(self: Arc<Self>, listener: &TcpListener) {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                thread::sleep(Duration::from_millis(50));
                continue;
            };
            if self.running.fetch_add(1, Ordering::Relaxed) >= MOST {
                self.running.fetch_sub(1, Ordering::Relaxed);
                continue;
            }
            let gate = self.clone();
            let begun = thread::Builder::new()
                .name("gate connection".into())
                .stack_size(256 << 10)
                .spawn(move || {
                    // An error only means that one side has gone.
                    let _ = gate.serve(stream);
                    gate.running.fetch_sub(1, Ordering::Relaxed);
                });
            if begun.is_err() {
                self.running.fetch_sub(1, Ordering::Relaxed);
            }
        }
    }

    fn serve(&self, client: TcpStream) -> io::Result<()> {
        client.set_read_timeout(Some(PATIENCE))?;
        client.set_nodelay(true)?;
        let mut from = BufReader::new(client.try_clone()?);
        let head = read_head(&mut from)?;
        let mut words = head[0].split(' ');
        let (method, target) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
        if method == "CONNECT" {
            let Some((host, port)) = split(target, None) else {
                return refuse(&client, "400 Bad Request");
            };
            let site = as_written(&host, port, 443);
            return match self.connect(&site, &host, port) {
                Ok(server) => {
                    (&client).write_all(b"HTTP/1.1 200 Connected\r\n\r\n")?;
                    // Without encryption only a WebSocket comes this way.
                    if from.fill_buf()?.first() != Some(&0x16) {
                        return Ok(());
                    }
                    client.set_read_timeout(None)?;
                    tunnel(from, &client, &server)
                }
                Err(Closed::Inside) => refuse(&client, "403 Forbidden"),
                Err(Closed::Failed) => refuse(&client, "502 Bad Gateway"),
            };
        }
        let Some((site, path)) = plain_target(target) else {
            return refuse(&client, "400 Bad Request");
        };
        let Some((host, port)) = split(site, Some(80)) else {
            return refuse(&client, "400 Bad Request");
        };
        match self.connect(&as_written(&host, port, 80), &host, port) {
            Ok(server) => pass_on(from, &client, &server, &head, method, path),
            Err(Closed::Inside) => refuse(&client, "403 Forbidden"),
            Err(Closed::Failed) => refuse(&client, "502 Bad Gateway"),
        }
    }

    /// Only to an address that was looked at.
    fn connect(&self, site: &str, host: &str, port: u16) -> Result<TcpStream, Closed> {
        for place in self.places(site, host, port)? {
            if let Ok(stream) = TcpStream::connect_timeout(&place, CONNECT) {
                let _ = stream.set_nodelay(true);
                return Ok(stream);
            }
        }
        Err(Closed::Failed)
    }

    fn places(&self, site: &str, host: &str, port: u16) -> Result<Vec<SocketAddr>, Closed> {
        let places = (self.look)(host, port).map_err(|_| Closed::Failed)?;
        let inside = places.iter().find(|it| is_local(&it.ip().to_string()));
        let Some(inside) = inside.map(|it| it.ip()) else {
            return Ok(places);
        };
        let is_allowed = {
            let mut allowed = self.allowed();
            let agreed = match allowed.sites.get_mut(site) {
                Some(place) => *place.get_or_insert(inside) == inside,
                None => false,
            };
            let is_allowed = agreed || allowed.everything;
            if !is_allowed {
                allowed.refused.insert(site.to_owned(), inside);
            }
            is_allowed
        };
        if is_allowed {
            // One that also leads elsewhere does not go there instead.
            let here = |it: &SocketAddr| it.ip() == inside;
            return Ok(places.into_iter().filter(here).collect());
        }
        (self.told)(site, inside);
        Err(Closed::Inside)
    }
}

fn look_up(host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    // The engine never asks a name server for these either.
    if host == "localhost" || host.ends_with(".localhost") {
        return Ok(vec![SocketAddr::from((Ipv4Addr::LOCALHOST, port))]);
    }
    let mut places: Vec<_> = (host, port).to_socket_addrs()?.collect();
    // Many networks promise IPv6 and do not have it.
    places.sort_by_key(SocketAddr::is_ipv6);
    places.dedup();
    Ok(places)
}

/// "[::1]:80" and "a.example", without the brackets and in small letters.
fn split(site: &str, usual: Option<u16>) -> Option<(String, u16)> {
    let (host, port) = match site.rfind(':') {
        Some(at) if !site.ends_with(']') => (&site[..at], Some(site[at + 1..].parse().ok()?)),
        _ => (site, usual),
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some((host, port?))
}

/// As it is in the address of the page, where the usual port is left out.
fn as_written(host: &str, port: u16, usual: u16) -> String {
    let host = match host.contains(':') {
        true => format!("[{host}]"),
        false => host.to_owned(),
    };
    match port == usual {
        true => host,
        false => format!("{host}:{port}"),
    }
}

/// The site and the rest of "http://site/path".
fn plain_target(target: &str) -> Option<(&str, &str)> {
    let scheme = target.get(..7)?;
    let rest = &target[7..];
    if !scheme.eq_ignore_ascii_case("http://") {
        return None;
    }
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (site, path) = rest.split_at(end);
    // A name with a sign-in is the engine's to take apart.
    (!site.contains('@')).then_some((site, path))
}

/// The lines up to the empty one.
fn read_head(from: &mut impl BufRead) -> io::Result<Vec<String>> {
    let mut left = from.take(HEAD);
    let mut lines = Vec::new();
    loop {
        let mut line = Vec::new();
        left.read_until(b'\n', &mut line)?;
        if line.pop() != Some(b'\n') {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        if line.is_empty() {
            break;
        }
        // Each byte becomes one letter, so that nothing is lost.
        lines.push(line.into_iter().map(char::from).collect());
    }
    if lines.is_empty() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(lines)
}

fn write_head(to: &mut impl Write, lines: &[String]) -> io::Result<()> {
    let mut head = Vec::new();
    for line in lines {
        head.extend(line.chars().map(|letter| letter as u8));
        head.extend(b"\r\n");
    }
    head.extend(b"\r\n");
    to.write_all(&head)
}

fn value<'a>(lines: &'a [String], name: &str) -> Option<&'a str> {
    lines.iter().skip(1).find_map(|line| {
        let (at, value) = line.split_once(':')?;
        at.trim().eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

/// Without what only concerns one connection. Each has one request.
fn without_connection(lines: &[String]) -> Vec<String> {
    const OWN: [&str; 5] = [
        "connection",
        "proxy-connection",
        "proxy-authorization",
        "keep-alive",
        "upgrade",
    ];
    let first = lines.iter().take(1);
    let others = lines.iter().skip(1).filter(|line| {
        let name = line.split(':').next().unwrap_or("").trim();
        !OWN.iter().any(|own| name.eq_ignore_ascii_case(own))
    });
    let mut lines: Vec<_> = first.chain(others).cloned().collect();
    lines.push("Connection: close".into());
    lines
}

fn refuse(mut client: &TcpStream, status: &str) -> io::Result<()> {
    write!(
        client,
        "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

/// One request and its answer.
fn pass_on(
    mut from: BufReader<TcpStream>,
    client: &TcpStream,
    server: &TcpStream,
    head: &[String],
    method: &str,
    path: &str,
) -> io::Result<()> {
    let mut asks = without_connection(head);
    let slash = if path.starts_with('/') { "" } else { "/" };
    asks[0] = format!("{method} {slash}{path} HTTP/1.1");
    write_head(&mut &*server, &asks)?;
    let chunked = value(head, "transfer-encoding").is_some();
    let length = value(head, "content-length").and_then(|it| it.parse().ok());
    let mut to = server.try_clone()?;
    thread::scope(|scope| {
        // The server may answer before it has everything.
        scope.spawn(move || {
            if chunked {
                let _ = pass_chunks(&mut from, &mut to);
            } else if let Some(length) = length {
                let _ = io::copy(&mut (&mut from).take(length), &mut to);
            }
        });
        let answered = answer(server, client);
        // Ends the other direction as well.
        let _ = server.shutdown(Shutdown::Both);
        let _ = client.shutdown(Shutdown::Both);
        answered
    })
}

fn answer(server: &TcpStream, mut client: &TcpStream) -> io::Result<()> {
    let mut from = BufReader::new(server);
    loop {
        let head = read_head(&mut from)?;
        let status = head[0].split(' ').nth(1).unwrap_or("");
        let is_early = status.starts_with('1');
        if is_early && status == "101" {
            return Ok(());
        }
        write_head(&mut client, &without_connection(&head))?;
        if !is_early {
            break;
        }
    }
    io::copy(&mut from, &mut client)?;
    Ok(())
}

/// Up to and with the last piece, and not a byte more.
fn pass_chunks(from: &mut impl BufRead, to: &mut impl Write) -> io::Result<()> {
    loop {
        let mut line = Vec::new();
        from.take(1 << 10).read_until(b'\n', &mut line)?;
        to.write_all(&line)?;
        let text = String::from_utf8_lossy(&line);
        let size = text.split(';').next().unwrap_or("").trim();
        let size = u64::from_str_radix(size, 16).map_err(|_| io::ErrorKind::InvalidData)?;
        if size == 0 {
            break;
        }
        let whole = size.checked_add(2).ok_or(io::ErrorKind::InvalidData)?;
        if io::copy(&mut from.take(whole), to)? < whole {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
    }
    // Lines may follow the last piece.
    loop {
        let mut line = Vec::new();
        from.take(8 << 10).read_until(b'\n', &mut line)?;
        to.write_all(&line)?;
        if line.is_empty() || line == b"\r\n" {
            return Ok(());
        }
    }
}

fn tunnel(
    mut from: BufReader<TcpStream>,
    client: &TcpStream,
    server: &TcpStream,
) -> io::Result<()> {
    let mut to = server.try_clone()?;
    thread::scope(|scope| {
        scope.spawn(move || {
            let _ = io::copy(&mut from, &mut to);
            let _ = to.shutdown(Shutdown::Write);
        });
        let copied = io::copy(&mut &*server, &mut &*client);
        let _ = client.shutdown(Shutdown::Both);
        let _ = server.shutdown(Shutdown::Both);
        copied.map(|_| ())
    })
}

/// For the fuzzer, see `fuzz/README.md`. Not in any normal build.
#[cfg(fuzzing)]
pub fn fuzz(data: &[u8]) {
    let mut from = data;
    if let Ok(head) = read_head(&mut from) {
        let words: Vec<_> = head[0].split(' ').collect();
        let target = words.get(1).copied().unwrap_or("");
        if let Some((host, port)) = split(target, None) {
            let _ = as_written(&host, port, 443);
            let _ = is_local(&host);
        }
        if let Some((site, _)) = plain_target(target) {
            let _ = split(site, Some(80));
        }
        let lines = without_connection(&head);
        let _ = (value(&head, "content-length"), value(&lines, "host"));
        let mut out = Vec::new();
        let _ = write_head(&mut out, &lines);
        let _ = read_head(&mut &out[..]).expect("what it wrote is a head");
    }
    let mut passed = Vec::new();
    if pass_chunks(&mut from, &mut passed).is_ok() {
        assert!(data.ends_with(from) && passed.len() <= data.len());
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    const OUTSIDE: IpAddr = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34));
    const ROUTER: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1));

    /// Each question gets the next answer, and the last one stays.
    fn gate(answers: Vec<Vec<IpAddr>>) -> (Arc<Gate>, mpsc::Receiver<(String, IpAddr)>) {
        let (sender, heard) = mpsc::channel();
        let sender = Mutex::new(sender);
        let answers = Mutex::new(answers);
        let look = move |_: &str, port| {
            let mut answers = answers.lock().unwrap();
            let next = match answers.len() {
                1 => answers[0].clone(),
                _ => answers.remove(0),
            };
            Ok(next
                .into_iter()
                .map(|it| SocketAddr::new(it, port))
                .collect())
        };
        let told = move |site: &str, place| {
            let _ = sender.lock().unwrap().send((site.to_owned(), place));
        };
        (Gate::with(Box::new(look), Box::new(told)).unwrap(), heard)
    }

    #[test]
    fn a_name_is_looked_at_for_every_connection() {
        let (gate, told) = gate(vec![vec![OUTSIDE], vec![ROUTER]]);
        let go = || gate.places("a.example", "a.example", 443);
        assert_eq!(go().unwrap(), [SocketAddr::new(OUTSIDE, 443)]);
        assert!(told.try_recv().is_err());
        // The answer has changed.
        assert!(matches!(go(), Err(Closed::Inside)));
        assert_eq!(told.try_recv().unwrap(), ("a.example".into(), ROUTER));
    }

    #[test]
    fn a_yes_is_for_one_site_and_one_place() {
        let nas = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 9));
        let answers = vec![vec![OUTSIDE, ROUTER], vec![OUTSIDE, ROUTER], vec![nas]];
        let (gate, _told) = gate(answers);
        let go = |site: &str| gate.places(site, "a.example", 8080);
        assert!(go("a.example:8080").is_err());
        gate.allow("a.example:8080");
        assert_eq!(
            go("a.example:8080").unwrap(),
            [SocketAddr::new(ROUTER, 8080)]
        );
        // Now it leads to another device.
        assert!(go("a.example:8080").is_err());
        assert!(go("a.example").is_err());
        gate.allow_everything(true);
        assert!(go("a.example").is_ok());
        gate.allow_everything(false);
        assert!(go("a.example").is_err());
    }

    #[test]
    fn addresses_are_taken_apart() {
        let one = |host: &str, port| Some((host.to_owned(), port));
        assert_eq!(split("A.example:81", None), one("a.example", 81));
        assert_eq!(split("a.example.", Some(80)), one("a.example", 80));
        assert_eq!(split("[::1]:443", None), one("::1", 443));
        assert_eq!(split("[::1]", Some(80)), one("::1", 80));
        for bad in ["", ":80", "a:b", "a:99999", "a.example"] {
            assert_eq!(split(bad, None), None, "{bad}");
        }
        assert_eq!(as_written("::1", 80, 80), "[::1]");
        assert_eq!(as_written("a", 81, 80), "a:81");
        assert_eq!(plain_target("http://a/b?c"), Some(("a", "/b?c")));
        assert_eq!(plain_target("HTTP://a?c"), Some(("a", "?c")));
        for bad in ["/path", "https://a/", "http://me@a/", "ftp://a/", "é"] {
            assert_eq!(plain_target(bad), None, "{bad}");
        }
    }

    /// Answers one request with what it got.
    fn echo() -> u16 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut from = BufReader::new(stream.try_clone().unwrap());
                let Ok(head) = read_head(&mut from) else {
                    continue;
                };
                let mut body = Vec::new();
                if value(&head, "transfer-encoding").is_some() {
                    pass_chunks(&mut from, &mut body).unwrap();
                } else if let Some(length) = value(&head, "content-length") {
                    let length = length.parse().unwrap();
                    from.take(length).read_to_end(&mut body).unwrap();
                }
                let text = format!("{}|{}", head.join("\n"), String::from_utf8_lossy(&body));
                write!(
                    &stream,
                    "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nKeep-Alive: 5\r\n\r\n{text}"
                )
                .unwrap();
            }
        });
        port
    }

    fn say(gate: &Gate, words: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, gate.port())).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        stream.write_all(words.as_bytes()).unwrap();
        let mut heard = String::new();
        let _ = stream.read_to_string(&mut heard);
        heard
    }

    #[test]
    fn one_request_goes_through_and_nothing_behind_it() {
        let port = echo();
        let (gate, _told) = gate(vec![vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]]);
        let site = format!("a.example:{port}");
        let start = format!("POST http://{site}/x?y HTTP/1.1\r\nHost: {site}\r\n");
        let small = format!("{start}Content-Length: 3\r\n\r\nabcGET /z HTTP/1.1\r\n\r\n");
        assert!(say(&gate, &small).starts_with("HTTP/1.1 403"));
        gate.allow(&site);
        let heard = say(&gate, &small);
        assert!(heard.contains("POST /x?y HTTP/1.1"), "{heard}");
        assert!(heard.ends_with("|abc"), "{heard}");
        assert!(!heard.contains("Keep-Alive"), "{heard}");
        let chunks = format!(
            "{start}Upgrade: websocket\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\nGET"
        );
        let heard = say(&gate, &chunks);
        assert!(heard.ends_with("|3\r\nabc\r\n0\r\n\r\n"), "{heard}");
        assert!(!heard.contains("websocket"), "{heard}");
        for bad in ["GET / HTTP/1.1\r\n\r\n", "CONNECT a HTTP/1.1\r\n\r\n"] {
            assert!(say(&gate, bad).starts_with("HTTP/1.1 400"));
        }
        // A WebSocket without encryption gets a door that leads nowhere.
        let socket = format!("CONNECT {site} HTTP/1.1\r\n\r\nGET / HTTP/1.1\r\n\r\n");
        let heard = say(&gate, &socket);
        assert_eq!(heard, "HTTP/1.1 200 Connected\r\n\r\n");
    }
}
