//! How many pictures a second dash's own window draws while something in it moves: with the
//! window active, only under the pointer, and left alone. On the screen that `DASH_TEST_PLACE`
//! is on, and at the speed of that screen.

use std::{thread, time::Duration};

use crate::{Profile, choices::Test, hand::Hand, place};
use anyhow::{Context, Result, ensure};

/// Of the pictures, in percent.
const ON_TIME: f64 = 95.;
const SLOWEST: f64 = 50.;
/// A window that nobody uses draws no more than this in a second.
const CALM: f64 = 40.;

#[derive(Clone, Copy, PartialEq)]
enum Use {
    Active,
    Pointed,
    Alone,
}

struct Show {
    test: Test,
    hand: Hand,
    frame: f64,
    wrong: usize,
}

impl Show {
    /// Draws while `act` is done again and again, and says how even that was.
    fn show(
        &mut self,
        what: &str,
        used: Use,
        mut act: impl FnMut(&mut Self, usize) -> Result<()>,
    ) -> Result<()> {
        let mut times = Vec::new();
        // Enough pictures that a few late ones do not decide it.
        let turns = if used == Use::Alone { 12 } else { 24 };
        for turn in 0..turns {
            // Whoever sits at the PC may have clicked somewhere.
            self.hand.set_active(used == Use::Active)?;
            self.test.tell("watch-motion on")?;
            act(self, turn)?;
            thread::sleep(Duration::from_millis(230));
            self.test.tell("watch-motion off")?;
            let line = self.test.wait("frames")?;
            if std::env::var_os("DASH_TIMES").is_some() {
                println!("  {what} {turn}:{}", &line["frames".len()..]);
            }
            for time in line.split_whitespace().skip(1) {
                times.push(time.parse::<f64>().context("no time")?);
            }
        }
        times.sort_by(f64::total_cmp);
        let count = times.len();
        let whole: f64 = times.iter().sum();
        let speed = count as f64 * 1000. / whole.max(1.);
        let on_time = times.iter().filter(|&&it| it <= self.frame * 1.5).count();
        let on_time = on_time as f64 * 100. / count.max(1) as f64;
        let slowest = times.last().copied().unwrap_or_default();
        let good = count > 60 / 4
            && match used {
                Use::Alone => speed <= CALM,
                _ => on_time >= ON_TIME && slowest <= SLOWEST,
            };
        self.wrong += usize::from(!good);
        println!(
            "{} {what:<44} {speed:>4.0} a second, {on_time:>5.1} % on time, slowest {slowest:>4.1} ms, \
             {count}",
            if good { "ok  " } else { "FAIL" },
        );
        Ok(())
    }

    /// Everything that moves by itself in a window.
    fn all(&mut self, size: &str, used: Use) -> Result<()> {
        let name = |what: &str| format!("{size}, {what}");
        self.test.run(&["select 1"])?;
        let page = self.hand.on_screen(700, 400)?;
        // By its place. Looking for its name is what a screen reader does, and dash then
        // describes the window with every picture.
        let tab = self.hand.on_screen(80, 64)?;
        let free = (tab.0, tab.1 + 300);
        if used == Use::Alone {
            // Out of the window again, or the pointer would still count.
            self.hand.jump_to(page.0, page.1)?;
            self.test.run(&["settings"])?;
            return self.show(&name("sections"), used, |it, turn| {
                it.test.tell(&format!("section {}", 1 + turn % 3))?;
                thread::sleep(Duration::from_millis(100));
                Ok(())
            });
        }
        self.test.run(&["settings"])?;
        self.hand.point(free.0, free.1)?;
        self.show(&name("sections"), used, |it, turn| {
            it.hand.point(free.0 + turn as i32 % 2, free.1)?;
            it.test.tell(&format!("section {}", 1 + turn % 3))
        })?;
        self.show(&name("tabs under the pointer"), used, |it, turn| {
            let down = if turn % 2 == 0 { 0 } else { 300 };
            it.hand.point(tab.0, tab.1 + down)
        })?;
        self.test.run(&["history"])?;
        let (x, y) = self.hand.on_screen(500, 300)?;
        self.show(&name("history, the wheel"), used, |it, turn| {
            for _ in 0..4 {
                it.hand.wheel(x, y, if turn % 4 < 2 { -120 } else { 120 })?;
                thread::sleep(Duration::from_millis(60));
            }
            Ok(())
        })
    }
}

/// More than one step of 255, which is what the end of a fade may leave.
fn differs(one: u32, other: u32) -> bool {
    let (one, other) = (one.to_le_bytes(), other.to_le_bytes());
    one.iter()
        .zip(other)
        .any(|(one, other)| one.abs_diff(other) > 1)
}

/// To look at what is wrong.
pub fn save(file: &std::path::Path, wide: i32, dots: &[u32]) -> Result<()> {
    let size = dots.len() as u32 * 4;
    let mut bytes = b"BM".to_vec();
    let high = -(dots.len() as i32 / wide);
    let head = [
        size + 54,
        0,
        54,
        40,
        wide as u32,
        high as u32,
        0x20_0001,
        0,
        size,
    ];
    bytes.extend(head.iter().flat_map(|it| it.to_le_bytes()));
    bytes.resize(54, 0);
    bytes.extend(dots.iter().flat_map(|it| it.to_le_bytes()));
    Ok(std::fs::write(file, bytes)?)
}

/// dash paints only what has changed. Nothing old may stay on the screen, so the window has to
/// look exactly as if all of it had just been painted.
pub fn repaint(port: u16) -> Result<()> {
    const STEPS: &str = "settings;section 1;section 2;section 3;section 3;section 5;section 6;\
        section 7;section 8;section 0;theme dark;section 3;look glass;section 1;theme light;\
        look dash;history;bookmarks;new-tab;select 1;open HERE/article;open HERE/keys;select 2;\
        layout;select 1;new-tab;history;theme dark;look glass;layout;look dash;theme light;\
        settings;section 3;downloads;keys escape;menu;keys down down;keys escape;close 3;\
        test-contrast on;section 2;test-contrast off;history;new-tab;close 2;select 1;settings";
    let home = Profile::new()?;
    let test = Test::start(port, &home.0, &["untouched"])?;
    let hand = Hand::new(test.dash.running.id())?;
    let mut it = Show {
        test,
        hand,
        frame: 0.,
        wrong: 0,
    };
    it.test.run(&["companion off", "resize 1000 700"])?;
    it.test.run(&["fill-history 300"])?;
    let mut seen = 0;
    for (number, step) in STEPS.split(';').enumerate() {
        it.test.tell(step.trim())?;
        // In the middle of a movement, and by the pointer.
        let (x, y) = it
            .hand
            .on_screen(60 + number as i32 % 5 * 40, 70 + number as i32 % 7 * 30)?;
        thread::sleep(Duration::from_millis(40));
        it.hand.point(x, y)?;
        thread::sleep(Duration::from_millis(60));
        it.hand.point(x + 500, y + 200)?;
        it.hand
            .wheel(x + 500, y + 200, if number % 2 == 0 { -120 } else { 120 })?;
        it.test.log.quiet(&it.test.dash, 700);
        if step.contains("contrast") {
            // dash looks at the colors of Windows every 2 s. The change must not come between
            // the pictures.
            it.test.log.quiet(&it.test.dash, 2500);
        }
        // The animals in Settings greet the pointer.
        it.test.run(&["test-still on"])?;
        let (_, _, earlier) = it.hand.picture()?;
        it.test.log.quiet(&it.test.dash, 350);
        let (_, wide, now) = it.hand.picture()?;
        it.test.run(&["test-repaint"])?;
        let (_, again, whole) = it.hand.picture()?;
        it.test.run(&["test-still off"])?;
        ensure!(wide == again, "the window has another size");
        // What moves by itself changes without being painted again. Something old does not.
        let is_old = |&at: &usize| differs(now[at], whole[at]) && now[at] == earlier[at];
        let other: Vec<usize> = (0..now.len()).filter(is_old).collect();
        seen += 1;
        if let (Some(first), Some(last)) = (other.first(), other.last()) {
            it.wrong += 1;
            if let Some(folder) = std::env::var_os("DASH_SAVE") {
                let folder = std::path::PathBuf::from(folder);
                save(&folder.join(format!("{number}-now.bmp")), wide, &now)?;
                save(&folder.join(format!("{number}-whole.bmp")), wide, &whole)?;
            }
            let wide = wide as usize;
            println!(
                "FAIL {step}: {} dots differ, from {},{} to {},{}",
                other.len(),
                first % wide,
                first / wide,
                last % wide,
                last / wide
            );
        }
    }
    it.test.end(&home.0)?;
    ensure!(
        it.wrong == 0,
        "{} of {seen} pictures had something old",
        it.wrong
    );
    println!("ok   all {seen} pictures are as if painted at once");
    Ok(())
}

pub fn run(port: u16) -> Result<()> {
    let home = Profile::new()?;
    let test = Test::start(port, &home.0, &["untouched"])?;
    let process = test.dash.running.id();
    let frame = 1000. / place::speed_of_screen(process)?;
    println!("the screen shows {:.0} pictures a second", 1000. / frame);
    let hand = Hand::new(process)?;
    let mut it = Show {
        test,
        hand,
        frame,
        wrong: 0,
    };
    it.test
        .run(&["test-pointer on", "companion off", "fill-history 2000"])?;
    thread::sleep(Duration::from_secs(1));
    // Only that one, more often: a single run has too few pictures to compare two builds.
    if std::env::var_os("DASH_POINTED").is_some() {
        for _ in 0..6 {
            it.all("window, under the pointer", Use::Pointed)?;
        }
        return it.test.end(&home.0);
    }
    it.all("window, active", Use::Active)?;
    it.all("window, under the pointer", Use::Pointed)?;
    it.all("window, alone", Use::Alone)?;
    it.test.run(&["maximize"])?;
    it.all("maximized, active", Use::Active)?;
    it.test.run(&["look glass"])?;
    it.all("maximized, Glass", Use::Active)?;
    it.test.run(&["look dash"])?;
    it.hand.find("Menu")?;
    it.all("maximized, screen reader", Use::Active)?;
    it.test.end(&home.0)?;
    ensure!(it.wrong == 0, "{} of them were not even", it.wrong);
    Ok(())
}
