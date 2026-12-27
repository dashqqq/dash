//! Checks that sleeping loses nothing the user cares about, in the real app.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};

use crate::{Dash, Profile, site};

/// Tabs may be suspended after 12 s and unloaded after 16 s, so by now every tab
/// that dash is willing to touch has been touched.
const WATCH: Duration = Duration::from_secs(24);

/// The first one is selected most of the time.
const PAGES: [&str; 9] = [
    "untouched",
    "typed",
    "audio",
    "call",
    "camera",
    "download",
    "plain",
    "scroll",
    "article",
];

pub fn run(port: u16) -> Result<()> {
    let profile = Profile::new()?;
    let folder = profile.0.clone();
    let downloads = profile.0.join("downloads");
    std::fs::create_dir(&downloads)?;
    let urls = PAGES.map(|page| format!("http://127.0.0.1:{port}/{page}"));
    let downloads_arg = downloads.display().to_string();
    let mut args = vec!["--fake-devices", "--downloads", &downloads_arg];
    args.extend(["--suspend-after", "12", "--unload-after", "16"]);
    args.extend(urls.iter().flat_map(|url| ["--tab", url]));
    let mut dash = Dash::start_in(profile, &args)?;
    let tab = |name: &str| 1 + PAGES.iter().position(|page| *page == name).unwrap_or(0);

    // Every page is set up while it is selected, one after another.
    let mut log = Log::default();
    log.wait(&dash, &format!("loaded {}", PAGES.len()))?;
    let camera = tab("camera");
    dash.tell(&format!("select {camera}"))?;
    // The engine asks for the microphone and the camera, together or one after the
    // other, and perhaps already while the other pages load.
    let on = format!("title {camera} camera on");
    for _ in 0..20 {
        dash.tell("devices on")?;
        log.quiet(&dash, 500);
        if log.0.contains(&on) {
            break;
        }
    }
    ensure!(log.0.contains(&on), "the camera did not start");
    for name in ["typed", "audio"] {
        dash.tell(&format!("select {}", tab(name)))?;
        log.quiet(&dash, 600);
        dash.tell("type hello")?;
        log.quiet(&dash, 400);
    }
    // It moves on to its second page by itself.
    let scroll = tab("scroll");
    dash.tell(&format!("select {scroll}"))?;
    log.wait(&dash, &format!("title {scroll} second 0"))?;
    log.quiet(&dash, 400);
    dash.tell("select 1")?;
    log.quiet(&dash, WATCH.as_millis() as u64);

    let expected: HashMap<&str, &str> = HashMap::from([
        ("typed", "suspended"),
        ("audio", "awake"),
        ("call", "awake"),
        ("camera", "awake"),
        ("plain", "unloaded"),
        ("scroll", "unloaded"),
        ("article", "unloaded"),
    ]);
    let call = log.title(tab("call"));
    let mut failures = 0;
    let mut result = |name: &str, seen: &str, wanted: &str| {
        let ok = seen == wanted;
        failures += usize::from(!ok);
        let mark = if ok { "ok  " } else { "FAIL" };
        println!(
            "{mark} {name}: {seen}{}",
            if ok {
                String::new()
            } else {
                format!(", expected {wanted}")
            }
        );
    };
    result("call", &call, "call connected");
    for name in &PAGES[1..] {
        if let Some(wanted) = expected.get(name) {
            result(name, &log.depth(tab(name)), wanted);
        }
    }

    // dash looks at the selected page regularly. That must not look like a click.
    let clicks = log.0.iter().any(|line| line == "title 1 clicked true");
    result("page seems clicked", &clicks.to_string(), "false");

    // The download takes longer than a tab may stay awake otherwise.
    let download = tab("download");
    let prefix = format!("download {download} finished");
    // On a busy computer it may have ended while the test waited for something else.
    let earlier = log.0.iter().find(|line| line.starts_with(&prefix)).cloned();
    let finished = match earlier {
        Some(line) => line,
        None => log.wait(&dash, &prefix)?,
    };
    result(
        "download finished",
        finished.rsplit(' ').next().unwrap_or(""),
        "true",
    );
    let early = log
        .0
        .iter()
        .position(|line| line.starts_with(&format!("slept {download} ")));
    let done = log
        .0
        .iter()
        .position(|line| line.starts_with(&format!("download {download} f")));
    let order = early.is_none_or(|early| done.is_some_and(|done| done < early));
    result("download tab awake until then", &order.to_string(), "true");
    let size = std::fs::metadata(downloads.join("slow.bin")).map_or(0, |file| file.len());
    result(
        "download size",
        &size.to_string(),
        &site::DOWNLOAD_SIZE.to_string(),
    );

    dash.tell(&format!("select {}", tab("typed")))?;
    let text = log.wait(&dash, &format!("title {} text", tab("typed")))?;
    result(
        "typed text",
        &text,
        &format!("title {} text hello", tab("typed")),
    );

    dash.tell(&format!("select {scroll}"))?;
    let place = log.wait(&dash, &format!("title {scroll} second"))?;
    result(
        "scroll after unloading",
        &place,
        &format!("title {scroll} second 3000"),
    );
    dash.tell("back")?;
    let place = log.wait(&dash, &format!("title {scroll} first"))?;
    result(
        "back after unloading",
        &place,
        &format!("title {scroll} first 1200"),
    );
    dash.tell("forward")?;
    let place = log.wait(&dash, &format!("title {scroll} second"))?;
    result(
        "forward again",
        &place,
        &format!("title {scroll} second 3000"),
    );

    // The profile is kept for a second start. Tab numbers begin again.
    let profile = std::mem::replace(&mut dash.running.profile, Profile(folder.join("none")));
    drop(dash);
    let mut dash = Dash::start_in(profile, &[])?;
    let mut log = Log::default();
    let place = log.wait_title(&dash, "second")?;
    result("scroll after a restart", &place, "second 3000");
    dash.tell("back")?;
    let place = log.wait_title(&dash, "first")?;
    result("back after a restart", &place, "first 1200");

    ensure!(failures == 0, "{failures} checks failed");
    println!("all checks passed");
    Ok(())
}

/// Everything dash said so far, and how many seconds each awaited answer took.
#[derive(Default)]
pub struct Log(pub Vec<String>, pub Vec<(String, f64)>);

impl Log {
    /// How deeply a tab sleeps now.
    pub fn depth(&self, tab: usize) -> String {
        let (slept, woke) = (format!("slept {tab} "), format!("woke {tab}"));
        let last = self.0.iter().rev().find_map(|line| {
            let depth = line.strip_prefix(&slept);
            depth.or((*line == woke).then_some("awake"))
        });
        last.unwrap_or("awake").to_owned()
    }

    pub fn quiet(&mut self, dash: &Dash, milliseconds: u64) {
        let end = Instant::now() + Duration::from_millis(milliseconds);
        while let Ok((_, line)) = dash.next(end) {
            self.0.push(line);
        }
    }

    /// For something that takes its time.
    pub fn wait_long(&mut self, dash: &Dash, prefix: &str, seconds: u64) -> Result<String> {
        let limit = Duration::from_secs(seconds);
        self.wait_until(dash, prefix, limit, |line| line.starts_with(prefix))
    }

    /// Looks only at new lines.
    pub fn wait_until(
        &mut self,
        dash: &Dash,
        what: &str,
        limit: Duration,
        found: impl Fn(&str) -> bool,
    ) -> Result<String> {
        let start = Instant::now();
        let end = start + limit;
        loop {
            let (_, line) = dash.next(end).with_context(|| {
                let recent = &self.0[self.0.len().saturating_sub(60)..];
                let own = dash.own_log();
                format!("dash did not report \"{what}\". Last: {recent:#?}\n{own}")
            })?;
            self.0.push(line.clone());
            if found(&line) {
                self.1
                    .push((what.to_owned(), start.elapsed().as_secs_f64()));
                return Ok(line);
            }
        }
    }

    /// The last title of this tab.
    pub fn title(&self, tab: usize) -> String {
        let start = format!("title {tab} ");
        let mut titles = self.0.iter().filter_map(|line| line.strip_prefix(&start));
        titles.next_back().unwrap_or("nothing").to_owned()
    }

    pub fn wait(&mut self, dash: &Dash, prefix: &str) -> Result<String> {
        self.wait_until(dash, prefix, crate::LOAD_LIMIT, |line| {
            line.starts_with(prefix)
        })
    }

    /// The title of any tab, without its number.
    fn wait_title(&mut self, dash: &Dash, prefix: &str) -> Result<String> {
        let title = |line: &str| {
            let mut parts = line.splitn(3, ' ');
            (parts.next() == Some("title")).then(|| parts.nth(1).unwrap_or("").to_owned())
        };
        let found = |line: &str| title(line).is_some_and(|title| title.starts_with(prefix));
        let line = self.wait_until(dash, prefix, crate::LOAD_LIMIT, found)?;
        Ok(title(&line).unwrap_or_default())
    }
}
