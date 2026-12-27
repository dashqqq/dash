//! Checks what happens when a site wants the camera, a place, and so on.

use std::time::{Duration, Instant};

use anyhow::{Result, ensure};

use crate::{
    Dash, Profile,
    keep::Log,
    leave::{Checks, print},
};

const KINDS: [&str; 5] = [
    "location",
    "notifications",
    "clipboard",
    "camera",
    "microphone",
];

pub fn run(port: u16) -> Result<()> {
    let mut dash = Dash::start_in(Profile::new()?, &["--fake-devices"])?;
    let mut log = Log::default();
    log.wait(&dash, "window")?;
    log.quiet(&dash, 1000);
    // The key events of the test must count as typing in a page with the focus.
    dash.tell("test-focus on")?;
    let mut test = Test {
        dash,
        log,
        port,
        tab: 1,
        presses: 0,
    };
    let mut checks = Checks::new();
    for kind in KINDS {
        test.open(kind)?;
        let mut seen = vec![test.press(kind, Some("once"))?, test.press(kind, None)?];
        // Another page of the same site was not meant.
        test.open(kind)?;
        seen.push(test.press(kind, Some("later"))?);
        seen.push(test.press(kind, Some("off"))?);
        seen.push(test.press(kind, None)?);
        checks.push((
            kind,
            seen.join(", "),
            "asked allowed, allowed, asked denied, asked denied, denied",
        ));
    }
    test.dash.tell("reset-permissions")?;
    let mut seen = Vec::new();
    for kind in KINDS {
        test.open(kind)?;
        seen.push(test.press(kind, Some("on"))?);
        test.open(kind)?;
        seen.push(test.press(kind, None)?);
    }
    seen.dedup();
    seen.truncate(2);
    checks.push((
        "after a reset: always",
        seen.join(", "),
        "asked allowed, allowed",
    ));
    test.dash.tell("quit")?;
    test.dash.ended_within(Duration::from_secs(15))?;
    print(checks)
}

struct Test {
    dash: Dash,
    log: Log,
    port: u16,
    tab: usize,
    /// In the page that is open.
    presses: usize,
}

impl Test {
    fn open(&mut self, kind: &str) -> Result<()> {
        self.tab += 1;
        self.presses = 0;
        let port = self.port;
        self.dash
            .tell(&format!("open http://127.0.0.1:{port}/ask?{kind}"))?;
        self.log.wait(&self.dash, &format!("loaded {}", self.tab))?;
        self.log.quiet(&self.dash, 400);
        Ok(())
    }

    /// Makes the page ask, answers dash's question if there is one, and says what
    /// the page got.
    fn press(&mut self, kind: &str, answer: Option<&str>) -> Result<String> {
        let tab = self.tab;
        self.presses += 1;
        let title = format!("title {tab} {kind} {} ", self.presses);
        let question = format!("asks {tab}");
        self.dash.tell("press a")?;
        let end = Instant::now() + Duration::from_secs(20);
        let mut asked = "";
        loop {
            let (_, line) = self.dash.next(end)?;
            if line == question {
                asked = "asked ";
                let answer = answer.unwrap_or("later");
                self.dash.tell(&format!("devices {answer}"))?;
            } else if let Some(got) = line.strip_prefix(&title) {
                let got = match got {
                    "allowed" | "granted" => "allowed",
                    "denied" | "default" | "NotAllowedError" => "denied",
                    other => other,
                };
                return Ok(format!("{asked}{got}"));
            }
            ensure!(Instant::now() < end, "{kind}: no answer");
            self.log.0.push(line);
        }
    }
}
