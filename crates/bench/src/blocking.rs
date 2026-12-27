//! Checks ad blocking with uBlock Origin Lite. `DASH_TEST_BLOCKER` is the file from
//! the official release.

use std::{fs, path::Path, time::Duration};

use anyhow::{Context, Result};

use crate::{
    Dash, Profile,
    downloads::end_and_keep,
    keep::Log,
    leave::{Checks, print},
};

const LIMIT: Duration = Duration::from_secs(20);
/// The first tab of the first private window is blank.
const PRIVATE: u64 = (1 << 40) + 2;

pub fn run(port: u16) -> Result<()> {
    let zip = std::env::var("DASH_TEST_BLOCKER").context("set DASH_TEST_BLOCKER to the file")?;
    let home = Profile::new()?;
    let page = |host: &str| format!("http://{host}:{port}/ads");
    let mut checks = Checks::new();

    let mut test = Test::start(&home.0, &page("127.0.0.1"))?;
    checks.push(("before", test.title(1)?, "ads 2, tracker 1"));
    let wrong = home.0.join("wrong.zip");
    fs::write(&wrong, "not the release")?;
    test.dash
        .tell(&format!("blocker-file {}", wrong.display()))?;
    checks.push(("another file", test.state()?, "blocking Failed"));
    let folder = home.0.join("data/ublock-origin-lite");
    checks.push(("files after it", folder.exists().to_string(), "false"));

    test.dash.tell(&format!("blocker-file {zip}"))?;
    checks.push(("the release", test.state()?, "blocking On"));
    checks.push((
        "a page",
        test.open(2, &page("127.0.0.1"))?,
        "ads 0, tracker 0",
    ));
    checks.push((
        "another site",
        test.open(3, &page("localhost"))?,
        "ads 0, tracker 0",
    ));

    // The page loads again by itself when the switch of its site changes.
    test.dash.tell("block-here off")?;
    checks.push(("site off", test.title(3)?, "ads 2, tracker 1"));
    checks.push((
        "others meanwhile",
        test.open(4, &page("127.0.0.1"))?,
        "ads 0, tracker 0",
    ));

    test.dash.tell("private-window")?;
    test.log.wait(&test.dash, "private window")?;
    test.dash
        .tell(&format!("private open {}", page("127.0.0.1")))?;
    println!("in a private window: {}", test.title(PRIVATE)?);
    test.dash.tell("private quit")?;
    test.log.quiet(&test.dash, 1500);
    test.end(&home.0)?;

    // Four tabs come back as 2 to 5.
    let mut test = Test::start(&home.0, &page("127.0.0.1"))?;
    checks.push((
        "first page after a restart",
        test.title(6)?,
        "ads 0, tracker 0",
    ));
    checks.push((
        "site still off",
        test.open(7, &page("localhost"))?,
        "ads 2, tracker 1",
    ));
    test.dash.tell("block-here on")?;
    checks.push(("site on again", test.title(7)?, "ads 0, tracker 0"));
    test.dash.tell("block off")?;
    checks.push(("switched off", test.state()?, "blocking Off"));
    checks.push((
        "a page without it",
        test.open(8, &page("127.0.0.1"))?,
        "ads 2, tracker 1",
    ));
    test.end(&home.0)?;

    // Now it is seven tabs.
    let mut test = Test::start(&home.0, &page("127.0.0.1"))?;
    checks.push(("off after a restart", test.title(9)?, "ads 2, tracker 1"));
    test.dash.tell("block on")?;
    checks.push(("switched on again", test.state()?, "blocking On"));
    checks.push((
        "a page with it",
        test.open(10, &page("localhost"))?,
        "ads 0, tracker 0",
    ));
    test.end(&home.0)?;
    turn_on(port, &mut checks)?;
    print(checks)
}

/// "Turn on" downloads the file. Here it comes from this program.
fn turn_on(port: u16, checks: &mut Checks) -> Result<()> {
    let home = Profile::new()?;
    let from = |path: &str| format!("blocker-from http://127.0.0.1:{port}/{path}");
    let mut test = Test::start(&home.0, &format!("http://127.0.0.1:{port}/ads"))?;
    checks.push(("another profile", test.title(1)?, "ads 2, tracker 1"));
    let folder = home.0.join("data/ublock-origin-lite");
    test.dash
        .tell("blocker-from http://127.0.0.1:9/blocker.zip")?;
    checks.push(("nobody answers", test.state()?, "blocking Failed"));
    test.dash.tell(&from("article"))?;
    checks.push(("it sends something else", test.state()?, "blocking Failed"));
    checks.push(("files after both", folder.exists().to_string(), "false"));
    test.dash.tell(&from("blocker.zip"))?;
    checks.push(("it sends the release", test.state()?, "blocking On"));
    checks.push((
        "a page",
        test.open(2, &format!("http://127.0.0.1:{port}/ads"))?,
        "ads 0, tracker 0",
    ));
    test.end(&home.0)
}

struct Test {
    dash: Dash,
    log: Log,
}

impl Test {
    fn start(home: &Path, url: &str) -> Result<Self> {
        let data = Profile(home.join("data"));
        fs::create_dir_all(&data.0)?;
        let dash = Dash::start_in(data, &["--tab", url])?;
        Ok(Self {
            dash,
            log: Log::default(),
        })
    }

    fn title(&mut self, tab: u64) -> Result<String> {
        let start = format!("title {tab} ");
        let line = self.log.wait(&self.dash, &format!("{start}ads "))?;
        Ok(line.trim_start_matches(&start).to_owned())
    }

    /// The last answer of the ad blocker, not counting a look at the start.
    fn state(&mut self) -> Result<String> {
        self.log.wait(&self.dash, "blocking ")
    }

    fn open(&mut self, tab: u64, url: &str) -> Result<String> {
        self.dash.tell(&format!("open {url}"))?;
        self.title(tab)
    }

    fn end(mut self, home: &Path) -> Result<()> {
        self.dash.tell("quit")?;
        self.dash.ended_within(LIMIT)?;
        end_and_keep(self.dash, home)
    }
}
