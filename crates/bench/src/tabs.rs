//! Checks that the selected tab can always be seen, in both layouts, with many tabs.

use std::thread;

use anyhow::{Result, anyhow};

use crate::{
    Dash, Profile,
    keep::Log,
    leave::{Checks, print},
};

const MANY: usize = 25;

pub fn run(port: u16) -> Result<()> {
    let checks = thread::scope(|scope| {
        let parts = [true, false].map(|top| scope.spawn(move || layout(port, top)));
        let mut checks = Checks::new();
        for part in parts {
            checks.extend(part.join().map_err(|_| anyhow!("a test panicked"))??);
        }
        anyhow::Ok(checks)
    })?;
    print(checks)
}

struct Test {
    dash: Dash,
    log: Log,
    port: u16,
}

/// What dash says about its tabs.
struct Seen {
    seen: bool,
    wide: f64,
    scrolled: f64,
    line: String,
}

impl Test {
    fn look(&mut self) -> Result<Seen> {
        self.dash.tell("tabs")?;
        let line = self.log.wait(&self.dash, "tabs")?;
        let words: Vec<&str> = line.split(' ').collect();
        let after = |name: &str| {
            let at = words.iter().position(|&word| word == name)?;
            words.get(at + 1).copied()
        };
        let number = |name| after(name).and_then(|word| word.parse().ok());
        Ok(Seen {
            seen: after("seen") == Some("true"),
            wide: number("wide").unwrap_or_default(),
            scrolled: number("scrolled").unwrap_or_default(),
            line: line.clone(),
        })
    }

    /// Looks after each command, and names those that hid the selected tab.
    fn after(&mut self, commands: &[&str]) -> Result<String> {
        let mut hidden = Vec::new();
        for command in commands {
            let address = format!("http://127.0.0.1:{}/plain", self.port);
            self.dash.tell(&command.replace("PAGE", &address))?;
            // Longer than tabs need to move to their places.
            self.log.quiet(&self.dash, 450);
            let seen = self.look()?;
            if !seen.seen {
                // Whether it was late or stays there.
                self.log.quiet(&self.dash, 1000);
                let later = self.look()?.line;
                hidden.push(format!("{command} ({}, later {later})", seen.line));
            }
        }
        if hidden.is_empty() {
            return Ok(format!("{} times in view", commands.len()));
        }
        Ok(hidden.join("; "))
    }
}

fn layout(port: u16, top: bool) -> Result<Checks> {
    let urls: Vec<String> = (0..MANY)
        .map(|_| format!("http://127.0.0.1:{port}/untouched"))
        .collect();
    let args: Vec<&str> = urls.iter().flat_map(|url| ["--tab", url]).collect();
    let dash = Dash::start(&args)?;
    let mut test = Test {
        dash,
        log: Log::default(),
        port,
    };
    test.log.wait(&test.dash, "ready 1")?;
    test.log.quiet(&test.dash, 1500);
    if top {
        test.dash.tell("layout")?;
        test.log.quiet(&test.dash, 500);
    }
    let mut checks = Checks::new();
    let names = if top {
        [
            "top: switching",
            "top: opening",
            "top: closing",
            "top: resizing",
            "top: sleeping and waking",
            "top: pinning",
            "top: the other layout and back",
            "top: after the wheel",
            "top: restored",
        ]
    } else {
        [
            "sidebar: switching",
            "sidebar: opening",
            "sidebar: closing",
            "sidebar: resizing",
            "sidebar: sleeping and waking",
            "sidebar: pinning",
            "sidebar: the other layout and back",
            "sidebar: after the wheel",
            "sidebar: restored",
        ]
    };
    let steps: [(&[&str], &str); 7] = [
        (
            &[
                "select 25",
                "select 1",
                "select 13",
                "select 24",
                "select 2",
            ],
            "5 times in view",
        ),
        (
            &["open PAGE", "select 12", "new-tab", "open PAGE"],
            "4 times in view",
        ),
        (
            &["select 20", "close 3", "close 25", "close 20", "close 19"],
            "5 times in view",
        ),
        (
            &[
                "select 17",
                "resize 640 480",
                "resize 1500 800",
                "resize 560 420",
                "resize 1000 640",
                "maximize",
                "maximize",
            ],
            "7 times in view",
        ),
        (
            &[
                "sleep 4",
                "sleep 5",
                "sleep 22",
                "sleep 23",
                "select 22",
                "select 4",
            ],
            "6 times in view",
        ),
        (
            &[
                "pin 6 on",
                "pin 7 on",
                "select 21",
                "pin 7 off",
                "pin 21 on",
                "select 18",
            ],
            "6 times in view",
        ),
        (
            &[
                "layout",
                "select 24",
                "layout",
                "layout",
                "resize 900 560",
                "layout",
            ],
            "6 times in view",
        ),
    ];
    for (name, (commands, wanted)) in names.into_iter().zip(steps) {
        checks.push((name, test.after(commands)?, wanted));
    }

    // The wheel moves the tabs. What the user does next brings the selected one back.
    let place = if top { "300 20" } else { "100 200" };
    let before = test.after(&["resize 700 420", "select 1"])?;
    let start = test.look()?;
    test.dash.tell(&format!("wheel {place} -260"))?;
    test.log.quiet(&test.dash, 300);
    let away = test.look()?;
    let name = if top {
        "top: the wheel"
    } else {
        "sidebar: the wheel"
    };
    // How far a notch goes is a setting of Windows.
    let moved = (away.scrolled - start.scrolled).round() >= 120.;
    checks.push((name, format!("{moved}, {}", away.seen), "true, false"));
    let back = test.after(&["select 2"])?;
    checks.push((
        names[7],
        format!("{before}, {back}"),
        "2 times in view, 1 times in view",
    ));

    // A second start with the same tabs.
    test.after(&["select 24"])?;
    let wide = test.look()?.wide;
    test.dash.tell("quit")?;
    test.log.quiet(&test.dash, 900);
    let _ = test.dash.tell("close-anyway on");
    test.dash.ended_within(crate::LOAD_LIMIT)?;
    let folder = test.dash.running.profile.0.clone();
    let profile = std::mem::replace(&mut test.dash.running.profile, Profile(folder.join("none")));
    drop(test);
    let mut test = Test {
        dash: Dash::start_in(profile, &[])?,
        log: Log::default(),
        port,
    };
    test.log.wait(&test.dash, "ready")?;
    test.log.quiet(&test.dash, 1200);
    let seen = test.look()?;
    let same = (seen.wide - wide).abs() < 1.5;
    let found = format!("{}, same width {same}", seen.seen);
    checks.push((names[8], found, "true, same width true"));
    Ok(checks)
}
