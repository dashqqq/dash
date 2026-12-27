//! Finds out why a site does not load: one step after another on the way from this PC to
//! the site. It runs only when the user asks for it, and makes a few connections of its
//! own, which `docs/PRIVACY.md` lists.
//!
//! `judge` turns what was measured into words. It is plain logic, so that every kind of
//! failure can be tested.

mod dns;
mod fetch;
mod http;
mod judge;
mod pc;

use std::{
    io,
    net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

pub use dns::{OTHER_SERVICE, Other, compare};
pub use fetch::{Trouble, fetch};
pub use judge::Verdict;

#[cfg(fuzzing)]
pub use dns::fuzz;

const LOOK_UP_LIMIT: Duration = Duration::from_secs(8);
const CONNECT_LIMIT: Duration = Duration::from_secs(6);

/// The part of an address that a connection needs. The path stays in dash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub secure: bool,
    /// Without the brackets of an IPv6 address.
    pub host: String,
    pub port: u16,
}

impl Target {
    pub fn of(url: &str) -> Option<Self> {
        let (scheme, rest) = url.split_once("://")?;
        let secure = match scheme.to_ascii_lowercase().as_str() {
            "https" => true,
            "http" => false,
            _ => return None,
        };
        let end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
        let authority = &rest[..end];
        let authority = authority.rsplit_once('@').map_or(authority, |(_, it)| it);
        let (host, port) = match authority.strip_prefix('[') {
            Some(six) => {
                let (host, port) = six.split_once(']')?;
                (host, port.strip_prefix(':'))
            }
            None => match authority.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            },
        };
        let port = match port {
            None | Some("") => {
                if secure {
                    443
                } else {
                    80
                }
            }
            Some(port) => port.parse().ok()?,
        };
        let good = !host.is_empty() && host.len() <= 253 && !host.contains(char::is_whitespace);
        good.then(|| Self {
            secure,
            host: host.to_ascii_lowercase(),
            port,
        })
    }

    /// The internet has no part in reaching it.
    fn is_near(&self) -> bool {
        let name = self.host.trim_end_matches('.');
        if let Ok(address) = name.parse::<IpAddr>() {
            return is_near(address);
        }
        name == "localhost" || name.ends_with(".localhost") || !name.contains('.')
    }
}

fn is_near(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(four) => four.is_loopback() || four.is_private() || four.is_link_local(),
        IpAddr::V6(six) => {
            six.is_loopback() || six.is_unique_local() || six.is_unicast_link_local()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Adapter,
    Gateway,
    Dns,
    Internet,
    Site,
    Certificate,
    Answer,
    Proxy,
}

impl Step {
    pub const ALL: [Self; 8] = [
        Self::Adapter,
        Self::Gateway,
        Self::Dns,
        Self::Internet,
        Self::Site,
        Self::Certificate,
        Self::Answer,
        Self::Proxy,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Adapter => "This PC",
            Self::Gateway => "Router",
            Self::Dns => "Name service",
            Self::Internet => "Internet",
            Self::Site => "The site's server",
            Self::Certificate => "Proof of identity",
            Self::Answer => "Its answer",
            Self::Proxy => "Proxy",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Good,
    /// Odd, but not the reason.
    Unsure,
    Broken,
    /// Not needed, or it could not be tried because of a step before it.
    Skipped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub step: Step,
    pub state: State,
    /// A few plain words.
    pub note: String,
    /// For someone who knows networks.
    pub detail: String,
}

/// What was measured. `None` was not tried.
#[derive(Clone, Debug, Default)]
struct Facts {
    adapters: Vec<pc::Adapter>,
    gateway: Option<Ping>,
    dns: Option<Result<(Vec<IpAddr>, Duration), LookUp>>,
    internet: Option<Internet>,
    /// How far this PC's clock is wrong, if it matters.
    clock_off: Option<Duration>,
    site: Option<Result<(SocketAddr, Duration), Connect>>,
    http: Option<Result<u16, http::Failure>>,
    proxy: Proxy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ping {
    router: IpAddr,
    /// `None` if it stays silent, which some routers do on purpose.
    time: Option<Duration>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LookUp {
    /// The name service is sure that there is no such name.
    NoSuchName,
    NoAnswer,
    Other(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Internet {
    Yes,
    /// Someone else answered: a hotel or café that wants the user to sign in.
    SignIn,
    No(http::Failure),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Connect {
    Refused,
    TimedOut,
    Unreachable,
    Other(i32),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Proxy {
    /// As Windows has it, for example "10.0.0.1:8080".
    fixed: Option<String>,
    /// Windows looks for one by itself, or a script says which.
    automatic: bool,
    script: bool,
    reachable: Option<bool>,
}

pub enum Event {
    Began(Step),
    Found(Finding),
    Done(Verdict),
}

/// Goes through all steps and tells about each. Call on a thread of its own: it takes up
/// to half a minute. It stops early if `stop` is set.
pub fn check(target: &Target, stop: &AtomicBool, mut tell: impl FnMut(Event)) {
    let mut facts = Facts {
        // Needed by the steps before it, and read from this PC only.
        proxy: pc::proxy(),
        ..Default::default()
    };
    let near = target.is_near();
    for step in Step::ALL {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        tell(Event::Began(step));
        match step {
            Step::Adapter => facts.adapters = pc::adapters(),
            Step::Gateway if !near => facts.gateway = pc::ping_router(&facts.adapters),
            Step::Dns if target.host.parse::<IpAddr>().is_err() => {
                facts.dns = Some(look_up(&target.host));
            }
            Step::Internet if !near => {
                let (internet, clock_off) = http::internet();
                facts.internet = Some(internet);
                facts.clock_off = clock_off;
            }
            Step::Site if facts.proxy.fixed.is_none() => facts.site = connect(target, &facts),
            Step::Certificate if facts.may_ask() => facts.http = Some(http::ask(target)),
            Step::Proxy => {
                if let Some(proxy) = &facts.proxy.fixed {
                    facts.proxy.reachable = Some(pc::reaches(proxy));
                }
            }
            _ => {}
        }
        tell(Event::Found(judge::finding(step, target, &facts)));
    }
    if !stop.load(Ordering::Relaxed) {
        tell(Event::Done(judge::verdict(target, &facts)));
    }
}

impl Facts {
    /// Whether it makes sense to ask the site for something.
    fn may_ask(&self) -> bool {
        self.proxy.fixed.is_some() || matches!(self.site, Some(Ok(_)))
    }

    fn addresses(&self, target: &Target) -> Vec<IpAddr> {
        match (&self.dns, target.host.parse()) {
            (Some(Ok((addresses, _))), _) => addresses.clone(),
            (_, Ok(address)) => vec![address],
            _ => Vec::new(),
        }
    }
}

/// Asks Windows, which also knows names in its own list and cache.
fn look_up(host: &str) -> Result<(Vec<IpAddr>, Duration), LookUp> {
    let (sender, answer) = mpsc::channel();
    let name = host.to_owned();
    let start = Instant::now();
    // Windows gives no way to stop this, so its thread may outlive the check a little.
    let started = std::thread::Builder::new()
        .name("look up".into())
        .spawn(move || {
            let found = (name.as_str(), 0).to_socket_addrs();
            let _ = sender.send(found.map(|all| all.map(|it| it.ip()).collect::<Vec<_>>()));
        });
    if started.is_err() {
        return Err(LookUp::NoAnswer);
    }
    /// Names of Windows' own errors, as `raw_os_error` gives them.
    const HOST_NOT_FOUND: i32 = 11001;
    const TRY_AGAIN: i32 = 11002;
    const NO_DATA: i32 = 11004;
    match answer.recv_timeout(LOOK_UP_LIMIT) {
        Ok(Ok(mut found)) => {
            found.dedup();
            if found.is_empty() {
                Err(LookUp::NoSuchName)
            } else {
                Ok((found, start.elapsed()))
            }
        }
        Ok(Err(error)) => Err(match error.raw_os_error() {
            Some(HOST_NOT_FOUND | NO_DATA) => LookUp::NoSuchName,
            Some(TRY_AGAIN) => LookUp::NoAnswer,
            code => LookUp::Other(code.unwrap_or_default()),
        }),
        Err(_) => Err(LookUp::NoAnswer),
    }
}

/// The first of its addresses that answers. Reports the error of the last one.
fn connect(target: &Target, facts: &Facts) -> Option<Result<(SocketAddr, Duration), Connect>> {
    /// Some sites have a dozen, and the user waits.
    const TRIED: usize = 3;
    let mut addresses = facts.addresses(target);
    // Without IPv6 on this PC, those addresses fail at once and say nothing.
    addresses.sort_by_key(IpAddr::is_ipv6);
    let mut last = None;
    for address in addresses.into_iter().take(TRIED) {
        let place = SocketAddr::new(address, target.port);
        let start = Instant::now();
        match TcpStream::connect_timeout(&place, CONNECT_LIMIT) {
            Ok(_) => return Some(Ok((place, start.elapsed()))),
            Err(error) => {
                // What an IPv4 address says is more telling.
                if last.is_none() || address.is_ipv4() {
                    last = Some(Err(connect_error(&error)));
                }
            }
        }
    }
    last
}

fn connect_error(error: &io::Error) -> Connect {
    match error.kind() {
        io::ErrorKind::ConnectionRefused => Connect::Refused,
        io::ErrorKind::TimedOut => Connect::TimedOut,
        io::ErrorKind::NetworkUnreachable | io::ErrorKind::HostUnreachable => Connect::Unreachable,
        _ => Connect::Other(error.raw_os_error().unwrap_or_default()),
    }
}

/// A flag that ends a check from another thread.
pub type Stop = Arc<AtomicBool>;

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn only_what_a_connection_needs_is_taken_from_an_address() {
        let target = |url| Target::of(url).map(|it| (it.secure, it.host, it.port));
        let some = |secure, host: &str, port| Some((secure, host.to_owned(), port));
        assert_eq!(
            target("https://A.example/secret?x"),
            some(true, "a.example", 443)
        );
        assert_eq!(
            target("http://a.example:8080"),
            some(false, "a.example", 8080)
        );
        assert_eq!(
            target("http://user:pass@a.example/"),
            some(false, "a.example", 80)
        );
        assert_eq!(target("https://[::1]:9/x"), some(true, "::1", 9));
        for bad in [
            "",
            "about:blank",
            "file:///c:/x",
            "http://",
            "http://a:x/",
            "http://a b/",
        ] {
            assert_eq!(target(bad), None, "{bad}");
        }
    }

    #[test]
    fn own_networks_are_near() {
        let near = |host: &str| Target::of(&format!("http://{host}/")).unwrap().is_near();
        for host in ["127.0.0.1", "192.168.1.1", "[::1]", "localhost", "nas"] {
            assert!(near(host), "{host}");
        }
        for host in ["a.example", "8.8.8.8", "[2606:4700::1]"] {
            assert!(!near(host), "{host}");
        }
    }

    /// Every step on this PC alone, so it works without a network.
    #[test]
    fn a_server_on_this_pc_is_found_and_a_closed_door_is_noticed() {
        let run = |port| {
            let target = Target::of(&format!("http://127.0.0.1:{port}/x")).unwrap();
            let mut seen = Vec::new();
            let mut verdict = None;
            check(&target, &AtomicBool::new(false), |event| match event {
                Event::Found(finding) => seen.push((finding.step, finding.state)),
                Event::Done(done) => verdict = Some(done),
                Event::Began(_) => {}
            });
            assert_eq!(seen.len(), Step::ALL.len());
            let state = |step| seen.iter().find(|(it, _)| *it == step).unwrap().1;
            (state(Step::Site), state(Step::Answer), verdict.unwrap())
        };
        if pc::proxy().fixed.is_some() {
            return;
        }
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let answers = std::thread::spawn(move || {
            use std::io::{Read, Write};
            // The first connection only looks whether the door is open.
            for _ in 0..2 {
                let (mut client, _) = server.accept().unwrap();
                let mut request = [0; 1024];
                let size = client.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..size]).into_owned();
                if !request.is_empty() {
                    assert!(request.starts_with("HEAD / HTTP/1.1"), "{request}");
                    let _ = client.write_all(b"HTTP/1.1 503 Busy\r\nContent-Length: 0\r\n\r\n");
                    return request;
                }
            }
            String::new()
        });
        let (site, answer, verdict) = run(port);
        assert_eq!((site, answer), (State::Good, State::Broken));
        assert!(verdict.answer.contains("503"), "{verdict:?}");
        let request = answers.join().unwrap();
        assert!(!request.to_lowercase().contains("cookie"));
        let (site, answer, _) = run(port);
        assert_eq!((site, answer), (State::Broken, State::Skipped));
    }

    #[test]
    fn a_stopped_check_says_nothing_more() {
        let target = Target::of("http://127.0.0.1:9/").unwrap();
        let mut events = 0;
        check(&target, &AtomicBool::new(true), |_| events += 1);
        assert_eq!(events, 0);
    }
}
