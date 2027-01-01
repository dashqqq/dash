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
    let parts: [(&str, Part); 9] = [
        ("pages", pages),
        ("themes", themes),
        ("homes", homes),
        ("scaled", scaled),
        ("gallery", gallery),
        ("welcome", welcome),
        ("sidebar", sidebar),
        ("long", long),
        ("update", update),
    ];
    for theme in ["light", "dark"] {
        for (name, part) in parts {
            // That one needs the Internet, so it has to be asked for.
            let all = wanted.is_empty() && name != "pages";
            if all || wanted.split(',').any(|it| it == name) {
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

/// What the companion sits on in each theme.
fn homes(port: u16, side: &str, album: &Album) -> Result<()> {
    let home = Profile::new()?;
    let (mut test, mut hand) = begin(port, &home, side, &["story"])?;
    test.run(&["fill-history 400", "new-tab"])?;
    hand.press("Skip")?;
    let all = ["dash", "glass", "ink", "dusk", "monsoon", "arcade"];
    let kinds = ["cat", "red-panda", "rhino", "owl"];
    for (look, kind) in all.into_iter().zip(kinds.into_iter().cycle()) {
        test.run(&[&format!("look {look}"), &format!("companion {kind}")])?;
        album.take(&mut test, &hand, &format!("home-{look}-{side}"))?;
    }
    test.close()
}

/// As on screens with other scalings. Only the window itself is told, so what lies above it in
/// a window of its own keeps its size.
fn scaled(port: u16, side: &str, album: &Album) -> Result<()> {
    let home = Profile::new()?;
    let (mut test, mut hand) = begin(port, &home, side, &["story"])?;
    test.run(&["fill-history 400", "new-tab"])?;
    hand.press("Skip")?;
    let looks = newer();
    for percent in [125, 150, 200] {
        test.run(&[&format!("test-scale {percent}"), "resize 940 530"])?;
        for look in &looks {
            test.run(&[&format!("look {look}")])?;
            album.take(&mut test, &hand, &format!("{look}-{percent}-{side}"))?;
        }
        test.run(&["settings", "section 0"])?;
        album.take(&mut test, &hand, &format!("gallery-{percent}-{side}"))?;
        test.run(&["new-tab"])?;
    }
    test.close()
}

/// All of them, or the ones that are asked for.
fn newer() -> Vec<String> {
    const ALL: &str = "gothic-midnight,berry-post,after-hours,neon-circuit,sakura-station,\
                       meadow-mail,frostline,orbit,lagoon,velvet-library";
    let looks = std::env::var("DASH_SHOTS_LOOKS").unwrap_or_else(|_| ALL.into());
    looks.split(',').map(str::to_owned).collect()
}

/// The newer themes with a page of a real site, and with a new tab.
fn pages(port: u16, side: &str, album: &Album) -> Result<()> {
    let home = Profile::new()?;
    let (mut test, mut hand) = begin(port, &home, side, &[])?;
    let wiki = "https://en.wikipedia.org/wiki";
    test.run(&["fill-history 400"])?;
    for page in ["Lighthouse", "Red_panda"] {
        test.run(&[&format!("open {wiki}/{page}")])?;
        test.log.quiet(&test.dash, 6000);
    }
    test.run(&["new-tab"])?;
    hand.press("Skip")?;
    // Each theme is seen with all four, two in each light.
    let kinds = ["cat", "red-panda", "rhino", "owl"];
    let first = if side == "light" { 0 } else { 2 };
    for (number, look) in newer().into_iter().enumerate() {
        let kind = |more: usize| format!("companion {}", kinds[(number * 2 + first + more) % 4]);
        test.run(&[&format!("look {look}"), &kind(0), "select 4"])?;
        album.take(&mut test, &hand, &format!("{look}-{side}-new-tab"))?;
        test.run(&["select 3", &kind(1)])?;
        album.take(&mut test, &hand, &format!("{look}-{side}-site"))?;
    }
    test.close()
}

/// The newer themes in windows of other sizes and with tabs above, and the gallery.
fn themes(port: u16, side: &str, album: &Album) -> Result<()> {
    let home = Profile::new()?;
    let (mut test, mut hand) = begin(port, &home, side, &["story", "article"])?;
    test.run(&["fill-history 400", "new-tab"])?;
    hand.press("Skip")?;
    let kinds = ["cat", "red-panda", "rhino", "owl"];
    for (number, look) in newer().into_iter().enumerate() {
        let kind = format!("companion {}", kinds[number % 4]);
        test.run(&[&format!("look {look}"), &kind, "layout"])?;
        album.take(&mut test, &hand, &format!("{look}-{side}-top"))?;
        test.run(&["layout", "resize 1700 960"])?;
        album.take(&mut test, &hand, &format!("{look}-{side}-large"))?;
        test.run(&["resize 760 560"])?;
        album.take(&mut test, &hand, &format!("{look}-{side}-small"))?;
        test.run(&["resize 1200 780"])?;
    }
    test.run(&["look dash", "settings", "section 0"])?;
    album.take(&mut test, &hand, &format!("gallery-{side}"))?;
    for (name, size) in [
        ("small", "760 560"),
        ("narrow", "560 480"),
        ("large", "1700 960"),
    ] {
        test.run(&[&format!("resize {size}")])?;
        album.take(&mut test, &hand, &format!("gallery-{name}-{side}"))?;
    }
    test.run(&["resize 1200 780"])?;
    hand.press("Berry Post. ")?;
    album.take(&mut test, &hand, &format!("gallery-trying-{side}"))?;
    test.close()
}

/// Every small picture of a theme, on screens with other scalings and scrolled a little.
fn gallery(port: u16, side: &str, album: &Album) -> Result<()> {
    let home = Profile::new()?;
    let (mut test, hand) = begin(port, &home, side, &["story"])?;
    test.run(&["companion rhino", "settings", "section 0"])?;
    let (x, y) = hand.find("Light or dark: Light")?.middle();
    for turn in 0..7 {
        album.take(&mut test, &hand, &format!("cards-{turn}-{side}"))?;
        // One notch after the other, so that every run comes to the same place.
        for _ in 0..2 {
            hand.wheel(x, y, -120)?;
            test.log.quiet(&test.dash, 500);
        }
    }
    for percent in [125, 150] {
        test.run(&[
            "section 1",
            &format!("test-scale {percent}"),
            "resize 1000 760",
            "section 0",
        ])?;
        album.take(&mut test, &hand, &format!("cards-{percent}-{side}"))?;
    }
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
