//! `bench shots`: pictures of what a person sees, to look at before a release: the welcome, both
//! sidebars and the note about a new version. In the folder of `DASH_TEST_PICTURES`.

use std::path::PathBuf;

use anyhow::{Context, Result};

use crate::{Profile, choices::Test, hand::Hand, updates::Home};

struct Album(PathBuf);

impl Album {
    fn take(&self, test: &mut Test, hand: &Hand, name: &str) -> Result<()> {
        test.log.quiet(&test.dash, 1600);
        let (wide, dots) = hand.whole_picture()?;
        crate::pictures::save(&self.0.join(format!("{name}.bmp")), wide, &dots)?;
        println!("{name}");
        Ok(())
    }
}

pub fn run(port: u16) -> Result<()> {
    let folder = std::env::var_os("DASH_TEST_PICTURES").context("DASH_TEST_PICTURES is not set")?;
    let album = Album(folder.into());
    // All of them, or those with these names.
    let wanted = std::env::var("DASH_SHOTS").unwrap_or_default();
    type Part = fn(u16, &str, &Album) -> Result<()>;
    let parts: [(&str, Part); 4] = [
        ("welcome", welcome),
        ("sidebar", sidebar),
        ("long", long),
        ("update", update),
    ];
    for theme in ["light", "dark"] {
        for (name, part) in parts {
            if wanted.is_empty() || wanted.split(',').any(|it| it == name) {
                part(port, theme, &album)?;
            }
        }
    }
    Ok(())
}

fn begin(port: u16, home: &Profile, theme: &str, pages: &[&str]) -> Result<(Test, Hand)> {
    let mut test = Test::start(port, &home.0, pages)?;
    let hand = settle(&mut test, theme)?;
    Ok((test, hand))
}

fn settle(test: &mut Test, theme: &str) -> Result<Hand> {
    let theme = format!("theme {theme}");
    test.run(&[
        "resize 1200 780",
        &theme,
        "test-hours day here",
        "companion cat",
    ])?;
    Hand::new(test.dash.running.id())
}

fn welcome(port: u16, theme: &str, album: &Album) -> Result<()> {
    let (home, others) = (Profile::new()?, Profile::new()?);
    let running = crate::moving::some_browsers(&others.0, 3000)?;
    let from = others.0.display().to_string();
    let mut test = Test::start_with(port, &home.0, &["--browsers-from", &from])?;
    let mut hand = settle(&mut test, theme)?;
    for step in 1..=4 {
        album.take(&mut test, &hand, &format!("welcome-{step}-{theme}"))?;
        // The last one would download the blocker, so "No" is chosen before that.
        if step == 3 {
            hand.press("No, leave pages")?;
        }
        if step < 4 {
            hand.press("button:Next")?;
        }
    }
    hand.press("Look at Chrome, Home")?;
    test.log.wait_long(&test.dash, "moving ", 60)?;
    album.take(&mut test, &hand, &format!("welcome-5-chrome-open-{theme}"))?;
    hand.press("Bring the rest without")?;
    test.log.wait_long(&test.dash, "moving done", 60)?;
    album.take(&mut test, &hand, &format!("welcome-6-came-{theme}"))?;
    drop(running);
    test.close()
}

fn sidebar(port: u16, theme: &str, album: &Album) -> Result<()> {
    let home = Profile::new()?;
    let (mut test, mut hand) = begin(port, &home, theme, &["links", "article", "story"])?;
    test.run(&["pin 1 on", "select 2"])?;
    album.take(&mut test, &hand, &format!("sidebar-names-{theme}"))?;
    hand.press("button:Show icons only")?;
    album.take(&mut test, &hand, &format!("sidebar-icons-{theme}"))?;
    let from = hand.on_screen(54, 400)?;
    let to = hand.on_screen(320, 400)?;
    hand.drag(from, to)?;
    album.take(&mut test, &hand, &format!("sidebar-wide-{theme}"))?;
    test.close()
}

/// More tabs than there is room for, with the companion on its ledge below them.
fn long(port: u16, theme: &str, album: &Album) -> Result<()> {
    let home = Profile::new()?;
    let (mut test, mut hand) = begin(port, &home, theme, &["links", "article", "story"])?;
    for _ in 0..7 {
        for page in ["look", "keys", "article"] {
            test.run(&[&format!("open HERE/{page}")])?;
        }
    }
    test.run(&["select 2"])?;
    album.take(&mut test, &hand, &format!("long-start-{theme}"))?;
    test.run(&["select 24"])?;
    album.take(&mut test, &hand, &format!("long-end-{theme}"))?;
    hand.press("button:Show icons only")?;
    album.take(&mut test, &hand, &format!("long-icons-end-{theme}"))?;
    test.run(&["select 1"])?;
    album.take(&mut test, &hand, &format!("long-icons-{theme}"))?;
    test.close()
}

fn update(port: u16, theme: &str, album: &Album) -> Result<()> {
    let home = Home::new(port, true)?;
    let mut test = home.start(port, &["article"])?;
    let mut hand = settle(&mut test, theme)?;
    test.tell("updates check")?;
    crate::updates::until(&mut test, "Offered")?;
    album.take(&mut test, &hand, &format!("update-{theme}"))?;
    hand.press("button:Update now")?;
    crate::updates::until(&mut test, "Ready")?;
    album.take(&mut test, &hand, &format!("update-ready-{theme}"))?;
    test.run(&["settings", "section 2"])?;
    album.take(&mut test, &hand, &format!("update-settings-{theme}"))?;
    test.close()
}
