//! Repeats each feature hundreds of times, alone in a dash of its own, and looks at what is
//! still growing at the end.

use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};

use crate::{
    Profile,
    choices::Test,
    door,
    hand::{Button, Hand},
    processes::{self, Group, Held},
    soak::slope,
};

/// What to do once. Every line is a command, or one of these:
/// `wait PREFIX` for what dash says, `rest MS`, `close-this` for the tab in front, and
/// `close-other` for the newest one. `left DOWN` and `right DOWN` press in the page in front, that
/// far below its top, `row NAME` in its menu, and `button NAME` in dash. `name NAME` presses
/// anything with that name, `menu-of NAME` with the right button, and `ctrl LETTER` is a key for the
/// one that has the keyboard. `sees PART` fails when dash does not describe itself so. `save FILE` and
/// `cancel-save` answer Windows. `start-again ADDRESS` starts dash a second time, and `restarted`
/// waits for the one that comes after a restart. `#` is the number of the round.
struct Feature {
    name: &'static str,
    before: &'static [&'static str],
    once: &'static [&'static str],
    more: &'static [&'static str],
    /// Each round takes many seconds, so no more of them than this.
    most: usize,
}

const fn feature(name: &'static str, once: &'static [&'static str]) -> Feature {
    Feature {
        name,
        before: &[],
        once,
        more: &[],
        most: usize::MAX,
    }
}

/// What changed last comes first.
const FEATURES: &[Feature] = &[
    feature(
        "what is new",
        &[
            "button Menu",
            "rest 60",
            "name row:What's new",
            "rest 200",
            "keys escape",
            "rest 60",
        ],
    ),
    feature(
        "find a tab",
        &[
            "keys ctrl-shift-a",
            "rest 120",
            "sees focus tab search",
            "keys s",
            "rest 60",
            "keys escape",
            "rest 60",
        ],
    ),
    Feature {
        before: &[
            "go HERE/story",
            "wait loaded",
            "rest 300",
            "focus-page",
            "rest 300",
        ],
        ..feature(
            "the selected words",
            &[
                "ctrl F",
                "rest 200",
                "sees focus find",
                "keys escape",
                "rest 150",
            ],
        )
    },
    Feature {
        before: &["go HERE/steps", "wait loaded", "companion cat", "rest 1200"],
        ..feature(
            "the paper of the companion",
            &[
                "name Four",
                "rest 100",
                "menu-of Open the case",
                "rest 700",
                "row Give to Bo",
                "rest 250",
                "sees guide 1 of 4",
                "name Done",
                "rest 120",
                "name Clear these steps",
                "rest 120",
                "sees guide none",
            ],
        )
    },
    Feature {
        before: &["companion off", "go HERE/foreign-video", "wait film there"],
        ..feature(
            "video shortcuts",
            &[
                "again arm 1",
                "wait again 1 Arm None",
                "again show 1",
                "wait again 1 Again ",
                "again stop 1",
                "wait again 1 Stop",
            ],
        )
    },
    feature(
        "menus",
        &["menu", "keys escape", "tab-menu 1", "keys escape"],
    ),
    feature(
        "a pop-up of a page",
        &[
            "open HERE/opener",
            "wait loaded",
            "rest 100",
            "type a",
            "wait loaded",
            "close-this",
            "close-this",
        ],
    ),
    feature(
        "a private window",
        &[
            "private-window",
            "wait private window",
            "rest 250",
            "private quit",
            "rest 1500",
        ],
    ),
    Feature {
        before: &["companion off", "go HERE/saving", "wait loaded"],
        ..feature(
            "saving files",
            &[
                "right 32",
                "rest 900",
                "row Save link as",
                "rest 900",
                "save OUT/#.pdf",
                "rest 1800",
                "right 400",
                "rest 900",
                "row Save as",
                "rest 900",
                "cancel-save",
                "rest 300",
            ],
        )
    },
    Feature {
        before: &["companion off", "go HERE/programs", "wait loaded"],
        ..feature(
            "a link to another program",
            // It never says yes, so no program starts.
            &["left 32", "rest 900", "button Dismiss", "rest 200"],
        )
    },
    feature(
        "a second start",
        &["start-again HERE/article?#", "wait loaded", "close-this"],
    ),
    feature(
        "closing with a question open",
        &[
            "open HERE/guarded",
            "wait loaded",
            "rest 150",
            "type a",
            "rest 150",
            "close-this",
            "wait asks",
            "rest 100",
            "leave off",
            "wait stays",
            "close-this",
            "wait asks",
            "rest 100",
            "leave on",
            "wait closes",
            "rest 60",
        ],
    ),
    Feature {
        before: &["start-new-tab on"],
        most: 100,
        ..feature(
            "the graphics switch",
            &[
                "graphics-card off",
                "restart",
                "restarted",
                "graphics-card on",
                "restart",
                "restarted",
            ],
        )
    },
    feature(
        "a tab",
        &["open HERE/article?#", "wait loaded", "close-this"],
    ),
    feature(
        "dash's own pages",
        &[
            "settings",
            "close-this",
            "history",
            "close-this",
            "bookmarks",
            "close-this",
            "downloads",
            "close-this",
            "permissions",
            "close-this",
        ],
    ),
    feature(
        "sections of the settings",
        &[
            "settings",
            "section 1",
            "section 2",
            "section 3",
            "section 4",
            "section 5",
            "section 6",
            "close-this",
        ],
    ),
    Feature {
        more: &["--suspend-after", "1", "--unload-after", "600"],
        ..feature(
            "sleeping and waking",
            &[
                "open HERE/article",
                "wait loaded",
                "select 1",
                "wait slept",
                "close-other",
            ],
        )
    },
    Feature {
        before: &["open HERE/article", "wait loaded", "select 1"],
        more: &["--suspend-after", "1", "--unload-after", "1"],
        ..feature(
            "unloading and loading",
            &[
                "wait slept 2 unloaded",
                "select 2",
                "wait loaded 2",
                "select 1",
            ],
        )
    },
    feature(
        "going to another page and back",
        // A page that comes back from memory is not always loaded.
        &[
            "go HERE/plain?#",
            "wait loaded",
            "back",
            "wait arrived",
            "rest 60",
        ],
    ),
    feature(
        "the address bar",
        &["address site # number", "rest 60", "keys escape"],
    ),
    feature(
        "a bookmark",
        &[
            "bookmark",
            "rest 40",
            "keys escape",
            "bookmark",
            "rest 40",
            "keys escape",
        ],
    ),
    feature(
        "light and dark",
        &["theme dark", "rest 60", "theme light", "rest 60"],
    ),
    feature(
        "six colors",
        &[
            "look dusk",
            "rest 40",
            "look glass",
            "rest 40",
            "look monsoon",
            "rest 40",
            "look arcade",
            "rest 40",
            "look ink",
            "rest 40",
            "look dash",
            "rest 40",
        ],
    ),
    feature(
        "tabs above and beside",
        &["layout", "rest 80", "layout", "rest 80"],
    ),
    feature(
        "the size of the window",
        &["resize 620 700", "rest 80", "resize 980 800", "rest 80"],
    ),
    feature(
        "full screen of a page",
        &["maximize", "rest 120", "maximize", "rest 120"],
    ),
    feature(
        "companions",
        &[
            "companion on",
            "rest 120",
            "stroll",
            "rest 80",
            "companion off",
            "rest 40",
        ],
    ),
    Feature {
        before: &["open HERE/video", "wait loaded"],
        ..feature("the glow", &["glow on", "rest 200", "glow off", "rest 60"])
    },
    feature(
        "a download",
        &[
            "go HERE/file/a#.bin",
            "wait download",
            "wait download",
            "rest 60",
        ],
    ),
    Feature {
        before: &["go HERE/article", "wait loaded"],
        ..feature("why a site does not load", &["why", "wait path"])
    },
    Feature {
        before: &["go HERE/story", "wait loaded"],
        ..feature(
            "a page as clean text",
            &["save-markdown OUT/#.md", "wait markdown"],
        )
    },
    Feature {
        before: &["go HERE/links", "wait loaded"],
        ..feature("links of a page", &["links", "wait links", "close-this"])
    },
    Feature {
        // A video with an address of its own. The one of "the glow" has none to save it from.
        before: &["go HERE/foreign-video", "wait film there"],
        ..feature(
            "looking for a video",
            &["film", "wait film offers", "keys escape"],
        )
    },
    Feature {
        before: &["vault use on", "wait vault used"],
        ..feature(
            "the vault",
            &[
                "vault bring OUT/export.csv",
                "wait vault brought",
                "vault delete",
                "wait vault",
                "vault use on",
                "wait vault used",
            ],
        )
    },
    feature(
        "questions of sites",
        &[
            "open HERE/ask?location",
            "wait loaded",
            "rest 400",
            "press a",
            "wait asks",
            // "Block" would be kept, and nothing would ask in the next round.
            "devices later",
            "rest 40",
            "close-this",
        ],
    ),
    feature(
        "bookmarks to a file and back",
        &[
            "export OUT/bookmarks.html",
            "rest 80",
            // Not the file from before: that would double the bookmarks each time.
            "import OUT/one.html",
            "rest 80",
        ],
    ),
    feature(
        "a page that is not there",
        &["open HERE/broken", "rest 250", "close-this"],
    ),
    feature(
        "a page engine that crashes",
        &[
            "open HERE/article?#",
            "wait loaded",
            "test-fail page",
            "rest 500",
            "close-this",
        ],
    ),
    feature("nothing at all", &["rest 200"]),
];

struct Sample {
    round: f64,
    own: Held,
    engine: Held,
}

struct Kind {
    name: &'static str,
    of: fn(&Held) -> f64,
    /// Less growth than this over the second half is noise.
    noise: [f64; 2],
}

/// For dash itself, and for everything that it started. The engine takes and gives memory in
/// large steps.
const KINDS: [Kind; 7] = [
    Kind {
        name: "RAM, MB",
        of: |it| it.ram as f64 / 1e6,
        noise: [2., 25.],
    },
    Kind {
        name: "reserved, MB",
        of: |it| it.committed as f64 / 1e6,
        noise: [2., 25.],
    },
    Kind {
        name: "handles",
        of: |it| it.handles as f64,
        noise: [10., 60.],
    },
    Kind {
        name: "GDI",
        of: |it| it.gdi as f64,
        noise: [3., 6.],
    },
    Kind {
        name: "USER",
        of: |it| it.user as f64,
        noise: [3., 6.],
    },
    Kind {
        name: "threads",
        of: |it| it.threads as f64,
        noise: [3., 12.],
    },
    Kind {
        name: "processes",
        of: |it| it.processes as f64,
        noise: [0.5, 1.5],
    },
];

/// No round may wait longer.
const ROUND: Duration = Duration::from_secs(120);

/// Windows shows its dialog when it is ready, and on a busy PC that takes a while.
fn in_time(mut answer: impl FnMut() -> Result<bool>) -> Result<()> {
    let start = Instant::now();
    while !answer()? {
        let waited = start.elapsed();
        ensure!(
            waited < Duration::from_secs(20),
            "nothing asked where to save"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Presses in dash as a user does. Only for the steps that need it, because it also reads dash as a
/// screen reader does.
fn by_hand(test: &mut Test, hand: &mut Option<Hand>, step: &str, home: &str) -> Result<bool> {
    let (verb, rest) = step.split_once(' ').unwrap_or((step, ""));
    if verb == "restarted" {
        let line = test.wait("again ")?;
        test.wait("window")?;
        test.log.quiet(&test.dash, 1500);
        // The hand of the last one would press nothing.
        test.dash.hand = None;
        *hand = Some(Hand::new(
            line.rsplit(' ').next().unwrap_or_default().parse()?,
        )?);
        return Ok(true);
    }
    if verb == "sees" {
        // On a busy PC it may take a moment. What never comes is a fault, and what comes late is said.
        let begin = std::time::Instant::now();
        while test.is(rest)? != rest {
            let waited = begin.elapsed();
            ensure!(waited.as_secs() < 3, "it is not \"{rest}\" after 3 s");
            test.log.quiet(&test.dash, 20);
        }
        let waited = begin.elapsed().as_millis();
        if waited > 60 {
            println!("    \"{rest}\" came {waited} ms late");
        }
        return Ok(true);
    }
    if verb == "start-again" {
        let address = rest.replace("HERE", &format!("http://127.0.0.1:{}", test.port()));
        let seen = door::start(&Path::new(home).join("data"), &[&address], door::LIMIT)?;
        ensure!(seen == "done", "the second start: {seen}");
        return Ok(true);
    }
    const VERBS: [&str; 9] = [
        "left",
        "right",
        "row",
        "button",
        "name",
        "menu-of",
        "ctrl",
        "save",
        "cancel-save",
    ];
    if !VERBS.contains(&verb) {
        return Ok(false);
    }
    if hand.is_none() {
        *hand = Some(Hand::new(test.dash.running.id())?);
    }
    let hand = hand.as_mut().context("no hand")?;
    match verb {
        "left" | "right" => {
            let mut all = hand.things()?.into_iter();
            let page = all.find(|it| it.name.ends_with(" - Web content"));
            let [left, top, ..] = page.context("there is no page")?.place;
            let button = if verb == "left" {
                Button::Left
            } else {
                Button::Right
            };
            hand.press_at(left + 45, top + rest.parse::<i32>()?, button)?;
        }
        "row" => hand.press_page_row(rest)?,
        "button" => drop(hand.press(&format!("button:{rest}"))?),
        "name" => drop(hand.press(rest)?),
        "menu-of" => drop(hand.press_with(rest, Button::Right)?),
        "ctrl" => hand.ctrl_key(u16::from(*rest.as_bytes().first().context("no letter")?))?,
        "save" => {
            let place = rest.replace('/', "\\");
            in_time(|| hand.save_as(Path::new(&place)))?;
        }
        _ => in_time(|| hand.cancel_dialog())?,
    }
    Ok(true)
}

fn once(
    test: &mut Test,
    hand: &mut Option<Hand>,
    steps: &[&str],
    round: usize,
    home: &str,
) -> Result<()> {
    for (at, step) in steps.iter().enumerate() {
        let step = step.replace('#', &round.to_string()).replace("OUT", home);
        // Otherwise the pause would swallow the line that the next step waits for.
        let waits = |it: &&&str| it.starts_with("wait ") || **it == "restarted";
        let next_waits = steps.get(at + 1).as_ref().is_some_and(waits);
        if by_hand(test, hand, &step, home)? {
            continue;
        }
        if let Some(prefix) = step.strip_prefix("wait ") {
            test.wait(prefix)?;
        } else if let Some(time) = step.strip_prefix("rest ") {
            test.log.quiet(&test.dash, time.parse()?);
        } else if step == "close-this" || step == "close-other" {
            let line = test.is("tab ")?;
            let front = line.split(' ').nth(1).context("no tab")?.to_owned();
            if step == "close-other" {
                test.tell(&format!("select {}", round + 2))?;
                test.log.quiet(&test.dash, 60);
                test.tell(&format!("close {}", round + 2))?;
            } else {
                test.tell(&format!("close {front}"))?;
            }
            if !next_waits {
                test.log.quiet(&test.dash, 40);
            }
        } else {
            test.tell(&step)?;
            if !next_waits {
                test.log.quiet(&test.dash, 25);
            }
        }
    }
    Ok(())
}

/// Whether something still climbs in the last half, and how it looks.
fn climbing(samples: &[Sample]) -> Vec<String> {
    let half = &samples[samples.len() / 2..];
    let rounds = half[half.len() - 1].round - half[0].round;
    let mut found = Vec::new();
    for kind in &KINDS {
        for (whose, noise) in ["dash", "engine"].into_iter().zip(kind.noise) {
            let of = |it: &Sample| match whose {
                "dash" => (kind.of)(&it.own),
                _ => (kind.of)(&it.engine),
            };
            let points: Vec<_> = half.iter().map(|it| (it.round, of(it))).collect();
            let grown = slope(&points) * rounds;
            // A single step up is not a climb: each third must be higher than the one before.
            let third = points.len() / 3;
            let mean = |at: usize| {
                let part = &points[at * third..(at + 1) * third];
                part.iter().map(|it| it.1).sum::<f64>() / third as f64
            };
            if grown > noise && mean(0) < mean(1) && mean(1) < mean(2) {
                found.push(format!("{whose} {} {grown:+.1}", kind.name));
            }
        }
    }
    found
}

fn repeat(port: u16, feature: &Feature, runs: usize) -> Result<Vec<String>> {
    let home = Profile::new()?;
    let out = home.0.to_string_lossy().into_owned();
    fs::write(
        home.0.join("export.csv"),
        "url,username,password\r\nhttps://one.example/,me,made-up\r\n\
         https://two.example/,me,made-up\r\n",
    )?;
    fs::write(
        home.0.join("one.html"),
        "<!DOCTYPE NETSCAPE-Bookmark-file-1><DL><p>\
         <DT><A HREF=\"https://one.example/\">One</A></DL><p>",
    )?;
    let first = format!("http://127.0.0.1:{port}/article?first");
    let mut args = vec!["--tab", &first];
    args.extend(feature.more);
    let mut test = Test::start_with(port, &home.0, &args)?;
    test.log.quiet(&test.dash, 1500);
    // Whatever goes wrong: nothing that comes after a restart stays open.
    let group = Group::of(&test.dash.running.child)?;
    let runs = runs.min(feature.most);
    let mut hand = None;
    let mut samples = Vec::new();
    let mut all = || -> Result<()> {
        // Otherwise "loaded" of the first page would count for the next one.
        test.log.0.clear();
        once(&mut test, &mut hand, feature.before, 0, &out)?;
        let every = (runs / 50).max(1);
        for round in 0..runs {
            let start = Instant::now();
            once(&mut test, &mut hand, feature.once, round, &out)
                .with_context(|| format!("round {}", round + 1))?;
            ensure!(
                start.elapsed() < ROUND,
                "round {} took {} s",
                round + 1,
                start.elapsed().as_secs()
            );
            test.log.0.clear();
            if (round + 1) % every == 0 {
                test.log.quiet(&test.dash, 700);
                let root = hand.as_ref().map_or(test.dash.running.id(), Hand::process);
                let (own, engine) = processes::held(root)?;
                samples.push(Sample {
                    round: round as f64,
                    own,
                    engine,
                });
            }
        }
        Ok(())
    };
    if let Err(error) = all() {
        group.stop()?;
        return Err(error);
    }
    let show = |whose: fn(&Sample) -> &Held| {
        let at = |index: usize| whose(&samples[index]);
        let (first, half, last) = (at(0), at(samples.len() / 2), at(samples.len() - 1));
        let one = |kind: &Kind| {
            let [a, b, c] = [first, half, last].map(kind.of);
            format!("{} {a:.0}/{b:.0}/{c:.0}", kind.name)
        };
        KINDS.iter().map(one).collect::<Vec<_>>().join(", ")
    };
    println!("    dash    {}", show(|it| &it.own));
    println!("    engine  {}", show(|it| &it.engine));
    // Whether something that grew comes to rest.
    for (what, of) in [
        (
            "dash handles",
            (|it| it.own.handles as f64) as fn(&Sample) -> f64,
        ),
        ("engine handles", |it| it.engine.handles as f64),
        ("engine threads", |it| it.engine.threads as f64),
    ] {
        let part = |at: usize| {
            let part = &samples[at * samples.len() / 10..(at + 1) * samples.len() / 10];
            format!(
                "{:.0}",
                part.iter().map(of).sum::<f64>() / part.len() as f64
            )
        };
        println!(
            "    {what}, by tenths: {}",
            (0..10).map(part).collect::<Vec<_>>().join(" ")
        );
    }
    println!("    {} at the end", test.is("tab ")?);
    let found = climbing(&samples);
    test.close()?;
    group.stop()?;
    Ok(found)
}

pub fn run(port: u16, runs: usize) -> Result<()> {
    ensure!(runs >= 60, "too few rounds to see anything: --runs 500");
    let only = std::env::var("DASH_LEAKS").unwrap_or_default();
    println!("each {runs} times; at the beginning, the middle and the end\n");
    let mut bad = Vec::new();
    let mut measured = 0;
    // "from a tab" leaves out what stands before it in the list.
    let first = only.strip_prefix("from ");
    let first = first.and_then(|it| FEATURES.iter().position(|one| one.name == it));
    let chosen = |at: usize, name: &str| first.map_or(name.contains(&only), |it| at >= it);
    for (at, feature) in FEATURES.iter().enumerate() {
        if !chosen(at, feature.name) {
            continue;
        }
        measured += 1;
        println!("{}", feature.name);
        if std::env::var_os("DASH_LEAKS_CHECK").is_some() {
            continue;
        }
        let start = Instant::now();
        let found = repeat(port, feature, runs);
        let words = match &found {
            Ok(found) if found.is_empty() => "ok".to_owned(),
            Ok(found) => format!("CLIMBS in the last half: {}", found.join(", ")),
            Err(error) => format!("NOT MEASURED: {error:#}"),
        };
        println!("    {words}  ({} s)", start.elapsed().as_secs());
        if words != "ok" {
            bad.push(feature.name);
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    ensure!(measured > 0, "no step is called \"{only}\"");
    ensure!(bad.is_empty(), "to look at: {}", bad.join("; "));
    println!("\nnothing climbs");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_climb_is_told_from_a_step_and_from_noise() {
        let samples = |of: fn(usize) -> u64| -> Vec<Sample> {
            let one = |at| Sample {
                round: at as f64 * 10.,
                own: Held {
                    handles: of(at),
                    ..Held::default()
                },
                engine: Held::default(),
            };
            (0..50).map(one).collect()
        };
        let found = climbing(&samples(|at| 300 + 2 * at as u64));
        assert_eq!(found, ["dash handles +48.0"]);
        assert!(climbing(&samples(|at| 300 + 20 * at.min(20) as u64)).is_empty());
        assert!(climbing(&samples(|at| 300 + at as u64 % 5)).is_empty());
    }
}
