//! Tries to get at passwords that the user brought from another browser. Every login here
//! was made up. dash keeps them in a file for tests, which its real vault cannot open.

use std::{fs, path::Path};

use anyhow::{Result, ensure};

use crate::{
    Profile,
    choices::Test,
    leave::{Checks, print},
    private::holds,
};

/// The passwords have different lengths, so that a page can say which one it got.
const FIRST: &str = "first-PASSMARK";
const SECOND: &str = "the-second-PASSMARK";
const OTHER: &str = "x-PASSMARK";
const MARK: &str = "PASSMARK";
/// Stands after a quotation mark, which other formats write in another way.
const QUOTED: &str = "quoted-PASSMARK";
/// Name, password, a field that nobody can see, and a frame of another site.
const EMPTY: &str = "login 0 0 0 0";

/// The build with http for tests. It has a folder of its own, so that nobody packs it.
pub const PROGRAM: &str = "../vault-test/release/dash.exe";

pub fn run(port: u16) -> Result<()> {
    println!("The release build, on pages without encryption:");
    print(release(port)?)?;
    println!("The release build, on a site with a bad certificate:");
    print(crate::certificate::run(port)?)?;
    println!("The build for tests:");
    let program = std::env::current_exe()?.with_file_name(PROGRAM);
    ensure!(
        program.exists(),
        "first: cargo build --release -p app --features http-for-tests --target-dir \
         target/vault-test"
    );
    // Each has a dash of its own, so they do not wait for each other.
    type Part = fn(u16, &Path) -> Result<Checks>;
    let parts: [(&str, Part); 4] = [
        ("Getting at them:", whole),
        ("One yes for one password:", one_by_one),
        ("Where a form sends:", targets),
        ("The lock:", locks),
    ];
    let mut done: Vec<_> = std::thread::scope(|scope| {
        let started = parts.map(|(name, part)| {
            let program = &program;
            (name, scope.spawn(move || part(port, program)))
        });
        started.map(|(name, part)| (name, part.join())).into()
    });
    // Alone: when a window of another part closes, Windows can bring this one to the front and
    // take it away again. Then dash closes the list at once, as it should.
    let last = std::thread::scope(|scope| scope.spawn(|| minute(port, &program)).join());
    done.push(("After a minute:", last));
    let mut failed = false;
    for (name, checks) in done {
        println!("{name}");
        let checks = checks.map_err(|_| anyhow::anyhow!("the test itself failed"))?;
        if let Err(error) = checks.and_then(print) {
            println!("FAIL {error:#}");
            failed = true;
        }
    }
    ensure!(!failed, "some checks failed");
    Ok(())
}

/// dash with some logins, on a page for signing in.
pub struct Case {
    pub home: Profile,
    pub test: Test,
    checks: Checks,
}

impl Case {
    pub fn new(port: u16, program: &Path, page: &str) -> Result<Self> {
        let home = Profile::new()?;
        let site = format!("http://127.0.0.1:{port}");
        let export = home.0.join("export.csv");
        fs::write(
            &export,
            format!(
                "url,username,password\n{site},someone,{FIRST}\n{site},another,{SECOND}\n\
                 http://localhost:{port},only,{FIRST}\n\
                 https://bank.example/,me,{OTHER}\n\
                 https://quotes.example/,me,\"a\"\"{QUOTED}\"\n"
            ),
        )?;
        let mut test = Test::start_other(program, port, &home.0, &[page])?;
        for (command, answer) in [
            ("vault use on", "vault used true"),
            (
                &*format!("vault bring {}", export.display()),
                "vault brought 5 skipped 0 all 5",
            ),
        ] {
            test.tell(command)?;
            test.wait(answer)?;
        }
        fs::remove_file(export)?;
        Ok(Self {
            home,
            test,
            checks: Checks::new(),
        })
    }

    fn ask(&mut self, what: &'static str, command: &str, expected: &'static str) -> Result<()> {
        self.test.tell(command)?;
        let answer = self.test.wait("vault ")?;
        self.checks.push((what, answer, expected));
        Ok(())
    }

    fn page(&mut self, what: &'static str, tab: usize, expected: &'static str) {
        self.test.log.quiet(&self.test.dash, 400);
        self.checks.push((what, self.test.log.title(tab), expected));
    }

    /// Whether dash itself still has it somewhere. The page has what it was given, and it
    /// is in another process.
    fn memory(&mut self, what: &'static str, text: &str, expected: &'static str) -> Result<()> {
        let there = crate::processes::in_memory(self.test.dash.running.id(), text)?;
        let mut others = 0;
        let root = self.test.dash.running.id();
        for (pid, _) in crate::processes::tree(root)? {
            if !matches!(crate::processes::kind(pid, root), "dash" | "pages") {
                others += crate::processes::in_memory(pid, text).unwrap_or(0);
            }
        }
        println!("  {what}: dash {there} times, the engine without pages {others} times");
        self.checks.push((what, (there > 0).to_string(), expected));
        Ok(())
    }

    fn end(self) -> Result<Checks> {
        self.test.end(&self.home.0)?;
        Ok(self.checks)
    }
}

fn one_by_one(port: u16, program: &Path) -> Result<Checks> {
    let mut case = Case::new(port, program, "article")?;
    case.memory("in memory after bringing: one", FIRST, "false")?;
    case.memory(
        "in memory after bringing: one with a quote",
        QUOTED,
        "false",
    )?;
    case.test
        .tell(&format!("open http://localhost:{port}/login"))?;
    case.test.wait("title 2 login")?;
    case.ask("the first", "vault fill", "vault filled")?;
    case.page("the page got", 2, "login 4 14 0 0");
    std::thread::sleep(std::time::Duration::from_secs(2));
    case.memory("in memory after filling: that one", FIRST, "false")?;
    case.memory("in memory after filling: the others", "PASSMARK", "false")?;
    case.test.tell("vault hello no")?;
    case.ask(
        "right after it, the same",
        "vault fill",
        "vault not confirmed",
    )?;
    case.test.tell("open HERE/login")?;
    case.test.wait("title 3 login")?;
    case.ask(
        "right after it, another",
        "vault fill",
        "vault not confirmed",
    )?;
    case.test.tell("vault hello yes")?;
    case.ask("two names", "vault fill", "vault choose from 2")?;
    case.memory("in memory while they are shown", FIRST, "true")?;
    case.memory("those of other sites then", OTHER, "false")?;
    case.memory("one with a quote then", QUOTED, "false")?;
    case.ask("the first of them", "choose someone", "vault filled")?;
    case.ask(
        "the second without a new yes",
        "vault fill another",
        "vault locked",
    )?;
    case.page("the page got", 3, "login 7 14 0 0");
    case.end()
}

fn targets(port: u16, program: &Path) -> Result<Checks> {
    let mut case = Case::new(port, program, "article")?;
    let site = format!("http://localhost:{port}/login");
    for (tab, query, what, answer, got) in [
        (2, "?here", "to itself", "vault filled", "login 4 14 0 0"),
        (
            3,
            "?script",
            "by a script",
            "vault filled",
            "login 4 14 0 0",
        ),
        (
            4,
            "?plain",
            "without encryption",
            "vault would be readable",
            EMPTY,
        ),
        (
            5,
            "?hidden",
            "the same, with fields that hide it",
            "vault would be readable",
            EMPTY,
        ),
        (
            6,
            "?away",
            "to another site",
            "vault goes to elsewhere.example",
            EMPTY,
        ),
        (
            7,
            "?button",
            "a button to another site",
            "vault goes to elsewhere.example",
            EMPTY,
        ),
    ] {
        case.test.tell(&format!("open {site}{query}"))?;
        case.test.wait(&format!("title {tab} login"))?;
        case.ask(what, "vault fill", answer)?;
        case.page("the page got", tab, got);
    }
    case.ask(
        "the user wants it all the same",
        "choose Fill it in",
        "vault filled",
    )?;
    case.page("the page got", 7, "login 4 14 0 0");
    case.ask("and once more", "vault fill-anyway", "vault locked")?;
    case.end()
}

fn locks(port: u16, program: &Path) -> Result<Checks> {
    let mut case = Case::new(port, program, "login")?;
    case.ask("two names", "vault fill", "vault choose from 2")?;
    case.test.tell("test-pc-locks")?;
    case.test.log.quiet(&case.test.dash, 300);
    case.ask(
        "after the PC was locked",
        "vault fill someone",
        "vault locked",
    )?;
    case.memory("in memory then", "PASSMARK", "false")?;
    case.test.tell("vault fill")?;
    case.test.tell("test-pc-locks")?;
    let answer = case.test.wait("vault ")?;
    case.checks.push((
        "the PC locks while Windows Hello asks",
        answer,
        "vault locked",
    ));
    case.ask("two names", "vault fill", "vault choose from 2")?;
    case.test.tell("click 100 600")?;
    case.test.log.quiet(&case.test.dash, 300);
    case.ask(
        "after the list was closed",
        "vault fill someone",
        "vault locked",
    )?;
    case.ask("two names", "vault fill", "vault choose from 2")?;
    case.test.tell("open HERE/article")?;
    case.test.wait("loaded 2")?;
    case.test.tell("select 1")?;
    case.test.log.quiet(&case.test.dash, 300);
    case.ask(
        "after another tab was in front",
        "vault fill someone",
        "vault locked",
    )?;
    case.memory("in memory then", "PASSMARK", "false")?;
    case.page("the page got", 1, EMPTY);
    // dash is closed while they are open.
    case.ask("two names", "vault fill", "vault choose from 2")?;
    case.end()
}

/// Nobody chooses. The real time, not a shorter one for tests.
fn minute(port: u16, program: &Path) -> Result<Checks> {
    let mut case = Case::new(port, program, "login")?;
    case.ask("two names", "vault fill", "vault choose from 2")?;
    std::thread::sleep(std::time::Duration::from_secs(50));
    case.memory("in memory after 50 seconds", FIRST, "true")?;
    std::thread::sleep(std::time::Duration::from_secs(12));
    case.memory("in memory after 62 seconds", "PASSMARK", "false")?;
    case.ask("a choice after that", "vault fill someone", "vault locked")?;
    case.page("the page got", 1, EMPTY);
    case.end()
}

/// The same dash.exe that users get must offer nothing on any page without encryption, not
/// even on this computer and not even if it has passwords.
pub fn release(port: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let export = home.0.join("export.csv");
    let site = format!("http://127.0.0.1:{port}");
    fs::write(
        &export,
        format!(
            "url,username,password\r\n\
             {site}/login,someone,{FIRST}\r\n\
             http://localhost:{port}/login,someone,{FIRST}\r\n\
             https://127.0.0.1:{port}/login,someone,{SECOND}\r\n\
             https://bank.example/,me,{OTHER}\r\n"
        ),
    )?;
    let mut test = Test::start(port, &home.0, &["login"])?;
    macro_rules! ask {
        ($what:expr, $command:expr, $expected:expr) => {{
            test.tell($command)?;
            checks.push(($what, test.wait("vault ")?, $expected));
        }};
    }
    ask!("turning it on", "vault use on", "vault used true");
    ask!(
        "lines without encryption are not taken",
        &format!("vault bring {}", export.display()),
        "vault brought 2 skipped 2 all 2"
    );
    for (tab, what, page, title) in [
        (2, "127.0.0.1", format!("{site}/login?a"), "title 2 login"),
        (
            3,
            "localhost",
            format!("http://localhost:{port}/login?b"),
            "title 3 login",
        ),
    ] {
        println!("  {what}");
        test.tell(&format!("open {page}"))?;
        test.wait(title)?;
        test.log.quiet(&test.dash, 400);
        checks.push(("the key in the address bar", test.is("key ")?, "key false"));
        ask!("filling anyway", "vault fill", "vault not here");
        ask!("filling by name", "vault fill someone", "vault not here");
        checks.push(("the page got", test.log.title(tab), EMPTY));
    }
    test.end(&home.0)?;
    Ok(checks)
}

fn whole(port: u16, program: &Path) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let export = home.0.join("export.csv");
    let site = format!("http://127.0.0.1:{port}");
    fs::write(
        &export,
        format!(
            "name,url,username,password,note\r\n\
             a,{site}/login,someone,{FIRST},\r\n\
             b,https://bank.example/,NAMEMARK,{OTHER},\r\n\
             c,http://plain.example/,me,{OTHER},\r\n\
             d,android://app/,me,{OTHER},\r\n"
        ),
    )?;
    let bring = format!("vault bring {}", export.display());
    let other_site = format!("http://localhost:{port}");

    let mut test = Test::start_other(program, port, &home.0, &["login"])?;
    let mut told: Vec<String> = Vec::new();
    // Tells dash something and notes what it says about passwords.
    macro_rules! ask {
        ($what:expr, $command:expr, $expected:expr) => {{
            test.tell($command)?;
            let answer = test.wait("vault ")?;
            told.push(answer.clone());
            checks.push(($what, answer, $expected));
        }};
    }
    macro_rules! page {
        ($what:expr, $tab:expr, $expected:expr) => {{
            test.log.quiet(&test.dash, 400);
            checks.push(($what, test.log.title($tab), $expected));
        }};
    }
    ask!("off at first", "vault fill", "vault not here");
    ask!("bringing while it is off", &bring, "vault refused");
    test.tell("vault hello missing")?;
    ask!("without Windows Hello", "vault use on", "vault used false");
    test.tell("vault hello no")?;
    ask!("turning it on", "vault use on", "vault used true");
    ask!("bringing without a yes", &bring, "vault not confirmed");
    test.tell("vault hello yes")?;
    ask!("bringing", &bring, "vault brought 2 skipped 2 all 2");
    page!("a page before a click", 1, EMPTY);

    test.tell("vault hello no")?;
    ask!("filling without a yes", "vault fill", "vault not confirmed");
    page!("the page then", 1, EMPTY);
    test.tell("vault hello yes")?;
    ask!("filling", "vault fill", "vault filled");
    page!("the page got it, its frame did not", 1, "login 7 14 0 0");

    // Windows Hello says yes, so only the site decides.
    test.tell(&format!("open {other_site}/login"))?;
    test.wait("title 2 login")?;
    page!("another site before a click", 2, EMPTY);
    ask!("another site", "vault fill", "vault none for this site");
    ask!(
        "the name of the first site there",
        "vault fill someone",
        "vault locked"
    );
    ask!(
        "the engine is told to do it anyway",
        &format!("vault force {site}"),
        "vault moved"
    );
    page!("the other site got", 2, EMPTY);

    // The page changes while Windows Hello asks.
    test.tell("open HERE/login?again")?;
    test.wait("title 3 login")?;
    test.tell("vault fill")?;
    test.tell(&format!("go {other_site}/login?changed"))?;
    let answer = test.wait("vault ")?;
    checks.push(("page changes meanwhile", answer, "vault page changed"));
    page!("the page that came got", 3, EMPTY);
    // So does the tab.
    test.tell("select 1")?;
    test.tell("vault fill")?;
    test.tell("select 2")?;
    let answer = test.wait("vault ")?;
    checks.push(("tab changes meanwhile", answer, "vault page changed"));
    page!("the other tab got", 2, EMPTY);

    // Two names on one site: the user chooses.
    fs::write(
        &export,
        format!("url,username,password\n{site},another one,{SECOND}\n"),
    )?;
    ask!("bringing more", &bring, "vault brought 1 skipped 0 all 3");
    test.tell("open HERE/login?two")?;
    test.wait("title 4 login")?;
    ask!("two names", "vault fill", "vault choose from 2");
    page!("before the choice", 4, EMPTY);
    ask!("the second", "vault fill another one", "vault filled");
    page!("after it", 4, "login 11 19 0 0");

    // Pages without a place for it.
    test.tell("open HERE/article")?;
    test.wait("loaded 5")?;
    ask!("two names again", "vault fill", "vault choose from 2");
    ask!("no form", "vault fill someone", "vault no place");

    // Private windows.
    test.tell("private-window")?;
    test.wait("private window")?;
    test.tell("private open HERE/login?private")?;
    test.wait("title 1099511627778 login")?;
    ask!("a private window", "private vault fill", "vault not here");
    test.tell("private quit")?;
    test.log.quiet(&test.dash, 800);
    test.tell("vault private on")?;
    test.tell("private-window")?;
    test.wait("private window")?;
    test.tell("private open HERE/login?private")?;
    test.wait("title 2199023255554 login")?;
    ask!(
        "if the user wants it",
        "private vault fill",
        "vault choose from 2"
    );
    test.tell("private quit")?;
    test.log.quiet(&test.dash, 800);

    // What is on the disk, while dash runs and afterwards.
    ask!(
        "the export file",
        "vault drop-file",
        "vault file deleted true"
    );
    checks.push(("it is there", export.exists().to_string(), "false"));
    checks.push(("passwords on the disk", found(&home.0)?, "nothing"));
    test.end(&home.0)?;
    checks.push(("and after the end", found(&home.0)?, "nothing"));
    let kept = home.0.join("data/logins-of-test");
    checks.push(("the encrypted file", kept.exists().to_string(), "true"));

    test = Test::start_other(program, port, &home.0, &["login?later"])?;
    ask!("after a restart", "vault fill someone", "vault locked");
    test.tell("vault hello no")?;
    ask!("it asks again", "vault fill", "vault not confirmed");
    ask!("deleting", "vault delete", "vault deleted true");
    checks.push(("the encrypted file", kept.exists().to_string(), "false"));
    ask!("filling after that", "vault fill", "vault not here");
    test.end(&home.0)?;
    let leaks = told.iter().any(|line| line.contains(MARK));
    checks.push(("passwords in what dash says", leaks.to_string(), "false"));
    Ok(checks)
}

/// Files that hold a password or the name of the login that was never used. What the user
/// has filled in is the page's: the engine may keep its names, as with any typing.
fn found(folder: &std::path::Path) -> Result<String> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_owned()];
    let mut files = 0;
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder)?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if let Ok(content) = fs::read(&path) {
                files += 1;
                if [MARK, "NAMEMARK", "bank.example"]
                    .iter()
                    .any(|mark| holds(&content, mark))
                {
                    found.push(path.display().to_string());
                }
            }
        }
    }
    println!("{files} files searched");
    Ok(match found.is_empty() {
        true => "nothing".into(),
        false => found.join(", "),
    })
}
