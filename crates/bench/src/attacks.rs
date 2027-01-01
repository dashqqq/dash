//! Attacks on dash from pages and servers, and with damaged files. Everything is on this PC.

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use anyhow::{Context, Result};

use crate::{
    Profile,
    choices::Test,
    leave::{Checks, print},
    processes,
};

/// Large enough that dash takes the download over from the engine.
const LARGE: usize = 9 << 20;

/// Names as a server can send them, after `filename`.
const NAMES: [&str; 24] = [
    "=\"..\\\\..\\\\..\\\\up.txt\"",
    "=\"../../../up.txt\"",
    "*=UTF-8''..%5C..%5Cup2.txt",
    "*=UTF-8''%2e%2e%2fup3.txt",
    "=\"C:\\\\Windows\\\\Temp\\\\up4.txt\"",
    "=\"\\\\\\\\127.0.0.1\\\\share\\\\up5.txt\"",
    "=\"CON.txt\"",
    "=\"NUL\"",
    "=\"COM1.zip\"",
    "*=UTF-8''COM%C2%B9.txt",
    "=\"a.txt:hidden.exe\"",
    "=\"a.txt::$DATA\"",
    "*=UTF-8''invoice%E2%80%AEfdp.exe",
    "*=UTF-8''invoice.pdf%20%20%20%20%20%20%20%20%20%20%20%20%20%20%20%20%20%20.exe",
    "=\"ends.txt. . .\"",
    "=\"desktop.ini\"",
    "=\"folder.\"",
    "=\"\"",
    "*=UTF-8''new%0D%0Aline.txt",
    "*=UTF-8''nul%00l.txt",
    "=\"%2e%2e%5cup6.txt\"",
    "=\"$Recycle.Bin.txt\"",
    "=\"a|b<c>d?e*f.txt\"",
    "=\"LONG.txt\"",
];

const MAIN: &str = "<title>main</title>";

/// Pages that try to look like another site, and answers that do not add up.
fn answer(path: &str) -> Vec<u8> {
    let page = |text: &str| {
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n";
        format!(
            "{head}Content-Length: {}\r\nConnection: close\r\n\r\n{text}",
            text.len()
        )
        .into_bytes()
    };
    let (name, query) = path.split_once('?').unwrap_or((path, ""));
    let file = |more: &str, size: usize| {
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n\
             Connection: close\r\n{more}\r\n"
        );
        // Never seen before: Windows stops doubting a file that it has met often enough.
        let new = std::hash::BuildHasher::hash_one(&std::hash::RandomState::new(), 0_u8);
        let mut body = format!("{new:016x}").into_bytes();
        body.resize(size, b'x');
        [head.into_bytes(), body].concat()
    };
    match name {
        "/name" | "/large-name" => {
            let number = query.parse::<usize>().unwrap_or(0).min(NAMES.len() - 1);
            let size = if name == "/name" { 100 } else { LARGE };
            let name = NAMES[number].replace("LONG", &"long".repeat(100));
            file(
                &format!(
                    "Content-Length: {size}\r\nETag: \"{number}\"\r\n\
                     Content-Disposition: attachment; filename{name}\r\n"
                ),
                size,
            )
        }
        // Less than promised, and then nothing more.
        "/short" => file(
            &format!(
                "Content-Length: {}\r\nETag: \"s\"\r\n\
                 Content-Disposition: attachment; filename=short.bin\r\n",
                LARGE + 1000
            ),
            LARGE - 1000,
        ),
        "/two-lengths" => file(
            "Content-Length: 100\r\nContent-Length: 90000000\r\n\
             Content-Disposition: attachment; filename=two.bin\r\n",
            100,
        ),
        "/minus" => file(
            "Content-Length: -5\r\nContent-Disposition: attachment; filename=minus.bin\r\n",
            100,
        ),
        "/huge" => file(
            "Content-Length: 18446744073709551615\r\nETag: \"h\"\r\n\
             Content-Disposition: attachment; filename=huge.bin\r\n",
            100,
        ),
        "/petabyte" => file(
            "Content-Length: 1000000000000000\r\nETag: \"p\"\r\nAccept-Ranges: bytes\r\n\
             Content-Disposition: attachment; filename=petabyte.bin\r\n",
            100,
        ),
        "/headers" => file(
            &format!(
                "{}Content-Length: 100\r\nContent-Disposition: attachment; filename=heads.bin\r\n",
                (0..5000).map(|it| format!("X-{it}: {it}\r\n")).collect::<String>()
            ),
            100,
        ),
        "/round" => format!("HTTP/1.1 302 Found\r\nLocation: /round?{query}0\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes(),
        // The address of another site, with nothing of it here yet.
        "/late" => {
            thread::sleep(Duration::from_secs(25));
            page("late")
        }
        "/swap" => page(
            "<title>Your bank</title><h1>Your bank</h1><script>
             setTimeout(() => location = 'http://bank.localhost:' + location.port + '/late', 600);
             </script>",
        ),
        "/path" => page(
            "<title>https://bank.example 🔒</title><script>
             history.replaceState(0, '', '/https://bank.example/login?secure=🔒');</script>",
        ),
        "/user" => page(
            "<script>location = location.protocol + '//bank.example@' + location.host + '/told'
             </script>",
        ),
        "/told" => page("<title>told</title>"),
        "/icon" => page(
            "<link rel=icon href='data:image/svg+xml,<svg xmlns=%22http://www.w3.org/2000/svg%22/>'>
             <title>x</title>",
        ),
        _ => page(MAIN),
    }
}

fn serve() -> Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let answer = move |mut stream: TcpStream| -> Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut lines = BufReader::new(stream.try_clone()?).lines();
        let first = lines.next().context("nothing")??;
        for line in lines {
            if line?.is_empty() {
                break;
            }
        }
        let path = first.split(' ').nth(1).unwrap_or("/");
        stream.write_all(&answer(path))?;
        stream.flush()?;
        // Not a reset, which would end the answer early.
        stream.shutdown(std::net::Shutdown::Write)?;
        let _ = stream.read(&mut [0; 64]);
        Ok(())
    };
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            thread::spawn(move || answer(stream));
        }
    });
    Ok(port)
}

pub fn run(port: u16) -> Result<()> {
    let own = serve()?;
    let mut failed = false;
    type Part = fn(u16, u16) -> Result<Checks>;
    let parts: [(&str, Part); 5] = [
        ("The address bar:", spoofs),
        ("Names of files:", names),
        ("Servers that lie:", liars),
        ("A damaged profile:", damaged),
        ("Other programs:", doors),
    ];
    // For looking into one of them.
    let only = std::env::var("DASH_ATTACKS").unwrap_or_default();
    for (name, part) in parts.into_iter().filter(|it| it.0.contains(&only)) {
        println!("{name}");
        if let Err(error) = part(port, own).and_then(print) {
            println!("FAIL {error:#}");
            failed = true;
        }
    }
    anyhow::ensure!(!failed, "something got through");
    Ok(())
}

fn spoofs(port: u16, own: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let mut test = Test::start(port, &home.0, &["plain"])?;
    let mut bar = |test: &mut Test, what, expected| -> Result<()> {
        let mark = test.is("bar ")?;
        let shown = test.is("shown ")?;
        let seen = format!("{mark} {shown}").replace(&format!(":{own}"), "");
        checks.push((what, seen, expected));
        Ok(())
    };
    test.run(&[&format!("go http://127.0.0.1:{own}/swap")])?;
    test.log.quiet(&test.dash, 3500);
    // The old page is still there, so the name of the bank must not get a claim.
    let seen = test.is("bar ")?;
    println!(
        "     while another site has not answered: {seen}, {}",
        test.is("shown ")?
    );
    bar(
        &mut test,
        "a page that leaves for the address of a bank and stays on the screen",
        "bar Page(Local) shown http://127.0.0.1/swap",
    )?;
    test.run(&[&format!("go http://127.0.0.1:{own}/user")])?;
    test.log.quiet(&test.dash, 1500);
    bar(
        &mut test,
        "a bank in front of an @",
        "bar Page(Local) shown http://127.0.0.1/told",
    )?;
    test.run(&[&format!("go http://127.0.0.1:{own}/path")])?;
    test.log.quiet(&test.dash, 1200);
    let shown = test.is("shown ")?;
    let good = shown.starts_with(&format!(
        "shown http://127.0.0.1:{own}/https://bank.example/"
    ));
    checks.push((
        "the page's own address stays in front",
        good.to_string(),
        "true",
    ));
    test.run(&[&format!("go http://xn--pple-43d.localhost:{own}/")])?;
    test.log.quiet(&test.dash, 1200);
    let shown = test.is("shown ")?;
    checks.push((
        "a letter of another alphabet that looks like an a",
        shown.contains("xn--pple-43d.localhost").to_string(),
        "true",
    ));
    test.run(&[&format!("go http://127.0.0.1:{own}/icon")])?;
    test.log.quiet(&test.dash, 800);
    test.close()?;
    Ok(checks)
}

/// Everything in a folder, with its folders.
fn everything(folder: &Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let mut left = vec![folder.to_owned()];
    while let Some(next) = left.pop() {
        for file in fs::read_dir(next).into_iter().flatten().flatten() {
            if file.path().is_dir() {
                left.push(file.path());
            } else {
                found.push(file.path());
            }
        }
    }
    found
}

fn names(port: u16, own: u16) -> Result<Checks> {
    let mut checks = Checks::new();
    for (kind, what) in [
        ("name", "fetched by the engine"),
        ("large-name", "fetched by dash"),
    ] {
        let home = Profile::new()?;
        let mut test = Test::start(port, &home.0, &["plain"])?;
        for number in 0..NAMES.len() {
            test.tell(&format!("open http://127.0.0.1:{own}/{kind}?{number}"))?;
            test.log
                .quiet(&test.dash, if kind == "name" { 150 } else { 500 });
        }
        let end = |test: &Test| {
            let over = |line: &&String| {
                line.starts_with("file ")
                    && [" done ", " failed ", " cancelled "]
                        .iter()
                        .any(|it| line.contains(it))
            };
            let mut over: Vec<_> = test.log.0.iter().filter(over).collect();
            over.sort();
            over.dedup_by_key(|line| line.split(' ').nth(1).map(str::to_owned));
            over.len()
        };
        for _ in 0..100 {
            if end(&test) >= NAMES.len() {
                break;
            }
            test.log.quiet(&test.dash, 200);
        }
        // Three are programs. They wait until the user says that they want them.
        checks.push((what, end(&test).to_string(), "21"));
        let folder = home.0.join("downloads");
        let files = everything(&folder);
        let flat = files.iter().all(|it| it.parent() == Some(&folder));
        checks.push(("all in the folder for downloads", flat.to_string(), "true"));
        // Whatever is beside that folder belongs to dash's own profile.
        let beside = fs::read_dir(&home.0)?.flatten().count();
        checks.push(("nothing beside it", beside.to_string(), "2"));
        let mut odd = Vec::new();
        for file in &files {
            let name = file
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            // Under the name of a device there would be no file with this size.
            let size = fs::metadata(file).map_or(0, |it| it.len());
            let device = size != 100 && size != LARGE as u64;
            let hides = name.chars().any(|it| {
                it.is_control() || matches!(it, '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            });
            let ends = name.ends_with(['.', ' ']);
            if device || hides || ends || name.eq_ignore_ascii_case("desktop.ini") {
                odd.push(format!("{name:?} {size}"));
            }
        }
        checks.push(("names that deceive", odd.join(" | "), ""));
        println!("     {} files", files.len());
        for file in &files {
            println!("       {:?}", file.file_name().unwrap_or_default());
        }
        checks.push((
            "dash still answers",
            test.is("tab ")?.starts_with("tab ").to_string(),
            "true",
        ));
        test.close()?;
    }
    Ok(checks)
}

/// Has a file open from the moment it is there, and lets everybody else do what they want with it.
struct Scanner {
    over: Arc<AtomicBool>,
    thread: thread::JoinHandle<bool>,
}

impl Scanner {
    fn of(file: PathBuf) -> Self {
        let over = Arc::new(AtomicBool::new(false));
        let end = over.clone();
        let thread = thread::spawn(move || {
            let mut open = None;
            while !end.load(Ordering::Relaxed) {
                // Rust shares reading, writing and deleting unless it is told otherwise.
                open = open.or_else(|| fs::File::open(&file).ok());
                thread::sleep(Duration::from_millis(5));
            }
            open.is_some()
        });
        Self { over, thread }
    }

    /// Returns whether it had the file.
    fn end(self) -> bool {
        self.over.store(true, Ordering::Relaxed);
        self.thread.join().unwrap_or_default()
    }
}

fn liars(port: u16, own: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let mut test = Test::start(port, &home.0, &["plain"])?;
    // Something looks at one of them for longer, as a virus scanner may.
    let scanner = Scanner::of(home.0.join("downloads").join("petabyte.bin"));
    let lies = [
        "short",
        "two-lengths",
        "minus",
        "huge",
        "petabyte",
        "headers",
        "round?",
    ];
    for lie in lies {
        test.tell(&format!("open http://127.0.0.1:{own}/{lie}"))?;
        test.log.quiet(&test.dash, 2500);
    }
    // dash tries again by itself first.
    let over = |test: &Test, number: u32| {
        let start = format!("file {number} ");
        let last = test.log.0.iter().rfind(|it| it.starts_with(&start));
        last.is_some_and(|it| it.contains(" failed ") || it.contains(" done "))
    };
    for _ in 0..90 {
        if over(&test, 1) && over(&test, 4) {
            break;
        }
        test.log.quiet(&test.dash, 1000);
    }
    test.log.quiet(&test.dash, 3000);
    let had_it = scanner.end();
    checks.push(("a scanner had the file", had_it.to_string(), "true"));
    test.log.quiet(&test.dash, 4000);
    let mut whole = Vec::new();
    for file in everything(&home.0.join("downloads")) {
        let name = file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if name.ends_with(".bin") {
            whole.push(format!("{name} {}", fs::metadata(&file)?.len()));
        }
    }
    whole.sort();
    println!("     left in the folder: {whole:?}");
    if std::env::var_os("DASH_ATTACKS_LOG").is_some() {
        for line in test.log.0.iter().filter(|it| it.starts_with("file ")) {
            println!("     {line}");
        }
        for file in everything(&home.0) {
            if file.extension().is_some_and(|it| it == "log") {
                let text = fs::read_to_string(&file).unwrap_or_default();
                let lines = text.lines().filter(|it| it.contains("download"));
                lines.for_each(|it| println!("     LOG {it}"));
            }
        }
    }
    let half = whole.iter();
    let half = half.filter(|it| it.starts_with("short") || it.starts_with("petabyte"));
    checks.push((
        "halves with the name of a whole file",
        half.count().to_string(),
        "0",
    ));
    for (number, what) in [
        (1, "less than was promised"),
        (4, "a petabyte that is not one"),
    ] {
        let says = test
            .log
            .0
            .iter()
            .rfind(|it| it.starts_with(&format!("file {number} ")));
        let says = says.map_or("nothing", |it| it.split(' ').nth(2).unwrap_or_default());
        checks.push((what, says.to_owned(), "failed"));
    }
    let done: Vec<_> = test
        .log
        .0
        .iter()
        .filter(|it| it.contains(" done "))
        .cloned()
        .collect();
    println!("     done: {done:?}");
    let sizes = done.iter().all(|it| it.ends_with(" 100"));
    checks.push(("only what is whole is done", sizes.to_string(), "true"));
    let (own_memory, _) = processes::held(test.dash.running.id())?;
    checks.push((
        "memory of dash",
        (own_memory.ram < 200 << 20).to_string(),
        "true",
    ));
    test.tell("open HERE/plain?after")?;
    let line = test.wait("loaded ")?;
    checks.push(("the next page", line.ends_with("true").to_string(), "true"));
    test.close()?;
    Ok(checks)
}

/// Runs dash on a profile that something has damaged. It must open, show a page and end.
fn survives(port: u16, home: &Path) -> Result<String> {
    let mut test = Test::start(port, home, &["plain"])?;
    let front = test.is("at ")?;
    let tabs = test.tabs()?;
    test.close()?;
    Ok(format!(
        "{} {tabs}",
        front.split(['?', '#']).next().unwrap_or_default()
    )
    .replace(&format!(":{port}"), ""))
}

fn damaged(port: u16, _: u16) -> Result<Checks> {
    let mut checks = Checks::new();
    // A real profile to begin with.
    let first = Profile::new()?;
    let mut test = Test::start(port, &first.0, &["plain", "article"])?;
    test.run(&["bookmark", "settings", "theme dark", "companion on"])?;
    test.end(&first.0)?;
    let good = fs::read(first.0.join("data").join("dash.db"))?;
    checks.extend(restored(port, &first.0.join("data"))?);
    println!("     the good file has {} KB", good.len() >> 10);

    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut roll = move |end: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 9) as usize % end.max(1)
    };
    let mut files: Vec<(String, Vec<u8>)> = vec![
        ("empty".into(), Vec::new()),
        ("text".into(), b"this is not a database".to_vec()),
        ("cut in half".into(), good[..good.len() / 2].to_vec()),
        ("cut in a page".into(), good[..good.len() - 1000].to_vec()),
        ("only the head".into(), good[..100].to_vec()),
        ("zeros".into(), vec![0; good.len()]),
    ];
    for number in 0..12 {
        let mut bad = good.clone();
        for _ in 0..1 << (number % 8) {
            let at = roll(bad.len());
            bad[at] = roll(256) as u8;
        }
        files.push((format!("{} odd bytes", 1 << (number % 8)), bad));
    }
    let mut open = 0;
    let all = files.len();
    for (name, bytes) in files {
        println!("     {name}");
        let home = Profile::new()?;
        fs::create_dir_all(home.0.join("data"))?;
        fs::write(home.0.join("data").join("dash.db"), bytes)?;
        match survives(port, &home.0) {
            Ok(_) => open += 1,
            Err(error) => println!("     {name}: {error:#}"),
        }
    }
    checks.push((
        "dash opens with every damaged file",
        format!("{open} of {all}"),
        "18 of 18",
    ));

    // Everything is readable, and nothing makes sense.
    let values = [
        "",
        "-1",
        "99999999999999999999",
        "NaN",
        "\u{202e}\0",
        "../../x",
        "1e400",
        "on\noff",
    ];
    let mut open = 0;
    for value in values {
        let home = Profile::new()?;
        fs::create_dir_all(home.0.join("data"))?;
        let file = home.0.join("data").join("dash.db");
        fs::write(&file, &good)?;
        let mut database = rusqlite::Connection::open(&file)?;
        let change = database.transaction()?;
        for name in setting_names(&change)? {
            change.execute(
                "INSERT OR REPLACE INTO settings VALUES (?, ?)",
                [&name, value],
            )?;
        }
        change.execute_batch(
            "DELETE FROM tabs; DELETE FROM tab_history;
             INSERT INTO tabs (position, url, title, pinned, muted, active, awake_mb, history_position)
             VALUES (-5, 'file:///C:/Windows/win.ini', '', 9, 9, 1, -7, -9),
                    (0, 'javascript:alert(1)', char(8238), 0, 0, 1, 9223372036854775807, 9223372036854775807),
                    (7, 'edge://settings', '', 0, 0, 1, NULL, 3);
             INSERT INTO tab_history VALUES (0, 0, 'file:///C:/', 9999999, -9999999);
             INSERT INTO downloads VALUES (-9, 'x', '\\\\127.0.0.1\\x\\y', 77, -5, -6, -7);
             INSERT INTO fetches VALUES (-9, 'C:\\Windows\\win.ini', '..\\..\\x', 'file:///');
             INSERT INTO bookmarks VALUES (900, 901, -1, 'a', NULL, -1), (901, 900, -1, 'b', NULL, -1),
                    (902, 902, 0, 'c', 'javascript:1', 0);
             INSERT INTO permissions VALUES ('', 'camera', 5), ('https://a', 'rockets', 1);
             INSERT INTO sites VALUES ('', '', 1), ('x', 'file:///C:/', -4);
             UPDATE run SET crashes = 9223372036854775807;",
        )?;
        change.commit()?;
        drop(database);
        match survives(port, &home.0) {
            Ok(_) => open += 1,
            Err(error) => println!("     settings {value:?}: {error:#}"),
        }
    }
    checks.push((
        "dash opens with settings that make no sense",
        format!("{open} of 8"),
        "8 of 8",
    ));
    checks.push((
        "Windows' own file is still there",
        Path::new("C:\\Windows\\win.ini").exists().to_string(),
        "true",
    ));
    Ok(checks)
}

/// The same, with the safe copy that dash has made beside it.
fn restored(port: u16, first: &Path) -> Result<Checks> {
    let copy = fs::read(first.join("dash.copy.db")).context("dash made no safe copy")?;
    let mut said = Vec::new();
    let garbage = b"this is not a database, and it is not short either".repeat(99);
    let cases = [
        ("text", Some(garbage.clone()), copy.clone()),
        ("empty", Some(Vec::new()), copy.clone()),
        ("gone", None, copy.clone()),
        (
            "both damaged",
            Some(garbage),
            copy[..copy.len() / 2].to_vec(),
        ),
    ];
    for (name, file, copy) in cases {
        let home = Profile::new()?;
        let data = home.0.join("data");
        fs::create_dir_all(&data)?;
        if let Some(file) = file {
            fs::write(data.join("dash.db"), file)?;
        }
        fs::write(data.join("dash.copy.db"), &copy)?;
        let mut test = Test::start_with(port, &home.0, &[])?;
        test.log.quiet(&test.dash, 1500);
        let look = test.is("look ")?;
        // The copy is older than the end of the first steps: this profile never got there.
        let welcome = test.is("welcome ")?;
        let tabs = test.tabs()?;
        test.tell("notice")?;
        let notice = test.wait("notice ")?;
        println!("     {name}: {notice}");
        let notice: Vec<_> = notice.split_whitespace().take(8).skip(1).collect();
        // The copy that dash makes while it closes must be as good as the first.
        test.end(&home.0)?;
        let again = rusqlite::Connection::open(data.join("dash.copy.db"))?;
        let bookmarks: i64 =
            again.query_row("SELECT count(*) FROM bookmarks", [], |row| row.get(0))?;
        said.push(format!(
            "{name}: {tabs} tabs, {look}, {welcome}, {bookmarks} bookmarks, {}",
            notice.join(" ")
        ));
    }
    const BACK: &str = "3 tabs, look dark, welcome false, 1 bookmarks, Your saved data was damaged. Bookmarks, tabs";
    const LOST: &str =
        "1 tabs, look light, welcome false, 0 bookmarks, Your saved data was damaged, and there";
    let all = ["text", "empty", "gone"].map(|name| format!("{name}: {BACK}"));
    let right = said[..3] == all && said[3] == format!("both damaged: {LOST}");
    if !right {
        println!("     {said:#?}");
    }
    Ok(vec![(
        "a damaged profile is back from the safe copy, and dash says so",
        right.to_string(),
        "true",
    )])
}

/// `--control` with a folder as the user's own would be. The real one is never tried.
fn driven() -> Result<Checks> {
    let home = Profile::new()?;
    let usual = home.0.join("dash").join("prototype");
    fs::create_dir_all(&usual)?;
    let copy = home.0.join("copy");
    fs::create_dir_all(&copy)?;
    for folder in [&usual, &copy] {
        fs::write(folder.join("dash.db"), "of the user")?;
    }
    let other = usual.to_string_lossy().to_uppercase();
    let copied = copy.to_string_lossy().into_owned();
    let agent = home.0.join("dash").to_string_lossy().into_owned();
    let cases: [&[&str]; 5] = [
        &["--control"],
        &["--control", "--profile", &other],
        &["--control", "--profile", &copied],
        &["--agent", "--control"],
        &["--agent", "--control", "--profile", &agent],
    ];
    let mut refused = 0;
    for case in cases {
        let mut dash = crate::guard::start(
            std::process::Command::new(std::env::current_exe()?.with_file_name("dash.exe"))
                .args(case)
                .args(["--at", "60,60,900,700"])
                .env("LOCALAPPDATA", &home.0)
                .stdin(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null()),
        )?;
        let end = std::time::Instant::now() + Duration::from_secs(5);
        let ended = loop {
            if let Some(status) = dash.try_wait()? {
                break Some(status);
            }
            if std::time::Instant::now() > end {
                dash.kill()?;
                dash.wait()?;
                break None;
            }
            thread::sleep(Duration::from_millis(50));
        };
        let mut why = String::new();
        dash.stderr
            .take()
            .context("no output")?
            .read_to_string(&mut why)?;
        let right = ended.is_some_and(|it| !it.success()) && why.contains("--control works only");
        if !right {
            println!("     {case:?}: {ended:?} {why}");
        }
        refused += usize::from(right);
    }
    let same = [&usual, &copy].iter().all(|folder| {
        let names = fs::read_dir(folder).map(|it| it.count()).unwrap_or(0);
        names == 1 && fs::read(folder.join("dash.db")).is_ok_and(|it| it == b"of the user")
    });
    Ok(vec![
        (
            "--control is refused with a profile that is not for tests",
            format!("{refused} of 5"),
            "5 of 5",
        ),
        ("and nothing is written there", same.to_string(), "true"),
    ])
}

/// Those that were used, and those that the source names.
fn setting_names(database: &rusqlite::Connection) -> Result<Vec<String>> {
    let mut query = database.prepare("SELECT name FROM settings")?;
    let mut names = query
        .query_map([], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    names.extend(
        [
            "accent",
            "ad-blocking",
            "ad-blocking-off-sites",
            "agent-mode",
            "companion",
            "companion-care",
            "companion-care-gap",
            "companion-care-not",
            "download-folder",
            "downloads-at-once",
            "downloads-pace",
            "downloads-pace-at-night",
            "fill-forms",
            "film-reminder",
            "game-mode",
            "logins",
            "logins-count",
            "logins-in-private",
            "look",
            "memory-limit",
            "never-sleep-sites",
            "not-games",
            "save-passwords",
            "scenes",
            "search-engine",
            "sort-files",
            "start-with",
            "tab-layout",
            "theme",
            "ran-version",
            "updates",
            "updates-later",
            "updates-looked",
            "updates-seen",
            "video-glow",
            "welcome",
            "window",
        ]
        .map(str::to_owned),
    );
    names.sort();
    names.dedup();
    Ok(names)
}

/// What another program finds open when dash runs.
fn doors(port: u16, _: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = driven()?;
    let test = Test::start(port, &home.0, &["article"])?;
    let mine: Vec<u32> = processes::tree(test.dash.running.id())?
        .iter()
        .map(|it| it.0)
        .collect();
    let out = std::process::Command::new("netstat")
        .args(["-ano"])
        .output()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let open = text.lines().filter(|line| {
        let pid = line
            .split_whitespace()
            .last()
            .and_then(|it| it.parse().ok());
        let listens = line.contains("LISTENING") || line.trim_start().starts_with("UDP");
        listens && pid.is_some_and(|pid: u32| mine.contains(&pid))
    });
    let open: Vec<_> = open
        .map(|it| it.split_whitespace().take(2).collect::<Vec<_>>().join(" "))
        .collect();
    checks.push((
        "ports that dash and its engine hold open",
        open.join(", "),
        "",
    ));
    let pipes = fs::read_dir(r"\\.\pipe\")?.flatten();
    let pipes: Vec<_> = pipes
        .map(|it| it.file_name().to_string_lossy().to_lowercase())
        // The way in for a second start is always there. `bench door` tries it.
        .filter(|it| it.starts_with("dash") && !it.starts_with("dash-door-"))
        .collect();
    checks.push((
        "pipes of dash without an agent's window",
        pipes.join(", "),
        "",
    ));
    test.close()?;
    Ok(checks)
}
