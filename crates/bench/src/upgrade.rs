//! `bench upgrade`: the new setup over the real, public beta.1 with data that somebody has used:
//! with everything open, stopped in the middle, cut off, without room, with a new version that
//! does not start, and with the portable dash only. Afterwards the data is compared item by item.
//!
//! The setup of beta.1 is not run, because it writes into the real list of installed programs. Its
//! files, its entry and its icons are laid out as it leaves them.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, types::ValueRef};

use crate::{
    Profile,
    choices::Test,
    hand::Hand,
    install::{NO_WINDOW, Place, Running, Setup, Started, entry, make_icon},
    leave::{Checks, print},
};

const BIG: usize = 24 << 20;
/// Files of beta.1 and of the new version that lie in the program folder.
const PROGRAM: &str = "dash.exe";
/// Downloads are slow while somebody watches them.
static SLOW: AtomicBool = AtomicBool::new(true);

/// The version that is there before. DASH_TEST_OLD_VERSION says so when it is not beta.1.
fn old_version() -> &'static str {
    static VERSION: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        std::env::var("DASH_TEST_OLD_VERSION").unwrap_or_else(|_| "0.1.0-beta.1".to_owned())
    });
    &VERSION
}

fn big() -> Vec<u8> {
    let mut state = 77_u32;
    let mut next = || {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (state >> 16) as u8
    };
    (0..BIG).map(|_| next()).collect()
}

/// A site that knows who is signed in, and has a large file.
fn serve() -> Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            thread::spawn(move || drop(answer(stream)));
        }
    });
    Ok(port)
}

fn answer(mut stream: TcpStream) -> Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let first = lines.next().context("nothing")??;
    let path = first.split(' ').nth(1).unwrap_or("/").to_owned();
    let (mut range, mut cookie) = (None, String::new());
    for line in lines.map_while(Result::ok).take_while(|it| !it.is_empty()) {
        let line = line.to_ascii_lowercase();
        if let Some(asked) = line.strip_prefix("range: bytes=") {
            let (from, to) = asked.split_once('-').unwrap_or_default();
            let to = to.parse().unwrap_or(BIG - 1).min(BIG - 1);
            range = Some((from.parse().unwrap_or(0).min(to), to));
        }
        if let Some(value) = line.strip_prefix("cookie: ") {
            cookie = value.to_owned();
        }
    }
    if path == "/big.bin" {
        let all = big();
        let (start, last) = range.unwrap_or((0, BIG - 1));
        let status = match range {
            None => "200 OK".into(),
            Some(_) => format!("206 Partial Content\r\nContent-Range: bytes {start}-{last}/{BIG}"),
        };
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: application/octet-stream\r\nETag: \"one\"\r\n\
             Accept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            last + 1 - start
        )?;
        for part in all[start..=last].chunks(128 << 10) {
            stream.write_all(part)?;
            if SLOW.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(250));
            }
        }
        return Ok(());
    }
    let (more, title) = match path.as_str() {
        "/sign-in" => (
            "Set-Cookie: who=anna; Max-Age=31536000; Path=/\r\n",
            "Signed in".to_owned(),
        ),
        "/account" if cookie.contains("who=anna") => ("", "Welcome Anna".into()),
        "/account" => ("", "Nobody is signed in".into()),
        other => ("", format!("Page {}", other.trim_start_matches('/'))),
    };
    let body = format!(
        "<!doctype html><title>{title}</title><h1>{title}</h1><textarea id=t autofocus></textarea>\
         <script>onbeforeunload = event => {{ if (t.value) event.preventDefault(); }};</script>"
    );
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n{more}Content-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    )?;
    Ok(())
}

/// Every row of every table, as text.
type Data = BTreeMap<String, BTreeSet<String>>;

struct World {
    home: Profile,
    old: PathBuf,
    port: u16,
}

impl World {
    fn all(&self) -> PathBuf {
        self.home.0.join("world")
    }

    fn place(&self) -> Place {
        let all = self.all();
        Place {
            local: all.join("local"),
            roaming: all.join("roaming"),
            home: all,
        }
    }

    fn data(&self) -> PathBuf {
        self.place().data()
    }

    fn update(&self) -> PathBuf {
        self.data().with_extension("update")
    }

    fn program(&self) -> PathBuf {
        self.place().programs().join(PROGRAM)
    }

    /// A dash that a test drives, with the same data as the one that a user starts.
    fn drive(&self, program: &Path, pages: &[&str]) -> Result<Test> {
        let folder = self.data();
        let downloads = self.all().join("downloads");
        fs::create_dir_all(&downloads)?;
        Test::start_there(program, self.port, &folder, &downloads, pages)
    }

    /// Somebody uses the public beta.1 for a while.
    fn make(&self) -> Result<()> {
        let place = self.place();
        for folder in [
            place.programs(),
            self.data(),
            place.home.join("temp"),
            place.home.join("Desktop"),
            // Every account has these. Without them the driver of an NVIDIA card finds no place
            // for its cache, and adds up the whole drive before the first picture.
            place.home.join("AppData/Local"),
            place.home.join("AppData/LocalLow"),
        ] {
            fs::create_dir_all(folder)?;
        }
        fs::create_dir_all(place.shortcut().parent().context("a folder")?)?;
        for file in fs::read_dir(&self.old)? {
            let file = file?;
            fs::copy(file.path(), place.programs().join(file.file_name()))?;
        }
        // The taskbar keeps a copy of such an icon.
        let pinned = place.roaming.join("dash-pinned.lnk");
        for icon in [place.shortcut(), place.desktop_icon(), pinned] {
            make_icon(&icon, &self.program())?;
        }

        let export = place.home.join("export.csv");
        let marks = place.home.join("marks.html");
        fs::write(
            &export,
            "url,username,password\r\nhttps://bank.example/,anna,first-secret\r\n\
             https://mail.example/,anna@mail.example,second-secret\r\n",
        )?;
        let links: String = (0..60)
            .map(|at| format!("<DT><A HREF=\"https://a.example/{at}\">Bookmark {at}</A>\n"))
            .collect();
        fs::write(
            &marks,
            format!("<!DOCTYPE NETSCAPE-Bookmark-file-1><DL><p>\n{links}</DL><p>"),
        )?;
        let mut test = self.drive(&self.old.join(PROGRAM), &["sign-in"])?;
        let bring = format!("vault bring {}", export.display());
        let import = format!("import {}", marks.display());
        test.run(&[
            "vault hello yes",
            "vault use on",
            &bring,
            &import,
            "bookmark",
            "theme dark",
            "look glass",
            "accent 46a758",
            "companion owl",
            "coat 1",
            "memory-limit 4",
            "not-game editor.exe on",
            "fill-history 3000",
        ])?;
        for page in ["news", "recipes", "music", "a-long-story"] {
            test.tell(&format!("open HERE/{page}"))?;
            test.log.quiet(&test.dash, 900);
        }
        test.run(&["go HERE/a-longer-story"])?;
        test.log.quiet(&test.dash, 800);
        test.run(&["pin 2 on", "pin 3 on", "open HERE/big.bin"])?;
        test.log.quiet(&test.dash, 5000);
        let ours = fs::read_dir(self.data().join("downloads"))?.count();
        ensure!(ours > 0, "beta.1 has not taken over the download");
        test.close()?;
        thread::sleep(Duration::from_secs(2));
        let base = Connection::open(self.data().join("dash.db"))?;
        base.execute(
            "INSERT OR REPLACE INTO settings VALUES ('name-owl', 'Mira')",
            [],
        )?;
        let there = rows(&self.data().join("dash.db"))?;
        for (table, rows) in &there {
            println!("  {table}: {}", rows.len());
        }
        // The real file has another name in a test. Its content is of the same kind.
        fs::copy(
            self.data().join("logins-of-test"),
            self.data().join("logins"),
        )?;
        Ok(())
    }

    fn put_aside(&self) -> Result<()> {
        copy_folder(&self.all(), &self.home.0.join("made"))
    }

    /// As it was after `make`, at the same place.
    fn again(&self, installed: bool) -> Result<()> {
        let all = self.all();
        for left in 0.. {
            match fs::remove_dir_all(&all) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound && left < 100 => {
                    thread::sleep(Duration::from_millis(100));
                }
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => break,
            }
        }
        copy_folder(&self.home.0.join("made"), &all)?;
        if installed {
            self.place().write_entry(old_version())
        } else {
            fs::remove_dir_all(self.place().programs())?;
            for icon in [self.place().shortcut(), self.place().desktop_icon()] {
                fs::remove_file(icon)?;
            }
            drop_entry()
        }
    }

    fn rows(&self) -> Result<Data> {
        rows(&self.data().join("dash.db"))
    }

    /// The program folder in short: whose dash.exe it is, and whether anything else is there.
    fn whose(&self, new: &[u8]) -> Result<&'static str> {
        let there = fs::read(self.program())?;
        Ok(if there == fs::read(self.old.join(PROGRAM))? {
            "the old one"
        } else if there == new {
            "the new one"
        } else {
            "a broken one"
        })
    }
}

/// What the list of programs says about the version.
fn listed() -> Result<String> {
    let asked = Command::new("reg")
        .args(["query", &entry()?, "/v", "DisplayVersion"])
        .creation_flags(NO_WINDOW)
        .output()?;
    let text = String::from_utf8_lossy(&asked.stdout).into_owned();
    Ok(text.split_whitespace().last().unwrap_or("nothing").into())
}

fn drop_entry() -> Result<()> {
    Command::new("reg")
        .args(["delete", &entry()?, "/f"])
        .creation_flags(NO_WINDOW)
        .output()?;
    Ok(())
}

pub fn copy_folder(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn rows(file: &Path) -> Result<Data> {
    let base = Connection::open(file)?;
    let tables: Vec<String> = base
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut data = Data::new();
    for table in tables {
        let mut all = base.prepare(&format!("SELECT * FROM \"{table}\""))?;
        let columns = all.column_count();
        let mut found = BTreeSet::new();
        let mut rows = all.query([])?;
        while let Some(row) = rows.next()? {
            let mut text = String::new();
            for column in 0..columns {
                text += &match row.get_ref(column)? {
                    ValueRef::Null => "-".into(),
                    ValueRef::Integer(it) => it.to_string(),
                    ValueRef::Real(it) => it.to_string(),
                    ValueRef::Text(it) => String::from_utf8_lossy(it).into_owned(),
                    ValueRef::Blob(it) => {
                        format!("{} bytes {:x?}", it.len(), &it[..it.len().min(16)])
                    }
                };
                text += " | ";
            }
            found.insert(text);
        }
        data.insert(table, found);
    }
    Ok(data)
}

/// What is there no more, or has changed. Rows that came since are fine.
fn lost(before: &Data, after: &Data, passing: &[&str]) -> String {
    let mut lost = Vec::new();
    for (table, rows) in before {
        let now = after.get(table);
        let gone = rows
            .iter()
            .filter(|row| !passing.iter().any(|it| row.starts_with(it)))
            .filter(|row| now.is_none_or(|now| !now.contains(*row)));
        lost.extend(gone.map(|row| format!("{table}: {row}")));
    }
    if lost.is_empty() {
        "nothing".into()
    } else {
        lost.join("\n")
    }
}

/// Files of the profile that neither dash nor its engine changes by itself.
fn vault(folder: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type()?.is_file() && name.starts_with("logins") {
            found.push((name, fs::read(entry.path())?));
        }
    }
    found.sort();
    Ok(found)
}

fn yes(it: bool) -> String {
    if it { "yes" } else { "no" }.into()
}

/// The new dash with the old data: what only it can tell.
fn use_it(world: &World, checks: &mut Checks) -> Result<()> {
    SLOW.store(false, Ordering::Relaxed);
    let mut test = world.drive(&world.program(), &[])?;
    test.run(&["vault hello yes"])?;
    test.tell("open HERE/account")?;
    test.log.quiet(&test.dash, 5000);
    let signed_in = test.log.0.iter().any(|it| it.contains("Welcome Anna"));
    checks.push(("still signed in", yes(signed_in), "yes"));
    let file = world.all().join("downloads/big.bin");
    let end = Instant::now() + Duration::from_secs(40);
    while !file.exists() && Instant::now() < end {
        test.log.quiet(&test.dash, 300);
    }
    let whole = fs::read(&file).is_ok_and(|it| it == big());
    checks.push(("the download goes on to the end", yes(whole), "yes"));
    test.close()?;
    SLOW.store(true, Ordering::Relaxed);
    Ok(())
}

/// dash is open with typed text and a download, and the user presses the one button.
fn whole(world: &World, new: &Path, broken: &Path) -> Result<Checks> {
    let _ = broken;
    let mut checks = Checks::new();
    let place = world.place();
    let icons = [
        place.shortcut(),
        place.desktop_icon(),
        place.roaming.join("dash-pinned.lnk"),
    ];
    let looks = |it: &PathBuf| fs::read(it).unwrap_or_default();
    let icons_before = icons.each_ref().map(looks);
    let logins = vault(&world.data())?;
    ensure!(!logins.is_empty(), "there are no passwords to keep");

    let mut old = world.drive(&world.program(), &["write-here"])?;
    old.log.quiet(&old.dash, 1500);
    old.run(&["focus-page", "type Dear"])?;
    old.log.quiet(&old.dash, 1000);
    let tabs = old.tabs()?;

    let mut setup = Setup::open(&place, new)?;
    let words = setup.says("Close dash and update")?;
    checks.push((
        "the first page has no options",
        yes(!words.contains("Options")),
        "yes",
    ));
    setup.press("Close dash and update")?;
    setup.says("Closing dash")?;
    old.wait("window asks")?;
    thread::sleep(Duration::from_secs(4));
    let waits = old.dash.running.child.try_wait()?.is_none();
    checks.push(("dash is not closed by force", yes(waits), "yes"));
    checks.push(("nothing has changed yet", listed()?, old_version()));
    // The user changes their mind in dash, looks, and lets the setup ask once more.
    old.run(&["close-anyway off"])?;
    old.log.quiet(&old.dash, 1500);
    setup.press("Ask dash again")?;
    old.wait("window asks")?;
    old.tell("close-anyway on")?;
    old.dash.ended_within(Duration::from_secs(30))?;
    let before = world.rows()?;

    let dash = Started::from(&world.program())?;
    setup.program.end()?;
    let new_program = fs::read(world.program())?;
    checks.push(("the program", world.whose(&new_program)?, "the new one").into_check());
    checks.push(("the list of programs", listed()?, env!("CARGO_PKG_VERSION")));
    let hand = Hand::new(dash.id())?;
    let mut names = Vec::new();
    let end = Instant::now() + Duration::from_secs(15);
    while names.len() < 4 && Instant::now() < end {
        let things = hand.things()?;
        names = [
            "Page news",
            "Page music",
            "Page a-longer-story",
            "Page write-here",
        ]
        .into_iter()
        .filter(|name| things.iter().any(|it| it.name.contains(name)))
        .collect();
    }
    println!("  of {tabs} tabs, looked for four and found {names:?}");
    checks.push(("the tabs are open again", names.len().to_string(), "4"));
    if let Some(folder) = std::env::var_os("DASH_TEST_PICTURES") {
        let (_, wide, points) = hand.picture()?;
        let file = Path::new(&folder).join("after-the-update.bmp");
        crate::pictures::save(&file, wide, &points)?;
    }
    dash.close()?;
    // Times and the count of starts change with every start, also without an update.
    let after = world.rows()?;
    let lost_now = lost(&before, &after, &["1 | http"]);
    for (table, rows) in &before {
        println!(
            "  {table}: {} before, {} after",
            rows.len(),
            after[table].len()
        );
    }
    checks.push(("lost or changed", lost_now, "nothing"));
    checks.push(("the passwords", yes(vault(&world.data())? == logins), "yes"));
    let same = icons.each_ref().map(looks) == icons_before;
    checks.push(("the icons are the same files", yes(same), "yes"));
    let copy = rows(&world.update().join("data-before/dash.db"))?;
    checks.push(("the safe copy", lost(&before, &copy, &[]), "nothing"));
    use_it(world, &mut checks)?;
    Ok(checks)
}

trait IntoCheck {
    fn into_check(self) -> (&'static str, String, &'static str);
}

impl IntoCheck for (&'static str, &'static str, &'static str) {
    fn into_check(self) -> (&'static str, String, &'static str) {
        (self.0, self.1.into(), self.2)
    }
}

/// Everything is as it was, and beta.1 opens with it.
fn as_before(world: &World, before: &Data, passing: &[&str], checks: &mut Checks) -> Result<()> {
    checks.push(("the program", world.whose(&[])?, "the old one").into_check());
    checks.push(("the list of programs", listed()?, old_version()));
    checks.push((
        "lost or changed",
        lost(before, &world.rows()?, passing),
        "nothing",
    ));
    let mut test = world.drive(&world.program(), &[])?;
    let tabs = test.tabs()?;
    checks.push(("beta.1 has its tabs", yes(tabs >= 5), "yes"));
    test.close()
}

/// dash is closed: one press, and it is there.
fn closed(world: &World, new: &Path, _: &Path) -> Result<Checks> {
    let before = world.rows()?;
    let mut setup = Setup::open(&world.place(), new)?;
    setup.press("Update")?;
    let start = Instant::now();
    let dash = Started::from(&world.program())?;
    let seen = start.elapsed().as_secs_f64();
    let journal = world.update().join("journal.txt");
    let good = || {
        fs::read_to_string(&journal)
            .unwrap_or_default()
            .contains("good")
    };
    while !good() && start.elapsed() < Duration::from_secs(15) {
        thread::sleep(Duration::from_millis(100));
    }
    println!(
        "  a window within {seen:.1} s, {} after {:.1} s, {:?}",
        if good() { "good" } else { "no word" },
        start.elapsed().as_secs_f64(),
        world.update().join("started.txt").exists()
    );
    setup.program.end()?;
    dash.close()?;
    // The download goes on at once, so its row changes.
    let gone = lost(&before, &world.rows()?, &["1 | http"]);
    Ok(vec![("lost or changed", gone, "nothing")])
}

/// "Cancel" while dash is asked, and while the copy is made.
fn cancel(world: &World, new: &Path, _: &Path) -> Result<Checks> {
    let mut checks = Checks::new();
    let place = world.place();
    let old = world.drive(&world.program(), &["write-here"])?;
    let mut setup = Setup::open(&place, new)?;
    // One page that cannot be asked is enough to keep dash open for a moment.
    let mut old = old;
    old.run(&["focus-page", "type Dear"])?;
    setup.press("Close dash and update")?;
    old.wait("window asks")?;
    setup.press("Cancel")?;
    setup.says("Update dash")?;
    old.run(&["close-anyway off"])?;
    old.log.quiet(&old.dash, 2500);
    let open = old.dash.running.child.try_wait()?.is_none();
    checks.push(("dash stays open", yes(open), "yes"));
    old.close()?;
    thread::sleep(Duration::from_secs(2));
    setup.close()?;
    let before = world.rows()?;

    // Now dash is closed, so the copy begins at once.
    let mut setup = Setup::open(&place, new)?;
    setup.says("Update dash")?;
    setup.stop_at_once()?;
    setup.says("Nothing on your PC was changed")?;
    setup.close()?;
    checks.push(("left beside the data", yes(world.update().exists()), "no"));
    as_before(world, &before, &[], &mut checks)?;
    Ok(checks)
}

/// The setup ends at any moment, as when the power goes. Whatever it was doing, there is a whole
/// dash and the data is untouched, and the next try works.
fn power(world: &World, new: &Path, _: &Path) -> Result<Checks> {
    let mut checks = Checks::new();
    let place = world.place();
    let before = world.rows()?;
    // How long all of it takes, to cut within it.
    let start = Instant::now();
    let done = place.command(new).arg("--silent").status()?;
    let long = start.elapsed();
    ensure!(done.success(), "it does not work even without a cut");
    let new_program = fs::read(world.program())?;
    println!("  all of it takes {:.2} s", long.as_secs_f64());
    let (mut bad, mut seen) = (Vec::new(), BTreeMap::<String, u32>::new());
    const CUTS: u32 = 10;
    // These are counted from when the setup begins to replace the program.
    const LATE: u32 = 20;
    for cut in 0..CUTS + LATE {
        world.again(true)?;
        let mut setup = place.command(new).arg("--silent").spawn()?;
        if cut < CUTS {
            thread::sleep(long * (cut + 1) / (CUTS + 1));
        } else {
            let journal = world.update().join("journal.txt");
            let begun = || fs::read_to_string(&journal).is_ok_and(|it| it.contains("changing"));
            while !begun() && setup.try_wait()?.is_none() {
                thread::yield_now();
            }
            thread::sleep(Duration::from_millis(u64::from(cut - CUTS) * 12));
        }
        setup.kill()?;
        setup.wait()?;
        let whose = world.whose(&new_program)?;
        let journal = fs::read_to_string(world.update().join("journal.txt")).unwrap_or_default();
        let stage = journal.lines().last().unwrap_or("stage copying").to_owned();
        *seen.entry(format!("{stage}, {whose}")).or_default() += 1;
        if whose == "a broken one" || lost(&before, &world.rows()?, &[]) != "nothing" {
            bad.push(format!("cut {cut}: {stage}, {whose}"));
        }
        let again = place.command(new).arg("--silent").status()?.success();
        if !again || world.whose(&new_program)? != "the new one" {
            bad.push(format!("cut {cut}: the next try failed"));
        }
        let copy = rows(&world.update().join("data-before/dash.db"))?;
        if lost(&before, &copy, &[]) != "nothing" {
            bad.push(format!("cut {cut}: the copy is not whole"));
        }
        let kept = fs::read(world.update().join("dash-before").join(PROGRAM)).unwrap_or_default();
        if kept != fs::read(world.old.join(PROGRAM))? {
            bad.push(format!("cut {cut}: the way back leads elsewhere"));
        }
    }
    for (what, times) in seen {
        println!("  {times} x {what}");
    }
    let bad = if bad.is_empty() {
        "nothing".into()
    } else {
        bad.join("; ")
    };
    checks.push(("broken by 30 cuts", bad, "nothing"));
    use_it(world, &mut checks)?;
    Ok(checks)
}

/// A file that says that it is larger than what is free, and takes no room itself.
fn full(world: &World, new: &Path, _: &Path) -> Result<Checks> {
    let mut checks = Checks::new();
    let before = world.rows()?;
    let huge = world.data().join("huge.bin");
    fs::write(&huge, "")?;
    let done = Command::new("fsutil")
        .args(["sparse", "setflag"])
        .arg(&huge)
        .creation_flags(NO_WINDOW)
        .output()?;
    ensure!(done.status.success(), "no such file is possible here");
    fs::OpenOptions::new()
        .write(true)
        .open(&huge)?
        .set_len(4 << 40)?;
    let mut setup = Setup::open(&world.place(), new)?;
    setup.press("Update")?;
    let words = setup.says("The disk is too full")?;
    println!("  {words}");
    setup.close()?;
    fs::remove_file(&huge)?;
    checks.push(("left beside the data", yes(world.update().exists()), "no"));
    as_before(world, &before, &[], &mut checks)?;
    Ok(checks)
}

/// A new dash that changes the data and then ends, instead of opening.
fn returns(world: &World, new: &Path, broken: &Path) -> Result<Checks> {
    let mut checks = Checks::new();
    let before = world.rows()?;
    let logins = vault(&world.data())?;
    let mut setup = Setup::open(&world.place(), broken)?;
    setup.press("Update")?;
    let words = setup.says("earlier version")?;
    checks.push(("it says so", yes(words.contains("Start dash")), "yes"));
    let spoiled = world.all().join("spoiled.txt").exists();
    checks.push(("the new one had changed the data", yes(spoiled), "yes"));
    checks.push(("the passwords", yes(vault(&world.data())? == logins), "yes"));
    checks.push((
        "lost or changed",
        lost(&before, &world.rows()?, &[]),
        "nothing",
    ));
    setup.press("Start dash")?;
    let dash = Started::from(&world.program())?;
    // Its download goes on at once, so that row changes.
    dash.close()?;
    as_before(world, &before, &["1 | http"], &mut checks)?;

    // The power goes in the middle of the way back, and a good setup is started afterwards.
    let mut cuts = 0;
    for wait in [0, 5, 20, 60, 150] {
        world.again(true)?;
        let setup = Setup::open(&world.place(), broken)?;
        let mut setup = setup;
        setup.press("Update")?;
        let journal = world.update().join("journal.txt");
        let end = Instant::now() + Duration::from_secs(40);
        loop {
            let now = fs::read_to_string(&journal).unwrap_or_default();
            if now.contains("returning") {
                thread::sleep(Duration::from_millis(wait));
                break;
            }
            ensure!(Instant::now() < end, "it does not go back");
            thread::sleep(Duration::from_millis(1));
        }
        let still = fs::read_to_string(&journal).unwrap_or_default();
        setup.program.0.kill()?;
        setup.program.0.wait()?;
        if still.contains("returning") {
            cuts += 1;
        }
        let good = world.place().command(new).arg("--silent").status()?;
        ensure!(
            good.success(),
            "the next setup failed after a cut at {wait} ms"
        );
        let gone = lost(&before, &world.rows()?, &[]);
        ensure!(gone == "nothing", "lost after a cut at {wait} ms: {gone}");
    }
    println!("  {cuts} of 5 cuts were in the middle of the way back");
    checks.push(("cut in the way back", yes(cuts > 0), "yes"));
    use_it(world, &mut checks)?;
    Ok(checks)
}

/// One value of dash's entry in the list of programs.
fn entry_says(name: &str) -> Result<String> {
    let asked = Command::new("reg")
        .args(["query", &entry()?, "/v", name])
        .creation_flags(NO_WINDOW)
        .output()?;
    let text = String::from_utf8_lossy(&asked.stdout).into_owned();
    let value = text.split_once("REG_SZ").map(|(_, value)| value.trim());
    Ok(value.unwrap_or("nothing").into())
}

/// The names in a folder.
fn inside(folder: &Path) -> String {
    let names = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names: Vec<_> = names
        .map(|it| it.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names.join(" ")
}

/// Waits until the uninstaller, or a copy of it, has emptied this.
fn is_gone(folder: &Path) -> bool {
    let end = Instant::now() + Duration::from_secs(20);
    while folder.exists() && Instant::now() < end {
        thread::sleep(Duration::from_millis(100));
    }
    !folder.exists()
}

/// dash is there already, and the user wants it in another folder.
fn moved(world: &World, new: &Path, broken: &Path) -> Result<Checks> {
    let mut checks = Checks::new();
    let before = world.rows()?;
    let place = world.place();
    let old_home = place.programs();
    let far = world.all().join("other").join("dash");
    let program = far.join(PROGRAM);
    let to = |folder: &Path| format!("--folder={}", folder.display());
    let is = |one: &str, two: &Path| yes(one.eq_ignore_ascii_case(&two.display().to_string()));
    let old_files = inside(&old_home);

    // Without a word about moving, nothing silently makes a second one.
    // A long path is shown without its middle.
    let looks = |text: &str| text.contains(r"\world\local\Programs\dash");
    let setup = Setup::open(&place, new)?;
    let mut setup = setup;
    let words = setup.says("Update it where it is")?;
    checks.push(("it says where dash is", yes(looks(&words)), "yes"));
    setup.press("Cancel")?;
    setup.program.end()?;
    checks.push(("cancelled", inside(&old_home), old_files.clone().leak()));
    checks.push(("and listed as before", listed()?, old_version()));

    // A folder with files of something else, and the one where it is already.
    let taken = world.all().join("taken").join("dash");
    fs::create_dir_all(&taken)?;
    fs::write(taken.join("README.md"), "mine")?;
    let mut setup = Setup::open(&place, new)?;
    setup.hand.press("Move it to another folder")?;
    setup.press("Next")?;
    setup.says("put it there again")?;
    setup.press("Move")?;
    setup.says("dash is there already")?;
    setup.press("Back")?;
    setup.says("Update it where it is")?;
    setup.press("Cancel")?;
    setup.program.end()?;
    let refused = place
        .command(new)
        .args(["--silent", "--move", &to(&taken)])
        .status()?;
    checks.push(("not into other files", yes(refused.success()), "no"));
    checks.push(("which stay", inside(&taken), "README.md"));
    checks.push(("still there", inside(&old_home), old_files.clone().leak()));
    checks.push((
        "listed there",
        is(&entry_says("InstallLocation")?, &old_home),
        "yes",
    ));

    // The new one does not start: the old one is back where it was, and nothing in the new place.
    let icon = fs::read(place.shortcut())?;
    let mut command = place.command(broken);
    let mut setup = Setup::with(command.args(["--move", &to(&far)]))?;
    setup.says("Move it to another folder")?;
    setup.press("Next")?;
    setup.says("put it there again")?;
    setup.press("Move")?;
    setup.says("earlier version")?;
    setup.press("Close")?;
    setup.program.end()?;
    checks.push(("a broken one leaves nothing", yes(far.exists()), "no"));
    checks.push((
        "the old one is whole",
        inside(&old_home),
        old_files.clone().leak(),
    ));
    checks.push((
        "listed where it was",
        is(&entry_says("InstallLocation")?, &old_home),
        "yes",
    ));
    checks.push(("nothing to empty", entry_says("MovedFrom")?, "nothing"));
    let same = fs::read(place.shortcut())? == icon;
    println!("  the icon in the Start menu has the same bytes: {same}");
    as_before(world, &before, &["1 | http"], &mut checks)?;

    // Now it works. Somebody's own file in the old folder stays.
    world.again(true)?;
    fs::write(old_home.join("mine.txt"), "mine")?;
    let mut command = place.command(new);
    let mut setup = Setup::with(command.args([&to(&far)]))?;
    setup.says("Move it to another folder")?;
    setup.press("Next")?;
    setup.says("put it there again")?;
    setup.press("Move")?;
    let dash = Started::from(&program)?;
    setup.program.end()?;
    dash.close()?;
    checks.push((
        "the old folder has only the other file",
        inside(&old_home),
        "mine.txt",
    ));
    checks.push((
        "listed in the new one",
        is(&entry_says("InstallLocation")?, &far),
        "yes",
    ));
    let uninstaller = far.join("dash-uninstall.exe");
    let named = entry_says("UninstallString")?.contains(&*uninstaller.to_string_lossy());
    checks.push(("and removed from there", yes(named), "yes"));
    checks.push(("nothing left to empty", entry_says("MovedFrom")?, "nothing"));
    checks.push((
        "lost or changed",
        lost(&before, &world.rows()?, &["1 | http"]),
        "nothing",
    ));
    for (name, icon) in [
        ("the Start menu leads there", place.shortcut()),
        ("the desktop leads there", place.desktop_icon()),
    ] {
        let leads = String::from_utf8_lossy(&fs::read(icon)?).replace('\0', "");
        let leads = leads.contains(r"other\dash\dash.exe") && !leads.contains(r"Programs\dash");
        checks.push((name, yes(leads), "yes"));
    }

    // Silently: only with the word for it. A third dash is never made.
    let third = world.all().join("third").join("dash");
    let done = place
        .command(new)
        .args(["--silent", &to(&third)])
        .status()?;
    checks.push(("silently updated where it is", yes(done.success()), "yes"));
    checks.push(("and not a second one", yes(third.exists()), "no"));

    // The power goes at any moment of a move: whichever dash is listed is whole, and the next
    // setup and the uninstaller know about both.
    let mut bad = Vec::new();
    let mut seen = BTreeSet::new();
    for wait in [0, 20, 60, 100, 140, 160, 180, 200, 220, 240, 260, 300, 400] {
        world.again(true)?;
        let mut setup = Running(
            place
                .command(new)
                .args(["--silent", "--move", &to(&far)])
                .spawn()?,
        );
        // The copy of the data comes first, and is cut in another part.
        let end = Instant::now() + Duration::from_secs(40);
        while !far.exists() {
            ensure!(Instant::now() < end, "it does not begin to move");
            thread::sleep(Duration::from_millis(1));
        }
        thread::sleep(Duration::from_millis(wait));
        let _ = setup.0.kill();
        setup.0.wait()?;
        let listed = PathBuf::from(entry_says("InstallLocation")?);
        if !listed.join(PROGRAM).is_file() || !listed.join("dash-uninstall.exe").is_file() {
            bad.push(format!("{wait} ms: {} is not whole", listed.display()));
        }
        let both = [&old_home, &far].map(|it| it.join(PROGRAM).is_file());
        let noted = entry_says("MovedFrom")? != "nothing";
        println!(
            "  cut at {wait} ms: old {}, new {}, noted {noted}",
            both[0], both[1]
        );
        seen.insert((both, noted));
        let done = place.command(new).arg("--silent").status()?;
        if !done.success() {
            bad.push(format!("{wait} ms: the next setup failed"));
        }
        let there = [&old_home, &far].map(|it| it.join(PROGRAM).is_file());
        if there[0] == there[1] {
            bad.push(format!(
                "{wait} ms: then old {}, new {}",
                there[0], there[1]
            ));
        }
        let gone = lost(&before, &world.rows()?, &[]);
        if gone != "nothing" {
            bad.push(format!("{wait} ms: {gone}"));
        }
    }
    checks.push(("wrong after 13 cuts", bad.join(", "), ""));
    checks.push(("cuts hit different moments", yes(seen.len() > 1), "yes"));

    // And removed: nothing stays in either place.
    let home = PathBuf::from(entry_says("InstallLocation")?);
    let uninstaller = home.join("dash-uninstall.exe");
    place.command(&uninstaller).arg("--silent").status()?;
    checks.push((
        "removed from the list",
        entry_says("InstallLocation")?,
        "nothing",
    ));
    let gone = is_gone(&home) && !old_home.join(PROGRAM).exists() && !program.exists();
    checks.push(("and from both folders", yes(gone), "yes"));
    checks.push(("its icons too", yes(place.shortcut().exists()), "no"));
    Ok(checks)
}

/// Only the portable dash was there, and it is open.
fn portable(world: &World, new: &Path, _: &Path) -> Result<Checks> {
    let mut checks = Checks::new();
    world.again(false)?;
    let mut old = world.drive(&world.old.join(PROGRAM), &[])?;
    old.log.quiet(&old.dash, 1000);
    let mut setup = Setup::open(&world.place(), new)?;
    let words = setup.says("Close dash and install")?;
    checks.push(("it is told", yes(words.contains("taken over")), "yes"));
    setup.press("Close dash and install")?;
    // Its download goes on afterwards, so it asks nothing.
    old.dash.ended_within(Duration::from_secs(30))?;
    let before = world.rows()?;
    let dash = Started::from(&world.program())?;
    setup.program.end()?;
    dash.close()?;
    let gone = lost(&before, &world.rows()?, &["1 | http"]);
    checks.push(("lost or changed", gone, "nothing"));
    use_it(world, &mut checks)?;
    Ok(checks)
}

/// This program takes the place of a new dash that has a fault.
pub fn pretend_broken() -> Result<()> {
    let data = std::env::var_os("LOCALAPPDATA").context("no folder")?;
    let profile = Path::new(&data).join("dash").join("prototype");
    ensure!(
        profile.join("for-tests").is_file(),
        "only the data of a test is ever spoiled"
    );
    fs::write(profile.join("dash.db"), "spoiled")?;
    for (name, _) in vault(&profile)? {
        fs::write(profile.join(name), "spoiled")?;
    }
    fs::write(profile.join("new-by-the-new-one"), "")?;
    let beside = std::env::var_os("USERPROFILE").context("no folder")?;
    fs::write(Path::new(&beside).join("spoiled.txt"), "")?;
    Ok(())
}

pub fn run() -> Result<()> {
    let from = |name: &str| std::env::var_os(name).with_context(|| format!("{name} is not set"));
    let new = PathBuf::from(from("DASH_TEST_SETUP")?);
    let broken = PathBuf::from(from("DASH_TEST_BROKEN_SETUP")?);
    entry()?;
    let world = World {
        home: Profile::new()?,
        old: from("DASH_TEST_OLD")?.into(),
        port: serve()?,
    };
    type Part = (&'static str, fn(&World, &Path, &Path) -> Result<Checks>);
    let parts: [Part; 8] = [
        ("closed", closed),
        ("whole", whole),
        ("cancel", cancel),
        ("power", power),
        ("full", full),
        ("returns", returns),
        ("portable", portable),
        ("moved", moved),
    ];
    world.make().context("beta.1 could not make its data")?;
    world.put_aside()?;
    let wanted = std::env::var("DASH_TEST_PARTS").unwrap_or_default();
    let mut checks = Checks::new();
    for (name, part) in parts {
        if wanted.is_empty() || wanted.split(',').any(|it| it == name) {
            println!("{name}");
            world.again(true)?;
            let done = part(&world, &new, &broken).with_context(|| format!("part {name}"));
            if done.is_err() {
                drop_entry()?;
                if let Some(folder) = std::env::var_os("DASH_TEST_KEEP") {
                    let _ = copy_folder(&world.all(), Path::new(&folder));
                }
            }
            checks.extend(done?);
        }
    }
    drop_entry()?;
    print(checks)
}
