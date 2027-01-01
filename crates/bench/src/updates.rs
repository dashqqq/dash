//! `bench updates`: a pretended GitHub that lies, breaks off and offers old versions, and a dash
//! that must only ever start a setup that is signed, whole and newer.
//!
//! The setup in here is this program itself, which only writes down that it was started.

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use update::{News, Version, hash, hex, keys, notes::Place, sign};

use crate::{
    Profile,
    choices::Test,
    hand::Hand,
    leave::{Checks, print},
};

const NEW: &str = "9.1.0";
const OLDER: &str = "9.0.0";
const RAN: &str = "setup-ran.txt";
/// What GitHub said on 28 December 2026 about the first public version, letter by letter.
const GITHUB: &str = include_str!("github-list.json");
const FIRST: &str = "0.1.0-beta.1";

/// What the server does wrong.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Fault {
    #[default]
    None,
    /// Signed by somebody else.
    OtherKey,
    /// One letter of the note is another one.
    ChangedNote,
    /// One byte of the setup is another one.
    ChangedSetup,
    /// The connection ends in the middle of the setup.
    Broken,
    /// The setup takes a while.
    Slow,
    /// A signed note of an old version under the name of a new one.
    OldNote,
    /// Not newer than what is here.
    SameVersion,
    Gone,
    /// In the words of the real GitHub: its long list, and files that lie on another server.
    AsGitHub,
    /// The list has the new version, but its files are not there yet.
    NoFiles,
    /// Too many questions from this address in an hour.
    Limit,
}

impl Fault {
    fn is_github(self) -> bool {
        matches!(self, Self::AsGitHub | Self::NoFiles | Self::Limit)
    }
}

struct Shared {
    fault: Fault,
    version: String,
    asked: Vec<String>,
    /// Every header that came, once.
    headers: Vec<String>,
}

struct Fake {
    port: u16,
    key: String,
    shared: Arc<Mutex<Shared>>,
}

impl Fake {
    fn start() -> Result<Self> {
        let (key, secret) = keys::make().context("no key")?;
        let (_, other) = keys::make().context("no key")?;
        let setup = Arc::new(fs::read(std::env::current_exe()?)?);
        let shared = Arc::new(Mutex::new(Shared {
            fault: Fault::None,
            version: NEW.into(),
            asked: Vec::new(),
            headers: Vec::new(),
        }));
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let own = shared.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (own, setup) = (own.clone(), setup.clone());
                // A broken connection is part of the test.
                thread::spawn(move || drop(answer(stream, &own, &setup, &secret, &other)));
            }
        });
        Ok(Self {
            port,
            key: hex(&key),
            shared,
        })
    }

    fn set(&self, fault: Fault, version: &str) {
        let mut shared = self.shared.lock().expect("no thread panics with it");
        shared.fault = fault;
        shared.version = version.into();
        shared.asked.clear();
    }

    /// How often dash asked for something like this.
    fn asked(&self, what: &str) -> usize {
        let shared = self.shared.lock().expect("no thread panics with it");
        shared.asked.iter().filter(|it| it.contains(what)).count()
    }

    fn args(&self) -> [String; 4] {
        let server = format!("http://127.0.0.1:{}", self.port);
        [
            "--updates-from".into(),
            server,
            self.key.clone(),
            "--fake-devices".into(),
        ]
    }
}

fn answer(
    mut stream: TcpStream,
    shared: &Mutex<Shared>,
    setup: &[u8],
    secret: &[u8; 96],
    other: &[u8; 96],
) -> Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let first = lines.next().context("nothing")??;
    let path = first.split(' ').nth(1).unwrap_or_default().to_owned();
    let headers: Vec<String> = lines
        .map_while(Result::ok)
        .take_while(|line| !line.is_empty())
        .collect();
    let (fault, version) = {
        let mut shared = shared.lock().expect("no thread panics with it");
        shared.asked.push(path.clone());
        for header in headers {
            if !shared.headers.contains(&header) {
                shared.headers.push(header);
            }
        }
        (shared.fault, shared.version.clone())
    };
    let (path, asked) = path.split_once('?').unwrap_or((&path, ""));
    if fault.is_github() && path.starts_with("/files/") && fault != Fault::NoFiles {
        // As GitHub does it: a signed address on another server, for a few minutes.
        let port = stream.local_addr()?.port();
        write!(
            stream,
            "HTTP/1.1 302 Found\r\nContent-Type: text/html; charset=utf-8\r\n\
             Location: http://localhost:{port}/asset{path}?sp=r&sv=2018-11-09&spr=https&\
             rscd=attachment%3B+filename%3Ddash&sig=a%2Bb%2Fc%3D&jwt=e30.e30.x\r\n\
             Cache-Control: no-cache\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )?;
        return Ok(());
    }
    // The other server knows only addresses that came whole.
    let is_whole =
        !path.starts_with("/asset") || asked.ends_with("&sig=a%2Bb%2Fc%3D&jwt=e30.e30.x");
    let mut body = if fault == Fault::Limit {
        b"{\"message\":\"API rate limit exceeded for 203.0.113.7.\"}".to_vec()
    } else if path == "/list" && fault.is_github() {
        let real = GITHUB.trim();
        let newer = real.replace(FIRST, &version);
        format!("{},{}", newer.trim_end_matches(']'), &real[1..]).into_bytes()
    } else if path == "/list" {
        let own = Version::parse(env!("CARGO_PKG_VERSION")).context("own version")?;
        let there = match fault {
            Fault::SameVersion => own.to_string(),
            _ => version,
        };
        format!("[{{\"tag_name\": \"v{there}\"}}, {{\"tag_name\": \"v0.1.0-beta.1\"}}]")
            .into_bytes()
    } else if path.ends_with("-update.txt") {
        let named = match fault {
            Fault::OldNote => "0.0.9",
            _ => &version,
        };
        let news = News {
            version: Version::parse(named).context("a version")?,
            size: setup.len(),
            hash: hash(setup).context("a hash")?,
            lines: [
                "The sidebar can be narrow",
                "dash starts faster",
                "Fewer surprises",
            ]
            .map(str::to_owned)
            .into(),
        };
        let text = news.text();
        let secret = if fault == Fault::OtherKey {
            other
        } else {
            secret
        };
        let signature = sign(text.as_bytes(), secret).context("no signature")?;
        let text = match fault {
            Fault::ChangedNote => text.replace("narrow", "marrow"),
            _ => text,
        };
        format!("{text}signature {}\n", hex(&signature)).into_bytes()
    } else {
        setup.to_vec()
    };
    let is_setup = path.ends_with("-setup.exe");
    if is_setup && fault == Fault::ChangedSetup {
        let middle = body.len() / 2;
        body[middle] ^= 1;
    }
    let code = match fault {
        Fault::Gone => "404 Not Found",
        Fault::NoFiles if path != "/list" => "404 Not Found",
        Fault::Limit => "403 rate limit exceeded",
        _ if !is_whole => "403 Forbidden",
        _ => "200 OK",
    };
    write!(
        stream,
        "HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    if is_setup && fault == Fault::Broken {
        stream.write_all(&body[..body.len() / 2])?;
    } else if is_setup && fault == Fault::Slow {
        for part in body.chunks(body.len() / 40 + 1) {
            stream.write_all(part)?;
            thread::sleep(Duration::from_millis(150));
        }
    } else {
        stream.write_all(&body)?;
    }
    Ok(())
}

/// This program was started as if it were a setup.
pub fn pretend_setup(args: &[String]) -> Result<()> {
    let beside = std::env::current_exe()?.with_file_name(RAN);
    Ok(fs::write(beside, args.join("\n"))?)
}

/// A dash in a folder of its own, and somebody who has used it before.
pub struct Home {
    all: Profile,
    program: PathBuf,
    fake: Fake,
}

impl Home {
    pub fn new(port: u16, installed: bool) -> Result<Self> {
        let all = Profile::new()?;
        let folder = all.0.join("program");
        fs::create_dir_all(&folder)?;
        let from = match std::env::var_os("DASH_TEST_PROGRAM") {
            Some(program) => PathBuf::from(program),
            None => std::env::current_exe()?.with_file_name("dash.exe"),
        };
        let program = folder.join("dash.exe");
        fs::copy(from, &program)?;
        if installed {
            fs::write(folder.join("dash-uninstall.exe"), "not a real one")?;
        }
        let home = Self {
            all,
            program,
            fake: Fake::start()?,
        };
        // The first steps are over, and dash has said that it looks for new versions.
        Test::start_other(&home.program, port, &home.all.0, &["article"])?.end(&home.all.0)?;
        home.set("welcome", Some("seen"))?;
        home.set("ran-version", Some(env!("CARGO_PKG_VERSION")))?;
        Ok(home)
    }

    fn set(&self, name: &str, value: Option<&str>) -> Result<()> {
        let database = rusqlite::Connection::open(self.all.0.join("data/dash.db"))?;
        match value {
            Some(value) => database.execute(
                "INSERT INTO settings VALUES (?, ?) ON CONFLICT DO UPDATE SET value = excluded.value",
                [name, value],
            )?,
            None => database.execute("DELETE FROM settings WHERE name = ?", [name])?,
        };
        Ok(())
    }

    pub fn start(&self, port: u16, pages: &[&str]) -> Result<Test> {
        let more = self.fake.args();
        let more: Vec<&str> = more.iter().map(String::as_str).collect();
        Test::start_other_with(&self.program, port, &self.all.0, pages, &more)
    }

    fn place(&self) -> Place {
        Place::of(&self.all.0.join("data"))
    }

    /// Whether the setup ran, and with what.
    fn setup_ran(&self) -> String {
        let file = self.place().folder().join(RAN);
        let end = Instant::now() + Duration::from_secs(5);
        while !file.exists() && Instant::now() < end {
            thread::sleep(Duration::from_millis(50));
        }
        let said = fs::read_to_string(file).unwrap_or("no".into());
        let folder = self.all.0.join("program").display().to_string();
        said.replace(&folder, "ITS FOLDER").replace('\n', " ")
    }
}

/// What dash says about updates, once it says something like this.
pub fn until(test: &mut Test, wanted: &str) -> Result<String> {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        let said = says(test)?;
        if said.contains(wanted) || Instant::now() > end {
            return Ok(said);
        }
        test.log.quiet(&test.dash, 200);
    }
}

fn says(test: &mut Test) -> Result<String> {
    test.tell("updates")?;
    let said = test.wait("updates ")?;
    Ok(said["updates ".len()..].to_owned())
}

/// Two ticks of the window, and a bit.
fn a_while(test: &mut Test) {
    test.log.quiet(&test.dash, 5000);
}

fn yes(it: bool) -> String {
    if it { "yes" } else { "no" }.into()
}

/// The whole way, with everything that has to be quiet on it.
fn good(port: u16) -> Result<Checks> {
    let home = Home::new(port, true)?;
    let mut checks = Checks::new();
    let mut test = home.start(port, &["article"])?;
    let bar = until(&mut test, "is here")?;
    checks.push((
        "the notice",
        bar,
        "Offered on true, bar dash 9.1.0 is here | The sidebar can be narrow / dash starts faster \
         / Fewer surprises | Update now | Later",
    ));
    checks.push((
        "nothing is fetched yet",
        home.fake.asked("setup").to_string(),
        "0",
    ));
    let sent = home
        .fake
        .shared
        .lock()
        .expect("no panic")
        .headers
        .join(", ");
    let sent = sent.replace(&home.fake.port.to_string(), "PORT");
    checks.push((
        "what GitHub gets",
        sent,
        "Connection: Keep-Alive, User-Agent: dash, Host: 127.0.0.1:PORT",
    ));

    test.run(&["update no"])?;
    a_while(&mut test);
    checks.push((
        "after \"Later\"",
        yes(says(&mut test)?.contains("bar nothing")),
        "yes",
    ));
    let looked = home.fake.asked("/list");
    checks.push(("looks in one day", looked.to_string(), "1"));
    test.run(&["update 1"])?;
    a_while(&mut test);
    let quiet = says(&mut test)?.contains("bar nothing");
    checks.push((
        "a day later it looks",
        home.fake.asked("/list").to_string(),
        "2",
    ));
    checks.push(("and stays quiet", yes(quiet), "yes"));
    test.run(&["update 2"])?;
    let again = until(&mut test, "is here")?;
    checks.push(("after three days", yes(again.contains("is here |")), "yes"));

    // The notice goes away for a game, a film and a call, and comes back.
    for (what, begin, end) in [
        ("a game", "test-game game.exe", "test-game off"),
        ("full screen", "fullscreen", "fullscreen"),
        ("a film", "go HERE/hum", "go HERE/article"),
        ("a call", "go HERE/video-call", "go HERE/article"),
    ] {
        test.run(&[begin])?;
        match what {
            "a film" => {
                test.log.quiet(&test.dash, 800);
                test.run(&["press a"])?;
            }
            "a call" => {
                test.wait("asks ")?;
                test.run(&["devices once"])?;
            }
            _ => {}
        }
        a_while(&mut test);
        let during = says(&mut test)?.contains("bar nothing");
        test.run(&[end])?;
        let after = until(&mut test, "is here |")?.contains("is here |");
        println!("  {what}: quiet {during}, back {after}");
        checks.push((what, format!("{}, {}", yes(during), yes(after)), "yes, yes"));
    }

    test.run(&["update yes"])?;
    let ready = until(&mut test, "is ready")?;
    checks.push((
        "fetched",
        ready,
        "Ready on true, bar dash 9.1.0 is ready. dash starts again, and your tabs come back. |  | \
         Restart now | Later",
    ));
    checks.push(("not started yet", home.setup_ran(), "no"));

    // A private window would not come back.
    test.tell("private-window")?;
    test.wait("private window")?;
    test.run(&["update yes"])?;
    let private = until(&mut test, "private windows first")?;
    checks.push((
        "a private window",
        yes(private.contains("private windows first")),
        "yes",
    ));
    test.run(&["private quit"])?;
    a_while(&mut test);
    until(&mut test, "Restart now")?;
    test.tell("update yes")?;
    test.dash.ended_within(Duration::from_secs(30))?;
    checks.push((
        "the setup",
        home.setup_ran(),
        "--after-dash --folder=ITS FOLDER",
    ));
    Ok(checks)
}

/// Each lie of the server, and that dash is as it was.
fn lies(port: u16) -> Result<Checks> {
    let home = Home::new(port, true)?;
    let mut checks = Checks::new();
    home.set("updates", Some("off"))?;
    let mut test = home.start(port, &["article"])?;
    a_while(&mut test);
    checks.push(("turned off", home.fake.asked("").to_string(), "0"));
    for (what, fault, version, wanted) in [
        ("another key", Fault::OtherKey, NEW, "Refused(Signature)"),
        (
            "a changed note",
            Fault::ChangedNote,
            NEW,
            "Refused(Signature)",
        ),
        ("an old note", Fault::OldNote, NEW, "Refused(Old)"),
        ("nothing newer", Fault::SameVersion, NEW, "Newest"),
        ("no answer", Fault::Gone, NEW, "Connection"),
        (
            "a changed setup",
            Fault::ChangedSetup,
            NEW,
            "Refused(Changed)",
        ),
        ("a broken download", Fault::Broken, NEW, "Connection"),
        // Signed long ago, and newer than this one, but a newer one was offered since.
        ("an older version", Fault::None, OLDER, "Refused(Old)"),
    ] {
        home.fake.set(fault, version);
        test.run(&["update check"])?;
        let mut said = until(&mut test, "on false")?;
        while said.starts_with("Looking") {
            said = until(&mut test, "on false")?;
        }
        if said.starts_with("Offered") {
            test.run(&["update get"])?;
            said = until(&mut test, "Trouble")?;
        }
        println!("  {what}: {said}");
        let right = said
            .split(" on ")
            .next()
            .unwrap_or_default()
            .contains(wanted);
        checks.push((what, yes(right), "yes"));
        test.run(&["update no"])?;
    }
    let left = home.place().setup().exists() || home.place().note().exists();
    checks.push(("left on the disk", yes(left), "no"));

    // The disk does not take it. A folder stands where the file should go.
    home.fake.set(Fault::None, NEW);
    let blocked = home.place().setup().with_extension("new");
    fs::create_dir_all(&blocked)?;
    test.run(&["update check"])?;
    until(&mut test, "Offered")?;
    test.run(&["update get"])?;
    let said = until(&mut test, "Trouble")?;
    checks.push((
        "cannot be saved",
        yes(said.contains("Trouble(Disk)")),
        "yes",
    ));
    fs::remove_dir(&blocked)?;
    test.run(&["update get"])?;
    let said = until(&mut test, "is ready")?;
    checks.push(("the second try", yes(said.starts_with("Ready")), "yes"));

    // Somebody changes the file between the download and the restart.
    let setup = home.place().setup();
    let mut data = fs::read(&setup)?;
    let last = data.len() - 1;
    data[last] ^= 1;
    fs::write(&setup, data)?;
    test.tell("update yes")?;
    test.wait("again ")?;
    // The next one has the same input and output as the first.
    test.wait("window")?;
    test.log.quiet(&test.dash, 1500);
    let said = says(&mut test)?;
    checks.push(("changed on the disk: the setup", home.setup_ran(), "no"));
    checks.push((
        "and dash begins again",
        yes(said.contains("on false")),
        "yes",
    ));
    test.tell("quit")?;
    test.log.quiet(&test.dash, 3000);
    Ok(checks)
}

/// The power goes while the setup comes.
fn cut(port: u16) -> Result<Checks> {
    let home = Home::new(port, true)?;
    let mut checks = Checks::new();
    home.fake.set(Fault::Slow, NEW);
    let mut test = home.start(port, &["article"])?;
    until(&mut test, "is here |")?;
    test.run(&["update yes"])?;
    until(&mut test, "Fetching(0.3")?;
    test.dash.running.child.kill()?;
    test.dash.running.child.wait()?;
    let left = home.place().setup().exists();
    checks.push(("half a setup", yes(left), "no"));
    home.keep(test);
    home.fake.set(Fault::None, NEW);
    let mut test = home.start(port, &["article"])?;
    test.run(&["update check"])?;
    until(&mut test, "Offered")?;
    test.run(&["update get"])?;
    let said = until(&mut test, "Ready")?;
    checks.push(("the next start", yes(said.starts_with("Ready")), "yes"));
    test.end(&home.all.0)?;
    checks.push(("closing alone installs nothing", home.setup_ran(), "no"));
    Ok(checks)
}

/// Not installed by its setup: it only says so and opens the page.
fn portable(port: u16) -> Result<Checks> {
    let home = Home::new(port, false)?;
    let mut checks = Checks::new();
    let mut test = home.start(port, &["article"])?;
    let bar = until(&mut test, "is here")?;
    checks.push((
        "the button",
        yes(bar.contains("| Open its page | Later")),
        "yes",
    ));
    test.run(&["update get"])?;
    let mut page = test.is("at ")?;
    let end = Instant::now() + Duration::from_secs(20);
    while page.ends_with("/article") && Instant::now() < end {
        test.log.quiet(&test.dash, 200);
        page = test.is("at ")?;
    }
    if page.ends_with("/article") {
        test.tell("describe")?;
        println!("    dash {}", test.log.wait(&test.dash, "is ")?);
        println!("    updates {}", says(&mut test)?);
        println!("    asked for the page: {}", home.fake.asked("/page"));
    }
    let page = page.replace(&home.fake.port.to_string(), "PORT");
    checks.push(("its page", page, "at http://127.0.0.1:PORT/page"));
    test.log.quiet(&test.dash, 2500);
    let bar = says(&mut test)?;
    checks.push((
        "the notice has gone",
        yes(!bar.contains("is here |")),
        "yes",
    ));
    checks.push((
        "nothing is fetched",
        home.fake.asked("setup").to_string(),
        "0",
    ));
    test.close()?;
    Ok(checks)
}

/// The same with the answers of the real GitHub.
fn github(port: u16) -> Result<Checks> {
    let home = Home::new(port, true)?;
    let mut checks = Checks::new();
    home.fake.set(Fault::AsGitHub, NEW);
    let mut test = home.start(port, &["article"])?;
    let bar = until(&mut test, "is here")?;
    checks.push((
        "GitHub's own list",
        yes(bar.contains("9.1.0 is here")),
        "yes",
    ));
    checks.push((
        "from the other server",
        home.fake.asked("/asset/files/v9.1.0/").to_string(),
        "1",
    ));
    test.run(&["update yes"])?;
    let bar = until(&mut test, "is ready")?;
    checks.push((
        "the setup too",
        home.fake
            .asked("/asset/files/v9.1.0/dash-9.1.0-setup.exe")
            .to_string(),
        "1",
    ));
    println!("    then: {bar}");
    test.end(&home.all.0)?;
    drop(home);
    // The public list as it is, and what goes wrong there.
    for (what, fault, version) in [
        ("only older versions", Fault::AsGitHub, FIRST),
        ("listed, but no files yet", Fault::NoFiles, NEW),
        ("too many questions", Fault::Limit, NEW),
    ] {
        let home = Home::new(port, true)?;
        home.fake.set(fault, version);
        let mut test = home.start(port, &["article"])?;
        a_while(&mut test);
        test.run(&["update check"])?;
        a_while(&mut test);
        let said = says(&mut test)?;
        println!("    {what}: {said}");
        checks.push((what, yes(said.contains("bar nothing")), "yes"));
        test.end(&home.all.0)?;
    }
    Ok(checks)
}

/// Somebody who comes from beta.1 is told before dash looks for the first time.
fn told(port: u16) -> Result<Checks> {
    let home = Home::new(port, true)?;
    let mut checks = Checks::new();
    home.set("ran-version", None)?;
    let mut test = home.start(port, &["article"])?;
    let bar = until(&mut test, "This is dash")?;
    checks.push(("is told", yes(bar.contains("Once a day it looks")), "yes"));
    a_while(&mut test);
    checks.push(("not before", home.fake.asked("").to_string(), "0"));
    test.run(&["update yes"])?;
    let bar = until(&mut test, "is here |")?;
    checks.push(("then it looks", yes(bar.contains("is here |")), "yes"));
    test.end(&home.all.0)?;
    let mut test = home.start(port, &["article"])?;
    a_while(&mut test);
    let bar = says(&mut test)?;
    checks.push(("only once", yes(!bar.contains("This is dash")), "yes"));
    // The copy from before the update has the history as well.
    let copy = home.place().folder().join("data-before");
    fs::create_dir_all(&copy)?;
    fs::write(copy.join("dash.db"), "old pages")?;
    test.run(&["delete-history"])?;
    test.log.quiet(&test.dash, 800);
    checks.push(("deleted pages stay in a copy", yes(copy.exists()), "no"));
    test.end(&home.all.0)?;
    Ok(checks)
}

/// What an update has brought: once, when nobody is busy, and without the keyboard.
fn news(port: u16) -> Result<Checks> {
    const TITLE: &str = "What's new in dash";
    let mut checks = Checks::new();
    let shows = |test: &Test| -> Result<bool> {
        Ok(Hand::new(test.dash.running.id())?.look(TITLE)?.is_some())
    };
    let waits_for = |test: &mut Test, wanted: bool| -> Result<bool> {
        for _ in 0..40 {
            test.log.quiet(&test.dash, 400);
            if shows(test)? == wanted {
                return Ok(true);
            }
        }
        Ok(false)
    };

    // A film or a game comes first. Then the PC goes off before anything was shown.
    let home = Home::new(port, true)?;
    home.set("ran-version", Some("0.1.0-beta.3"))?;
    home.set("news-shown", Some("0.1.0-beta.3"))?;
    let mut test = home.start(port, &["article"])?;
    test.run(&["fullscreen"])?;
    test.log.quiet(&test.dash, 9000);
    checks.push(("waits for fullscreen", yes(shows(&test)?), "no"));
    test.run(&["test-game game.exe", "fullscreen"])?;
    test.log.quiet(&test.dash, 9000);
    checks.push(("waits for a game", yes(shows(&test)?), "no"));
    test.dash.running.child.kill()?;
    test.dash.running.child.wait()?;
    home.keep(test);

    let mut test = home.start(port, &["article"])?;
    test.run(&["focus-page"])?;
    let came = waits_for(&mut test, true)?;
    checks.push(("comes after the next start", yes(came), "yes"));
    checks.push((
        "the page keeps the keyboard",
        test.is("focus")?,
        "focus page",
    ));
    let mut hand = Hand::new(test.dash.running.id())?;
    save_picture(&hand, "news")?;
    a_while(&mut test);
    let bar = says(&mut test)?;
    checks.push(("no second notice", yes(bar.contains("bar nothing")), "yes"));
    for (name, picture) in [
        ("row:What came before", "news-before"),
        ("row:Try steps with a sample", "news-sample"),
        ("row:Next step", ""),
        ("row:Next step", ""),
        ("row:Next step", "news-sample-end"),
        ("row:Back", ""),
        ("row:All changes", "news-all"),
        ("row:Back", ""),
        ("row:What came before", ""),
        ("row:Set up video shortcuts", "news-shortcuts"),
    ] {
        hand.press(name)?;
        test.log.quiet(&test.dash, 600);
        if !picture.is_empty() {
            save_picture(&hand, picture)?;
        }
    }
    checks.push(("a sample is no guide", test.is("guide")?, "guide none"));
    test.tell("steering")?;
    let steering = test.wait("steering ")?;
    checks.push(("no key is taken", yes(steering.contains("Off")), "yes"));
    test.end(&home.all.0)?;
    let mut test = home.start(port, &["article"])?;
    test.log.quiet(&test.dash, 9000);
    checks.push(("only once", yes(shows(&test)?), "no"));
    // But whenever it is asked for.
    let mut hand = Hand::new(test.dash.running.id())?;
    hand.press("button:Menu")?;
    test.log.quiet(&test.dash, 600);
    hand.press("row:What's new")?;
    checks.push(("from the menu", yes(waits_for(&mut test, true)?), "yes"));
    hand.press("row:Done")?;
    checks.push(("and closed", yes(waits_for(&mut test, false)?), "yes"));
    // Both buttons lead to where they say.
    for (row, what, there) in [
        (
            "row:Choose how lively",
            "leads to the companion",
            "How lively it is: Quiet",
        ),
        ("row:Look at the themes", "leads to the themes", "Lagoon. "),
    ] {
        hand.press("button:Menu")?;
        test.log.quiet(&test.dash, 600);
        hand.press("row:What's new")?;
        test.log.quiet(&test.dash, 600);
        hand.press(row)?;
        test.log.quiet(&test.dash, 900);
        checks.push((what, yes(hand.look(there)?.is_some()), "yes"));
    }
    test.end(&home.all.0)?;

    // An older one that came back has no news, and neither has the same one after it.
    for (what, ran, shown) in [
        ("after an older one came back", "9.9.9", None),
        ("the same again", env!("CARGO_PKG_VERSION"), None),
        (
            "up again after going back",
            "0.1.0-beta.2",
            Some(env!("CARGO_PKG_VERSION")),
        ),
    ] {
        home.set("ran-version", Some(ran))?;
        home.set("news-shown", shown)?;
        let mut test = home.start(port, &["article"])?;
        test.log.quiet(&test.dash, 9000);
        checks.push((what, yes(shows(&test)?), "no"));
        test.end(&home.all.0)?;
    }

    // Nobody there to hold anything.
    home.set("ran-version", Some("0.1.0-beta.1"))?;
    home.set("news-shown", None)?;
    home.set("cat", Some("off"))?;
    let mut test = home.start(port, &["article"])?;
    checks.push((
        "two versions later",
        yes(waits_for(&mut test, true)?),
        "yes",
    ));
    let hand = Hand::new(test.dash.running.id())?;
    let plain = hand.look("Your companion is off")?.is_some();
    checks.push(("without a companion", yes(plain), "yes"));
    save_picture(&hand, "news-alone")?;
    test.end(&home.all.0)?;
    Ok(checks)
}

fn save_picture(hand: &Hand, name: &str) -> Result<()> {
    if let Some(folder) = std::env::var_os("DASH_TEST_PICTURES") {
        let (wide, dots) = hand.whole_picture()?;
        crate::pictures::save(&Path::new(&folder).join(format!("{name}.bmp")), wide, &dots)?;
    }
    Ok(())
}

impl Home {
    /// The data of a dash that was cut off stays for the next one.
    fn keep(&self, test: Test) {
        let data = self.all.0.join("data");
        let aside = self.all.0.join("aside");
        // Its engine lets go a moment later.
        for _ in 0..100 {
            if fs::rename(&data, &aside).is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        drop(test);
        let _ = fs::rename(&aside, &data);
    }
}

pub fn run(port: u16) -> Result<()> {
    ensure!(Path::new(&std::env::current_exe()?).is_file(), "no program");
    type Part = (&'static str, fn(u16) -> Result<Checks>);
    let parts: [Part; 7] = [
        ("good", good),
        ("lies", lies),
        ("cut", cut),
        ("portable", portable),
        ("told", told),
        ("news", news),
        ("github", github),
    ];
    let wanted = std::env::var("DASH_TEST_PARTS").unwrap_or_default();
    let mut checks = Checks::new();
    for (name, part) in parts {
        if wanted.is_empty() || wanted.split(',').any(|it| it == name) {
            println!("{name}");
            checks.extend(part(port).with_context(|| format!("part {name}"))?);
        }
    }
    print(checks)
}
