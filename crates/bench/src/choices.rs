//! Checks that settings do what they say, and dash's own pages and keys.

use std::{fs, path::Path, thread, time::Duration};

use anyhow::{Context as _, Result, anyhow};

use crate::{
    Dash, Profile,
    downloads::end_and_keep,
    keep::Log,
    leave::{Checks, print},
};

const LIMIT: Duration = Duration::from_secs(20);

pub fn run(port: u16) -> Result<()> {
    let checks = thread::scope(|scope| {
        let tests = [settings, clicks, problems, keyboard, session]
            .map(|test| scope.spawn(move || test(port)));
        let mut checks = Checks::new();
        for test in tests {
            match test.join().map_err(|_| anyhow!("a test panicked"))? {
                Ok(results) => checks.extend(results),
                // The others are worth reading as well.
                Err(error) => checks.push(("a whole test", format!("{error:?}"), "an end")),
            }
        }
        anyhow::Ok(checks)
    })?;
    print(checks)
}

pub struct Test {
    pub dash: Dash,
    pub log: Log,
    port: u16,
}

impl Test {
    pub fn start(port: u16, home: &Path, pages: &[&str]) -> Result<Self> {
        Self::begin(port, home, pages, &[], None)
    }

    /// Another build of dash.
    pub fn start_other(program: &Path, port: u16, home: &Path, pages: &[&str]) -> Result<Self> {
        Self::begin(port, home, pages, &[], Some(program))
    }

    pub fn start_other_with(
        program: &Path,
        port: u16,
        home: &Path,
        pages: &[&str],
        more: &[&str],
    ) -> Result<Self> {
        Self::begin(port, home, pages, more, Some(program))
    }

    /// Without a page, and with more to say to dash.
    pub fn start_with(port: u16, home: &Path, more: &[&str]) -> Result<Self> {
        Self::begin(port, home, &[], more, None)
    }

    fn begin(
        port: u16,
        home: &Path,
        pages: &[&str],
        more: &[&str],
        program: Option<&Path>,
    ) -> Result<Self> {
        let data = Profile(home.join("data"));
        fs::create_dir_all(&data.0)?;
        // Nothing may end up in the user's own folder.
        let downloads = home.join("downloads");
        fs::create_dir_all(&downloads)?;
        Self::begin_in(port, data, &downloads, pages, more, program)
    }

    /// With this data, which stays afterwards.
    pub fn start_there(
        program: &Path,
        port: u16,
        data: &Path,
        downloads: &Path,
        pages: &[&str],
    ) -> Result<Self> {
        let none = Profile(data.with_file_name("none"));
        let given = Profile(data.to_owned());
        let mut test = Self::begin_in(port, given, downloads, pages, &[], Some(program))?;
        // Dropping one deletes its folder.
        std::mem::forget(std::mem::replace(&mut test.dash.running.profile, none));
        Ok(test)
    }

    fn begin_in(
        port: u16,
        data: Profile,
        downloads: &Path,
        pages: &[&str],
        more: &[&str],
        program: Option<&Path>,
    ) -> Result<Self> {
        let urls: Vec<String> = pages
            .iter()
            .map(|page| format!("http://127.0.0.1:{port}/{page}"))
            .collect();
        let folder = downloads.to_string_lossy();
        let mut args = vec!["--downloads", &folder];
        args.extend(urls.iter().flat_map(|url| ["--tab", url]));
        args.extend(more);
        let dash = match program {
            Some(program) => Dash::start_other(program, data, &args)?,
            None => Dash::start_in(data, &args)?,
        };
        let mut log = Log::default();
        log.wait(
            &dash,
            if pages.is_empty() {
                "window"
            } else {
                "settled"
            },
        )?;
        log.quiet(&dash, 800);
        Ok(Self { dash, log, port })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn tell(&mut self, command: &str) -> Result<()> {
        let port = self.port.to_string();
        let command = command.replace("HERE", "http://127.0.0.1:PORT");
        self.dash.tell(&command.replace("PORT", &port))?;
        Ok(())
    }

    /// Runs commands with a moment after each.
    pub fn run(&mut self, commands: &[&str]) -> Result<()> {
        for command in commands {
            self.tell(command)?;
            self.log.quiet(&self.dash, 350);
        }
        Ok(())
    }

    /// One of the things that dash says about itself.
    pub fn is(&mut self, what: &str) -> Result<String> {
        self.tell("describe")?;
        let line = self.log.wait(&self.dash, "is ")?;
        let found = line[3..].split(", ").find(|part| part.starts_with(what));
        Ok(found.unwrap_or("nothing").to_owned())
    }

    /// The number of the tab in front.
    pub fn active(&mut self) -> Result<usize> {
        let line = self.is("tab ")?;
        let number = line.split(' ').nth(1).unwrap_or_default();
        number.parse().with_context(|| line.clone())
    }

    /// How many tabs there are.
    pub fn tabs(&mut self) -> Result<i64> {
        let line = self.is("tab ")?;
        let number = line.rsplit(' ').next().unwrap_or_default();
        number.parse().with_context(|| line.clone())
    }

    pub fn wait(&mut self, prefix: &str) -> Result<String> {
        self.log.wait(&self.dash, prefix)
    }

    pub fn end(mut self, home: &Path) -> Result<()> {
        self.tell("quit")?;
        self.dash.ended_within(LIMIT)?;
        end_and_keep(self.dash, home)
    }

    pub fn close(mut self) -> Result<()> {
        self.tell("quit")?;
        self.log.quiet(&self.dash, 700);
        // It may have closed already.
        let _ = self.tell("close-anyway on");
        self.dash.ended_within(LIMIT)?;
        Ok(())
    }
}

fn settings(port: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let mut test = Test::start(port, &home.0, &["untouched"])?;
    test.tell("open HERE/look")?;
    test.wait("title 2 look")?;
    test.tell("theme dark")?;
    test.log.quiet(&test.dash, 800);
    checks.push(("dark dash", test.is("look")?, "look dark"));
    checks.push(("dark page", test.log.title(2), "look dark"));
    test.run(&["theme light"])?;
    checks.push(("light dash", test.is("look")?, "look light"));
    checks.push(("light page", test.log.title(2), "look light"));
    test.tell("test-contrast on")?;
    test.log.quiet(&test.dash, 2500);
    checks.push(("high contrast", test.is("look")?, "look contrast"));
    test.tell("test-contrast off")?;
    test.log.quiet(&test.dash, 2500);
    checks.push(("high contrast ends", test.is("look")?, "look light"));

    checks.push(("search engine", test.is("search")?, "search DuckDuckGo"));
    test.run(&["engine 4"])?;
    checks.push(("another engine", test.is("search")?, "search Startpage"));

    test.tell("open HERE/memory")?;
    checks.push((
        "new site",
        test.wait("title 3 known")?,
        "title 3 known false false",
    ));
    test.tell("open HERE/memory")?;
    checks.push((
        "known site",
        test.wait("title 4 known")?,
        "title 4 known true true",
    ));
    test.tell("delete-data sites")?;
    test.wait("deleted Sites")?;
    test.tell("open HERE/memory")?;
    checks.push((
        "after deleting",
        test.wait("title 5 known")?,
        "title 5 known false false",
    ));
    test.tell("delete-data cache")?;
    checks.push(("cache", test.wait("deleted Cache")?, "deleted Cache true"));
    test.tell("delete-data forms")?;
    checks.push(("forms", test.wait("deleted Forms")?, "deleted Forms true"));

    let other = home.0.join("other");
    fs::create_dir_all(&other)?;
    test.run(&[&format!("download-folder {}", other.display())])?;
    test.tell("open HERE/get")?;
    test.wait("loaded 6")?;
    test.run(&["test-focus on"])?;
    test.tell("type a")?;
    test.wait("download 6 finished")?;
    checks.push((
        "download folder",
        other.join("small.bin").exists().to_string(),
        "true",
    ));

    // As with a drive that was pulled out. The engine would drop the file without a word.
    let gone = home.0.join("gone");
    test.run(&[&format!("download-folder {}", gone.display())])?;
    test.log.quiet(&test.dash, 500);
    test.tell("open HERE/get")?;
    test.wait("loaded 7")?;
    test.run(&["test-focus on"])?;
    test.log.quiet(&test.dash, 500);
    println!("     {}", test.is("focus ")?);
    test.tell("type a")?;
    let arrived = test.wait("download 7 finished");
    if let Err(error) = &arrived {
        println!("     {error:#}");
    }
    let arrived = arrived.is_ok();
    let usual = home.0.join("downloads").join("small.bin").exists();
    checks.push((
        "a download without its folder",
        (arrived && usual).to_string(),
        "true",
    ));

    test.run(&["pin 1 on", "start-new-tab on"])?;
    test.end(&home.0)?;
    let mut test = Test::start(port, &home.0, &[])?;
    checks.push((
        "start with a new tab",
        test.is("tab ")?.replace("tab 3", "tab 2"),
        "tab 2 of 2",
    ));
    checks.push(("look is kept", test.is("look")?, "look light"));
    checks.push(("engine is kept", test.is("search")?, "search Startpage"));
    test.run(&["tasks"])?;
    checks.push(("task manager", test.is("screen")?, "screen Task manager"));
    test.close()?;
    Ok(checks)
}

/// A middle click opens a tab behind, a click on a link for a new window in front.
fn clicks(port: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let mut test = Test::start(port, &home.0, &["links"])?;
    test.tell("click-page 50 50 middle")?;
    test.wait("loaded 2")?;
    test.log.quiet(&test.dash, 400);
    checks.push(("middle click", test.is("tab ")?, "tab 1 of 2"));
    test.tell("click-page 50 150 middle")?;
    test.wait("loaded 3")?;
    test.log.quiet(&test.dash, 400);
    checks.push(("middle click, new window", test.is("tab ")?, "tab 1 of 3"));
    test.tell("click-page 50 150")?;
    test.wait("loaded 4")?;
    test.log.quiet(&test.dash, 400);
    checks.push(("click, new window", test.is("tab ")?, "tab 4 of 4"));
    test.close()?;
    Ok(checks)
}

fn problems(port: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let mut test = Test::start(port, &home.0, &["untouched"])?;
    test.run(&["test-offline on"])?;
    test.tell("keys f5")?;
    test.wait("loaded 1 false")?;
    checks.push(("offline", test.is("problem")?, "problem Offline"));
    test.log.quiet(&test.dash, 2500);
    checks.push(("still offline", test.is("problem")?, "problem Offline"));
    test.run(&["test-offline off"])?;
    test.tell("keys f5")?;
    test.wait("loaded 1 true")?;
    checks.push(("online again", test.is("problem")?, "problem none"));
    // Reserved for names that never exist.
    test.tell("open http://dash-test.invalid/")?;
    test.wait("loaded 2 false")?;
    checks.push(("no such site", test.is("problem")?, "problem NotFound"));
    // Nobody listens there: the port was free a moment ago.
    let free = std::net::TcpListener::bind(("127.0.0.1", 0))?
        .local_addr()?
        .port();
    test.tell(&format!("open http://127.0.0.1:{free}/"))?;
    test.wait("loaded 3 false")?;
    // The engine gives no reason, and only its own page has it, which names another browser. Its
    // second try must not count as an answer.
    test.log.quiet(&test.dash, 3000);
    checks.push(("no answer", test.is("problem")?, "problem Refused"));
    test.tell("open http://127.0.0.1:1/")?;
    test.log.quiet(&test.dash, 1500);
    checks.push(("a forbidden port", test.is("problem")?, "problem Other"));
    // Without a page of the site, the engine would show one that names another browser.
    let failures = [
        (
            "error 500 without a page",
            "empty-500",
            "problem Answer(500)",
        ),
        (
            "error 404 without a page",
            "empty-404",
            "problem Answer(404)",
        ),
        ("error 404 with its own page", "own-404", "problem none"),
        ("in circles", "circles", "problem Circles"),
        ("nonsense", "nonsense", "problem Nonsense"),
    ];
    for (tab, (what, path, wanted)) in (5..).zip(failures) {
        test.tell(&format!("open http://127.0.0.1:{port}/{path}"))?;
        test.wait(&format!("loaded {tab} false"))?;
        test.log.quiet(&test.dash, 500);
        checks.push((what, test.is("problem")?, wanted));
    }
    test.close()?;
    Ok(checks)
}

fn keyboard(port: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let mut test = Test::start(port, &home.0, &["untouched", "article", "plain"])?;
    test.run(&["keys ctrl-l"])?;
    checks.push(("Ctrl+L", test.is("focus")?, "focus address"));
    // Backwards from the address: reload, and then the tabs.
    test.run(&["keys shift-tab"])?;
    checks.push(("Shift+Tab", test.is("focus")?, "focus control"));
    let mut steps = 0;
    while test.is("focus")? != "focus tabs" && steps < 8 {
        test.run(&["keys shift-tab"])?;
        steps += 1;
    }
    checks.push(("the list of tabs", test.is("focus")?, "focus tabs"));
    test.run(&["keys down enter"])?;
    checks.push(("Down and Enter", test.is("tab ")?, "tab 2 of 3"));
    checks.push(("the page then", test.is("focus")?, "focus page"));
    test.run(&["keys ctrl-l", "keys tab"])?;
    checks.push(("Tab from the address", test.is("focus")?, "focus control"));
    let mut steps = 0;
    while test.is("focus")? == "focus control" && steps < 8 {
        test.run(&["keys tab"])?;
        steps += 1;
    }
    checks.push(("Tab into the page", test.is("focus")?, "focus page"));
    test.run(&["keys ctrl-l"])?;
    for _ in 0..8 {
        if test.is("focus")? == "focus tabs" {
            break;
        }
        test.run(&["keys shift-tab"])?;
    }
    test.run(&["keys down delete"])?;
    test.log.quiet(&test.dash, 800);
    checks.push(("Down and Delete", test.is("tab ")?, "tab 2 of 2"));
    checks.push(("still in the list", test.is("focus")?, "focus tabs"));
    test.run(&["keys shift-f10"])?;
    checks.push(("Shift+F10", test.is("menu")?, "menu true"));
    test.run(&["keys escape"])?;
    checks.push(("Escape", test.is("menu")?, "menu false"));
    test.run(&["keys ctrl-,"])?;
    checks.push(("Ctrl+comma", test.is("screen")?, "screen Settings"));
    test.run(&["keys shift-escape"])?;
    checks.push(("Shift+Escape", test.is("screen")?, "screen Task manager"));
    test.run(&["keys ctrl-h", "keys tab tab tab"])?;
    let mut steps = 0;
    while test.is("focus")? != "focus list" && steps < 20 {
        test.run(&["keys tab"])?;
        steps += 1;
    }
    checks.push(("the list of the history", test.is("focus")?, "focus list"));
    test.run(&["keys enter"])?;
    checks.push(("Enter opens a line", test.is("screen")?, "screen none"));
    test.close()?;
    Ok(checks)
}

/// Sends dash's own window the question that Windows asks before it shuts down.
fn session(port: u16) -> Result<Checks> {
    let mut checks = Checks::new();
    let home = Profile::new()?;
    let mut test = Test::start(port, &home.0, &["untouched", "typed"])?;
    test.run(&["test-session-end"])?;
    checks.push((
        "nothing to lose",
        test.dash.ended_within(LIMIT).is_ok().to_string(),
        "true",
    ));
    drop(test);

    let home = Profile::new()?;
    let mut test = Test::start(port, &home.0, &["untouched", "typed"])?;
    test.run(&["select 2", "type hello"])?;
    test.tell("test-alt")?;
    checks.push(("Alt in a page", test.wait("alt over")?, "alt over true"));
    test.tell("test-session-end")?;
    checks.push(("typed text", test.wait("session")?, "session may end false"));
    checks.push(("dash asks", test.wait("window asks")?, "window asks for 1"));
    test.run(&["close-anyway off"])?;
    // A page without "Leave this page?" does not stop the window from closing.
    test.tell("quit")?;
    let closed = match test.dash.ended_within(LIMIT) {
        Ok(_) => "closed".to_owned(),
        Err(error) => format!("{error:#}\n{}", test.dash.own_log()),
    };
    checks.push(("the close button afterwards", closed, "closed"));
    Ok(checks)
}
