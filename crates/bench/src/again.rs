//! `bench again`: shows the last seconds of a video again, twenty times and more, and looks what
//! really came of it. With a film of its own, or with `DASH_AGAIN_FROM` a page of YouTube, as its
//! number, signed out. With `DASH_TEST_REAL_MOUSE` another window is in front and the key is a real
//! one: only on a PC that nobody uses.

use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use crate::{
    Profile,
    choices::Test,
    film,
    hand::{Hand, KeyInFront},
    leave::{Checks, print},
};

/// 8:42, as in the plan.
const PLACE: f64 = 522.;
const LONG: i64 = 640;

const PAGE: &str = r#"<!doctype html><title>film</title>
<style>body{margin:0;background:#111;color:#eee}video{width:960px;height:540px;display:block}</style>
<div id=player class=html5-video-player><video id=clip preload=auto></video></div><p>
<button>Begin</button><button>Go there</button><button>Near the start</button><button>To zero</button>
<button>Half</button><button>Once</button><button>Double</button><button>Seek</button>
<button>Pause it</button><button>Play it</button><button>Ad comes</button><button>Ad goes</button>
<button>Next film</button><button>Other element</button><button>A second one</button>
<script>
const long = '/film.mp4', short = '/short.mp4';
const clip = () => document.querySelector('video');
clip().src = long;
if (location.search === '?untouched') clip().currentTime = 100;
const jobs = {
  'Begin': () => clip().play(),
  'Go there': () => { clip().pause(); clip().currentTime = 522; },
  'Near the start': () => { clip().pause(); clip().currentTime = 4; },
  'To zero': () => { clip().pause(); clip().currentTime = 0; },
  'Half': () => clip().playbackRate = 0.5,
  'Once': () => clip().playbackRate = 1,
  'Double': () => clip().playbackRate = 2,
  'Seek': () => clip().currentTime = 60,
  'Pause it': () => clip().pause(),
  'Play it': () => clip().play(),
  'Ad comes': () => { player.classList.add('ad-showing'); clip().src = short; clip().play(); },
  'Ad goes': () => { player.classList.remove('ad-showing'); clip().src = long; clip().currentTime = 522; },
  'Next film': () => { history.pushState(0, '', '?v=next'); clip().src = short; clip().play(); },
  'Other element': () => { const it = clip().cloneNode(); it.src = long; clip().replaceWith(it); it.currentTime = 50; },
  'A second one': () => { const it = clip().cloneNode(); it.src = long; player.append(it); it.currentTime = 50; },
};
for (const it of document.querySelectorAll('button')) it.onclick = jobs[it.textContent];
</script>"#;

/// Serves the page and the films, also from the middle, as a player needs it.
fn serve(long: Vec<u8>, short: Vec<u8>) -> Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let films = Arc::new((long, short));
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let films = films.clone();
            // A player hangs up in the middle all the time.
            thread::spawn(move || answer(stream, &films));
        }
    });
    Ok(port)
}

fn answer(mut stream: TcpStream, films: &(Vec<u8>, Vec<u8>)) -> Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let first = lines.next().context("no request")??;
    let mut from = 0;
    for line in lines.map_while(Result::ok).take_while(|it| !it.is_empty()) {
        if let Some(range) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
            from = range
                .split('-')
                .next()
                .unwrap_or_default()
                .parse()
                .unwrap_or(0);
        }
    }
    let path = first.split(' ').nth(1).unwrap_or("/");
    let (kind, body) = match path {
        "/film.mp4" => ("video/mp4", &films.0[..]),
        "/short.mp4" => ("video/mp4", &films.1[..]),
        _ => ("text/html; charset=utf-8", PAGE.as_bytes()),
    };
    let (all, rest) = (body.len(), body.get(from..).unwrap_or_default());
    write!(
        stream,
        "HTTP/1.1 206 Partial Content\r\nContent-Type: {kind}\r\nAccept-Ranges: bytes\r\n\
         Content-Range: bytes {from}-{}/{all}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        all - 1,
        rest.len()
    )?;
    stream.write_all(rest)?;
    Ok(())
}

struct Stage {
    _home: Profile,
    test: Test,
    hand: Hand,
    key: Option<KeyInFront>,
    /// Which tab has the film.
    tab: u64,
}

/// How the video stands.
#[derive(Debug)]
struct State {
    at: f64,
    paused: bool,
    ad: bool,
    raw: Value,
}

/// One try, as it was seen.
struct Try {
    /// The place, where it was afterwards, and what the script said of the end.
    before: f64,
    after: f64,
    over: f64,
    /// Until the picture moved from the earlier place.
    began: f64,
    took: f64,
}

impl Stage {
    fn tell(&mut self, what: &str) -> Result<()> {
        self.test.tell(&format!("again {what} {}", self.tab))
    }

    /// The command, and what dash answers at once.
    fn say(&mut self, what: &str) -> Result<String> {
        // Nothing of before counts as the answer.
        self.test.log.quiet(&self.test.dash, 20);
        match (what, &self.key) {
            // The real key, while the other window is in front.
            ("show", Some(key)) => {
                key.press()?;
                self.tell(what)?;
            }
            _ => self.tell(what)?,
        }
        let name = match what {
            "show" => "Again",
            "arm" => "Arm",
            "toggle" => "Toggle",
            _ => "Stop",
        };
        let start = format!("again {} {name} ", self.tab);
        let line = self.test.log.wait(&self.test.dash, &start)?;
        Ok(line[start.len()..].to_owned())
    }

    fn state(&mut self) -> Result<State> {
        self.tell("state")?;
        let start = format!("again {} state ", self.tab);
        let line = self.test.log.wait(&self.test.dash, &start)?;
        let raw: Value = serde_json::from_str(&line[start.len()..]).unwrap_or_default();
        Ok(State {
            at: raw["at"].as_f64().unwrap_or(-1.),
            paused: raw["paused"].as_bool().unwrap_or(true),
            ad: raw["ad"].as_bool().unwrap_or(false),
            raw,
        })
    }

    fn quiet(&mut self, time: u64) {
        self.test.log.quiet(&self.test.dash, time);
    }

    /// Presses a button of the page and gives it a moment.
    fn press(&mut self, name: &str) -> Result<()> {
        self.hand.press(name)?;
        self.quiet(900);
        Ok(())
    }

    /// The video is paused: ten seconds, once.
    fn once(&mut self) -> Result<Try> {
        let before = self.state()?;
        ensure!(before.paused, "it plays before the try");
        let start = Instant::now();
        let said = self.say("show")?;
        ensure!(said == "None", "it says {said}");
        let mut began = None;
        while began.is_none() && start.elapsed() < Duration::from_secs(8) {
            let now = self.state()?;
            if !now.paused && now.at < before.at - before.at.min(10.) / 2. {
                began = Some(start.elapsed().as_secs_f64());
            } else {
                self.quiet(15);
            }
        }
        let told = format!("again {} Shown", self.tab);
        let line = self.test.log.wait_long(&self.test.dash, &told, 25)?;
        let took = start.elapsed().as_secs_f64();
        let over = line
            .split_once("over: ")
            .and_then(|(_, rest)| rest.trim_end_matches([' ', '}']).parse().ok())
            .context("no end")?;
        self.quiet(500);
        let after = self.state()?;
        ensure!(after.paused, "it goes on playing");
        if let Some(key) = &self.key {
            key.nothing_changed()?;
        }
        Ok(Try {
            before: before.at,
            after: after.at,
            over,
            began: began.context("it never began")?,
            took,
        })
    }

    /// Several tries. What went wrong is said, and counts.
    fn tries(&mut self, count: usize, name: &str) -> Vec<Result<Try>> {
        let mut all = Vec::new();
        for at in 1..=count {
            let done = self.once();
            match &done {
                Ok(it) => println!(
                    "  {name} {at}: from {:.2} back, {:+.0} ms at the end, stands at {:+.0} ms, \
                     begins after {:.0} ms, {:.2} s in all",
                    it.before,
                    it.over * 1000.,
                    (it.after - it.before) * 1000.,
                    it.began * 1000.,
                    it.took
                ),
                Err(error) => {
                    let first = format!("{error:#}");
                    println!(
                        "  {name} {at}: MISSED, {}",
                        first.lines().next().unwrap_or("")
                    );
                    // The next one begins from a clear state.
                    self.quiet(2000);
                    if self.state().is_ok_and(|it| !it.paused && !it.ad) {
                        let _ = self.say("toggle");
                    }
                }
            }
            all.push(done);
            self.quiet(400);
        }
        all
    }
}

fn worst(all: &[Result<Try>]) -> f64 {
    let over = all.iter().flatten().map(|it| it.over.abs() * 1000.);
    over.fold(0., f64::max)
}

pub fn run(port: u16) -> Result<()> {
    match std::env::var("DASH_AGAIN_FROM") {
        Ok(number) if !number.is_empty() => youtube(port, &number),
        _ => local(port),
    }
}

fn stage(port: u16, page: &str) -> Result<Stage> {
    let home = Profile::new()?;
    let mut test = Test::start(port, &home.0, &["plain"])?;
    test.run(&["companion off", "resize 1280 800"])?;
    test.tell(&format!("open {page}"))?;
    test.log.quiet(&test.dash, 2500);
    let hand = Hand::new(test.dash.running.id())?;
    Ok(Stage {
        _home: home,
        test,
        hand,
        key: None,
        tab: 2,
    })
}

fn in_front(it: &mut Stage) -> Result<()> {
    if std::env::var_os("DASH_TEST_REAL_MOUSE").is_some() {
        crate::hand::nobody_is_here()?;
        it.key = Some(KeyInFront::new()?);
        println!("another window is in front, and the key is a real one");
    }
    Ok(())
}

fn local(port: u16) -> Result<()> {
    let folder = Profile::new()?;
    std::fs::create_dir_all(&folder.0)?;
    let make = |name: &str, seconds| -> Result<Vec<u8>> {
        let path = folder.0.join(name);
        film::make(&path, film::What::Both, false, seconds, 180)?;
        Ok(std::fs::read(path)?)
    };
    let site = serve(make("long.mp4", LONG)?, make("short.mp4", 30)?)?;
    let page = format!("http://127.0.0.1:{site}/watch");
    let count = std::env::var("DASH_AGAIN_TRIES")
        .ok()
        .and_then(|it| it.parse().ok())
        .unwrap_or(10);
    let mut stage = stage(port, &page)?;
    let it = &mut stage;
    let mut checks = Checks::new();
    let yes = |it: bool| it.to_string();

    checks.push(("before anything is chosen", it.say("show")?, "Some(Gone)"));
    checks.push(("nothing has begun", it.say("arm")?, "Some(None)"));
    it.press("Begin")?;
    checks.push(("the film is chosen", it.say("arm")?, "None"));
    in_front(it)?;
    it.say("toggle")?;
    it.quiet(300);
    checks.push(("paused", yes(it.state()?.paused), "true"));
    it.say("toggle")?;
    it.quiet(300);
    checks.push(("and playing", yes(it.state()?.paused), "false"));
    if it.key.is_some() {
        it.say("toggle")?;
        // The page cannot be pressed without going to it, so the place is where it is by now.
        it.quiet(300);
        it.say("toggle")?;
        it.quiet(11_000);
        it.say("toggle")?;
        it.quiet(300);
    } else {
        it.press("Go there")?;
    }
    let all = it.tries(count, "local");
    let good = all.iter().flatten().count();
    checks.push(("all tries", yes(good == count), "true"));
    println!(
        "  {good} of {count}, at most {:.0} ms behind the place",
        worst(&all)
    );
    checks.push(("within 250 ms", yes(worst(&all) <= 250.), "true"));
    if it.key.is_some() {
        return print(checks);
    }
    let there = it.state()?.at;
    checks.push((
        "it does not wander",
        yes((there - PLACE).abs() < 3.),
        "true",
    ));

    // While it plays: ten seconds back, and on.
    for (rate, name) in [(1., "Once"), (0.5, "Half"), (2., "Double")] {
        it.press("Go there")?;
        it.press(name)?;
        it.press("Play it")?;
        let before = it.state()?;
        it.say("show")?;
        it.quiet(700);
        let after = it.state()?;
        let time = (number(&after.raw, "now") - number(&before.raw, "now")) / 1000. * rate;
        let back = before.at + time - after.at;
        println!("  playing at {rate}: {back:.2} s back");
        checks.push((
            "ten seconds back while playing",
            yes((back - 10.).abs() < 1.),
            "true",
        ));
        it.quiet(11_000 / rate.max(1.) as u64);
        checks.push(("and it goes on", yes(it.state()?.paused), "false"));
    }
    it.press("Once")?;

    it.press("Near the start")?;
    let near = it.once()?;
    checks.push((
        "near the start",
        yes((near.after - 4.).abs() < 0.25),
        "true",
    ));
    it.press("To zero")?;
    checks.push(("at the start", it.say("show")?, "Some(Start)"));

    // Once more in the middle, and whatever the user does ends it.
    it.press("Go there")?;
    it.say("show")?;
    it.quiet(5000);
    it.say("show")?;
    it.quiet(7000);
    checks.push((
        "pressed again, it begins again",
        yes(it.state()?.paused),
        "false",
    ));
    let told = format!("again {} Shown", it.tab);
    it.test.log.wait_long(&it.test.dash, &told, 20)?;
    let end = it.state()?;
    checks.push((
        "and ends at the same place",
        yes((end.at - PLACE).abs() < 0.3),
        "true",
    ));
    for (what, wanted) in [("Seek", "false"), ("Pause it", "true")] {
        it.press("Go there")?;
        it.say("show")?;
        it.quiet(3000);
        it.press(what)?;
        it.quiet(9500);
        let after = it.state()?;
        checks.push(("the user's own hand counts", yes(after.paused), wanted));
        let shown = it
            .test
            .log
            .0
            .iter()
            .rev()
            .take(4)
            .any(|it| it.contains("Shown"));
        checks.push(("and nothing stops it later", yes(shown), "false"));
    }

    // An ad is left alone, and afterwards it is the same film again.
    it.press("Go there")?;
    it.press("Ad comes")?;
    let before = it.state()?.at;
    checks.push(("during an ad", it.say("show")?, "Some(Ad)"));
    checks.push(("nor paused", it.say("toggle")?, "Some(Ad)"));
    it.quiet(1000);
    let after = it.state()?;
    checks.push((
        "the ad goes on",
        yes(after.at > before && !after.paused),
        "true",
    ));
    it.press("Ad goes")?;
    it.press("Pause it")?;
    checks.push(("the film after the ad", yes(it.once().is_ok()), "true"));

    it.press("Next film")?;
    checks.push((
        "another film in the same element",
        it.say("show")?,
        "Some(Gone)",
    ));
    checks.push(("and it stays so", it.say("toggle")?, "Some(Gone)"));
    checks.push(("until it is chosen", it.say("arm")?, "None"));
    it.press("Other element")?;
    checks.push(("another element", it.say("show")?, "Some(Gone)"));
    it.press("Begin")?;
    it.press("A second one")?;
    checks.push(("two of them", it.say("arm")?, "Some(Several)"));

    // Nobody has pressed anything in this page, so it may not make a sound.
    it.test.tell(&format!("open {page}?untouched"))?;
    it.quiet(3000);
    it.tab = 3;
    checks.push(("an untouched page", it.say("arm")?, "None"));
    let before = it.state()?.at;
    it.say("show")?;
    let told = format!("again {} ", it.tab);
    let line = it.test.log.wait_long(&it.test.dash, &told, 5)?;
    println!("  untouched: {line}");
    it.quiet(1000);
    let after = it.state()?;
    let stands = after.paused && (after.at - before).abs() < 0.1;
    let denied = line.contains("Denied");
    checks.push((
        "refused, it stands where it was",
        yes(!denied || stands),
        "true",
    ));
    println!("  the engine refused it: {denied}");

    checks.push(("stopped", it.say("stop")?, "None"));
    checks.push(("nothing more", it.say("show")?, "Some(Gone)"));
    print(checks)
}

fn number(raw: &Value, name: &str) -> f64 {
    raw[name].as_f64().unwrap_or(0.)
}

/// An ordinary film on YouTube, signed out.
fn youtube(port: u16, film: &str) -> Result<()> {
    let count = std::env::var("DASH_AGAIN_TRIES")
        .ok()
        .and_then(|it| it.parse().ok())
        .unwrap_or(20);
    ensure!(
        film.chars()
            .all(|it| it.is_ascii_alphanumeric() || it == '-' || it == '_'),
        "not the number of a film"
    );
    let page = format!("https://www.youtube.com/watch?v={film}&t=530s");
    let mut stage = stage(port, &page)?;
    let it = &mut stage;
    it.quiet(6000);
    let album = std::env::var_os("DASH_TEST_PICTURES");
    let look = |it: &Stage, name: &str| -> Result<()> {
        if let Some(folder) = &album {
            let (wide, dots) = it.hand.whole_picture()?;
            let file = std::path::Path::new(folder).join(format!("{name}.bmp"));
            crate::pictures::save(&file, wide, &dots)?;
        }
        Ok(())
    };
    look(it, "youtube-begin")?;
    println!("  first: {}", it.state()?.raw);
    let (mut ads, mut pressed) = (0, 0);
    // Ads run to their end, and nothing touches them.
    let end = Instant::now() + Duration::from_secs(200);
    loop {
        let now = it.state()?;
        if !now.ad && !now.paused && now.at > 1. {
            break;
        }
        ensure!(Instant::now() < end, "no film plays: {}", now.raw);
        if now.ad {
            if ads == 0 {
                println!("  an ad: arm says {}", it.say("arm")?);
            }
            ads += 1;
        } else if now.paused && pressed < 4 {
            // As a user would: a press on the player.
            let (x, y) = it.hand.on_screen(500, 330)?;
            it.hand.press_at(x, y, crate::hand::Button::Left)?;
            pressed += 1;
        }
        it.quiet(2000);
    }
    println!("  the film plays, {ads} looks at ads, {pressed} presses");
    let armed = it.say("arm")?;
    look(it, "youtube-armed")?;
    ensure!(
        armed == "None",
        "it cannot be chosen: {armed}, {}",
        it.state()?.raw
    );
    in_front(it)?;
    it.quiet(12_000);
    let mut all = Vec::new();
    let mut again = 0;
    while all.len() < count {
        let now = it.state()?;
        if now.ad {
            // Never touched. What dash says about it is told, and then it waits.
            println!("  an ad in between: show says {}", it.say("show")?);
            it.quiet(5000);
            again += 1;
            ensure!(again < 60, "too many ads");
            continue;
        }
        if !now.paused {
            it.say("toggle")?;
            it.quiet(500);
        }
        all.extend(it.tries(1, &format!("{} of {count},", all.len() + 1)));
        if all.len() % 5 == 0 {
            // While it plays: back, and on.
            it.say("toggle")?;
            it.quiet(2500);
            let before = it.state()?;
            let said = it.say("show")?;
            it.quiet(2500);
            let after = it.state()?;
            let time = (number(&after.raw, "now") - number(&before.raw, "now")) / 1000.;
            println!(
                "  while playing: {said}, {:.2} s back after {time:.1} s, plays on: {}",
                before.at + time - after.at,
                !after.paused
            );
        }
        // On to a new place.
        it.say("toggle")?;
        it.quiet(3000);
    }
    look(it, "youtube-end")?;
    let good = all.iter().flatten().count();
    let mut over: Vec<_> = all.iter().flatten().map(|it| it.over * 1000.).collect();
    over.sort_by(f64::total_cmp);
    println!(
        "YouTube, signed out: {good} of {count}. Behind the place: middle {:.0} ms, worst {:.0} ms",
        over.get(over.len() / 2).copied().unwrap_or(f64::NAN),
        worst(&all)
    );
    it.say("stop")?;
    print(vec![(
        "all tries",
        good.to_string(),
        count.to_string().leak(),
    )])
}

/// The finished thing: its panel, the two keys, and everything that ends it.
pub fn steer(port: u16) -> Result<()> {
    let folder = Profile::new()?;
    std::fs::create_dir_all(&folder.0)?;
    let path = folder.0.join("long.mp4");
    film::make(&path, film::What::Both, false, LONG, 180)?;
    let site = serve(std::fs::read(&path)?, Vec::new())?;
    let page = format!("http://127.0.0.1:{site}/watch");
    let real = std::env::var_os("DASH_TEST_REAL_MOUSE").is_some();
    let home = Profile::new()?;
    let test = Test::start_with(
        port,
        &home.0,
        &["--suspend-after", "2", "--unload-after", "4"],
    )?;
    let hand = Hand::new(test.dash.running.id())?;
    let mut it = Stage {
        _home: home,
        test,
        hand,
        key: None,
        tab: 2,
    };
    it.test.run(&["companion off", "resize 1280 800"])?;
    it.test.tell(&format!("open {page}"))?;
    it.quiet(2500);
    let mut checks = Checks::new();
    let yes = |it: bool| it.to_string();

    // Nothing has begun yet, and the panel says what to do.
    it.panel()?;
    it.look("panel")?;
    it.hand.press("Start")?;
    it.quiet(1200);
    checks.push(("not without a video", it.steering()?.0, "Off"));
    let says = it.hand.look("Play the video first, then press Start.")?;
    checks.push(("it says why", yes(says.is_some()), "true"));
    it.look("panel-why")?;
    it.test.run(&["focus-page"])?;
    it.quiet(400);
    it.press("Begin")?;

    // Another program has a key. Then dash has none of them.
    {
        let _theirs = crate::hand::hold(&[0x2D])?;
        it.panel()?;
        it.hand.press("Start")?;
        it.quiet(1200);
        let state = it.steering()?;
        checks.push(("a key that is taken", state.0, "Off"));
        let told = state.2.contains("Another program already uses Insert");
        checks.push(("it says which", yes(told), "true"));
        checks.push((
            "the other is free",
            yes(crate::hand::hold(&[0x13]).is_ok()),
            "true",
        ));
        crate::hand::let_go();
    }
    crate::hand::let_go();

    // On, from the panel that is still open.
    it.hand.press("Start")?;
    it.quiet(1500);
    let (state, turn, _) = it.steering()?;
    checks.push(("on", state, "On(TabId(2))"));
    checks.push((
        "dash has them",
        yes(crate::hand::hold(&[0x13]).is_err()),
        "true",
    ));
    checks.push((
        "both of them",
        yes(crate::hand::hold(&[0x2D]).is_err()),
        "true",
    ));
    it.look("on")?;
    it.quiet(3500);
    if real {
        crate::hand::nobody_is_here()?;
        it.key = Some(KeyInFront::without_key()?);
    }
    let key = |it: &mut Stage, turn: usize, which: usize| -> Result<()> {
        match &it.key {
            Some(front) => front.type_key([0x13, 0x2D][which]),
            None => it.hand.video_key(turn, which),
        }
    };
    if !it.state()?.paused {
        key(&mut it, turn, 1)?;
        it.quiet(500);
    }
    let before = it.state()?;
    checks.push(("the second key pauses", yes(before.paused), "true"));
    for _ in 0..3 {
        let told = format!("again {} Shown", it.tab);
        key(&mut it, turn, 0)?;
        it.quiet(2000);
        checks.push(("the first shows it again", yes(it.state()?.paused), "false"));
        it.test.log.wait_long(&it.test.dash, &told, 25)?;
        it.quiet(300);
        let after = it.state()?;
        let good = after.paused && (after.at - before.at).abs() < 0.25;
        checks.push(("and stops where it was", yes(good), "true"));
    }
    if let Some(front) = &it.key {
        front.nothing_changed()?;
        checks.push(("the other window got no key", front.got().to_string(), "0"));
    }

    // Its tab is in the background, and past the minute that any tab gets after its last sound.
    it.test.run(&["select 1"])?;
    std::thread::sleep(Duration::from_secs(70));
    it.quiet(1000);
    checks.push(("it stays awake", it.test.log.depth(2), "awake"));
    let before = it.state()?;
    let start = Instant::now();
    key(&mut it, turn, 0)?;
    let told = format!("again {} Shown", it.tab);
    let line = it.test.log.wait_long(&it.test.dash, &told, 25)?;
    println!(
        "  in the background: {line}, {:.2} s",
        start.elapsed().as_secs_f64()
    );
    it.quiet(300);
    let after = it.state()?;
    let good = after.paused && (after.at - before.at).abs() < 0.35;
    checks.push(("also in the background", yes(good), "true"));
    it.test.run(&["tasks"])?;
    it.quiet(1500);
    it.look("task-manager")?;
    let line = it.hand.look("list:")?.is_some();
    println!("  the task manager has lines: {line}");
    it.hand.press("Stop: film")?;
    it.quiet(600);
    checks.push(("stopped in the task manager", it.steering()?.0, "Off"));
    if let Some(front) = it.key.take() {
        // They are the other window's again.
        front.type_key(0x13)?;
        front.type_key(0x2D)?;
        it.quiet(400);
        checks.push((
            "the other window gets both again",
            front.got().to_string(),
            "2",
        ));
    }
    checks.push((
        "the keys are free",
        yes(crate::hand::hold(&[0x13, 0x2D]).is_ok()),
        "true",
    ));
    crate::hand::let_go();
    it.test.log.wait_long(&it.test.dash, "slept 2", 90)?;
    println!("  and then it sleeps");
    it.hand.video_key(turn, 1)?;
    it.quiet(500);
    checks.push(("an old press does nothing", it.steering()?.0, "Off"));

    // Whatever else ends it.
    for (what, end) in [
        ("another page", "go HERE/plain"),
        ("sleeping", "sleep 2"),
        ("closing", "close 2"),
    ] {
        it.test.run(&["select 2"])?;
        it.quiet(1500);
        it.test.tell(&format!("go {page}"))?;
        it.quiet(2500);
        it.press("Begin")?;
        it.panel()?;
        it.hand.press("Start")?;
        it.quiet(1200);
        checks.push(("on again", it.steering()?.0, "On(TabId(2))"));
        it.test.run(&[end])?;
        it.quiet(2500);
        println!("  {what}: {}", it.steering()?.2);
        checks.push(("the page ends it", it.steering()?.0, "Off"));
        let free = crate::hand::hold(&[0x13, 0x2D]).is_ok();
        crate::hand::let_go();
        checks.push(("and the keys are free", yes(free), "true"));
    }

    // Other keys, by the menu.
    it.test.tell(&format!("open {page}"))?;
    it.quiet(2500);
    it.panel()?;
    it.hand.press("Play or pause")?;
    it.quiet(500);
    it.look("keys")?;
    it.hand.press("A key of the number pad")?;
    it.quiet(500);
    it.look("number-pad")?;
    it.hand.press("Num 5")?;
    it.quiet(500);
    let keys = it.steering()?.2;
    checks.push((
        "another key",
        yes(keys.starts_with("Pause | Num 5 |")),
        "true",
    ));
    it.hand.press("Play or pause")?;
    it.quiet(500);
    it.hand.press("Pause")?;
    it.quiet(500);
    let keys = it.steering()?.2;
    checks.push((
        "the same key twice",
        yes(keys.starts_with("Num 5 | Pause |")),
        "true",
    ));
    it.test.run(&["focus-page"])?;
    it.test.tell("private-window")?;
    it.test.wait("private window")?;
    it.test.tell(&format!("private open {page}"))?;
    it.quiet(3000);
    it.test.tell("private menu")?;
    it.quiet(800);
    it.hand.press("Page tools")?;
    it.quiet(600);
    let menu = it.hand.look("Find in page")?.is_some();
    let offered = it.hand.look("Video shortcuts")?.is_some();
    checks.push(("the menu of a private window", yes(menu), "true"));
    checks.push(("does not offer it", yes(offered), "false"));
    print(checks)
}

impl Stage {
    fn panel(&mut self) -> Result<()> {
        for name in ["button:Menu", "Page tools", "Video shortcuts"] {
            self.hand.press(name)?;
            self.quiet(600);
        }
        Ok(())
    }

    /// The state, its turn, and the rest.
    fn steering(&mut self) -> Result<(String, usize, String)> {
        self.test.tell("steering")?;
        let line = self.test.wait("steering ")?;
        let line = line.strip_prefix("steering ").unwrap_or(&line).to_owned();
        let mut parts = line.splitn(3, " | ");
        let mut part = || parts.next().unwrap_or_default().to_owned();
        let state = part();
        Ok((state, part().parse().unwrap_or(0), part()))
    }

    fn look(&self, name: &str) -> Result<()> {
        if let Some(folder) = std::env::var_os("DASH_TEST_PICTURES") {
            let (wide, dots) = self.hand.whole_picture()?;
            let file = std::path::Path::new(&folder).join(format!("steer-{name}.bmp"));
            crate::pictures::save(&file, wide, &dots)?;
        }
        Ok(())
    }
}
