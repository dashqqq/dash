//! `bench presses`: buttons, menu rows, tabs and lists, pressed the way Windows delivers a
//! real press. See `hand.rs`. Nothing here may take a way that a user does not have.

use std::{path::Path, time::Duration};

use anyhow::{Context, Result, ensure};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_UP,
};

use crate::{
    Profile,
    choices::Test,
    companions, films,
    hand::{Button, Hand, Landed},
    leave::{Checks, print},
    place::{title, windows_of},
    processes, vault,
};

/// A dash, and the hand that uses it.
struct Desk {
    home: Profile,
    test: Test,
    hand: Hand,
    checks: Checks,
}

impl Desk {
    fn new(port: u16, pages: &[&str]) -> Result<Self> {
        let home = Profile::new()?;
        let test = Test::start(port, &home.0, pages)?;
        let hand = Hand::new(test.dash.running.id())?;
        Ok(Self {
            home,
            test,
            hand,
            checks: Checks::new(),
        })
    }

    fn check(&mut self, what: &'static str, seen: String, wanted: &'static str) {
        self.checks.push((what, seen, wanted));
    }

    /// Presses these after each other, and then looks at one thing that dash says of itself.
    fn try_out(
        &mut self,
        what: &'static str,
        names: &[&str],
        about: &str,
        wanted: &'static str,
    ) -> Result<()> {
        let mut seen = None;
        for name in names {
            match self.hand.press(name) {
                Ok(Landed::TitleBar) => {
                    seen = Some(format!("\"{name}\" is the title bar for Windows"));
                    break;
                }
                Ok(_) => self.test.log.quiet(&self.test.dash, 300),
                Err(error) => {
                    let words = format!("{error:#}");
                    seen = Some(words.chars().take(160).collect());
                    break;
                }
            }
        }
        let seen = match seen {
            Some(seen) => seen,
            None => self.test.is(about)?,
        };
        self.check(what, seen, wanted);
        Ok(())
    }

    /// It can happen while the test still looks at something else.
    fn has_slept(&mut self, tab: usize) -> Result<()> {
        let says = format!("slept {tab} ");
        if !self.test.log.0.iter().any(|it| it.starts_with(&says)) {
            self.test.wait(&says)?;
        }
        Ok(())
    }

    /// One thing that dash says of itself.
    fn looks(&mut self, about: &str, what: &'static str, wanted: &'static str) -> Result<()> {
        let seen = self.test.is(about)?;
        self.check(what, seen, wanted);
        Ok(())
    }

    fn there(&self, name: &str) -> Result<bool> {
        Ok(self.hand.look(name)?.is_some())
    }

    fn end(self) -> Result<Checks> {
        let Self {
            home,
            mut test,
            checks,
            ..
        } = self;
        test.tell("keys escape")?;
        test.end(&home.0)?;
        Ok(checks)
    }
}

pub fn run(port: u16) -> Result<()> {
    crate::KEYBOARD.store(true, std::sync::atomic::Ordering::Relaxed);
    type Part = fn(u16) -> Result<Checks>;
    let parts: [(&str, Part); 67] = [
        ("probe", probe),
        ("menus", menus),
        ("lists", lists),
        ("strip", strip),
        ("narrow", narrow),
        ("side", side),
        ("others", others),
        ("video", video),
        ("passwords", passwords),
        ("keys", keys),
        ("shortcuts", shortcuts),
        ("tab-search", tab_search),
        ("find-words", find_words),
        ("find-from", find_from),
        ("gallery", gallery),
        ("tiles", tiles),
        ("moods", moods),
        ("guide", guide),
        ("zoom", zoom),
        ("closed", closed),
        ("own-pages", own_pages),
        ("scrolling", scrolling),
        ("welcome", welcome),
        ("crashed", crashed),
        ("words", words),
        ("fields", fields),
        ("taps", taps),
        ("paths", paths),
        ("programs", programs),
        ("saving", saving),
        ("quick", quick),
        ("after-page", after_page),
        ("woken", woken),
        ("woken-real", woken_real),
        ("woken-usual", woken_usual),
        ("back-forward", back_forward),
        ("reload-crashed", reload_crashed),
        ("sleeping", sleeping),
        ("drafts", drafts),
        ("small", small),
        ("basics", basics),
        ("everyday-keys", everyday_keys),
        ("everyday-rest", everyday_rest),
        ("find-and-page", find_and_page),
        ("everyday-mouse", everyday_mouse),
        ("engines", engines),
        ("fetching", fetching),
        ("screens", screens),
        ("tools", tools),
        ("leaving", leaving),
        ("private", private),
        ("private-list", private_list),
        ("warned", warned),
        ("warned-real", warned_real),
        ("find-bbc", find_bbc),
        ("ledge", ledge),
        ("snap", snap),
        ("snap-real", snap_real),
        ("guide-end", guide_end),
        ("first-page", first_page),
        ("notices", notices),
        ("lit", lit),
        ("rows", rows),
        ("wheel", wheel),
        ("nap", nap),
        ("checksum", checksum),
        ("agent", agent),
    ];
    let only = std::env::var("DASH_PRESSES").ok();
    let known = |only: &String| parts.iter().any(|(name, _)| name == only);
    ensure!(only.as_ref().is_none_or(known), "there is no such part");
    let mut checks = Checks::new();
    // One after the other: a press goes to whatever lies on top.
    for (name, part) in parts {
        // It checks nothing by itself.
        if only.as_ref().is_some_and(|only| only != name) || only.is_none() && name == "probe" {
            continue;
        }
        println!("{name}");
        match part(port) {
            Ok(done) => checks.extend(done),
            Err(error) => checks.push((name, format!("{error:#}"), "an end")),
        }
    }
    print(checks)
}

/// Every pop-up that belongs to a page or to the toolbar.
fn menus(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article", "story"])?;
    let it = &mut desk;
    it.try_out(
        "main menu: a row",
        &["button:Menu", "row:History"],
        "screen",
        "screen History",
    )?;
    it.try_out(
        "a tab in the sidebar",
        &["tab:A story"],
        "tab ",
        "tab 2 of 3",
    )?;
    it.try_out(
        "Page tools, and a row of it",
        &["button:Menu", "Page tools", "Find in page"],
        "menu",
        "menu false",
    )?;
    let there = it.there("Close find bar")?;
    it.check("the find bar", there.to_string(), "true");
    if there {
        it.try_out(
            "a button of the find bar",
            &["Close find bar"],
            "focus",
            "focus page",
        )?;
    }
    it.try_out(
        "zoom in the menu keeps it open",
        &["button:Menu", "Zoom in"],
        "menu",
        "menu true",
    )?;
    it.try_out(
        "the menu button closes the menu",
        &["button:Menu"],
        "menu",
        "menu false",
    )?;

    it.try_out(
        "the downloads list",
        &["button:Downloads"],
        "menu",
        "menu true",
    )?;
    it.try_out("a row of it", &["Downloads at once"], "menu", "menu true")?;
    let changed = it.hand.look("Downloads at once")?.is_some();
    it.check("the list stays", changed.to_string(), "true");
    it.try_out(
        "its button closes it",
        &["button:Downloads"],
        "menu",
        "menu false",
    )?;

    it.test.run(&["select 1"])?;
    it.hand.press_with("tab:A story", Button::Right)?;
    it.test.log.quiet(&it.test.dash, 300);
    it.try_out("menu of a tab", &["Duplicate tab"], "tab ", "tab 4 of 4")?;
    it.hand.press_with("tab:A story", Button::Middle)?;
    it.test.log.quiet(&it.test.dash, 600);
    let tabs = it.test.is("tab ")?;
    it.check(
        "a middle click closes a tab",
        tabs.ends_with("of 3").to_string(),
        "true",
    );

    it.test.run(&["select 1"])?;
    it.try_out("the star", &["Bookmark this page"], "menu", "menu true")?;
    it.try_out(
        "a row below the star",
        &["Remove bookmark"],
        "menu",
        "menu false",
    )?;
    let gone = it.there("Bookmark this page")?;
    it.check("the bookmark is gone", gone.to_string(), "true");

    it.test.run(&[&format!("address 127.0.0.1:{port}/pl")])?;
    it.try_out(
        "a suggestion below the address",
        &[&format!("row:127.0.0.1:{port}/pl")],
        "at ",
        "at",
    )?;
    if let Some(last) = it.checks.last_mut()
        && last.1.ends_with("/pl")
    {
        last.1 = "at".into();
    }
    it.try_out("a new tab", &["button:New tab"], "at ", "at ")?;
    it.try_out(
        "the back button of a page",
        &["tab:A story", "Reload"],
        "tab ",
        "tab 4 of 4",
    )?;
    desk.end()
}

/// Menus that open where the pointer is, in dash's own pages.
fn lists(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    it.test.run(&["companion off", "settings"])?;
    // It is below the themes.
    it.bring("Glass")?;
    it.hand.press("Glass")?;
    for (what, now, wanted) in [
        ("Glass, Windows allows it", "test-solid off", "false"),
        ("Glass, Windows forbids it", "test-solid on", "true"),
        ("Glass, allowed again", "test-solid off", "false"),
    ] {
        it.test.tell(now)?;
        // dash asks Windows from time to time.
        it.test.log.quiet(&it.test.dash, 2500);
        let said = it.there("Glass is solid now, because Windows has transparency effects")?;
        it.check(what, said.to_string(), wanted);
    }
    it.try_out(
        "a section",
        &["Start and updates"],
        "screen",
        "screen Settings",
    )?;
    it.try_out(
        "a choice from a list",
        &["Search with: DuckDuckGo", "row:Ecosia"],
        "search",
        "search Ecosia",
    )?;
    it.try_out(
        "another list",
        &["When dash starts", "row:A new tab"],
        "menu",
        "menu false",
    )?;
    let there = it.there("When dash starts: A new tab")?;
    it.check("it is chosen", there.to_string(), "true");
    it.try_out(
        "a switch",
        &["tab:Downloads", "Sort into folders"],
        "menu",
        "menu false",
    )?;
    it.try_out(
        "how much memory",
        &[
            "Memory and games",
            "Pause background tabs",
            "After 30 minutes",
        ],
        "menu",
        "menu false",
    )?;
    let there = it.there("Pause background tabs: After 30 minutes")?;
    it.check("it is chosen as well", there.to_string(), "true");
    it.hand.press("Memory limit: ")?;
    it.test.log.quiet(&it.test.dash, 300);
    let marked = it.hand.look("row:Automatic")?;
    let marked = marked.is_some_and(|row| row.name.ends_with(", Current"));
    it.check(
        "the memory list marks the present one",
        marked.to_string(),
        "true",
    );
    it.test.run(&["keys escape"])?;
    it.test.run(&["history"])?;
    it.hand.press_with("link:Article", Button::Right)?;
    it.test.log.quiet(&it.test.dash, 300);
    it.try_out(
        "menu of a page in the history",
        &["Delete this page"],
        "menu",
        "menu false",
    )?;
    desk.end()
}

fn strip(port: u16) -> Result<Checks> {
    along_the_top(port, true)
}

/// The sidebar is pulled wider, narrower and down to icons, and stays so.
fn side(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article", "story", "links"])?;
    let it = &mut desk;
    it.test.run(&["pin 3 on", "select 1"])?;
    it.test.log.quiet(&it.test.dash, 700);
    let edge = |it: &mut Desk, wide: i32| it.hand.on_screen(wide - 2, 400);
    let mut wide = 228;
    // To where the pointer lets go of the edge, and what is left then.
    for (what, to, wanted) in [
        ("pulled out", 330, "side names 330"),
        ("pulled in", 190, "side names 190"),
        ("pulled in too far", 150, "side names 168"),
        ("down to icons", 70, "side icons 56"),
        ("out of the icons", 260, "side names 260"),
        ("pulled over half of the window", 900, "side names 420"),
    ] {
        let (from, end) = (edge(it, wide)?, edge(it, to)?);
        it.hand.drag(from, end)?;
        it.test.log.quiet(&it.test.dash, 600);
        let seen = it.test.is("side")?;
        wide = seen.rsplit(' ').next().unwrap_or_default().parse()?;
        it.check(what, seen, wanted);
    }
    it.try_out(
        "a tab in the wide one",
        &["tab:A story"],
        "tab ",
        "tab 2 of 3",
    )?;
    it.try_out(
        "the button for icons",
        &["button:Show icons only"],
        "side",
        "side icons 56",
    )?;
    it.try_out(
        "a tab in the narrow one",
        &["tab:Article"],
        "tab ",
        "tab 1 of 3",
    )?;
    it.try_out("a pinned one there", &["tab:links"], "tab ", "tab 3 of 3")?;
    // The whole name, beside the tab.
    let windows = |it: &Desk| windows_of(&[it.test.dash.running.id()]).len();
    let page = it.hand.on_screen(600, 500)?;
    it.hand.jump_to(page.0, page.1)?;
    it.test.log.quiet(&it.test.dash, 700);
    let before = windows(it);
    let (x, y) = it.hand.find("tab:A story")?.middle();
    it.hand.point(x - 3, y)?;
    it.hand.point(x, y)?;
    it.test.log.quiet(&it.test.dash, 1500);
    let named = windows(it) > before;
    it.check(
        "pointing at an icon tells its name",
        named.to_string(),
        "true",
    );
    it.hand.jump_to(page.0, page.1)?;
    it.test.log.quiet(&it.test.dash, 500);
    it.try_out("the plus there", &["button:New tab"], "tab ", "tab 4 of 4")?;
    it.hand.press_at(x, y, Button::Middle)?;
    it.test.log.quiet(&it.test.dash, 700);
    let seen = it.test.is("tab ")?;
    it.check("a middle click closes one there", seen, "tab 4 of 3");

    // It comes back like this.
    desk = again(desk, port)?;
    let it = &mut desk;
    let seen = it.test.is("side")?;
    it.check("after a restart", seen, "side icons 56");
    const CTRL: u16 = 0x11;
    const SHIFT: u16 = 0x10;
    it.hand.chord(&[CTRL, SHIFT], u16::from(b'B'))?;
    it.test.log.quiet(&it.test.dash, 600);
    let seen = it.test.is("side")?;
    it.check("the shortcut brings the names back", seen, "side names 420");
    // A smaller window keeps room for the page.
    it.test.run(&["resize 700 700"])?;
    it.test.log.quiet(&it.test.dash, 700);
    let seen = it.test.is("side")?;
    it.check("in a small window", seen, "side names 248");
    desk.end()
}

/// A window that is too narrow for the sidebar.
fn narrow(port: u16) -> Result<Checks> {
    along_the_top(port, false)
}

fn along_the_top(port: u16, chosen: bool) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article", "story", "links"])?;
    let it = &mut desk;
    let how = if chosen { "layout" } else { "resize 640 700" };
    it.test.run(&[how])?;
    it.test.log.quiet(&it.test.dash, 700);
    it.try_out(
        "a tab along the top",
        &["tab:A story"],
        "tab ",
        "tab 2 of 3",
    )?;
    it.try_out("and another one", &["tab:Article"], "tab ", "tab 1 of 3")?;

    let (from, to) = (it.hand.find("tab:Article")?, it.hand.find("tab:links")?);
    let end = (to.place[2] - 6, to.middle().1);
    let landed = it.hand.drag(from.middle(), end)?;
    it.test.log.quiet(&it.test.dash, 500);
    let order = match landed {
        Landed::TitleBar => "the window would move".into(),
        _ => {
            let left = |name: &str| anyhow::Ok(it.hand.find(name)?.place[0]);
            (left("tab:Article")? > left("tab:links")?).to_string()
        }
    };
    it.check("dragging one behind the others", order, "true");

    let (x, y) = it.hand.find("tab:A story")?.middle();
    let landed = it.hand.press_at(x, y, Button::Middle)?;
    it.test.log.quiet(&it.test.dash, 700);
    let tabs = match landed {
        Landed::TitleBar => "the window would get it".into(),
        _ => it.test.is("tab ")?,
    };
    it.check("a middle click", tabs, "tab 1 of 2");
    // The first cross in the row belongs to the other one.
    it.try_out(
        "the cross of a tab",
        &["button:Close tab"],
        "tab ",
        "tab 1 of 1",
    )?;

    // What is left of the row moves the window.
    let (plus, small) = (it.hand.find("button:New tab")?, it.hand.find("Minimize")?);
    let free = ((plus.place[2] + small.place[0]) / 2, small.middle().1);
    let landed = it.hand.press_at(free.0, free.1, Button::Left)?;
    it.check("the free part", format!("{landed:?}"), "TitleBar");
    it.try_out("the plus", &["button:New tab"], "tab ", "tab 4 of 2")?;
    desk.end()
}

/// The lists that belong to neither the toolbar nor a tab.
fn others(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article", "story"])?;
    let it = &mut desk;
    // At night the cat sleeps.
    it.test.run(&["test-hours day here", "companion cat"])?;
    let place = companions::until(&mut it.test.dash, &mut it.test.log, "resting")?;
    let (x, y) = it.hand.on_screen(place.0, place.1)?;
    it.hand.press_at(x, y, Button::Right)?;
    it.test.log.quiet(&it.test.dash, 300);
    it.try_out(
        "the companion's menu",
        &["row:Choose another"],
        "screen",
        "screen Settings",
    )?;
    it.try_out(
        "a question in the settings",
        &["Privacy", "Delete: Cached files", "row:Keep"],
        "menu",
        "menu false",
    )?;
    it.try_out(
        "the answer yes",
        &["Delete: Cached files", "row:Delete"],
        "menu",
        "menu false",
    )?;
    let deleted = it.test.log.0.iter().any(|line| line.contains("deleted"));
    it.check("something was deleted", deleted.to_string(), "true");
    it.test.run(&["history"])?;
    it.try_out(
        "a question after a question",
        &[
            "button:Delete…",
            "row:The beginning",
            "row:Delete everything",
        ],
        "menu",
        "menu false",
    )?;
    let left = it.there("link:Article")?;
    it.check("the history is empty", (!left).to_string(), "true");

    // Its own pixels are larger in a higher window. It must not end up beside the window.
    let mut places = Vec::new();
    it.test
        .run(&["look arcade", "resize 1040 760", "new-tab"])?;
    for high in [800, 760, 800, 760, 800] {
        it.test.run(&[&format!("resize 1040 {high}")])?;
        it.test.log.quiet(&it.test.dash, 500);
        let place = companions::until(&mut it.test.dash, &mut it.test.log, "resting")?;
        places.push((high, place.0));
    }
    println!("the companion is at {places:?}");
    let same = places.iter().all(|it| it.1.abs_diff(places[0].1) < 8);
    it.check("the companion after a resize", same.to_string(), "true");
    it.test.run(&["look dash", "keys ctrl-w"])?;

    // It offers to put a heavy tab to sleep. Any tab is heavy now.
    it.test.run(&["select 1", "test-care 1"])?;
    let place = companions::until(&mut it.test.dash, &mut it.test.log, "at-the-heavy-tab")?;
    let (x, y) = it.hand.on_screen(place.0, place.1)?;
    it.hand.press_at(x, y, Button::Left)?;
    it.test.log.quiet(&it.test.dash, 300);
    it.try_out(
        "the companion's offer",
        &["row:Put it to sleep"],
        "menu",
        "menu false",
    )?;
    it.has_slept(2)?;
    desk.end()
}

fn video(port: u16) -> Result<Checks> {
    let page = films::page_to_save()?;
    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    it.test.tell(&format!("open {page}"))?;
    it.test.wait("film there")?;
    it.test.run(&["focus-page"])?;
    it.hand.press("Save this video")?;
    it.test.wait("film offers")?;
    it.test.log.quiet(&it.test.dash, 300);
    let focus = it.test.is("focus")?;
    it.check("the keyboard is not in the page", focus, "focus none");
    it.hand.press("row:360p")?;
    it.test.log.quiet(&it.test.dash, 300);
    let said = it.there("Saving the video. See Downloads.")?;
    it.check("dash says so", said.to_string(), "true");
    let list = it.there("row:360p")?;
    it.check("the list has gone", list.to_string(), "false");
    let is_done = |line: &String| line.starts_with("file 1 done");
    let saved = it.test.log.0.iter().any(is_done)
        || it
            .test
            .log
            .wait_long(&it.test.dash, "file 1 done", 40)
            .is_ok();
    if !saved {
        println!("{:#?}\n{}", it.test.log.0, it.test.dash.own_log());
    }
    it.check("it is saved", saved.to_string(), "true");
    desk.end()
}

/// Needs the build with http for tests. Windows Hello is only pretended.
fn passwords(port: u16) -> Result<Checks> {
    let program = match std::env::var_os("DASH_TEST_VAULT_PROGRAM") {
        Some(older) => Path::new(&older).to_owned(),
        None => std::env::current_exe()?.with_file_name(vault::PROGRAM),
    };
    ensure!(program.exists(), "see `bench vault` for the build it needs");
    let case = vault::Case::new(port, &program, "login")?;
    let hand = Hand::new(case.test.dash.running.id())?;
    let mut desk = Desk {
        home: case.home,
        test: case.test,
        hand,
        checks: Checks::new(),
    };
    let it = &mut desk;
    it.test.log.quiet(&it.test.dash, 500);
    it.hand.press("Fill in your password")?;
    // First Windows Hello, which is only pretended here, gives its answer.
    it.test.wait("vault choose")?;
    let menu = it.test.is("menu")?;
    it.check("the key in the address bar", menu, "menu true");
    it.try_out("a name", &["row:another"], "menu", "menu false")?;
    it.test.log.quiet(&it.test.dash, 500);
    let page = it.test.log.title(1);
    let filled = page.starts_with("login 7 ").to_string();
    it.check("the page has that login", filled, "true");

    it.test.run(&["settings", "section 7"])?;
    let delete = "Delete all passwords that dash keeps";
    let (x, y) = it.hand.find("Remember what you enter in forms")?.middle();
    for _ in 0..12 {
        it.hand.wheel(x, y, -120)?;
    }
    it.test.log.quiet(&it.test.dash, 700);
    it.hand.press(delete)?;
    it.test.log.quiet(&it.test.dash, 300);
    it.try_out("keeping them", &["row:Keep"], "menu", "menu false")?;
    let kept = it.there(delete)?;
    it.check("they are still there", kept.to_string(), "true");
    it.hand.press(delete)?;
    it.test.log.quiet(&it.test.dash, 300);
    it.try_out("deleting them", &["row:Delete"], "menu", "menu false")?;
    it.test.log.quiet(&it.test.dash, 500);
    let kept = it.there(delete)?;
    it.check("they are gone", kept.to_string(), "false");
    desk.end()
}

const ENTER: u16 = 0x0D;
const ESCAPE: u16 = 0x1B;
const DOWN: u16 = 0x28;
const TAB: u16 = 0x09;

/// What the page has got, without its size.
fn typed(it: &mut Desk) -> String {
    it.test.log.quiet(&it.test.dash, 500);
    let title = it.test.log.title(1);
    let typed = title.strip_prefix("keys ").unwrap_or(&title);
    typed.split(' ').next().unwrap_or_default().to_owned()
}

/// While a list is open it has the keys, and the page gets them back afterwards.
fn keys(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["keys", "story"])?;
    let it = &mut desk;
    it.test.run(&["select 1", "focus-page"])?;
    it.hand.key(b'A'.into())?;
    let first = typed(it);
    it.check("the page has the keys", first, "a");
    type Way = (&'static str, &'static [&'static str], Button);
    let ways: [Way; 5] = [
        ("downloads", &["button:Downloads"], Button::Left),
        ("the main menu", &["button:Menu"], Button::Left),
        ("Page tools", &["button:Menu", "Page tools"], Button::Left),
        ("the star", &["Bookmark this page"], Button::Left),
        ("the menu of a tab", &["tab:A story"], Button::Right),
    ];
    let mut before = "a".to_owned();
    for (what, names, button) in ways {
        for name in names {
            it.hand.press_with(name, button)?;
            it.test.log.quiet(&it.test.dash, 300);
        }
        let open = it.test.is("menu")?;
        it.check(what, open, "menu true");
        // Nothing is marked yet, so Enter has nothing to choose.
        for key in [ENTER, b'X'.into(), DOWN, TAB, DOWN] {
            it.hand.key(key)?;
        }
        let now = typed(it);
        let more = now.strip_prefix(&before).unwrap_or("something else");
        it.check("the page got", more.to_owned(), "");
        it.hand.key(ESCAPE)?;
        it.test.log.quiet(&it.test.dash, 300);
        let open = it.test.is("menu")?;
        it.check("Escape closes it", open, "menu false");
        it.hand.key(b'C'.into())?;
        let now = typed(it);
        let more = now.strip_prefix(&before).unwrap_or("something else");
        it.check("then the page has the keys again", more.to_owned(), "c");
        before = now;
    }
    // Chosen with the arrow keys and Enter.
    it.hand.press("button:Downloads")?;
    it.test.log.quiet(&it.test.dash, 300);
    it.test.run(&["keys escape", "keys ctrl-t"])?;
    let tabs = it.test.is("tab ")?;
    it.check("a shortcut after a list", tabs, "tab 3 of 3");
    desk.end()
}

/// The button that was pressed goes away with its line.
fn shortcuts(port: u16) -> Result<Checks> {
    const T: u16 = b'T' as u16;
    let mut desk = Desk::new(port, &["article", "story", "links"])?;
    let it = &mut desk;
    it.test.run(&["focus-page"])?;
    it.hand.ctrl_key(T)?;
    it.test.log.quiet(&it.test.dash, 500);
    let tabs = it.test.is("tab ")?;
    it.check("Ctrl+T in a page", tabs, "tab 4 of 4");
    it.test.run(&["tasks"])?;
    it.hand.press("Sleep: A story")?;
    it.has_slept(2)?;
    it.test.log.quiet(&it.test.dash, 500);
    it.hand.ctrl_key(T)?;
    it.test.log.quiet(&it.test.dash, 500);
    let tabs = it.test.is("tab ")?;
    it.check("Ctrl+T after Sleep", tabs, "tab 5 of 5");
    it.test.run(&["tasks"])?;
    it.hand.press("Close: A story")?;
    it.test.log.quiet(&it.test.dash, 700);
    it.hand.ctrl_key(T)?;
    it.test.log.quiet(&it.test.dash, 500);
    let tabs = it.test.is("tab ")?;
    it.check("Ctrl+T after Close", tabs, "tab 6 of 5");
    desk.end()
}

impl Desk {
    /// Presses these letters, as somebody types them.
    fn types(&mut self, text: &str) -> Result<()> {
        for letter in text.bytes() {
            self.hand.key(letter.to_ascii_uppercase().into())?;
        }
        self.test.log.quiet(&self.test.dash, 350);
        Ok(())
    }

    /// Whether the open list has a row that begins like this.
    fn lists(&mut self, what: &'static str, row: &str, wanted: &'static str) -> Result<()> {
        let there = self.hand.look(row)?.is_some();
        self.check(what, there.to_string(), wanted);
        Ok(())
    }
}

/// "Find a tab", with the keyboard and with the mouse.
fn tab_search(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["story", "links", "article", "story", "plain"])?;
    let it = &mut desk;
    let both = [VK_CONTROL.0, VK_SHIFT.0];
    let a = b'A'.into();
    it.test.run(&["companion off", "tasks"])?;
    it.hand.press("Sleep: links")?;
    it.has_slept(2)?;
    it.test.run(&["select 3", "focus-page"])?;
    it.test.log.quiet(&it.test.dash, 800);
    it.hand.chord(&both, a)?;
    it.test.log.quiet(&it.test.dash, 700);
    it.looks("focus", "the field has the keyboard", "focus tab search")?;
    it.lists("the present tab", "row:Article", "true")?;
    it.lists("one that sleeps", "row:links", "true")?;
    picture(it, "tab-search")?;
    it.types("sto")?;
    it.lists("what does not fit is gone", "row:links", "false")?;
    it.lists("what fits stays", "row:A story", "true")?;
    picture(it, "tab-search-words")?;
    // The second of two with the same name. Then the marked one closes, and no other is meant.
    it.hand.key(VK_DOWN.0)?;
    it.test.run(&["close 4"])?;
    it.test.log.quiet(&it.test.dash, 500);
    it.looks("tab ", "looking has changed nothing", "tab 3 of 5")?;
    it.hand.key(VK_RETURN.0)?;
    it.test.log.quiet(&it.test.dash, 700);
    it.looks("tab ", "Enter goes to the one that is left", "tab 1 of 5")?;
    it.looks("focus", "and the page has the keyboard", "focus page")?;
    it.check("the other still sleeps", it.test.log.depth(2), "unloaded");

    it.hand.chord(&both, a)?;
    it.test.log.quiet(&it.test.dash, 600);
    it.types("xyz")?;
    it.lists("nothing fits", "No tab with these words", "true")?;
    it.hand.key(VK_RETURN.0)?;
    it.test.log.quiet(&it.test.dash, 700);
    it.looks("tab ", "Enter opens nothing then", "tab 1 of 5")?;
    let at = it.test.is("at ")?;
    it.check(
        "and searches nothing",
        at.ends_with("/story").to_string(),
        "true",
    );
    it.hand.key(VK_ESCAPE.0)?;
    it.test.log.quiet(&it.test.dash, 500);
    it.looks("focus", "Escape goes back to the page", "focus page")?;
    it.looks("menu", "and the list is gone", "menu false")?;

    it.hand.press("button:Menu")?;
    it.hand.press("row:Find a tab")?;
    it.test.log.quiet(&it.test.dash, 600);
    it.types("lin")?;
    it.check("typing wakes nothing", it.test.log.depth(2), "unloaded");
    it.hand.press("row:links")?;
    it.test.log.quiet(&it.test.dash, 1500);
    it.looks("tab ", "a press on a row goes there", "tab 2 of 5")?;
    it.check("and wakes it", it.test.log.depth(2), "awake");

    // A private window has only its own tabs, and the normal one never shows them.
    it.test.tell("private-window")?;
    it.test.wait("private window")?;
    it.test.tell("private open HERE/article?hidden")?;
    it.test.log.quiet(&it.test.dash, 2500);
    it.hand.chord(&both, a)?;
    it.test.log.quiet(&it.test.dash, 600);
    it.types("sto")?;
    it.lists("no normal tab in a private window", "row:A story", "false")?;
    desk.end()
}

impl Desk {
    /// Selects something on the page of steps, and presses "Give to" in the engine's own menu.
    fn gives(&mut self, button: &str, at: &str, name: &str) -> Result<bool> {
        self.hand.press(button)?;
        self.test.log.quiet(&self.test.dash, 300);
        self.hand.press_with(at, Button::Right)?;
        std::thread::sleep(Duration::from_millis(900));
        let rows = self.hand.page_menu()?;
        let there = rows.iter().any(|it| it.name.starts_with("Give to"));
        if there {
            self.hand.press_page_row(&format!("Give to {name}"))?;
        } else {
            println!(
                "  {button}: {:?}",
                rows.iter().map(|it| &it.name).collect::<Vec<_>>()
            );
            self.hand.key(VK_ESCAPE.0)?;
        }
        self.test.log.quiet(&self.test.dash, 700);
        Ok(there)
    }

    /// Presses a button of the paper.
    /// Turns the wheel until this is well inside the window, as somebody would who looks for it.
    fn bring(&mut self, name: &str) -> Result<()> {
        let mut last = None;
        for _ in 0..40 {
            let ([_, top, _, bottom], ..) = self.hand.picture()?;
            let (_, y) = self.hand.find(name)?.middle();
            // The list of sections may stay above the settings, and covers what is behind it.
            let turn = match y {
                y if y > bottom - 60 => -120,
                y if y < top + 230 => 120,
                _ => return Ok(()),
            };
            // It is at the end already.
            if last == Some((y, turn)) {
                return Ok(());
            }
            last = Some((y, turn));
            let (x, y) = self.hand.on_screen(700, 400)?;
            self.hand.wheel(x, y, turn)?;
            self.test.log.quiet(&self.test.dash, 350);
        }
        anyhow::bail!("\"{name}\" does not come into view")
    }

    fn does(&mut self, name: &str) -> Result<()> {
        // Themes and their filter may be further down, or behind the list of sections.
        if name.ends_with(". ") || name.starts_with("Show themes") {
            self.bring(name)?;
        }
        self.hand.press(name)?;
        self.test.log.quiet(&self.test.dash, 500);
        Ok(())
    }
}

/// "Give to Bo": steps from the menu of a real page, on the paper of the companion.
fn guide(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["steps", "story"])?;
    let it = &mut desk;
    it.test.run(&["companion cat", "select 1", "focus-page"])?;
    it.test.log.quiet(&it.test.dash, 1200);
    for (button, at) in [
        ("A field", "typed here"),
        ("A password", "secret"),
        ("An editor", "written here"),
    ] {
        let there = it.gives(button, at, "Bo")?;
        it.check("nothing from a field", there.to_string(), "false");
    }
    for (button, at, what, wanted) in [
        (
            "With picture",
            "inside picture",
            "a picture among the steps",
            "true",
        ),
        (
            "With picture",
            "outside picture",
            "but not one elsewhere",
            "false",
        ),
    ] {
        let there = it.gives(button, at, "Bo")?;
        it.check(what, there.to_string(), wanted);
    }
    it.looks("guide", "the steps around the picture", "guide 1 of 2")?;
    it.does("Clear these steps")?;
    it.gives("With warnings", "Unplug it", "Bo")?;
    it.looks("guide", "a warning is no step", "guide 1 of 3")?;
    let whole = "Unplug it. WARNING: It may be hot. Wait an hour.";
    it.lists("it stands with its step", whole, "true")?;
    it.does("Clear these steps")?;
    it.gives("Too many", "line 5", "Bo")?;
    it.looks("guide", "31 steps are too many", "guide none")?;
    it.lists("and it says so", "Too much at once", "true")?;
    it.gives("Too long", "ééé", "Bo")?;
    it.looks("guide", "501 letters are too many", "guide none")?;
    picture(it, "guide-refused")?;

    it.gives("Four", "Open the case", "Bo")?;
    it.looks("guide", "four lines", "guide 1 of 4")?;
    it.looks("focus", "the page keeps the keyboard", "focus page")?;
    picture(it, "guide-first")?;
    it.lists("the first of them", "Open the case.", "true")?;
    // The page goes, and the paper stays.
    it.test.run(&["close 1"])?;
    it.test.log.quiet(&it.test.dash, 900);
    it.does("Done")?;
    it.looks("guide", "the next", "guide 2 of 4")?;
    let seen = it.hand.look("Take <b>it</b> out & look.")?.is_some();
    it.check("markup is only text", seen.to_string(), "true");
    picture(it, "guide-second")?;
    for (number, other) in ["red-panda", "rhino", "owl", "cat"].into_iter().enumerate() {
        it.test.run(&[&format!("companion {other}")])?;
        it.test.log.quiet(&it.test.dash, 900);
        it.looks("guide", "another companion takes it", "guide 2 of 4")?;
        picture(it, &format!("guide-animal-{number}"))?;
    }
    it.does("Back")?;
    it.looks("guide", "back", "guide 1 of 4")?;
    it.does("Fold the paper")?;
    it.looks("guide", "folded", "guide 1 of 4 folded")?;
    picture(it, "guide-folded")?;
    it.does("Show the step")?;
    it.looks("guide", "and open again", "guide 1 of 4")?;

    // Others come while it is not finished.
    it.test.run(&["open HERE/steps"])?;
    it.test.log.quiet(&it.test.dash, 1200);
    it.gives("One", "Only this", "Bo")?;
    it.looks(
        "guide",
        "the old ones stay until it is agreed",
        "guide 1 of 4",
    )?;
    picture(it, "guide-replace")?;
    it.does("Keep them")?;
    it.looks("guide", "kept", "guide 1 of 4")?;
    for _ in 0..3 {
        it.does("Done")?;
    }
    it.does("Finish")?;
    it.looks("guide", "finished", "guide All done")?;
    picture(it, "guide-finished")?;
    it.does("Again")?;
    it.looks("guide", "again", "guide 1 of 4")?;
    it.gives("One", "Only this", "Bo")?;
    it.does("Replace them")?;
    it.looks("guide", "a single line", "guide Note")?;
    picture(it, "guide-one")?;

    // The companion does not go with the steps unasked.
    it.test.run(&["companion off"])?;
    it.test.log.quiet(&it.test.dash, 600);
    it.looks("guide", "asked before it goes", "guide Note")?;
    picture(it, "guide-home")?;
    it.does("Send home and forget them")?;
    it.looks("guide", "gone with it", "guide none")?;
    let there = it.gives("One", "Only this", "Bo")?;
    it.check("nobody is there to take it", there.to_string(), "false");
    it.test.run(&["companion cat"])?;
    it.test.log.quiet(&it.test.dash, 800);

    // No room for a paper: a button, and its menu.
    for (what, change, back) in [
        ("tabs at the top", "layout", "layout"),
        ("a low window", "resize 1000 440", "resize 1000 700"),
    ] {
        it.gives("Four", "Open the case", "Bo")?;
        it.test.run(&[change])?;
        it.test.log.quiet(&it.test.dash, 900);
        println!("  {what}");
        it.does("Steps from Bo, 1 of 4")?;
        picture(it, &format!("guide-menu-{}", what.replace(' ', "-")))?;
        it.does("row:Done")?;
        it.looks("guide", "by the menu", "guide 2 of 4")?;
        it.looks("menu", "which stays", "menu true")?;
        // With the keyboard alone. Closed and opened again, no row is marked.
        it.does("Steps from Bo, 2 of 4")?;
        it.looks("menu", "the button closes it", "menu false")?;
        it.does("Steps from Bo, 2 of 4")?;
        it.hand.key(VK_DOWN.0)?;
        it.hand.key(VK_RETURN.0)?;
        it.test.log.quiet(&it.test.dash, 500);
        it.looks("guide", "and with the keyboard", "guide 3 of 4")?;
        it.does("row:Clear")?;
        it.looks("guide", "cleared", "guide none")?;
        it.looks("menu", "and closed", "menu false")?;
        it.test.run(&[back, "focus-page"])?;
        it.test.log.quiet(&it.test.dash, 900);
    }

    it.gives("Four", "Open the case", "Bo")?;
    it.test.run(&["delete-history"])?;
    it.test.log.quiet(&it.test.dash, 700);
    it.looks("guide", "deleting everything takes it too", "guide none")?;
    it.test.tell("private-window")?;
    it.test.wait("private window")?;
    it.test.tell("private open HERE/steps")?;
    it.test.log.quiet(&it.test.dash, 2500);
    let there = it.gives("One", "Only this", "Bo")?;
    it.check("not in a private window", there.to_string(), "false");
    let Desk {
        home, test, checks, ..
    } = desk;
    test.end(&home.0)?;
    let mut checks = checks;
    let mut scan = crate::private::Scan::default();
    scan.look(&home.0, "/story", "Take <b>it</b> out")?;
    println!(
        "  has the page: {:?}, the steps: {:?}",
        scan.normal, scan.private
    );
    let finds = !scan.normal.is_empty();
    checks.push(("what is saved is found", finds.to_string(), "true"));
    let nowhere = scan.private.is_empty();
    checks.push(("the steps are written nowhere", nowhere.to_string(), "true"));
    Ok(checks)
}

fn picture(it: &Desk, name: &str) -> Result<()> {
    if let Some(folder) = std::env::var_os("DASH_TEST_PICTURES") {
        let (wide, dots) = it.hand.whole_picture()?;
        let file = std::path::Path::new(&folder).join(format!("{name}.bmp"));
        crate::pictures::save(&file, wide, &dots)?;
    }
    Ok(())
}

/// The companion is glad once when the last step is done, looks once at another theme, takes the
/// paper over from another one, and stays still when it is told to be quiet.
fn moods(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["steps", "story"])?;
    let it = &mut desk;
    let begin = [
        "test-hours day here",
        "companion cat",
        "select 1",
        "focus-page",
    ];
    it.test.run(&begin)?;
    it.test.log.quiet(&it.test.dash, 2500);
    let does = |it: &mut Desk| companions::seen(&mut it.test.dash, &mut it.test.log);
    it.gives("One", "Only this", "Bo")?;
    it.hand.press("Finish")?;
    let glad = companions::until(&mut it.test.dash, &mut it.test.log, "cheers").is_ok();
    it.check("glad about the last step", glad.to_string(), "true");
    it.test.log.quiet(&it.test.dash, 2500);
    let (.., now) = does(it)?;
    it.check("and calm again", (now != "cheers").to_string(), "true");

    // Another one takes the paper, which waits where it was.
    it.gives("Four", "Open the case", "Bo")?;
    it.does("Done")?;
    let (at, ..) = does(it)?;
    it.test.run(&["companion red-panda"])?;
    it.test.log.quiet(&it.test.dash, 250);
    picture(it, "moods-takes-over")?;
    it.looks("guide", "the step stays", "guide 2 of 4")?;
    it.test.log.quiet(&it.test.dash, 5000);
    let (then, ..) = does(it)?;
    let same = (then - at).abs() <= 4;
    it.check(
        "the new one stands where the paper was",
        same.to_string(),
        "true",
    );
    picture(it, "moods-has-taken")?;
    it.does("Clear these steps")?;

    // Quiet, in the settings.
    it.test.run(&["settings", "section 1"])?;
    it.test.log.quiet(&it.test.dash, 700);
    it.looks("lively", "at first", "lively usual")?;
    it.does("How lively it is: Quiet")?;
    it.looks("lively", "quiet", "lively quiet")?;
    picture(it, "moods-quiet")?;
    let (x, y, _) = does(it)?;
    let mut moved = 0;
    for _ in 0..3 {
        it.test.run(&["stroll"])?;
        it.test.log.quiet(&it.test.dash, 700);
        let (now_x, now_y, doing) = does(it)?;
        moved += i32::from((now_x, now_y) != (x, y) || doing != "resting");
    }
    it.check("it does not move", moved.to_string(), "0");
    it.does("How lively it is: Off")?;
    it.looks("lively", "off", "lively off")?;
    it.does("How lively it is: Usual")?;
    it.looks("lively", "usual again", "lively usual")?;
    it.does("How lively it is: Quiet")?;
    // It is still there after a new start, with everything it can do.
    let Desk {
        home,
        test,
        mut checks,
        ..
    } = desk;
    test.end(&home.0)?;
    let mut test = Test::start(port, &home.0, &["story"])?;
    let now = test.is("lively")?;
    checks.push(("quiet after a new start", now, "lively quiet"));
    test.end(&home.0)?;
    Ok(checks)
}

/// Trying a theme changes nothing until it is kept.
fn gallery(port: u16) -> Result<Checks> {
    const COLOR: (i32, i32) = (400, 12);
    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    let settings = [
        "theme dark",
        "accent 46a758",
        "look dusk",
        "companion owl",
        "coat 2",
    ];
    it.test.run(&settings)?;
    it.test.run(&["settings", "section 0"])?;
    it.test.log.quiet(&it.test.dash, 900);
    let color = |it: &Desk| {
        let (x, y) = it.hand.on_screen(COLOR.0, COLOR.1)?;
        it.hand.color(x, y)
    };
    let dusk = color(it)?;
    it.check(
        "it says which one is in use",
        it.there("Dusk. ")?.to_string(),
        "true",
    );
    it.does("Berry Post. ")?;
    it.looks("theme", "tried, not saved", "theme berry-post tried")?;
    it.lists("the bar is there", "You are trying Berry Post", "true")?;
    let berry = color(it)?;
    it.check(
        "the window looks like it",
        (berry != dusk).to_string(),
        "true",
    );
    picture(it, "gallery-trying")?;
    it.test.run(&["select 1", "focus-page"])?;
    it.lists("also on a page", "You are trying Berry Post", "true")?;
    it.does("button:Cancel")?;
    it.looks("theme", "cancelled", "theme dusk")?;
    it.check(
        "exactly as it was",
        (color(it)? == dusk).to_string(),
        "true",
    );
    it.lists("the bar is gone", "You are trying Berry Post", "false")?;

    // Another one after the first, other choices meanwhile, and Escape.
    it.test.run(&["select 2"])?;
    it.does("Gothic Midnight. ")?;
    it.does("Monsoon. ")?;
    it.test.run(&["theme light", "accent ff0000"])?;
    it.looks("theme", "the second one", "theme monsoon tried")?;
    it.hand.key(VK_ESCAPE.0)?;
    it.test.log.quiet(&it.test.dash, 600);
    it.looks("theme", "Escape cancels", "theme dusk")?;
    it.check(
        "side and accent too",
        (color(it)? == dusk).to_string(),
        "true",
    );

    // With the keyboard alone, and kept.
    it.does("Gothic Midnight. ")?;
    it.does("button:Keep theme")?;
    it.looks("theme", "kept", "theme gothic-midnight")?;
    it.lists(
        "the bar is gone again",
        "You are trying Gothic Midnight",
        "false",
    )?;
    it.does("Show themes: Pixel")?;
    it.lists("only those with pixels", "Monsoon. ", "false")?;
    it.lists("Berry Post is one", "Berry Post. ", "true")?;
    it.lists("Arcade is one", "Arcade. ", "true")?;
    it.does("Show themes: All")?;

    // dash ends by force while another one is tried.
    it.does("Berry Post. ")?;
    it.looks("theme", "tried again", "theme berry-post tried")?;
    let Desk {
        home,
        mut test,
        mut checks,
        ..
    } = desk;
    test.dash.running.child.kill()?;
    test.dash.running.child.wait()?;
    // Dropping the profile would delete what the next start has to find.
    let none = Profile(home.0.join("none"));
    std::mem::forget(std::mem::replace(&mut test.dash.running.profile, none));
    drop(test);
    let mut test = Test::start(port, &home.0, &[])?;
    let now = test.is("theme")?;
    checks.push(("the kept one is back", now, "theme gothic-midnight"));
    test.end(&home.0)?;
    Ok(checks)
}

/// The gallery with the keyboard alone, in a usual and in a small window.
fn tiles(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    it.test
        .run(&["theme dark", "look dash", "settings", "section 0"])?;
    it.does("Show themes: All")?;
    // Light, Dark, Pixel, and then the theme in use.
    for _ in 0..4 {
        it.hand.key(TAB)?;
    }
    let goes = |it: &mut Desk, keys: &[u16]| -> Result<()> {
        for &key in keys {
            it.hand.key(key)?;
            it.test.log.quiet(&it.test.dash, 120);
        }
        it.test.log.quiet(&it.test.dash, 500);
        Ok(())
    };
    // All of the tile that has the keyboard is in the window.
    let is_seen = |it: &mut Desk, name: &str| -> Result<String> {
        let ([_, top, _, bottom], ..) = it.hand.picture()?;
        let [_, from, _, to] = it.hand.find(name)?.place;
        Ok((from >= top + 40 && to <= bottom).to_string())
    };
    it.test.log.quiet(&it.test.dash, 500);
    it.looks("focus", "Tab reaches the theme in use", "focus Dash")?;
    goes(it, &[VK_RIGHT.0])?;
    it.looks("focus", "right", "focus Gothic Midnight")?;
    goes(it, &[VK_DOWN.0])?;
    it.looks("focus", "down, three in a row", "focus Neon Circuit")?;
    goes(it, &[VK_LEFT.0, VK_UP.0, VK_UP.0])?;
    it.looks("focus", "left and up, and no further", "focus Dash")?;
    goes(it, &[VK_DOWN.0; 6])?;
    it.looks("focus", "down to the last one", "focus Arcade")?;
    let seen = is_seen(it, "Arcade. ")?;
    it.check("which is in view", seen, "true");
    picture(it, "tiles-last")?;
    goes(it, &[VK_RETURN.0])?;
    it.looks("theme", "Enter tries it", "theme arcade tried")?;
    goes(it, &[TAB, VK_RETURN.0])?;
    it.looks("theme", "Tab and Enter keep it", "theme arcade")?;
    it.looks("focus", "and the gallery has the keyboard", "focus Arcade")?;
    let seen = is_seen(it, "Arcade. ")?;
    it.check("in view, now the first", seen, "true");
    goes(it, &[VK_RIGHT.0, VK_RETURN.0])?;
    it.looks("theme", "another one", "theme gothic-midnight tried")?;
    goes(it, &[VK_ESCAPE.0])?;
    it.looks("theme", "Escape goes back", "theme arcade")?;
    it.looks("focus", "the keyboard stays there", "focus Gothic Midnight")?;
    goes(it, &[TAB])?;
    it.looks("focus", "one Tab leaves the gallery", "focus control")?;

    it.test.run(&["resize 760 560"])?;
    it.does("Show themes: All")?;
    goes(it, &[TAB, TAB, TAB, TAB, VK_DOWN.0])?;
    it.looks("focus", "two in a row", "focus Berry Post")?;
    let seen = is_seen(it, "Berry Post. ")?;
    it.check("in view in a small window", seen, "true");
    goes(it, &[VK_DOWN.0; 8])?;
    it.looks("focus", "the last row there", "focus Dusk")?;
    let seen = is_seen(it, "Dusk. ")?;
    it.check("in view as well", seen, "true");
    picture(it, "tiles-small")?;
    desk.end()
}

/// Ctrl+F looks for the words that are selected, but never for what is in a field.
fn find_words(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["story", "words"])?;
    let it = &mut desk;
    const F: u16 = b'F' as u16;
    it.test.run(&["companion off", "select 1", "focus-page"])?;
    it.test.log.quiet(&it.test.dash, 800);
    it.hand.ctrl_key(F)?;
    it.test.log.quiet(&it.test.dash, 900);
    it.looks(
        "looks for",
        "the selected words",
        "looks for Only this part.",
    )?;
    it.looks("found", "are found", "found 1 of 1")?;
    it.looks("focus", "the field has the keyboard", "focus find")?;
    picture(it, "find-words")?;
    // They are marked, so typing replaces them.
    it.types("one")?;
    it.test.log.quiet(&it.test.dash, 500);
    it.looks("looks for", "typing replaces them", "looks for one")?;
    it.hand.key(VK_ESCAPE.0)?;
    it.test.log.quiet(&it.test.dash, 500);
    it.looks("focus", "Escape goes back to the page", "focus page")?;

    it.test.run(&["select 2", "focus-page"])?;
    it.test.log.quiet(&it.test.dash, 600);
    for (button, what, wanted) in [
        (
            "Nothing",
            "without a selection the last one",
            "looks for one",
        ),
        ("Two lines", "not two lines", "looks for one"),
        ("Password", "never a password", "looks for one"),
        ("Field", "nor what is in a field", "looks for one"),
        ("Editor", "nor in an editor", "looks for one"),
        ("Long", "nor half a page", "looks for one"),
        ("A few", "but a few words", "looks for blue door"),
    ] {
        it.hand.press(button)?;
        it.test.log.quiet(&it.test.dash, 300);
        it.hand.ctrl_key(F)?;
        it.test.log.quiet(&it.test.dash, 700);
        it.looks("looks for", what, wanted)?;
        println!("  {button}: {}", it.test.is("found")?);
        it.hand.key(VK_ESCAPE.0)?;
        it.test.log.quiet(&it.test.dash, 300);
    }
    // Two times the same key, while the bar is open.
    it.hand.press("A few")?;
    it.hand.ctrl_key(F)?;
    it.test.log.quiet(&it.test.dash, 700);
    it.looks("found", "both are counted", "found 1 of 2")?;
    let shown = it.test.is("shown")?;
    let clean = !shown.contains("blue") && !it.test.is("words")?.contains("blue");
    it.check("no other field has them", clean.to_string(), "true");
    let copied = it.test.is("copied")?;
    it.check(
        "nor what is copied",
        copied.contains("blue").to_string(),
        "false",
    );
    desk.end()
}

/// The search begins at the words that are selected, in whatever way they were, and not at another
/// place with the same words.
fn find_from(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["find-from"])?;
    let it = &mut desk;
    it.test.run(&["companion off", "focus-page"])?;
    let mut wrong = Vec::new();
    for name in [
        "exact 1", "exact 2", "exact 3", "exact 4", "exact 5", "space 2", "space 3", "before 2",
        "before 5", "block 1", "block 4",
    ] {
        it.hand.press(name)?;
        it.test.log.quiet(&it.test.dash, 300);
        it.hand.ctrl_key(b'F'.into())?;
        it.test.log.quiet(&it.test.dash, 900);
        let seen = format!("{}, {}", it.test.is("looks for")?, it.test.is("found")?);
        println!("  {name}: {seen}");
        let number = name.chars().last().unwrap_or_default();
        if seen != format!("looks for green gate, found {number} of 5") {
            wrong.push(format!("{name}: {seen}"));
        }
        it.hand.key(VK_ESCAPE.0)?;
        it.test.log.quiet(&it.test.dash, 300);
    }
    it.check("places that are wrong", wrong.join("; "), "");
    desk.end()
}

fn zoom(port: u16) -> Result<Checks> {
    const UP: [u32; 9] = [110, 125, 150, 175, 200, 250, 300, 400, 500];
    const DOWN: [u32; 16] = [
        400, 300, 250, 200, 175, 150, 125, 110, 100, 90, 80, 75, 67, 50, 33, 25,
    ];
    let mut desk = Desk::new(port, &["keys"])?;
    let it = &mut desk;
    // What dash says, what its menu says, and how large the page is.
    let size = |it: &mut Desk| -> Result<String> {
        it.test.log.quiet(&it.test.dash, 450);
        let dash = it.test.is("zoom")?;
        let menu = it.hand.look("Reset zoom")?.map(|thing| thing.name);
        let menu = menu.unwrap_or("closed".into());
        let tab = it.test.active()?;
        let page = it.test.log.title(tab);
        let page = page.rsplit(' ').next().unwrap_or_default().to_owned();
        Ok(format!("{dash}, {menu}, {page}"))
    };
    it.hand.press("button:Menu")?;
    let mut wrong = Vec::new();
    for (name, steps) in [("Zoom in", &UP[..]), ("Zoom out", &DOWN[..])] {
        for step in steps {
            it.hand.press(name)?;
            let seen = size(it)?;
            if seen != format!("zoom {step}, Reset zoom, now {step}%, {step}") {
                wrong.push(format!("{step}: {seen}"));
            }
        }
    }
    it.check("steps that are wrong", wrong.join("; "), "");
    it.test
        .run(&["keys escape", "go http://localhost:PORT/keys"])?;
    it.test.log.quiet(&it.test.dash, 700);
    let seen = size(it)?;
    it.check("another site", seen, "zoom 100, closed, 100");
    let place = it.hand.on_screen(600, 500)?;
    it.hand.zoom_wheel(place.0, place.1, 120)?;
    let seen = size(it)?;
    let turned = seen != "zoom 100, closed, 100" && {
        let parts: Vec<_> = seen.split(", ").collect();
        parts[0].strip_prefix("zoom ") == Some(parts[2])
    };
    println!("the wheel with Ctrl: {seen}");
    it.check("the wheel with Ctrl", turned.to_string(), "true");
    it.test.run(&["open HERE/keys"])?;
    it.test.log.quiet(&it.test.dash, 900);
    let first = size(it)?;
    it.check("the first site, in a new tab", first, "zoom 25, closed, 25");

    let Desk {
        home, test, checks, ..
    } = desk;
    test.end(&home.0)?;
    let test = Test::start(port, &home.0, &["keys"])?;
    let hand = Hand::new(test.dash.running.id())?;
    let mut desk = Desk {
        home,
        test,
        hand,
        checks,
    };
    let it = &mut desk;
    it.test.log.quiet(&it.test.dash, 900);
    let again = size(it)?;
    it.check("after a restart", again, "zoom 25, closed, 25");
    it.test.run(&["open http://localhost:PORT/keys"])?;
    it.test.log.quiet(&it.test.dash, 900);
    let other = size(it)?;
    it.check(
        "the other one after a restart",
        (other == seen).to_string(),
        "true",
    );
    desk.end()
}

/// A private window has closed. dash still knows what its pages use, and acts on it.
fn closed(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article", "story"])?;
    let it = &mut desk;
    it.test.run(&["companion cat", "memory-limit 8192"])?;
    it.test.tell("private-window")?;
    it.test.wait("private window")?;
    it.test.run(&["private open HERE/article?private"])?;
    it.test.log.quiet(&it.test.dash, 2500);
    it.test.run(&["private quit"])?;
    it.test.log.quiet(&it.test.dash, 3000);
    // These have never been measured before.
    it.test
        .run(&["open HERE/links", "open HERE/wake", "tasks"])?;
    it.test.log.quiet(&it.test.dash, 7000);
    let line = it.hand.look("list:links, ")?.map(|thing| thing.name);
    let line = line.unwrap_or("no line".into());
    println!("{line}");
    let known = line.contains(" MB, processor ") && !line.contains(" 0 MB");
    it.check(
        "the task manager knows a new page",
        known.to_string(),
        "true",
    );
    let whole = it.hand.look("list:All of dash, ")?.map(|thing| thing.name);
    println!("{whole:?}");

    it.test.run(&["test-care 1"])?;
    let there = companions::until(&mut it.test.dash, &mut it.test.log, "at-the-heavy-tab");
    it.check(
        "the companion offers a new page",
        there.is_ok().to_string(),
        "true",
    );
    it.test.run(&["companion off", "theme dark"])?;
    it.test.tell("budget")?;
    let budget = it.test.wait("budget")?;
    let used = budget.split(' ').nth(1).and_then(|used| used.parse().ok());
    let used: u32 = used.unwrap_or(0);
    println!("{budget}");
    it.test.tell(&format!("memory-limit {}", used.min(64)))?;
    let slept = |line: &str| line.starts_with("slept ") && line.ends_with("unloaded");
    let limit = Duration::from_secs(60);
    let slept = it
        .test
        .log
        .wait_until(&it.test.dash, "a page to go", limit, slept);
    it.check(
        "the limit unloads a page",
        slept.is_ok().to_string(),
        "true",
    );
    let log = it.test.dash.full_log();
    let bad = ["not measured", "did not take a setting", "0x8007139F"];
    let bad = log
        .lines()
        .filter(|line| bad.iter().any(|it| line.contains(it)));
    let bad: Vec<_> = bad.take(2).collect();
    it.check("complaints of the engine", bad.join("; "), "");
    desk.end()
}

/// The same profile, after dash was closed.
fn again(desk: Desk, port: u16) -> Result<Desk> {
    let Desk {
        home, test, checks, ..
    } = desk;
    test.end(&home.0)?;
    let test = Test::start(port, &home.0, &[])?;
    let hand = Hand::new(test.dash.running.id())?;
    Ok(Desk {
        home,
        test,
        hand,
        checks,
    })
}

/// Pages of dash itself are tabs like others.
fn own_pages(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    it.test.run(&["companion off", "history", "settings"])?;
    it.try_out("a section", &["Privacy"], "screen", "screen Settings")?;
    let mut desk = again(desk, port)?;
    let it = &mut desk;
    it.test.log.quiet(&it.test.dash, 700);
    let front = it.test.is("screen")?;
    it.check("the page that was in front", front, "screen Settings");
    let section = it.there("Site permissions")? || it.there("button:Review")?;
    it.check("at the section that was open", section.to_string(), "true");
    // A page of dash makes no sound, a site can.
    for (what, tab, wanted) in [
        ("Mute tab for Settings", "tab:Settings", "false"),
        ("Mute tab for a site", "tab:Article", "true"),
    ] {
        it.hand.press_with(tab, Button::Right)?;
        it.test.log.quiet(&it.test.dash, 300);
        let offered = it.there("Mute tab")?;
        it.check(what, offered.to_string(), wanted);
        it.test.run(&["keys escape"])?;
        it.test.log.quiet(&it.test.dash, 300);
    }
    it.try_out("another one", &["tab:History"], "screen", "screen History")?;
    let filled = it.there("link:Article")?;
    it.check("with its list", filled.to_string(), "true");
    it.try_out("and back", &["tab:Settings"], "screen", "screen Settings")?;
    it.try_out(
        "a shortcut there",
        &["Privacy"],
        "screen",
        "screen Settings",
    )?;
    it.hand.ctrl_key(0x4C)?;
    it.test.log.quiet(&it.test.dash, 300);
    let focus = it.test.is("focus")?;
    it.check("Ctrl+L", focus, "focus address");
    desk.end()
}

/// The companion naps beside a tab that has just gone to sleep. It must not lie on a number, neither
/// on that of the tab nor on the one above.
fn nap(port: u16) -> Result<Checks> {
    let mut checks = Checks::new();
    for (kind, seen, clear) in [
        ("cat", "the cat is there", "the cat covers no number"),
        (
            "red-panda",
            "the red panda is there",
            "nor does the red panda",
        ),
        ("rhino", "the rhino is there", "nor the rhino"),
        ("owl", "the owl is there", "nor the owl"),
    ] {
        let home = Profile::new()?;
        let times = ["--suspend-after", "2", "--unload-after", "600"];
        let mut test = Test::start_with(port, &home.0, &times)?;
        test.run(&[&format!("companion {kind}")])?;
        test.tell("open HERE/article")?;
        test.wait("loaded 2")?;
        test.tell("open HERE/story")?;
        test.wait("slept 2")?;
        let hand = Hand::new(test.dash.running.id())?;
        // It is often there before the number.
        let end = std::time::Instant::now() + Duration::from_secs(20);
        while hand.look("tab:Article, asleep, about")?.is_none() {
            ensure!(std::time::Instant::now() < end, "there is no number");
            test.log.quiet(&test.dash, 50);
        }
        // It moves aside at once, and not when it has finished what it does.
        test.log.quiet(&test.dash, 300);
        let mut naps = Vec::new();
        for _ in 0..12 {
            naps.push(hand.picture()?);
            test.log.quiet(&test.dash, 250);
        }
        let row = hand.find("tab:Article")?.place;
        // "Asleep", and what all of them save.
        let head = [row[0], row[1] - 26, row[2], row[1]];
        test.run(&["companion off"])?;
        test.log.quiet(&test.dash, 800);
        let ([left, top, ..], wide, empty) = hand.picture()?;
        let differ = |[x0, y0, x1, y1]: [i32; 4], nap: &[u32]| {
            let dots =
                (y0 - top..y1 - top).flat_map(|y| (x0 - left..x1 - left).map(move |x| (x, y)));
            let dots = dots.map(|(x, y)| (y * wide + x) as usize);
            dots.filter(|&at| nap[at] != empty[at]).count()
        };
        // "~12 MB" at the right end.
        let number = [row[2] - 42, row[1], row[2], row[3]];
        let there = naps.iter().map(|nap| differ(row, &nap.2)).max();
        let covered = naps
            .iter()
            .map(|nap| differ(number, &nap.2) + differ(head, &nap.2));
        let covered = covered.max().unwrap_or_default();
        println!("  {kind}: {there:?} dots in the row, {covered} on the numbers");
        if let Ok(folder) = std::env::var("DASH_SAVE") {
            let file = std::path::Path::new(&folder).join(format!("nap-{kind}.bmp"));
            crate::pictures::save(&file, wide, &naps[0].2)?;
        }
        checks.push((seen, (there > Some(60)).to_string(), "true"));
        checks.push((clear, (covered == 0).to_string(), "true"));
        test.end(&home.0)?;
    }
    Ok(checks)
}

/// The wheel over a long page of dash.
fn scrolling(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    it.test.run(&["companion off", "settings"])?;
    it.try_out("a long section", &["Look"], "screen", "screen Settings")?;
    let top = |it: &Desk, name: &str| anyhow::Ok(it.hand.find(name)?.place[1]);
    let (mark, section) = ("Gothic Midnight. ", "Privacy");
    let (before, beside) = (top(it, mark)?, top(it, section)?);
    let (x, y) = it.hand.find(mark)?.middle();
    it.hand.wheel(x, y, -120)?;
    let mut steps = vec![before];
    let end = std::time::Instant::now() + Duration::from_millis(500);
    while std::time::Instant::now() < end {
        if let Some(thing) = it.hand.look(mark)?
            && steps.last() != Some(&thing.place[1])
        {
            steps.push(thing.place[1]);
        }
    }
    println!("the page was at {steps:?}");
    let after = top(it, mark)?;
    it.check("one notch moves it", (before - after).to_string(), "100");
    let glides = steps.is_sorted_by(|a, b| a > b) && steps.len() > 2;
    it.check("it glides there", glides.to_string(), "true");
    let same = top(it, section)? == beside;
    it.check("the list of sections stays", same.to_string(), "true");

    // The other way before it has come to rest.
    it.hand.wheel(x, y, -120)?;
    std::thread::sleep(Duration::from_millis(40));
    it.hand.wheel(x, y, 120)?;
    it.test.log.quiet(&it.test.dash, 500);
    let back = top(it, mark)? <= after + 100 && top(it, mark)? >= after;
    it.check("turned round on the way", back.to_string(), "true");

    let here = top(it, mark)?;
    it.try_out("another section", &["Privacy"], "screen", "screen Settings")?;
    it.try_out("and back", &["Look"], "screen", "screen Settings")?;
    let same = top(it, mark)? == here;
    it.check("it is where it was", same.to_string(), "true");
    desk.end()
}

/// A page that does not answer is asked to close, and then its engine crashes.
fn crashed(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article", "hang"])?;
    let it = &mut desk;
    it.test.run(&["companion off", "select 2"])?;
    let field = it.hand.on_screen(300, 70)?;
    it.hand.press_at(field.0, field.1, Button::Left)?;
    it.hand.key(u16::from(b'A'))?;
    it.test.wait("title 2 hanging")?;
    it.test.log.quiet(&it.test.dash, 400);
    it.test.tell("close 2")?;
    it.test.tell("test-fail page")?;
    it.test.log.quiet(&it.test.dash, 3000);
    let tabs = it.test.is("tab ")?;
    it.check(
        "the tab is closed after its page crashed",
        tabs,
        "tab 1 of 1",
    );
    desk.end()
}

/// One press on "Reload page" brings a crashed page back: a slow one, one that comes together with
/// the pointer, and with the keyboard in the page before.
fn reload_crashed(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article", "story"])?;
    let it = &mut desk;
    it.test.run(&["companion off", "select 1"])?;
    let page = it.hand.find("Article - Web content")?.middle();
    for time in 0..12 {
        let (slow, wait) = (time % 2 == 0, [100, 1000, 3000][time / 2 % 3]);
        it.hand.arrive(page.0, page.1, Button::Left, 1)?;
        it.test.log.quiet(&it.test.dash, 300);
        it.test.tell("test-fail page")?;
        let end = std::time::Instant::now() + Duration::from_secs(10);
        while !it.there("button:Reload page")? && std::time::Instant::now() < end {
            it.test.log.quiet(&it.test.dash, 50);
        }
        it.test.log.quiet(&it.test.dash, wait);
        let (x, y) = it.hand.find("button:Reload page")?.middle();
        if slow {
            it.hand.press_at(x, y, Button::Left)?;
        } else {
            it.hand.arrive(x, y, Button::Left, 1)?;
        }
        it.test.log.quiet(&it.test.dash, 2500);
        let back = !it.there("button:Reload page")? && it.there("Article - Web content")?;
        println!("slow {slow}, {wait} ms after the crash: back {back}");
        it.check("one press", back.to_string(), "true");
    }
    desk.end()
}

/// The first steps ask about ads, download nothing before the answer, and can be left.
fn welcome(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    // Not the real file, so nothing is installed from here.
    let wrong = format!("blocker-address http://127.0.0.1:{port}/article");
    it.test.run(&["companion off", &wrong, "new-tab"])?;
    let asked = |it: &mut Desk| {
        let seen = it.test.log.0.iter();
        seen.filter(|line| line.starts_with("blocking ")).count()
    };
    for name in ["button:Next", "button:Next"] {
        it.hand.press(name)?;
        it.test.log.quiet(&it.test.dash, 500);
    }
    let there = it.there("Yes, block them")?;
    it.check("it asks about ads", there.to_string(), "true");
    let before = asked(it);
    it.check("and has not downloaded anything", before.to_string(), "0");
    // Without touching anything: "Yes" is chosen.
    it.hand.press("button:Next")?;
    it.test.wait("blocking ")?;
    it.test.log.quiet(&it.test.dash, 500);
    let told = it.there("Ad blocking is off")?;
    it.check(
        "it tells that the file was not right",
        told.to_string(),
        "true",
    );
    let skip = it.there("button:Skip")? || it.there("button:Start browsing")?;
    it.check("the last step can be left", skip.to_string(), "true");
    let mut checks = desk.end()?;

    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    it.test.run(&["companion off", &wrong, "new-tab"])?;
    for name in [
        "button:Next",
        "button:Next",
        "No, leave pages",
        "button:Next",
    ] {
        it.hand.press(name)?;
        it.test.log.quiet(&it.test.dash, 500);
    }
    it.test.log.quiet(&it.test.dash, 1500);
    let after = asked(it);
    it.check("\"No\" downloads nothing", after.to_string(), "0");
    checks.extend(desk.end()?);

    // Chrome is still open: what can be done about it is in view, without scrolling.
    let (home, others) = (Profile::new()?, Profile::new()?);
    let running = crate::moving::some_browsers(&others.0, 100)?;
    let from = others.0.display().to_string();
    let test = Test::start_with(port, &home.0, &["--browsers-from", &from])?;
    let hand = Hand::new(test.dash.running.id())?;
    let mut desk = Desk {
        home,
        test,
        hand,
        checks: Checks::new(),
    };
    let it = &mut desk;
    it.test.run(&["companion off"])?;
    for name in [
        "button:Next",
        "button:Next",
        "No, leave pages",
        "button:Next",
    ] {
        it.hand.press(name)?;
        it.test.log.quiet(&it.test.dash, 500);
    }
    for (what, name, wanted) in [
        ("Chrome is still open", "Look at Chrome, Home", "Locked"),
        ("\"Try again\" is in view", "button:Try again", "Locked"),
        (
            "so is the way without tabs",
            "Bring the rest without",
            "Did not come: Chrome was still open",
        ),
    ] {
        it.hand.press(name)?;
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut seen = String::new();
        while !seen.contains(wanted) && std::time::Instant::now() < end {
            seen = it.test.log.wait_long(&it.test.dash, "moving ", 20)?;
        }
        it.check(what, seen.contains(wanted).to_string(), "true");
    }
    drop(running);
    checks.extend(desk.end()?);
    Ok(checks)
}

/// What was typed stays, and one row of a list is marked.
fn words(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    // At night it sleeps, and also when nobody has used the PC for a while.
    it.test
        .run(&["test-hours day here", "companion cat", "new-tab"])?;
    it.try_out(
        "the welcome ends",
        &["button:Skip"],
        "welcome",
        "welcome false",
    )?;
    // The companion goes from the panel of the welcome to the search box, and not past it.
    let after = companions::until(&mut it.test.dash, &mut it.test.log, "resting")?;
    it.test.run(&["close 2", "new-tab"])?;
    let usual = companions::until(&mut it.test.dash, &mut it.test.log, "resting")?;
    println!("the companion is at {after:?}, and usually at {usual:?}");
    let same = after.0.abs_diff(usual.0) < 8 && after.1.abs_diff(usual.1) < 8;
    it.check("the companion after the welcome", same.to_string(), "true");
    it.test.run(&["companion off"])?;
    // First in the search box, then in the address bar as well.
    for (box_, about, wanted) in [
        ("search", "words", "words ab"),
        ("address", "shown", "shown ab"),
    ] {
        if box_ == "address" {
            it.hand.ctrl_key(0x4C)?;
            it.test.log.quiet(&it.test.dash, 300);
        }
        let focus = it.test.is("focus")?;
        it.hand.key(0x41)?;
        it.hand.key(0x42)?;
        it.test.log.quiet(&it.test.dash, 300);
        let typed = it.test.is(about)?;
        println!("{focus}, {typed}");
        it.check("typed", typed, wanted);
        it.try_out("another tab", &["tab:Article"], "tab ", "tab 1 of 2")?;
        it.try_out("and back", &["tab:New tab"], about, wanted)?;
    }

    it.test.run(&["select 1"])?;
    it.hand.press("button:Menu")?;
    it.test.log.quiet(&it.test.dash, 300);
    // The pointer, and then the keys: they go on from the row below it.
    let (x, y) = it.hand.find("row:History")?.middle();
    it.hand.point(x - 3, y)?;
    it.hand.point(x, y)?;
    std::thread::sleep(Duration::from_millis(100));
    it.hand.key(DOWN)?;
    it.hand.key(0x26)?;
    it.hand.key(ENTER)?;
    it.test.log.quiet(&it.test.dash, 400);
    let screen = it.test.is("screen")?;
    it.check("keys go on from the pointer", screen, "screen History");
    desk.end()
}

/// What people do with the address bar and other text fields without thinking.
fn fields(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article", "story"])?;
    let it = &mut desk;
    it.test.run(&["companion off", "select 1"])?;
    let page = format!("http://127.0.0.1:{port}/article");
    let (x, y) = it.hand.find("button:Reload")?.middle();
    // On the words of the address, and behind them.
    let (at, behind) = ((x + 205, y), (x + 320, y));
    let shown = |it: &mut Desk| -> Result<String> {
        it.test.log.quiet(&it.test.dash, 250);
        let shown = it.test.is("shown")?;
        Ok(shown.trim_start_matches("shown").trim().to_owned())
    };
    let kind = |text: &str| match text {
        "x" => "all",
        _ if text == page => "nothing",
        _ if text.len() == page.len() + 1 => "a place",
        _ if text.contains('x') && text.starts_with("http") => "a part",
        _ => "something else",
    };
    // Letters replace what is selected, so they show what that was.
    for (what, times, wanted) in [
        ("the first click selects the address", vec![1], "all"),
        ("the second places the cursor", vec![1, 1], "a place"),
        ("a double click selects a word", vec![2], "a part"),
        ("three clicks select all", vec![1, 3], "all"),
    ] {
        it.hand.press("tab:A story")?;
        it.hand.press("tab:Article")?;
        // Long enough between them that they are not one double click.
        for times in times {
            it.test.log.quiet(&it.test.dash, 700);
            it.hand.tap(at.0, at.1, Button::Left, times)?;
        }
        it.hand.key(0x58)?;
        let seen = shown(it)?;
        println!("{what}: {seen}");
        it.check(what, kind(&seen).into(), wanted);
        // The suggestions and the text go, and then the bar loses the keyboard.
        it.hand.key(ESCAPE)?;
        let back = (shown(it)? == page).to_string();
        it.check("Escape brings the address back", back, "true");
    }
    it.hand.press("tab:A story")?;
    it.hand.press("tab:Article")?;
    it.hand.press_at(at.0, at.1, Button::Left)?;
    it.hand.key(0x58)?;
    let slow = kind(&shown(it)?);
    it.check("a slow click selects it as well", slow.into(), "all");
    it.hand.key(ESCAPE)?;
    it.hand.key(ESCAPE)?;
    it.hand.press("tab:A story")?;
    it.hand.press("tab:Article")?;
    it.hand.drag((at.0 + 50, y), (at.0 + 5, y))?;
    it.hand.key(0x58)?;
    let dragged = shown(it)?;
    println!("dragging: {dragged}");
    it.check("dragging selects a part", kind(&dragged).into(), "a part");
    // Typed letters are one step, and taken back together.
    it.hand.key(0x59)?;
    it.hand.ctrl_key(0x5A)?;
    let undone = (shown(it)? == page).to_string();
    it.check("Ctrl+Z", undone, "true");
    it.hand.ctrl_key(0x59)?;
    let redone = kind(&shown(it)?);
    it.check("Ctrl+Y", redone.into(), "a part");
    it.hand.key(ESCAPE)?;
    it.hand.key(ESCAPE)?;

    // The menu.
    it.test
        .run(&["test-copied one two", "select 2", "select 1"])?;
    it.hand.tap(at.0, at.1, Button::Right, 1)?;
    it.test.log.quiet(&it.test.dash, 300);
    let rows = it.hand.things()?;
    let mut missing = Vec::new();
    for row in ["Undo", "Cut", "Copy", "Paste", "Paste and go", "Select all"] {
        if !rows.iter().any(|it| it.name.starts_with(row)) {
            missing.push(row);
        }
    }
    it.check("the menu misses", format!("{missing:?}"), "[]");
    it.try_out(
        "a menu keeps the keyboard there",
        &[],
        "focus",
        "focus address",
    )?;
    it.hand.press("row:Copy")?;
    it.test.log.quiet(&it.test.dash, 300);
    let copied = it.test.is("copied")?.ends_with(&page).to_string();
    it.check("Copy takes the whole address", copied, "true");
    it.test.run(&["test-copied one two"])?;
    it.hand.press_at(behind.0, y, Button::Right)?;
    it.try_out("Paste", &["row:Select all"], "menu", "menu false")?;
    it.hand.press_at(behind.0, y, Button::Right)?;
    it.try_out("Paste", &["row:Paste"], "shown", "shown one two")?;
    it.hand.press_at(behind.0, y, Button::Right)?;
    let undo = it.hand.press("row:Undo").map(drop);
    let undone = undo.is_ok() && shown(it)? == page;
    it.check("Undo in the menu", undone.to_string(), "true");
    it.hand.key(ESCAPE)?;
    it.test
        .run(&[&format!("test-copied http://127.0.0.1:{port}/story")])?;
    it.hand.press_at(at.0, y, Button::Right)?;
    it.hand.press("row:Paste and go")?;
    it.test.log.quiet(&it.test.dash, 1500);
    let story = shown(it)?.ends_with("/story").to_string();
    it.check("Paste and go", story, "true");

    // The search box of a new tab.
    it.test.run(&["test-copied old", "new-tab"])?;
    if it.there("button:Skip")? {
        it.hand.press("button:Skip")?;
    }
    it.test.log.quiet(&it.test.dash, 400);
    it.hand.key(0x41)?;
    it.hand.key(0x42)?;
    // The lower of the two buttons is the one in the search box.
    let buttons = it.hand.things()?;
    let buttons = buttons
        .iter()
        .filter(|it| it.name.starts_with("Search with"));
    let low = buttons.map(|it| it.middle()).max_by_key(|it| it.1);
    let (x, y) = low.context("no search box")?;
    let x = x + 24;
    it.hand.tap(x, y, Button::Left, 2)?;
    it.hand.key(0x43)?;
    it.try_out("a double click in the search box", &[], "words", "words c")?;
    it.hand.press_at(x, y, Button::Right)?;
    it.try_out(
        "Select all there",
        &["row:Select all"],
        "menu",
        "menu false",
    )?;
    it.hand.press_at(x, y, Button::Right)?;
    it.try_out("Cut there", &["row:Cut"], "words", "words ")?;
    it.try_out("is copied", &[], "copied", "copied c")?;
    it.hand.press_at(x, y, Button::Right)?;
    it.try_out("Undo there", &["row:Undo"], "words", "words c")?;
    it.hand.key(ESCAPE)?;

    // The find bar, where nothing can be opened.
    it.test
        .run(&["select 1", "focus-page", "keys ctrl-f", "test-copied word"])?;
    let (x, y) = it.hand.find("button:Previous match")?.middle();
    let x = x - 160;
    it.hand.press_at(x, y, Button::Right)?;
    it.test.log.quiet(&it.test.dash, 300);
    let go = it.there("row:Paste and go")?.to_string();
    it.check("no Paste and go in the find bar", go, "false");
    it.try_out("but Paste", &["row:Paste"], "menu", "menu false")?;
    desk.end()
}

/// The user's own "Sleep now", which only asks if something of theirs would end.
fn sleeping(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["hum"])?;
    let it = &mut desk;
    it.test.run(&["companion off", "focus-page"])?;
    // The number is the one of the tab. Whether it slept, within what "at once" means here.
    let sleep = |it: &mut Desk, tab: &str| -> Result<()> {
        it.hand.press_with(tab, Button::Right)?;
        it.hand.press("row:Sleep now")?;
        Ok(())
    };
    let slept = |it: &mut Desk, number: usize| {
        it.test.log.quiet(&it.test.dash, 2500);
        let says = format!("slept {number} ");
        let line = it.test.log.0.iter().rfind(|line| line.starts_with(&says));
        line.map_or("awake".into(), |line| line[says.len()..].to_owned())
    };
    it.hand.key(0x41)?;
    it.test.wait("audio 1 started")?;
    it.test.tell("open HERE/typed")?;
    it.test.wait("loaded 2 true")?;
    sleep(it, "tab:hum")?;
    let seen = slept(it, 1);
    println!("playing: {seen}");
    it.check(
        "a tab that plays sleeps",
        (seen != "awake").to_string(),
        "true",
    );
    let silent = it.test.log.0.iter().any(|it| it == "audio 1 stopped");
    it.check("and is silent", silent.to_string(), "true");

    // The minute after a sound is for when dash decides by itself.
    it.test.tell("open HERE/hum?short")?;
    it.test.wait("loaded 3 true")?;
    it.test.run(&["focus-page"])?;
    it.hand.key(0x41)?;
    it.test.wait("audio 3 started")?;
    it.test.wait("audio 3 stopped")?;
    it.test.run(&["select 2", "close 1"])?;
    sleep(it, "tab:hum")?;
    let seen = slept(it, 3);
    println!("just silent: {seen}");
    it.check(
        "a tab that has just played",
        (seen != "awake").to_string(),
        "true",
    );

    // Text that was not sent.
    it.test.run(&["focus-page"])?;
    it.hand.key(0x42)?;
    it.hand.key(0x43)?;
    it.test.tell("open HERE/call")?;
    it.test.wait("title 4 call connected")?;
    sleep(it, "tab:text")?;
    let seen = slept(it, 2);
    it.check("unsent text keeps it awake", seen, "awake");
    it.try_out("dash asks", &[], "notice", "notice true")?;
    it.hand.press("button:Put to sleep")?;
    let seen = slept(it, 2);
    it.check("the user's yes", seen, "suspended");
    it.try_out("the question is gone", &[], "notice", "notice false")?;
    it.hand.press("tab:text")?;
    it.test.log.quiet(&it.test.dash, 1200);
    let text = it.test.log.title(2);
    it.check("the text is still there", text, "text bc");

    // A call.
    sleep(it, "tab:call")?;
    let seen = slept(it, 4);
    it.check("a call goes on", seen, "awake");
    it.hand.press("button:Dismiss")?;
    let seen = slept(it, 4);
    it.check("also after a no", seen, "awake");
    sleep(it, "tab:call")?;
    it.hand.press("button:Put to sleep")?;
    let seen = slept(it, 4);
    it.check("until the user says yes", seen, "unloaded");

    // A download goes on without its page.
    it.test.tell("open HERE/download")?;
    it.test.wait("download 5 started")?;
    it.hand.press("tab:text")?;
    sleep(it, "tab:download")?;
    let seen = slept(it, 5);
    it.check("a page that downloads", seen, "suspended");
    // It takes 34 seconds.
    it.test.log.quiet(&it.test.dash, 30_000);
    let done = it.test.wait("download 5 finished")?;
    it.check(
        "the download comes to its end",
        done,
        "download 5 finished true",
    );

    // The menu says what is true now.
    it.test.tell("open HERE/article")?;
    it.test.wait("loaded 6 true")?;
    it.test.run(&["select 2"])?;
    it.hand.press_with("tab:Article", Button::Right)?;
    it.test.log.quiet(&it.test.dash, 300);
    let before = it.there("row:Sleep now")?;
    it.test.run(&["sleep 6"])?;
    let seen = slept(it, 6);
    println!("{seen}");
    let after = it.there("row:Sleep now")?;
    it.check(
        "an open menu follows",
        format!("{before} {after}"),
        "true false",
    );
    it.try_out("and stays open", &[], "menu", "menu true")?;
    desk.end()
}

/// What people do without thinking.
fn basics(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["basics"])?;
    let it = &mut desk;
    it.test.run(&["companion off"])?;
    let page = it.hand.find("basics - Web content")?.place;
    let at = |x: i32, y: i32| (page[0] + x, page[1] + y);
    let settle = |it: &mut Desk| {
        it.test.log.quiet(&it.test.dash, 1200);
    };
    let names = |it: &mut Desk, x: i32, y: i32| -> Result<Vec<String>> {
        let (x, y) = at(x, y);
        it.hand.press_at(x, y, Button::Right)?;
        it.test.log.quiet(&it.test.dash, 900);
        let rows = it.hand.page_menu()?.into_iter();
        Ok(rows.map(|it| it.name).collect())
    };
    let away = |it: &mut Desk| -> Result<()> {
        it.hand.key(ESCAPE)?;
        it.test.log.quiet(&it.test.dash, 300);
        Ok(())
    };
    for (what, x, y, wanted) in [
        (
            "the menu of a page",
            400,
            500,
            "Back, Refresh, Save as, Print",
        ),
        (
            "of a link",
            60,
            32,
            "Open link in new tab, Open link in private window, Save link as, Copy link",
        ),
        (
            "of a picture",
            50,
            100,
            "Open image in new tab, Save image as, Copy image, Copy image link",
        ),
        (
            "of a field",
            80,
            222,
            "Emoji, Undo, Cut, Copy, Paste, Paste as plain text, Select all, Writing direction",
        ),
    ] {
        let mut rows = names(it, x, y)?;
        rows.retain(|it| it != "More tools" && it != "Inspect" && it != "Redo");
        it.check(what, rows.join(", "), wanted);
        away(it)?;
    }

    // The menu of a link.
    names(it, 60, 32)?;
    let pressed = it.hand.press_page_row("Open link in new tab");
    settle(it);
    let tabs = it.test.is("tab ")?;
    it.check(
        "a link opens in a new tab behind this one",
        format!("{pressed:?}, tab {tabs}"),
        "Ok(()), tab tab 1 of 2",
    );
    if pressed.is_err() {
        away(it)?;
    }
    names(it, 50, 100)?;
    let pressed = it.hand.press_page_row("Open image in new tab");
    settle(it);
    let tabs = it.test.is("tab ")?;
    it.check(
        "a picture too",
        format!("{pressed:?}, {tabs}"),
        "Ok(()), tab 1 of 3",
    );
    if pressed.is_err() {
        away(it)?;
    }
    let (x, y) = at(60, 172);
    it.hand.tap(x, y, Button::Left, 2)?;
    names(it, 60, 172)?;
    let pressed = it.hand.press_page_row("Search for “Somewords”");
    settle(it);
    let shown = it.test.is("at ")?;
    it.check(
        "selected words are searched for",
        format!("{pressed:?}, {}", shown.contains("q=Somewords")),
        "Ok(()), true",
    );
    if pressed.is_ok() {
        it.test.run(&["close-tab"])?;
    } else {
        away(it)?;
    }
    // It lies over the others, so it is the last.
    let windows = |it: &Desk| crate::place::windows_of(&[it.hand.process()]).len();
    let before = windows(it);
    names(it, 60, 32)?;
    let pressed = it.hand.press_page_row("Open link in private window");
    settle(it);
    let news = windows(it) > before;
    it.check(
        "a private window",
        format!("{pressed:?}, {news}"),
        "Ok(()), true",
    );
    if pressed.is_err() {
        away(it)?;
    }
    desk.end()
}

/// Keys that work the same in all browsers, pressed while the page has the keyboard, and then
/// while dash has it.
fn everyday_keys(port: u16) -> Result<Checks> {
    const CTRL: u16 = 0x11;
    const SHIFT: u16 = 0x10;
    const ALT: u16 = 0x12;
    /// The keys, what is said of dash afterwards, and what that is.
    type Step = (
        &'static str,
        &'static [u16],
        u16,
        &'static str,
        &'static str,
    );
    const STEPS: [Step; 23] = [
        ("Alt+Left", &[ALT], 0x25, "at ", "basics"),
        ("Alt+Right", &[ALT], 0x27, "at ", "story"),
        ("the key for back", &[], 0xA6, "at ", "basics"),
        ("the key for forward", &[], 0xA7, "at ", "story"),
        ("Ctrl+L", &[CTRL], 0x4C, "focus ", "address"),
        ("Alt+D", &[ALT], 0x44, "focus ", "address"),
        ("F6", &[], 0x75, "focus ", "address"),
        ("Ctrl+Plus", &[CTRL], 0xBB, "zoom ", "110"),
        ("Ctrl+Minus", &[CTRL], 0xBD, "zoom ", "100"),
        (
            "Ctrl+Plus on the number block",
            &[CTRL],
            0x6B,
            "zoom ",
            "110",
        ),
        ("Ctrl+0", &[CTRL], 0x30, "zoom ", "100"),
        ("Ctrl+1", &[CTRL], 0x31, "tab ", "1 of 3"),
        ("Ctrl+9", &[CTRL], 0x39, "tab ", "3 of 3"),
        ("Ctrl+Shift+Tab", &[CTRL, SHIFT], 0x09, "tab ", "2 of 3"),
        ("Ctrl+Tab", &[CTRL], 0x09, "tab ", "3 of 3"),
        ("Ctrl+Page Up", &[CTRL], 0x21, "tab ", "2 of 3"),
        ("Ctrl+Page Down", &[CTRL], 0x22, "tab ", "3 of 3"),
        ("Ctrl+H", &[CTRL], 0x48, "screen ", "History"),
        ("Ctrl+3 on it", &[CTRL], 0x33, "tab ", "3 of 4"),
        ("Ctrl+Shift+O", &[CTRL, SHIFT], 0x4F, "screen ", "Bookmarks"),
        ("Ctrl+3 on them", &[CTRL], 0x33, "tab ", "3 of 5"),
        (
            "Ctrl+Shift+Delete",
            &[CTRL, SHIFT],
            0x2E,
            "screen ",
            "Settings",
        ),
        ("Ctrl+3 after that", &[CTRL], 0x33, "tab ", "3 of 6"),
    ];
    let mut checks = Checks::new();
    for in_page in [true, false] {
        let mut desk = Desk::new(port, &["basics", "story", "basics"])?;
        let it = &mut desk;
        it.test
            .run(&["companion off", "select 3", "go HERE/story"])?;
        let page = it.hand.find("A story - Web content")?.place;
        for (name, held, key, about, wanted) in STEPS {
            // Which tab and which page is seen when the keys are pressed.
            it.test.log.quiet(&it.test.dash, 300);
            if it.test.is("screen ")?.ends_with("none") {
                if in_page {
                    let (x, y) = (page[0] + 400, page[1] + 500);
                    it.hand.press_at(x, y, Button::Left)?;
                } else {
                    let (x, y) = it.hand.find("button:Reload")?.middle();
                    it.hand.press_at(x + 200, y, Button::Left)?;
                }
            }
            it.test.log.quiet(&it.test.dash, 200);
            it.hand.chord(held, key)?;
            it.test.log.quiet(&it.test.dash, 700);
            let seen = it.test.is(about)?;
            let seen = seen.rsplit(['/', ' ']).next().unwrap_or_default();
            let wanted = wanted.rsplit(' ').next().unwrap_or_default();
            let tab = it.test.is("tab ")?;
            println!("  {in_page} {name}: {about}{seen}, {tab}");
            // It stays a failure. This only tells a key that was lost from a page that was slow.
            if seen != wanted {
                it.test.log.quiet(&it.test.dash, 3000);
                println!("    after 3 s more: {}", it.test.is(about)?);
            }
            checks.push((name, seen.to_owned(), wanted));
        }
        // Everything again, also what was kept.
        it.test.log.0.clear();
        it.hand.chord(&[CTRL], 0x74)?;
        it.test.log.quiet(&it.test.dash, 1000);
        let again = it.test.log.0.iter().any(|it| it.starts_with("arrived 3"));
        checks.push(("Ctrl+F5 loads the page", again.to_string(), "true"));
        checks.append(&mut desk.end()?);
    }
    Ok(checks)
}

/// A press wakes a tab, and the next one goes to the title bar, with nothing in the page between.
/// Calm presses, and ones that are over before dash has seen them.
fn woken(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article", "story"])?;
    let it = &mut desk;
    let mut lost = Vec::new();
    for company in ["on", "off"] {
        it.test.run(&[&format!("companion {company}")])?;
        for depth in ["suspended", "unloaded"] {
            for wait in [20, 300, 1500] {
                for what in ["button:Menu", "Maximize"] {
                    for quick in [true, false] {
                        it.test.run(&["select 1"])?;
                        it.test.log.quiet(&it.test.dash, 300);
                        it.test.run(&["sleep 2"])?;
                        if depth == "unloaded" {
                            it.test.log.quiet(&it.test.dash, 300);
                            it.test.run(&["sleep 2"])?;
                        }
                        it.test.log.quiet(&it.test.dash, 600);
                        let (x, y) = it.hand.find(what)?.middle();
                        let was = it.hand.shape()?;
                        let tab = it.hand.find("tab:A story")?.middle();
                        if quick {
                            it.hand.arrive(tab.0, tab.1, Button::Left, 1)?;
                        } else {
                            it.hand.press_at(tab.0, tab.1, Button::Left)?;
                        }
                        std::thread::sleep(Duration::from_millis(wait));
                        match (quick, what) {
                            (true, "Maximize") => it.hand.arrive_button(x, y)?,
                            (true, _) => drop(it.hand.arrive(x, y, Button::Left, 1)?),
                            _ => drop(it.hand.press_at(x, y, Button::Left)?),
                        }
                        it.test.log.quiet(&it.test.dash, 700);
                        let works = match what {
                            "Maximize" => it.hand.shape()? != was,
                            _ => it.test.is("menu")? == "menu true",
                        };
                        let case = format!("{company} {depth} {wait} {what} quick {quick}");
                        println!("{case}: {works}, {}", it.test.is("tab ")?);
                        if !works {
                            lost.push(case);
                        }
                        it.test.run(&["keys escape"])?;
                        it.hand.show_normal()?;
                        it.test.log.quiet(&it.test.dash, 300);
                    }
                }
            }
        }
    }
    it.check("presses that were lost", lost.join(", "), "");
    desk.end()
}

/// How long the pointer rests on the tab, in milliseconds: DASH_TEST_WAITS, with commas.
fn waits() -> Vec<u64> {
    let wanted = std::env::var("DASH_TEST_WAITS").unwrap_or_else(|_| "300,1500,5000".into());
    wanted.split(',').filter_map(|it| it.parse().ok()).collect()
}

/// As `woken`, with the mouse of this PC, because Windows itself then says what is pressed, active
/// and has the keyboard. Only when asked for by name, and only while nobody uses the PC.
fn woken_real(port: u16) -> Result<Checks> {
    if std::env::var("DASH_TEST_REAL_MOUSE").is_err() {
        println!("left out: set DASH_TEST_REAL_MOUSE while nobody uses this PC");
        return Ok(Checks::default());
    }
    crate::hand::nobody_is_here()?;
    let mut desk = Desk::new(
        port,
        &["article", "story", "video", "scroll", "basics", "plain"],
    )?;
    let it = &mut desk;
    let (mut last, mut lost, mut good) = (None, Vec::new(), 0);
    // Others sleep too, so that the list has its lower part all the time.
    for number in [4, 5, 6] {
        it.test.run(&[&format!("sleep-anyway {number}")])?;
        it.test.log.quiet(&it.test.dash, 300);
        it.test.run(&[&format!("sleep-anyway {number}")])?;
    }
    let depths = std::env::var("DASH_TEST_DEPTHS").unwrap_or_else(|_| "unloaded".into());
    for depth in depths.split(',') {
        for wait in waits() {
            for beside in [true, false] {
                for (number, name) in [(2, "tab:A story"), (3, "tab:video")] {
                    for scrolls in [false, true] {
                        for what in ["button:Menu", "Maximize"] {
                            it.test.run(&["select 1"])?;
                            it.test.log.quiet(&it.test.dash, 300);
                            let deep = ["awake", "suspended", "unloaded"];
                            for _ in 0..deep.iter().position(|it| *it == depth).unwrap_or(0) {
                                it.test.run(&[&format!("sleep-anyway {number}")])?;
                                it.test.log.quiet(&it.test.dash, 400);
                            }
                            let (x, y) = it.hand.find(what)?.middle();
                            let was = it.hand.shape()?;
                            // The page with the video renames itself while it plays.
                            let renamed = it.hand.look("tab:clicked ")?.is_some();
                            let name = if number == 3 && renamed {
                                "tab:clicked "
                            } else {
                                name
                            };
                            let tab = it.hand.find(name)?.middle();
                            it.hand.real_press(tab.0, tab.1, &mut last)?;
                            std::thread::sleep(Duration::from_millis(wait));
                            if scrolls {
                                it.hand.real_wheel(x - 300, y + 400, &mut last)?;
                                std::thread::sleep(Duration::from_millis(300));
                            }
                            it.hand.real_press(x, y, &mut last)?;
                            it.test.log.quiet(&it.test.dash, 700);
                            let works = match what {
                                "Maximize" => it.hand.shape()? != was,
                                _ => it.test.is("menu")? == "menu true",
                            };
                            let case = format!(
                                "{depth} {wait} {what} {name}, scrolls {scrolls}, tabs beside {beside}"
                            );
                            println!("{case}: {works}, {}", it.test.is("tab ")?);
                            if works {
                                good += 1;
                            } else {
                                lost.push(case);
                            }
                            it.test.run(&["keys escape"])?;
                            it.hand.show_normal()?;
                            it.test.log.quiet(&it.test.dash, 300);
                        }
                    }
                }
                it.test.run(&["layout"])?;
                it.test.log.quiet(&it.test.dash, 500);
            }
        }
    }
    println!("{good} presses worked");
    it.check("presses that were lost", lost.join(", "), "");
    desk.end()
}

/// As `woken_real`, but dash is started as a user does it, without any test mode, and its tabs have
/// slept since the last time. Another window comes to the front in between: never, right before the
/// second press, or right after the first one.
fn woken_usual(port: u16) -> Result<Checks> {
    if std::env::var("DASH_TEST_REAL_MOUSE").is_err() {
        println!("left out: set DASH_TEST_REAL_MOUSE while nobody uses this PC");
        return Ok(Checks::default());
    }
    crate::hand::nobody_is_here()?;
    let mut desk = Desk::new(
        port,
        &["article", "story", "calm", "article", "story", "calm"],
    )?;
    desk.test.tell("select 1")?;
    desk.test.log.quiet(&desk.test.dash, 1500);
    desk.test.tell("quit")?;
    desk.test.dash.ended_within(Duration::from_secs(20))?;
    let data = desk.test.dash.running.profile.0.clone();
    let mut checks = Checks::new();
    let (mut last, mut lost) = (None, Vec::new());
    let other = crate::hand::Other::new(1500, 60)?;
    let program = std::env::current_exe()?.with_file_name("dash.exe");
    let order = std::env::var("DASH_TEST_LEAVES").unwrap_or_else(|_| "never,late,early".into());
    for leaves in order.split(',') {
        for wait in waits() {
            for what in ["button:Menu", "Close"] {
                let mut dash = crate::guard::start(
                    std::process::Command::new(&program)
                        .args(["--mute", "--profile"])
                        .arg(&data),
                )?;
                std::thread::sleep(Duration::from_secs(4));
                let hand = crate::hand::Hand::new(dash.id())?;
                let result = (|| -> Result<bool> {
                    let (x, y) = hand.find(what)?.middle();
                    let tab = hand.find("tab:A story")?.middle();
                    hand.real_press(tab.0, tab.1, &mut last)?;
                    if leaves == "early" {
                        // Before the page is there and gets the keyboard.
                        std::thread::sleep(Duration::from_millis(20));
                        hand.real_press_on(&other, &mut last)?;
                    }
                    std::thread::sleep(Duration::from_millis(wait));
                    if leaves == "late" {
                        hand.real_press_on(&other, &mut last)?;
                        std::thread::sleep(Duration::from_millis(300));
                    }
                    let front = hand.is_in_front()?;
                    hand.real_press(x, y, &mut last)?;
                    std::thread::sleep(Duration::from_millis(1500));
                    println!("in front before: {front}");
                    Ok(match what {
                        "Close" => dash.try_wait()?.is_some(),
                        _ => {
                            hand.look("button:Settings")?.is_some()
                                || hand.look("Settings")?.is_some()
                        }
                    })
                })();
                let case = format!("leaves {leaves} {wait} {what}");
                println!("{case}: {result:?}");
                if !matches!(result, Ok(true)) {
                    lost.push(case);
                }
                if dash.try_wait()?.is_none() {
                    hand.close()?;
                    std::thread::sleep(Duration::from_millis(1500));
                    if dash.try_wait()?.is_none() {
                        dash.kill()?;
                    }
                }
                dash.wait()?;
                result?;
            }
        }
    }
    checks.push(("presses that were lost", lost.join(", "), ""));
    Ok(checks)
}

/// The keys for back and forward in a page, again and again, and how long the page takes.
fn back_forward(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["basics"])?;
    let it = &mut desk;
    it.test.run(&["companion off", "go HERE/story"])?;
    let page = it.hand.find("A story - Web content")?.place;
    let mut slowest = 0;
    let mut lost = 0;
    for round in 1..=30 {
        for (name, key, wanted) in [("back", 0xA6, "basics"), ("forward", 0xA7, "story")] {
            it.hand
                .press_at(page[0] + 400, page[1] + 500, Button::Left)?;
            it.test.log.quiet(&it.test.dash, 200);
            let theirs = it.hand.keyboard_is_in_page()?;
            let start = std::time::Instant::now();
            it.hand.chord(&[], key)?;
            while !it.test.is("at ")?.ends_with(wanted) && start.elapsed().as_secs() < 6 {
                it.test.log.quiet(&it.test.dash, 20);
            }
            let took = start.elapsed().as_millis();
            slowest = slowest.max(took);
            if took > 700 {
                println!("{round} {name}: {took} ms, the page had the keyboard: {theirs}");
            }
            if took >= 6000 {
                lost += 1;
                it.test.run(&[&format!("go HERE/{wanted}")])?;
            }
        }
    }
    println!("slowest {slowest} ms");
    it.check("keys that were lost", lost.to_string(), "0");
    desk.end()
}

/// Links with each button, the buttons at the side of the mouse, and what the menus offer.
fn everyday_mouse(port: u16) -> Result<Checks> {
    const CTRL: u16 = 0x11;
    const SHIFT: u16 = 0x10;
    let mut desk = Desk::new(port, &["basics"])?;
    let it = &mut desk;
    it.test.run(&["companion off"])?;
    let page = it.hand.find("basics - Web content")?.place;
    let at = |x: i32, y: i32| (page[0] + x, page[1] + y);
    let tab = |it: &mut Desk| -> Result<String> {
        it.test.log.quiet(&it.test.dash, 1000);
        it.test.is("tab ")
    };
    let shown = |it: &mut Desk| -> Result<String> {
        it.test.log.quiet(&it.test.dash, 1000);
        let shown = it.test.is("at ")?;
        Ok(shown.rsplit('/').next().unwrap_or_default().to_owned())
    };
    let (x, y) = at(60, 32);
    it.hand.press_at(x, y, Button::Middle)?;
    let seen = tab(it)?;
    it.check("a link with the middle button", seen, "tab 1 of 2");
    it.hand.click_with(&[CTRL], x, y, Button::Left)?;
    let seen = tab(it)?;
    it.check("a link with Ctrl", seen, "tab 1 of 3");
    it.hand.click_with(&[SHIFT], x, y, Button::Left)?;
    let seen = tab(it)?;
    it.check("a link with Shift", seen, "tab 4 of 4");
    it.test.run(&["select 1"])?;
    it.hand.press_at(x, y + 240, Button::Left)?;
    let seen = tab(it)?;
    it.check("a link that wants a new tab", seen, "tab 5 of 5");
    it.test.run(&["select 1"])?;
    it.hand.press_at(x, y, Button::Left)?;
    let seen = shown(it)?;
    it.check("a link", seen, "story");

    // Over a button, and where the window can be dragged.
    let (button, line) = it.hand.find("button:Reload")?.middle();
    it.hand.side_button(button, line, false)?;
    let seen = shown(it)?;
    it.check("the side button for back, over dash", seen, "basics");
    it.hand.side_button(button, line, true)?;
    let seen = shown(it)?;
    it.check("the side button for forward", seen, "story");
    let menu = it.hand.find("button:Menu")?.place;
    it.hand.side_button(menu[0] - 60, line, false)?;
    let seen = shown(it)?;
    it.check("the side button on an empty place", seen, "basics");

    let (x, y) = at(400, 500);
    it.hand.zoom_wheel(x, y, 120)?;
    it.test.log.quiet(&it.test.dash, 700);
    let seen = it.test.is("zoom ")?;
    it.check("the wheel with Ctrl", seen, "zoom 110");
    it.hand.press_at(x, y, Button::Left)?;
    it.hand.chord(&[CTRL], b'0'.into())?;

    it.hand.chord(&[CTRL], b'S'.into())?;
    it.test.log.quiet(&it.test.dash, 1500);
    let seen = it.hand.cancel_dialog()?;
    it.check("Ctrl+S asks where to", seen.to_string(), "true");
    it.hand.press_at(x, y, Button::Left)?;
    it.hand.chord(&[CTRL], b'P'.into())?;
    it.test.log.quiet(&it.test.dash, 2500);
    let seen = it.hand.engine_shows("Print")?;
    it.check("Ctrl+P shows the preview", seen.to_string(), "true");
    it.hand.key(ESCAPE)?;
    it.test.log.quiet(&it.test.dash, 700);
    let seen = it.hand.engine_shows("Print")?;
    it.check("and Escape closes it", seen.to_string(), "false");

    // What Enter opens, beside this page.
    it.test.run(&["keys ctrl-l"])?;
    let address = format!("127.0.0.1:{port}/story");
    for letter in address.chars() {
        it.test.run(&[&format!("keys {letter}")])?;
    }
    it.hand.chord(&[0x12], 0x0D)?;
    let seen = format!("{}, {}", tab(it)?, shown(it)?);
    it.check("Alt+Enter in the address bar", seen, "tab 6 of 6, story");

    // The menu of a tab.
    it.test.run(&["select 1"])?;
    it.hand.press_with("tab:basics", Button::Right)?;
    it.test.log.quiet(&it.test.dash, 400);
    it.test.log.0.clear();
    it.hand.press("row:Reload tab")?;
    it.test.log.quiet(&it.test.dash, 1000);
    let seen = it.test.log.0.iter().any(|it| it.starts_with("arrived 1"));
    it.check("Reload tab", seen.to_string(), "true");
    it.hand.press_with("tab:basics", Button::Right)?;
    it.test.log.quiet(&it.test.dash, 400);
    it.hand.press("row:Close tabs below")?;
    let seen = tab(it)?;
    it.check("Close tabs below", seen, "tab 1 of 1");
    it.hand.press_with("tab:basics", Button::Right)?;
    it.test.log.quiet(&it.test.dash, 400);
    it.hand.press("row:Reopen closed tab")?;
    let seen = tab(it)?;
    it.check(
        "Reopen closed tab",
        seen.contains("of 2").to_string(),
        "true",
    );
    desk.end()
}

/// The keys that open or change something else than a tab, and the last rows of the menu.
fn everyday_rest(port: u16) -> Result<Checks> {
    const CTRL: u16 = 0x11;
    const SHIFT: u16 = 0x10;
    let mut desk = Desk::new(port, &["story", "basics"])?;
    let it = &mut desk;
    it.test.run(&["companion off", "select 2"])?;
    let page = it.hand.find("basics - Web content")?.place;
    let (x, y) = (page[0] + 400, page[1] + 500);
    let press = |it: &mut Desk, held: &[u16], key: u16| -> Result<()> {
        it.hand.press_at(x, y, Button::Left)?;
        it.test.log.quiet(&it.test.dash, 250);
        it.hand.chord(held, key)?;
        it.test.log.quiet(&it.test.dash, 700);
        Ok(())
    };
    for (name, key) in [("Ctrl+K", b'K'), ("Ctrl+E", b'E')] {
        press(it, &[CTRL], key.into())?;
        let focus = it.test.is("focus ")?;
        it.check(name, focus, "focus address");
    }
    press(it, &[CTRL], b'J'.into())?;
    let menu = it.test.is("menu ")?;
    it.check("Ctrl+J opens the downloads", menu, "menu true");
    it.hand.key(ESCAPE)?;
    press(it, &[CTRL], b'D'.into())?;
    let kept = it.hand.look("Edit bookmark")?.is_some();
    it.check("Ctrl+D keeps the page", kept.to_string(), "true");
    it.hand.key(ESCAPE)?;

    // The search in the page, from the first match on.
    press(it, &[CTRL], b'F'.into())?;
    it.test.run(&["keys l", "keys i", "keys n", "keys k"])?;
    it.test.log.quiet(&it.test.dash, 700);
    let mut seen = vec![it.test.is("found ")?];
    for (held, key) in [
        (&[][..], 0x0D),
        (&[SHIFT], 0x0D),
        (&[], 0x72),
        (&[SHIFT], 0x72),
        (&[CTRL], b'G'.into()),
        (&[CTRL, SHIFT], b'G'.into()),
    ] {
        it.hand.chord(held, key)?;
        it.test.log.quiet(&it.test.dash, 500);
        seen.push(it.test.is("found ")?);
    }
    it.check(
        "Enter, F3, Ctrl+G, and back with Shift",
        seen.join("; ").replace("found ", ""),
        "1 of 2; 2 of 2; 1 of 2; 2 of 2; 1 of 2; 2 of 2; 1 of 2",
    );
    it.hand.key(ESCAPE)?;

    let wide = |it: &Desk| -> Result<i32> {
        let place = it.hand.find("basics - Web content")?.place;
        Ok(place[2] - place[0])
    };
    let before = wide(it)?;
    press(it, &[], 0x7A)?;
    let larger = wide(it)? > before;
    it.hand.key(0x7A)?;
    it.test.log.quiet(&it.test.dash, 700);
    let seen = format!("{larger}, {}", wide(it)? == before);
    it.check("F11, and again", seen, "true, true");

    it.hand.press_with("tab:basics", Button::Right)?;
    it.test.log.quiet(&it.test.dash, 400);
    it.hand.press("row:Pin tab")?;
    it.test.log.quiet(&it.test.dash, 400);
    it.hand.press_with("tab:basics", Button::Right)?;
    it.test.log.quiet(&it.test.dash, 400);
    let pinned = it.hand.look("Unpin tab")?.is_some();
    it.check("Pin tab", pinned.to_string(), "true");
    it.hand.press("row:Unpin tab")?;
    it.test.log.quiet(&it.test.dash, 400);
    it.hand.press_with("tab:basics", Button::Right)?;
    it.test.log.quiet(&it.test.dash, 400);
    it.hand.press("row:Close other tabs")?;
    it.test.log.quiet(&it.test.dash, 700);
    let tabs = it.test.is("tab ")?;
    it.check("Close other tabs", tabs, "tab 2 of 1");

    // The developer tools are a window of the engine.
    for (name, held, key) in [
        ("F12", &[][..], 0x7B),
        ("Ctrl+Shift+I", &[CTRL, SHIFT], b'I'.into()),
        ("Ctrl+Shift+J", &[CTRL, SHIFT], b'J'.into()),
        ("Ctrl+Shift+C", &[CTRL, SHIFT], b'C'.into()),
    ] {
        press(it, held, key)?;
        it.test.log.quiet(&it.test.dash, 1500);
        let seen = it.hand.close_devtools()?;
        it.check(name, seen.to_string(), "true");
    }
    press(it, &[CTRL], 0xBC)?;
    let screen = it.test.is("screen ")?;
    it.check("Ctrl+comma", screen, "screen Settings");
    desk.end()
}

/// The keyboard belongs to what was clicked, also beside an open search.
fn find_and_page(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["basics"])?;
    let it = &mut desk;
    it.test.run(&["companion off"])?;
    let page = it.hand.find("basics - Web content")?.place;
    for (what, term) in [
        ("with nothing in it", ""),
        ("with a word that is there", "link"),
        ("with one that is not", "zzz"),
    ] {
        it.test.run(&["keys ctrl-f"])?;
        for letter in term.chars() {
            it.test.run(&[&format!("keys {letter}")])?;
        }
        it.test.log.quiet(&it.test.dash, 700);
        it.hand
            .press_at(page[0] + 400, page[1] + 500, Button::Left)?;
        it.test.log.quiet(&it.test.dash, 700);
        let focus = it.test.is("focus ")?;
        println!(
            "{:?}",
            it.test.log.0.iter().rev().take(6).collect::<Vec<_>>()
        );
        it.check(what, focus, "focus page");
        it.test.run(&["keys ctrl-f", "keys escape"])?;
    }
    desk.end()
}

/// Small faults that a reviewer has seen.
fn small(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["download", "article"])?;
    let it = &mut desk;
    it.test.run(&["companion off", "select 2"])?;
    // A list that is short enough does not scroll.
    it.hand.press("button:Downloads")?;
    it.test.log.quiet(&it.test.dash, 600);
    let first = it.hand.find("list:slow.bin")?;
    let (x, y) = first.middle();
    for _ in 0..3 {
        it.hand.wheel(x, y, -120)?;
    }
    it.test.log.quiet(&it.test.dash, 500);
    let moved = first.place[1] - it.hand.find("list:slow.bin")?.place[1];
    println!("the short list moves by {moved}");
    it.check(
        "the short list moves by",
        format!("{moved} pixels"),
        "0 pixels",
    );
    it.hand.key(ESCAPE)?;

    // Windows counts processor time in steps, and a short look sees one or none.
    let mut most = 0_f32;
    for _ in 0..12 {
        it.test.run(&["tasks"])?;
        for wait in [50, 150, 400] {
            it.test.log.quiet(&it.test.dash, wait);
            for thing in it.hand.things()? {
                let words = thing.name.split_once("processor ");
                let number = words.and_then(|(_, it)| it.split(' ').next()?.parse().ok());
                most = most.max(number.unwrap_or_default());
            }
        }
        it.test.run(&["select 1", "select 2"])?;
    }
    println!("the most that any line said: {most} %");
    it.check("no line says too much", (most < 12.).to_string(), "true");
    it.test.run(&["settings"])?;
    it.hand.press("tab:Downloads")?;
    let same = it
        .hand
        .find("Downloads at once")?
        .name
        .starts_with("Downloads at once");
    it.check("one name for the setting", same.to_string(), "true");
    desk.end()
}

/// Half-written text in a new tab, over a restart, and where it must not be.
fn drafts(port: u16) -> Result<Checks> {
    let mut checks = Checks::new();
    let home = Profile::new()?;
    let begin = |pages: &[&str]| -> Result<(Test, Hand)> {
        let test = Test::start(port, &home.0, pages);
        let test = test.or_else(|_| Test::start_with(port, &home.0, &[]))?;
        let hand = Hand::new(test.dash.running.id())?;
        Ok((test, hand))
    };
    let (mut test, hand) = begin(&["article"])?;
    test.run(&["companion off", "new-tab"])?;
    let mut hand = hand;
    if hand.look("button:Skip")?.is_some() {
        hand.press("button:Skip")?;
        test.log.quiet(&test.dash, 400);
    }
    for key in [0x51, 0x57, 0x45, 0x52] {
        hand.key(key)?;
    }
    test.log.quiet(&test.dash, 300);
    checks.push(("typed", test.is("words")?, "words qwer"));
    test.end(&home.0)?;
    let (mut test, hand) = begin(&[])?;
    test.log.quiet(&test.dash, 800);
    checks.push(("after a restart", test.is("words")?, "words qwer"));
    checks.push((
        "in its own tab",
        test.is("tab ")?.ends_with("of 2").to_string(),
        "true",
    ));

    // In the address bar, and from a dash that stops at once.
    hand.ctrl_key(0x4C)?;
    for key in [0x41, 0x53, 0x44, 0x46] {
        hand.key(key)?;
    }
    test.log.quiet(&test.dash, 2500);
    let running = &mut test.dash.running.child;
    running.kill()?;
    running.wait()?;
    crate::downloads::end_and_keep(test.dash, &home.0)?;
    let (mut test, mut hand) = begin(&[])?;
    test.log.quiet(&test.dash, 800);
    checks.push(("after a crash", test.is("shown")?, "shown asdf"));
    checks.push(("and the other text", test.is("words")?, "words qwer"));
    hand.press("tab:Article")?;
    test.log.quiet(&test.dash, 300);
    hand.press("tab:New tab")?;
    test.log.quiet(&test.dash, 300);
    checks.push(("behind another tab", test.is("words")?, "words qwer"));

    test.run(&["delete-history"])?;
    test.log.quiet(&test.dash, 1500);
    checks.push(("browsing data deleted", test.is("words")?, "words "));
    let left = |word: &[u8]| -> Result<bool> {
        let mut found = false;
        for file in std::fs::read_dir(home.0.join("data"))? {
            let file = file?.path();
            if file.is_file() && file.file_name().is_some_and(|it| it != "lock") {
                // Letters of any size, one after the other.
                let bytes = std::fs::read(&file)?.to_ascii_lowercase();
                found |= bytes.windows(word.len()).any(|it| it == word);
            }
        }
        Ok(found)
    };
    checks.push((
        "nothing of it on the disk",
        left(b"qwer")?.to_string(),
        "false",
    ));

    // A private window writes nothing down.
    test.tell("private-window")?;
    test.wait("private window")?;
    test.run(&[
        "private address zxcvb",
        "private new-tab",
        "private address zxcvb",
    ])?;
    test.log.quiet(&test.dash, 2500);
    checks.push((
        "nor from a private window",
        left(b"zxcvb")?.to_string(),
        "false",
    ));
    test.run(&["private quit"])?;
    test.end(&home.0)?;
    let (mut test, _) = begin(&[])?;
    test.log.quiet(&test.dash, 800);
    checks.push((
        "the empty tab is not kept",
        test.is("tab ")?.ends_with("of 1").to_string(),
        "true",
    ));
    test.end(&home.0)?;
    Ok(checks)
}

/// Press and release arrive together.
fn taps(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article", "story", "counter"])?;
    let it = &mut desk;
    it.test.run(&["companion off", "select 1"])?;
    let look = |it: &mut Desk, name: &str, about: &str| -> Result<String> {
        if let Err(error) = it.hand.tap_on(name) {
            return Ok(format!("{error:#}").chars().take(160).collect());
        }
        it.test.log.quiet(&it.test.dash, 400);
        it.test.is(about)
    };
    for (what, name, about, wanted) in [
        ("a tab", "tab:A story", "tab ", "tab 2 of 3"),
        ("the menu button", "button:Menu", "menu", "menu true"),
        ("a row", "row:History", "screen", "screen History"),
        ("New tab", "button:New tab", "tab ", "tab 5 of 5"),
    ] {
        let seen = look(it, name, about)?;
        it.check(what, seen, wanted);
    }
    // The cross is there once the pointer is over the tab.
    for (what, name, wanted) in [
        ("a cross", "tab:A story", "tab 5 of 4"),
        ("the next", "tab:Article", "tab 5 of 3"),
        ("the cross of this tab", "tab:New tab", "tab 3 of 2"),
    ] {
        let [_, top, right, bottom] = it.hand.find(name)?.place;
        let (x, y) = (right - 18, (top + bottom) / 2);
        let (away, _) = it.hand.find("button:Menu")?.middle();
        it.hand.point(away, y + 300)?;
        std::thread::sleep(Duration::from_millis(200));
        it.hand.arrive(x, y, Button::Left, 1)?;
        it.test.log.quiet(&it.test.dash, 500);
        let seen = it.test.is("tab ")?;
        it.check(what, seen, wanted);
    }
    desk.end()
}

/// Another program starts only after a question that says what kind it is. No program is started
/// here: dash says what it would do.
fn programs(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["programs"])?;
    let it = &mut desk;
    it.test.run(&["companion off"])?;
    let [left, top, ..] = it.hand.find("programs - Web content")?.place;
    let asks = |it: &Desk| -> Result<String> {
        let all = it.hand.things()?;
        let bar = all.iter().find(|it| it.name.contains(" wants to open "));
        let words = bar.map_or("nothing", |it| it.name.as_str());
        Ok(words
            .split_once(" wants to open ")
            .map_or(words, |it| it.1)
            .to_owned())
    };
    let started = |it: &Desk| {
        let all = it.test.log.0.iter();
        all.filter(|it| it.starts_with("program "))
            .count()
            .to_string()
    };
    for (what, down, wanted) in [
        ("a letter", 32, "your mail program"),
        ("a call", 72, "a program for phone calls"),
        (
            "something else",
            112,
            "another program, for “dash-test-nobody” links",
        ),
        ("a letter in a new tab", 152, "your mail program"),
        ("a search in Windows", 232, "nothing"),
    ] {
        it.hand.press_at(left + 45, top + down, Button::Left)?;
        it.test.log.quiet(&it.test.dash, 1200);
        let seen = asks(it)?;
        println!("{what}: {seen}");
        it.check(what, seen, wanted);
        let own = it.hand.cancel_dialog()?;
        it.check("no window of Windows", own.to_string(), "false");
        let tab = it.test.is("tab ")?;
        it.check("still the page", tab, "tab 1 of 1");
        let seen = started(it);
        it.check("nothing has started", seen, "0");
        if wanted != "nothing" && it.there("button:Dismiss")? {
            it.hand.press("button:Dismiss")?;
            it.test.log.quiet(&it.test.dash, 300);
            let seen = asks(it)?;
            it.check("it goes", seen, "nothing");
        }
    }
    // After a "no", only the user can bring it back.
    it.hand.press_at(left + 40, top + 192, Button::Left)?;
    it.test.log.quiet(&it.test.dash, 8000);
    let seen = asks(it)?;
    it.check("a page does not ask again by itself", seen, "nothing");
    it.hand.press_at(left + 45, top + 32, Button::Left)?;
    it.test.log.quiet(&it.test.dash, 1200);
    it.hand.press("button:Open it")?;
    it.test.log.quiet(&it.test.dash, 500);
    let seen = started(it);
    it.check("Open it", seen, "1");
    let told = it.test.log.0.iter().find(|it| it.starts_with("program "));
    let told = told.cloned().unwrap_or_default();
    it.check(
        "with its address",
        told,
        "program mailto:nobody@dash.example?subject=a%20test",
    );
    desk.end()
}

/// What the user saves is in the list of dash, and the engine shows no list of its own.
fn saving(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["saving"])?;
    let it = &mut desk;
    it.test.run(&["companion off"])?;
    let [left, top, ..] = it.hand.find("saving - Web content")?.place;
    let folder = it.home.0.join("saved");
    std::fs::create_dir_all(&folder)?;
    for (what, down, row, name) in [
        ("a link", 32, "Save link as", "mine.pdf"),
        ("a link to a page", 172, "Save link as", "linked.html"),
        ("a picture", 100, "Save image as", "dot.svg"),
        ("a program", 252, "Save link as", "setup.exe"),
        ("another file in its place", 32, "Save link as", "mine.pdf"),
        ("the page, from its menu", 400, "Save as", "menu.html"),
        ("the page, by key", 400, "", "key.html"),
        ("the page in one file", 400, "Save as", "whole.mhtml"),
    ] {
        let (x, y) = (left + 45, top + down);
        if row.is_empty() {
            it.hand.press_at(x, y, Button::Left)?;
            it.hand.chord(&[0x11], b'S'.into())?;
        } else {
            it.hand.press_at(x, y, Button::Right)?;
            it.test.log.quiet(&it.test.dash, 700);
            it.hand.press_page_row(row)?;
        }
        it.test.log.quiet(&it.test.dash, 1800);
        let place = folder.join(name);
        let old = place.exists();
        if old {
            std::fs::write(&place, "old")?;
        }
        let asked = it.hand.save_as(&place)?;
        it.check(what, asked.to_string(), "true");
        if old {
            // Windows asks about the other file.
            it.check("asks", it.hand.agree_dialog()?.to_string(), "true");
        }
        it.test.log.quiet(&it.test.dash, 2500);
        let there = std::fs::metadata(&place).is_ok_and(|it| it.len() > 3);
        it.check("the file is there", there.to_string(), "true");
        let box_of_edge = it.hand.engine_list()?;
        it.check("no list of the engine", box_of_edge.to_string(), "false");
    }
    it.hand.press_at(left + 45, top + 32, Button::Right)?;
    it.test.log.quiet(&it.test.dash, 700);
    it.hand.press_page_row("Save link as")?;
    it.test.log.quiet(&it.test.dash, 1800);
    it.check("asks where", it.hand.cancel_dialog()?.to_string(), "true");
    it.test.log.quiet(&it.test.dash, 1000);
    it.test.run(&["downloads"])?;
    it.test.log.quiet(&it.test.dash, 700);
    let all = it.hand.things()?;
    let nothing = !all.iter().any(|it| it.name.contains("notes.pdf"));
    it.check("cancelled, nothing is saved", nothing.to_string(), "true");
    for name in [
        "setup.exe",
        "mine.pdf",
        "linked.html",
        "dot.svg",
        "menu.html",
        "key.html",
        "whole.mhtml",
    ] {
        let seen = all.iter().any(|it| it.name.contains(name));
        println!("{name}: {seen}");
        it.check("in the list of dash", seen.to_string(), "true");
    }
    // A program is held until the user has answered, and only then the engine shows its list.
    it.hand.press("Show the safety warning")?;
    it.test.log.quiet(&it.test.dash, 1500);
    let shown = it.hand.engine_list()?;
    it.check("the warning, if asked for", shown.to_string(), "true");
    it.test.run(&["downloads"])?;
    it.test.log.quiet(&it.test.dash, 700);
    it.hand.press("Cancel download")?;
    it.test.log.quiet(&it.test.dash, 700);
    desk.end()
}

/// The small scene at the bottom of the sidebar: there in the new themes, and gone where it would
/// be in the way.
fn ledge(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    // How many colors there are to the right of the companion, above its ledge.
    let colors = |it: &mut Desk| -> Result<usize> {
        it.test.log.quiet(&it.test.dash, 900);
        let ([left, top, right, _], wide, dots) = it.hand.picture()?;
        let (from, _) = it.hand.on_screen(130, 0)?;
        let (to, end) = it.hand.on_screen(205, 780 - 40)?;
        anyhow::ensure!(to < right, "the window is too small");
        let mut seen = std::collections::HashSet::new();
        for y in end - 50..end - 4 {
            for x in from..to {
                seen.insert(dots[((y - top) * wide + x - left) as usize]);
            }
        }
        Ok(seen.len())
    };
    it.test.run(&[
        "resize 1200 780",
        "companion owl",
        "theme dark",
        "look dash",
    ])?;
    it.test.run(&["select 1", "focus-page"])?;
    let none = colors(it)?;
    println!("  without a scene: {none}");
    it.check("none in an old theme", (none <= 1).to_string(), "true");
    for look in [
        "gothic-midnight",
        "berry-post",
        "after-hours",
        "neon-circuit",
        "sakura-station",
        "meadow-mail",
        "frostline",
        "orbit",
        "lagoon",
        "velvet-library",
    ] {
        for side in ["dark", "light"] {
            it.test
                .run(&[&format!("look {look}"), &format!("theme {side}")])?;
            let seen = colors(it)?;
            println!("  {look}, {side}: {seen}");
            it.check("a new theme has one", (seen > 4).to_string(), "true");
        }
    }
    let gone = |it: &mut Desk, what: &'static str, off: &str, on: &str| -> Result<()> {
        it.test.run(&[off])?;
        let mut without = colors(it)?;
        for _ in 0..4 {
            if without <= 1 {
                break;
            }
            without = colors(it)?;
        }
        it.test.run(&[on])?;
        let mut with = colors(it)?;
        // dash looks at the colors of Windows every two seconds.
        for _ in 0..4 {
            if with > 4 {
                break;
            }
            with = colors(it)?;
        }
        println!("  {what}: {without}, then {with}");
        it.check(what, format!("{} {}", without <= 1, with > 4), "true true");
        Ok(())
    };
    gone(
        it,
        "gone without the companion",
        "companion off",
        "companion owl",
    )?;
    gone(
        it,
        "gone with high contrast",
        "test-contrast on",
        "test-contrast off",
    )?;
    it.test.run(&["settings", "section 0"])?;
    it.bring("Plain background")?;
    it.does("Plain background")?;
    it.test.run(&["select 1"])?;
    let seen = colors(it)?;
    println!("  plain background: {seen}");
    it.check(
        "gone with a plain background",
        (seen <= 1).to_string(),
        "true",
    );
    it.test.run(&["settings", "section 0"])?;
    it.bring("Plain background")?;
    it.does("Plain background")?;
    // More tabs than there is room for.
    for _ in 0..22 {
        it.test.run(&["new-tab"])?;
    }
    it.test.run(&["select 1"])?;
    let seen = colors(it)?;
    println!("  many tabs: {seen}");
    it.check(
        "gone when tabs need the space",
        (seen <= 1).to_string(),
        "true",
    );
    desk.end()
}

/// The engine's own list in a private window knows nothing of the normal one, and the other way
/// round.
fn private_list(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    let waits = |it: &mut Desk, time| it.test.log.quiet(&it.test.dash, time);
    it.test.run(&["companion off"])?;
    // Waits for the held program, and lets the engine ask about it.
    let asks = |it: &mut Desk, window: &str, own: &str, other: &str| -> Result<(bool, bool)> {
        it.test.tell(&format!("{window}go HERE/get/{own}"))?;
        waits(it, 2500);
        it.test.tell(&format!("{window}downloads"))?;
        waits(it, 1000);
        it.hand.press("Show the safety warning")?;
        let (mut has_own, mut has_other) = (false, false);
        for _ in 0..12 {
            waits(it, 300);
            let names = it.hand.engine_names()?;
            has_own |= names.iter().any(|it| it.contains(own));
            has_other |= names.iter().any(|it| it.contains(other));
        }
        Ok((has_own, has_other))
    };
    let (own, _) = asks(it, "", "of-normal.held.exe", "of-private.held.exe")?;
    it.check("a normal window shows its own", own.to_string(), "true");
    it.test.run(&["downloads"])?;
    waits(it, 700);
    it.hand.press("Cancel download")?;
    // Its list goes with the page that it belongs to.
    it.test.run(&["open HERE/story", "close 1"])?;
    waits(it, 2500);
    let left = it.hand.engine_names()?;
    println!("  the engine still shows {left:?}");
    let left = left.iter().any(|it| it.contains("of-normal"));
    it.check("its list has closed", left.to_string(), "false");
    it.test.tell("private-window")?;
    it.test.wait("private window")?;
    waits(it, 1500);
    it.test.tell("private open HERE/look")?;
    waits(it, 2500);
    let (own, other) = asks(it, "private ", "of-private.held.exe", "of-normal.held.exe")?;
    it.check("a private window shows its own", own.to_string(), "true");
    it.check("and none of the normal one", other.to_string(), "false");
    // Or dash asks about it at the end.
    it.test.tell("private downloads")?;
    waits(it, 1000);
    it.hand.press("Cancel download")?;
    waits(it, 1000);
    desk.end()
}

/// The engine warns about a program in a list of its own. The next shortcut is still for dash.
fn warned(port: u16) -> Result<Checks> {
    let mut checks = Checks::new();
    for (address, first, what) in [
        (false, "the first Ctrl+Shift+N", "focus page"),
        (true, "the same from the address bar", "focus address"),
    ] {
        let mut desk = Desk::new(port, &["article"])?;
        let it = &mut desk;
        it.test.run(&["companion off", "focus-page"])?;
        it.test.log.quiet(&it.test.dash, 800);
        it.test.tell("go HERE/warns-later")?;
        it.test.log.quiet(&it.test.dash, 1200);
        if address {
            it.hand.ctrl_key(b'L'.into())?;
        }
        it.test.log.quiet(&it.test.dash, 4000);
        for line in it.hand.engine_keyboards()? {
            println!("  {line}");
        }
        let shown = it.hand.engine_names()?;
        let shown = shown.iter().any(|it| it.contains("warns.held"));
        it.check("the engine still warns", shown.to_string(), "true");
        it.looks("focus", "dash knows who has the keyboard", what)?;
        it.hand.chord(&[VK_CONTROL.0, VK_SHIFT.0], b'N'.into())?;
        it.test.log.quiet(&it.test.dash, 2500);
        let opened = it.test.log.0.iter().any(|it| it == "private window");
        it.check(first, opened.to_string(), "true");
        let front = it.hand.active_title()?;
        let front = front.ends_with("dash private");
        it.check(
            "and the private window is in front",
            front.to_string(),
            "true",
        );
        it.test.tell("downloads")?;
        it.test.log.quiet(&it.test.dash, 900);
        it.hand.press("Show the safety warning")?;
        it.test.log.quiet(&it.test.dash, 1500);
        let seen = it.hand.engine_list()?;
        it.check("opened with the mouse", seen.to_string(), "true");
        it.hand.ctrl_key(b'T'.into())?;
        it.test.log.quiet(&it.test.dash, 1200);
        it.looks("tab ", "a shortcut works then too", "tab 2 of 2")?;
        // Somebody without a mouse has to get into it.
        it.test.run(&["select 1"])?;
        it.hand.ctrl_key(b'J'.into())?;
        it.test.log.quiet(&it.test.dash, 700);
        it.test.tell("download review 1")?;
        it.test.log.quiet(&it.test.dash, 2000);
        let list = it.hand.engine_keyboards()?;
        println!("  {}", list.join("\n  "));
        let has_keys = it.hand.keyboard_is_in_list()?;
        it.check("opened with the keyboard", has_keys.to_string(), "true");
        it.hand.key(VK_ESCAPE.0)?;
        it.test.log.quiet(&it.test.dash, 700);
        it.test.tell("downloads")?;
        it.test.log.quiet(&it.test.dash, 900);
        // dash would ask about it at the end.
        it.hand.press("Cancel download")?;
        it.test.log.quiet(&it.test.dash, 900);
        checks.extend(desk.end()?);
    }
    Ok(checks)
}

/// As `warned`, with the keys and the mouse of this PC: the first shortcut after the warning, from
/// the page and from the address bar, soon after it and later. Only when asked for by name.
fn warned_real(port: u16) -> Result<Checks> {
    if std::env::var("DASH_TEST_REAL_MOUSE").is_err() {
        println!("left out: set DASH_TEST_REAL_MOUSE while nobody uses this PC");
        return Ok(Checks::default());
    }
    const SHIFTED: [u16; 2] = [VK_CONTROL.0, VK_SHIFT.0];
    let mut lost = Vec::new();
    let mut good = 0;
    for (name, held, key) in [
        ("Ctrl+Shift+N", &SHIFTED[..], b'N'),
        ("Ctrl+T", &SHIFTED[..1], b'T'),
        ("Ctrl+J", &SHIFTED[..1], b'J'),
        ("Ctrl+L", &SHIFTED[..1], b'L'),
    ] {
        for address in [false, true] {
            if address && key == b'L' {
                continue;
            }
            for wait in [150, 2500] {
                crate::hand::nobody_is_here()?;
                let mut desk = Desk::new(port, &["article"])?;
                let it = &mut desk;
                let mut last = None;
                it.test.run(&["companion off"])?;
                it.test.tell("go HERE/warns-later")?;
                it.test.log.quiet(&it.test.dash, 1000);
                let page = it.hand.find("button:Menu")?.middle();
                it.hand.real_press(page.0 - 300, page.1 + 400, &mut last)?;
                if address {
                    it.hand.real_keys(&SHIFTED[..1], b'L'.into())?;
                }
                it.test.log.quiet(&it.test.dash, 300);
                println!(
                    "  before: {}, {}",
                    it.test.is("focus")?,
                    it.hand.real_front()?
                );
                let begin = std::time::Instant::now();
                while !it
                    .hand
                    .engine_names()?
                    .iter()
                    .any(|it| it.contains("warns.held"))
                {
                    ensure!(begin.elapsed().as_secs() < 12, "the engine did not warn");
                    std::thread::sleep(Duration::from_millis(60));
                }
                let mut seen = String::new();
                let warned = std::time::Instant::now();
                loop {
                    let now = it.hand.real_front()?;
                    if now != seen {
                        println!("  {:>4} ms: {now}", warned.elapsed().as_millis());
                        seen = now;
                    }
                    if warned.elapsed().as_millis() >= wait {
                        break;
                    }
                    it.test.log.quiet(&it.test.dash, 20);
                }
                let front = it.hand.is_in_front()?;
                it.hand.real_keys(held, key.into())?;
                it.test.log.quiet(&it.test.dash, 1800);
                let works = match key {
                    b'N' => {
                        it.test.log.0.iter().any(|it| it == "private window")
                            && it.hand.active_title()?.ends_with("dash private")
                    }
                    b'T' => it.test.is("tab ")? == "tab 2 of 2",
                    b'J' => it.hand.look("Cancel download")?.is_some(),
                    _ => it.test.is("focus")? == "focus address",
                };
                let case = format!("{name}, address bar {address}, after {wait} ms");
                println!("{case}: {works}, dash in front before: {front}");
                if works {
                    good += 1;
                } else {
                    lost.push(case);
                }
                // dash would ask about it at the end.
                if it.hand.look("Cancel download")?.is_none() {
                    it.test.tell("downloads")?;
                    it.test.log.quiet(&it.test.dash, 900);
                }
                it.hand.press("Cancel download")?;
                it.test.log.quiet(&it.test.dash, 700);
                desk.end()?;
            }
        }
    }
    Ok(vec![
        ("shortcuts that were lost", lost.join("; "), ""),
        ("shortcuts that worked", good.to_string(), "14"),
    ])
}

/// Ctrl+F with a heading of the real BBC page, selected in the ways of a user. Needs the internet,
/// so only when asked for by name.
fn find_bbc(port: u16) -> Result<Checks> {
    let Ok(address) = std::env::var("DASH_TEST_BBC") else {
        println!("left out: set DASH_TEST_BBC to an article and DASH_TEST_HEADING to its heading");
        return Ok(Checks::default());
    };
    let heading = std::env::var("DASH_TEST_HEADING")?;
    crate::hand::nobody_is_here()?;
    let mut last = None;
    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    it.test.run(&["companion off"])?;
    it.test.tell(&format!("go {address}"))?;
    it.test.log.quiet(&it.test.dash, 9000);
    let mut wrong = Vec::new();
    for round in 0..3 {
        // The tab and the page have the same name.
        let page = it.hand.find("button:Menu")?.place;
        let mut all = it.hand.things()?;
        all.retain(|it| it.name.starts_with(&heading) && it.place[1] > page[3] + 60);
        all.sort_by_key(|it| it.place[3] - it.place[1]);
        let place = all.first().context("no heading on the page")?.place;
        let (x, y) = (place[0] + 40, place[1] + 18);
        println!("  the heading is at {place:?}");
        for presses in [2, 3] {
            // The search may have moved the page.
            it.hand.real_keys(&[VK_CONTROL.0], VK_HOME.0)?;
            it.test.log.quiet(&it.test.dash, 700);
            it.hand.real_presses((x, y), presses, &mut last)?;
            it.test.log.quiet(&it.test.dash, 400);
            it.hand.real_keys(&[VK_CONTROL.0], b'F'.into())?;
            it.test.log.quiet(&it.test.dash, 900);
            let words = it.test.is("looks for")?;
            println!("  {presses} presses: {words}, {}", it.test.is("found")?);
            if round == 0 {
                picture(it, &format!("bbc-{presses}"))?;
            }
            let words = words.trim_start_matches("looks for ").to_owned();
            let fits = if presses == 2 {
                !words.is_empty() && heading.contains(&words) && words != heading
            } else {
                words == heading
            };
            let first = it.test.is("found")?;
            if !first.starts_with("found 1 of ") {
                wrong.push(format!("{presses} presses: {first}"));
            }
            if !fits {
                wrong.push(format!("{presses} presses: {words}"));
            }
            it.hand.real_keys(&[], VK_ESCAPE.0)?;
            it.test.log.quiet(&it.test.dash, 300);
        }
    }
    it.check("words that were not taken", wrong.join("; "), "");
    desk.end()
}

/// Windows leaves the toolbar alone: no snap layouts and no "Close" over dash's own buttons.
/// What Windows does with its own frame shows only on a real desktop.
fn snap(port: u16) -> Result<Checks> {
    const WINDOW_BUTTONS: [i32; 3] = [8, 9, 20];
    let mut desk = Desk::new(port, &["steps"])?;
    let it = &mut desk;
    it.test.run(&["companion cat", "layout"])?;
    it.test.log.quiet(&it.test.dash, 700);
    it.gives("Four", "Open the case", "Bo")?;
    for (large, own, theirs) in [
        (
            false,
            "the toolbar is dash's",
            "the title buttons are Windows'",
        ),
        (true, "also when maximized", "and these stay so"),
    ] {
        if large {
            it.hand.press("button:Maximize")?;
            it.test.log.quiet(&it.test.dash, 1200);
        }
        let mut wrong = Vec::new();
        for name in ["button:Steps from Bo", "button:Downloads", "button:Menu"] {
            let [left, top, right, bottom] = it.hand.find(name)?.place;
            for y in (top..bottom).step_by(4) {
                for x in (left..right).step_by(4) {
                    it.hand.point(x, y)?;
                    let kind = it.hand.kind_of_place(x, y)?;
                    if kind != 1 {
                        wrong.push(format!("{kind} at {x} {y} on {name}"));
                    }
                }
            }
        }
        println!("  {} places are not dash's: {wrong:?}", wrong.len());
        it.check(own, wrong.len().to_string(), "0");
        let last = if large {
            "button:Restore"
        } else {
            "button:Maximize"
        };
        let mut kinds = Vec::new();
        for name in ["button:Minimize", last, "button:Close"] {
            let (x, y) = it.hand.find(name)?.middle();
            it.hand.point(x, y)?;
            kinds.push(it.hand.kind_of_place(x, y)?);
        }
        it.check(theirs, (kinds == WINDOW_BUTTONS).to_string(), "true");
    }
    it.hand.press("button:Restore")?;
    it.test.log.quiet(&it.test.dash, 600);
    it.test.run(&["layout"])?;
    it.test.log.quiet(&it.test.dash, 600);
    it.does("Clear these steps")?;
    desk.end()
}

/// The same with the real pointer on the real desktop: whether Windows opens its snap layouts.
/// It must do so at "Maximize", or this test could not see them.
fn snap_real(port: u16) -> Result<Checks> {
    if std::env::var("DASH_TEST_REAL_MOUSE").is_err() {
        println!("left out: set DASH_TEST_REAL_MOUSE while nobody uses this PC");
        return Ok(Checks::default());
    }
    crate::hand::nobody_is_here()?;
    let mut desk = Desk::new(port, &["steps"])?;
    let it = &mut desk;
    it.test.run(&["companion cat", "layout"])?;
    it.test.log.quiet(&it.test.dash, 700);
    it.gives("Four", "Open the case", "Bo")?;
    let mut last = None;
    // What Windows opens while the pointer rests there. Afterwards it goes away again.
    let mut opens = |it: &mut Desk, name: &str, part: i32| -> Result<Vec<String>> {
        let [left, top, right, bottom] = it.hand.find(name)?.place;
        let (x, y) = it.hand.on_screen(500, 500)?;
        it.hand.real_rest(x, y, &mut last)?;
        std::thread::sleep(Duration::from_millis(1200));
        let before = it.hand.strangers()?;
        let x = left + (right - left) * part / 4;
        it.hand.real_rest(x, (top + bottom) / 2, &mut last)?;
        std::thread::sleep(Duration::from_millis(2000));
        let mut now = it.hand.strangers()?;
        now.retain(|it| !before.contains(it));
        Ok(now.into_iter().map(|(_, class)| class).collect())
    };
    for (large, own, theirs) in [
        (false, "nothing opens over the toolbar", "but at Maximize"),
        (true, "nor when maximized", "and at Restore"),
    ] {
        if large {
            it.hand.press("button:Maximize")?;
            it.test.log.quiet(&it.test.dash, 1200);
        }
        let mut wrong = Vec::new();
        for name in ["button:Steps from Bo", "button:Downloads", "button:Menu"] {
            for part in 1..=3 {
                let came = opens(it, name, part)?;
                if !came.is_empty() {
                    wrong.push(format!("{came:?} at {name}, part {part}"));
                }
            }
        }
        println!("  opened over the toolbar: {wrong:?}");
        it.check(own, wrong.len().to_string(), "0");
        let last = if large {
            "button:Restore"
        } else {
            "button:Maximize"
        };
        let came = opens(it, last, 2)?;
        println!("  opened at {last}: {came:?}");
        it.check(theirs, (!came.is_empty()).to_string(), "true");
    }
    // Since beta.4 dash asks before it closes with unfinished steps, so they are cleared.
    // The pointer goes away first, or the snap layouts lie over the button.
    let (x, y) = it.hand.on_screen(500, 500)?;
    it.hand.real_rest(x, y, &mut last)?;
    std::thread::sleep(Duration::from_millis(1200));
    it.does("button:Steps from Bo")?;
    it.does("row:Clear")?;
    desk.end()
}

/// Closing the window with an unfinished list of steps: dash asks, but only once.
fn guide_end(port: u16) -> Result<Checks> {
    let mut checks = Checks::new();
    for part in ["stays", "closes", "finishes"] {
        let mut desk = Desk::new(port, &["steps"])?;
        let it = &mut desk;
        it.test.run(&["companion cat", "focus-page"])?;
        it.test.log.quiet(&it.test.dash, 900);
        it.gives("Four", "Open the case", "Bo")?;
        it.test.tell("quit")?;
        it.test.log.quiet(&it.test.dash, 1500);
        it.test.tell("notice")?;
        let says = it.test.wait("notice ")?;
        it.check(
            "it asks",
            says,
            "notice Bo still has your steps, at 1 of 4. Closing forgets them.",
        );
        match part {
            "stays" => {
                picture(it, "guide-end")?;
                it.does("button:Cancel")?;
                it.looks("guide", "the steps are still there", "guide 1 of 4")?;
                it.test.tell("notice")?;
                let says = it.test.wait("notice ")?;
                it.check("the question is gone", says.trim_end().into(), "notice");
                // The next time it closes at once, which the end of the test checks.
            }
            "closes" => {
                it.hand.press("button:Close anyway")?;
                let Desk {
                    mut test,
                    checks: mut seen,
                    ..
                } = desk;
                let ended = test.dash.ended_within(Duration::from_secs(8)).is_ok();
                seen.push(("Close anyway", ended.to_string(), "true"));
                checks.extend(seen);
                continue;
            }
            _ => {
                for _ in 0..3 {
                    it.does("button:Done")?;
                }
                it.does("button:Finish")?;
                it.test.tell("notice")?;
                let says = it.test.wait("notice ")?;
                it.check("all done, nothing to ask", says.trim_end().into(), "notice");
                it.looks("guide", "and dash is open", "guide All done")?;
            }
        }
        checks.extend(desk.end()?);
    }
    Ok(checks)
}

/// dash starts on the section of Settings that was open last time, and it is complete.
fn first_page(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    it.test
        .run(&["companion rhino", "settings", "section 1", "close 1"])?;
    it.test.log.quiet(&it.test.dash, 900);
    it.looks("named", "after choosing the section", "named Bhola")?;
    let Desk {
        home,
        mut test,
        mut checks,
        ..
    } = desk;
    test.tell("quit")?;
    test.dash.ended_within(Duration::from_secs(10))?;
    let none = Profile(home.0.join("none"));
    std::mem::forget(std::mem::replace(&mut test.dash.running.profile, none));
    drop(test);
    let mut test = Test::start(port, &home.0, &[])?;
    let seen = test.is("screen ")?;
    checks.push(("Settings again", seen, "screen Settings"));
    let seen = test.is("named")?;
    checks.push(("the name is in its field", seen, "named Bhola"));
    test.end(&home.0)?;
    Ok(checks)
}

/// The buttons of the window, let go before dash has dealt with the press.
fn quick(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    it.test.run(&["companion off"])?;
    let places = ["Minimize", "Maximize"].map(|name| it.hand.find(name).map(|it| it.middle()));
    let [small, large] = places;
    let ((small_x, small_y), (large_x, large_y)) = (small?, large?);
    let page = it.hand.find("Article - Web content")?.middle();
    for wait in [0, 200, 1000, 5000, 60_000] {
        for before in [
            "a page has the keyboard",
            "another window is in front",
            "neither",
        ] {
            it.hand.press_at(page.0, page.1, Button::Left)?;
            it.test.log.quiet(&it.test.dash, 300);
            match before {
                "neither" => it.test.run(&["keys ctrl-l"])?,
                "another window is in front" => it.hand.leave_window(),
                _ => {}
            }
            it.test.log.quiet(&it.test.dash, 300);
            let was = it.hand.shape()?;
            it.hand.flick(large_x, large_y, wait)?;
            it.test.log.quiet(&it.test.dash, 700);
            let large = it.hand.shape()?;
            println!("{before}, {wait} us: {was} then {large}");
            it.check(before, (was != large).to_string(), "true");
            it.hand.show_normal()?;
            it.test.log.quiet(&it.test.dash, 500);
            it.hand.flick(small_x, small_y, wait)?;
            it.test.log.quiet(&it.test.dash, 700);
            it.check("minimized", it.hand.shape()?, "small");
            it.hand.show_normal()?;
            it.test.log.quiet(&it.test.dash, 500);
        }
    }
    desk.end()
}

/// A click in the page, and at once one click on a button of the title bar. The pointer jumps
/// there, and press and release come together.
fn after_page(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    it.test.run(&["companion off"])?;
    let page = it.hand.find("Article - Web content")?.middle();
    for wait in [0, 20, 60, 150, 400, 1500] {
        for time in 1..=3 {
            let (x, y) = it.hand.find("button:Menu")?.middle();
            it.hand.arrive(page.0, page.1, Button::Left, 1)?;
            std::thread::sleep(Duration::from_millis(wait));
            if wait >= 400 {
                let focus = it.test.is("focus")?;
                it.check("the page has the keyboard", focus, "focus page");
                let theirs = it.hand.keyboard_is_in_page()?;
                it.check("Windows says so too", theirs.to_string(), "true");
            }
            it.hand.arrive(x, y, Button::Left, 1)?;
            it.test.log.quiet(&it.test.dash, 500);
            let seen = it.test.is("menu")?;
            println!("menu, {wait} ms after the page, {time}: {seen}");
            it.check("the three dots", seen, "menu true");
            it.test.run(&["keys escape"])?;
            it.test.log.quiet(&it.test.dash, 300);

            let (x, y) = it.hand.find("Maximize")?.middle();
            let was = it.hand.shape()?;
            it.hand.arrive(page.0, page.1, Button::Left, 1)?;
            std::thread::sleep(Duration::from_millis(wait));
            it.hand.arrive_button(x, y)?;
            it.test.log.quiet(&it.test.dash, 600);
            let now = it.hand.shape()?;
            println!("maximize, {wait} ms after the page, {time}: {was} then {now}");
            it.check("a button of the window", (was != now).to_string(), "true");
            it.hand.show_normal()?;
            it.test.log.quiet(&it.test.dash, 400);
        }
    }
    let (x, y) = it.hand.find("Close")?.middle();
    it.hand.arrive(page.0, page.1, Button::Left, 1)?;
    it.hand.arrive_button(x, y)?;
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while it.test.dash.running.child.try_wait()?.is_none() && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100));
    }
    let closed = it.test.dash.running.child.try_wait()?.is_some();
    it.check("the cross", closed.to_string(), "true");
    Ok(std::mem::take(&mut desk.checks))
}

/// The path of a file stays on this PC: no search, and no row that would be one. The names here
/// are made up.
fn paths(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    it.test.run(&["companion off"])?;
    let page = it.test.is("at http")?;
    let says = |it: &Desk| -> Result<bool> {
        let all = it.hand.things()?;
        Ok(all
            .iter()
            .any(|it| it.name.contains("can't open files yet")))
    };
    for (what, path) in [
        ("a path", r"C:\Users\nobody\test.pdf"),
        ("in quotes", "\"C:\\Users\\nobody\\my test.pdf\""),
        ("in the network", r"\\nowhere\nobody\test.pdf"),
        ("as an address", "file:///C:/Users/nobody/test.pdf"),
    ] {
        it.test.run(&["keys ctrl-l"])?;
        it.test.tell(&format!("address {path}"))?;
        it.test.log.quiet(&it.test.dash, 500);
        let rows = it.hand.things()?;
        let searches = rows
            .iter()
            .any(|it| it.name.contains("nobody") && it.name.contains("Search "));
        let seen = format!("says so {}, offers a search {searches}", says(it)?);
        println!("{what}: {seen}");
        it.check("typed", seen, "says so true, offers a search false");
        // Enter, and Alt with it.
        for held in [&[][..], &[0x12]] {
            it.hand.chord(held, 0x0D)?;
            it.test.log.quiet(&it.test.dash, 700);
            let same = it.test.is("at http")? == page && it.test.is("tab ")? == "tab 1 of 1";
            let seen = format!("same page {same}, says so {}", says(it)?);
            it.check("after Enter", seen, "same page true, says so true");
        }
        it.test.run(&["keys escape", "keys escape"])?;
    }
    // From the menu of the field.
    it.test.tell(r"test-copied C:\Users\nobody\test.pdf")?;
    let (x, y) = it.hand.find("button:Reload")?.middle();
    it.hand.press_at(x + 205, y, Button::Right)?;
    it.test.log.quiet(&it.test.dash, 300);
    it.hand.press("row:Paste and go")?;
    it.test.log.quiet(&it.test.dash, 500);
    let seen = format!(
        "same page {}, says so {}",
        it.test.is("at http")? == page,
        says(it)?
    );
    it.check("Paste and go", seen, "same page true, says so true");
    // And the field of a new tab.
    it.test.run(&["keys escape", "keys escape", "new-tab"])?;
    it.test.log.quiet(&it.test.dash, 500);
    if it.there("button:Skip")? {
        it.hand.press("button:Skip")?;
        it.test.log.quiet(&it.test.dash, 400);
    }
    it.hand.ctrl_key(0x56)?;
    it.test.log.quiet(&it.test.dash, 500);
    let seen = format!("{}, says so {}", it.test.is("words")?, says(it)?);
    it.check(
        "in a new tab",
        seen,
        r"words C:\Users\nobody\test.pdf, says so true",
    );
    it.hand.key(0x0D)?;
    it.test.log.quiet(&it.test.dash, 700);
    let seen = format!(
        "at a page {}, says so {}",
        it.test.is("at http")?.contains("http"),
        says(it)?
    );
    it.check("Enter there", seen, "at a page false, says so true");
    desk.end()
}

fn engines(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    it.test.run(&["companion off", "new-tab"])?;
    it.try_out(
        "the welcome ends",
        &["button:Skip"],
        "welcome",
        "welcome false",
    )?;
    for (what, engine, wanted) in [
        ("Google", "row:Google", "search Google"),
        ("Bing", "row:Bing", "search Bing"),
        ("Brave", "row:Brave Search", "search Brave Search"),
        ("Startpage", "row:Startpage", "search Startpage"),
        ("Ecosia", "row:Ecosia", "search Ecosia"),
        ("DuckDuckGo", "row:DuckDuckGo", "search DuckDuckGo"),
    ] {
        it.try_out(what, &["button:Search with", engine], "search", wanted)?;
    }
    // The other button is the one in the address bar.
    let buttons = it.hand.things()?;
    let buttons = buttons
        .iter()
        .filter(|it| it.name.starts_with("Search with"));
    let places: Vec<_> = buttons.map(|it| it.middle()).collect();
    let low = places.iter().max_by_key(|it| it.1).copied();
    let low = low.filter(|it| places.iter().any(|other| other.1 + 60 < it.1));
    if let Some((x, y)) = low {
        it.hand.press_at(x, y, Button::Left)?;
        it.test.log.quiet(&it.test.dash, 300);
    }
    it.try_out("in the search box", &["row:Bing"], "search", "search Bing")?;
    it.try_out(
        "one of their own",
        &["button:Search with", "row:Another one"],
        "screen",
        "screen Settings",
    )?;
    desk.end()
}

/// The button in the toolbar says how far a download is.
fn fetching(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    it.test.tell("open HERE/get/slow.bin")?;
    let far = |name: &str| {
        let part = name.strip_suffix(" percent")?.rsplit(' ').next()?;
        part.parse::<u32>().ok()
    };
    let mut seen = Vec::new();
    let end = std::time::Instant::now() + Duration::from_secs(12);
    while std::time::Instant::now() < end && seen.len() < 3 {
        let name = it.hand.look("button:Downloads")?.map(|it| it.name);
        if let Some(part) = name.as_deref().and_then(far)
            && seen.last() != Some(&part)
        {
            seen.push(part);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("percent: {seen:?}");
    // The slow page sends its file in few large pieces.
    let grows = seen.len() > 1 && seen.is_sorted();
    it.check("the button counts", grows.to_string(), "true");
    desk.test.close()?;
    Ok(desk.checks)
}

/// Only reads what is on the clipboard. Without a checksum there, dash shows that of the file.
fn checksum(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    it.test.tell("open HERE/get/sum")?;
    let done = |line: &str| line.starts_with("file ") && line.contains(" done ");
    let limit = Duration::from_secs(20);
    it.test
        .log
        .wait_until(&it.test.dash, "a file", limit, done)?;
    it.test.run(&["companion off", "new-tab"])?;
    it.hand.press("button:Downloads")?;
    it.test.log.quiet(&it.test.dash, 300);
    let compare = "row:Compare with the checksum I copied";
    if !it.there(compare)? {
        it.hand.press("Check this file")?;
        it.test.log.quiet(&it.test.dash, 300);
    }
    it.hand.press(compare)?;
    let said = it.test.wait("checksum ")?;
    println!("  {said}");
    it.test.log.quiet(&it.test.dash, 400);
    let again = it.there("row:Check again")?;
    it.check("the file was compared", again.to_string(), "true");
    desk.end()
}

/// Its window belongs to a second dash, which ends with the first one here.
fn agent(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    let group = processes::Group::of(&it.test.dash.running.child)?;
    let root = it.test.dash.running.id();
    it.hand.press("button:Menu")?;
    it.test.log.quiet(&it.test.dash, 300);
    let offered = it.there("row:Agent mode")?;
    it.check(
        "off: the menu does not offer it",
        offered.to_string(),
        "false",
    );
    it.test
        .run(&["keys escape", "companion off", "settings", "section 8"])?;
    it.hand.press("button:Agent mode")?;
    it.test.log.quiet(&it.test.dash, 400);
    // The advice comes first.
    it.hand.press("button:Turn on")?;
    it.test.log.quiet(&it.test.dash, 400);
    let before = windows_of_agent(root)?;
    it.hand.press("button:Menu")?;
    it.test.log.quiet(&it.test.dash, 300);
    it.hand.press("row:Agent mode")?;
    let end = std::time::Instant::now() + Duration::from_secs(15);
    let mut opened = before;
    while opened == before && std::time::Instant::now() < end {
        it.test.log.quiet(&it.test.dash, 250);
        opened = windows_of_agent(root)?;
    }
    it.check("its window opens", (opened - before).to_string(), "1");
    group.stop()?;
    Ok(desk.checks)
}

/// Those with the title of an agent's window, in programs that this dash has started.
fn windows_of_agent(root: u32) -> Result<usize> {
    let started = processes::tree(root)?.into_iter().map(|(pid, _)| pid);
    let started: Vec<_> = started.filter(|&pid| pid != root).collect();
    let titles = windows_of(&started).into_iter().map(|it| title(it.0));
    Ok(titles.filter(|it| it.contains("agent window")).count())
}

/// The rest of the menu.
fn tools(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["links"])?;
    let it = &mut desk;
    it.test.run(&["companion off"])?;
    it.try_out(
        "the links of a page",
        &["button:Menu", "Page tools", "row:Download links"],
        "screen",
        "screen Download links",
    )?;
    it.test.run(&["select 1"])?;
    it.try_out(
        "why it does not load",
        &["button:Menu", "Page tools", "row:Why won't it load"],
        "screen",
        "screen Why won't it load?",
    )?;
    it.try_out(
        "the task manager",
        &["button:Menu", "row:Task manager"],
        "screen",
        "screen Task manager",
    )?;
    it.try_out(
        "questions of sites",
        &["button:Menu", "row:Site permissions"],
        "screen",
        "screen Site permissions",
    )?;
    it.hand.press("button:Menu")?;
    it.hand.press("row:New private window")?;
    let opened = it.test.wait("private window").is_ok();
    it.check("a private window", opened.to_string(), "true");
    it.test.run(&["private quit"])?;
    desk.end()
}

/// A private window opens on the screen where the user is.
fn screens(_port: u16) -> Result<Checks> {
    crate::place::private_beside()
}

/// Does what DASH_PRESS_STEPS says and tells what comes of it, for looking into a fault.
/// "+Menu" presses with the hand, "=menu" asks dash, "#13" is a key, "?Reset" looks for a
/// name, and anything else goes to dash.
/// Where dash goes when the tab on screen sleeps or closes: to the page used last that is awake.
/// Never to a page of its own, and it wakes nothing.
fn leaving(port: u16) -> Result<Checks> {
    let mut checks = Checks::new();
    for settings in [false, true] {
        for sleeps in [true, false] {
            let what = match (settings, sleeps) {
                (false, true) => ["sleep", "sleep, others asleep", "sleep, a new tab is there"],
                (false, false) => ["close", "close, others asleep", "close, a new tab is there"],
                (true, true) => [
                    "sleep beside Settings",
                    "sleep beside Settings, others asleep",
                    "sleep beside Settings, a new tab is there",
                ],
                (true, false) => [
                    "close beside Settings",
                    "close beside Settings, others asleep",
                    "close beside Settings, a new tab is there",
                ],
            };
            checks.extend(leave(port, settings, sleeps, what)?);
        }
    }
    Ok(checks)
}

/// The page in front: the end of its address, or which one of dash's own.
fn in_front(test: &mut Test) -> Result<String> {
    let at = test.is("at ")?;
    let screen = test.is("screen ")?;
    Ok(match (at.rsplit('/').next(), screen.as_str()) {
        (Some(page), _) if at.contains('/') => page.to_owned(),
        (_, "screen none") => "new tab".into(),
        (_, own) => own.to_owned(),
    })
}

fn leave(port: u16, settings: bool, sleeps: bool, what: [&'static str; 3]) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article", "look", "keys", "untouched"])?;
    let it = &mut desk;
    it.test.run(&["companion off"])?;
    // Used in this order. The neighbours of the last one are others.
    for tab in [4, 2, 1] {
        it.test.run(&[&format!("select {tab}")])?;
    }
    if settings {
        it.test.run(&["settings"])?;
    }
    it.test.run(&["select 3"])?;
    let start = it.test.log.0.len();
    let go = |it: &mut Desk, tab: &str| -> Result<String> {
        if sleeps {
            it.hand.press_with(tab, Button::Right)?;
            it.test.log.quiet(&it.test.dash, 300);
            it.hand.press("row:Sleep now")?;
        } else {
            it.hand.press_with(tab, Button::Middle)?;
        }
        it.test.log.quiet(&it.test.dash, 1200);
        in_front(&mut it.test)
    };
    let first = go(it, "tab:keys")?;
    let is_right = first == "article";
    it.check(what[0], first, "article");
    if !is_right {
        // The rest builds on it.
        return desk.end();
    }
    // Now all the others sleep.
    it.test.run(&["sleep 2", "sleep 4"])?;
    // Whichever is first.
    let end = std::time::Instant::now() + Duration::from_secs(20);
    let sleeps = |it: &Desk, tab: &str| {
        it.test.log.0[start..]
            .iter()
            .any(|line| line.starts_with(tab))
    };
    while !(sleeps(it, "slept 2 ") && sleeps(it, "slept 4 ")) {
        ensure!(
            std::time::Instant::now() < end,
            "still awake: {:?}",
            &it.test.log.0[start..]
        );
        it.test.log.quiet(&it.test.dash, 100);
    }
    it.test.log.quiet(&it.test.dash, 2500);
    let second = go(it, "tab:Article")?;
    it.check(what[1], second, "new tab");
    // Again, from a page that is opened now.
    it.test.tell("select 2")?;
    it.test.wait("woke 2")?;
    it.test.log.quiet(&it.test.dash, 800);
    let third = go(it, "tab:look")?;
    it.check(what[2], third, "new tab");
    let woke = it.test.log.0[start..]
        .iter()
        .filter(|line| line.starts_with("woke "));
    let woke = woke.cloned().collect::<Vec<_>>().join(", ");
    it.check("woken", woke, "woke 2");
    desk.end()
}

/// A new private window has the keyboard, whatever had it before.
fn private(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article"])?;
    let it = &mut desk;
    it.test.run(&["companion off", "new-tab"])?;
    it.hand.press("button:Skip")?;
    it.test.run(&["select 1", "focus-page"])?;
    it.hand.press("button:Menu")?;
    it.test.log.quiet(&it.test.dash, 300);
    it.hand.press("row:New private window")?;
    it.test.wait("private window")?;
    it.test.log.quiet(&it.test.dash, 700);
    for key in *b"AB" {
        it.hand.key(key.into())?;
    }
    it.test.log.quiet(&it.test.dash, 400);
    it.test.tell("private describe")?;
    let line = it.test.wait("is ")?;
    let words = line.split(", ").find(|it| it.starts_with("words"));
    it.check(
        "typed at once",
        words.unwrap_or(&line).to_owned(),
        "words ab",
    );
    desk.end()
}

/// A notice is only looked at.
fn notices(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["keys", "article"])?;
    let it = &mut desk;
    const WORDS: &str = "Nothing is selected on this page.";
    let notice = ["button:Menu", "Page tools", "Copy selection as clean text"];
    let show = |it: &mut Desk| -> Result<()> {
        it.test.run(&["select 1", "focus-page"])?;
        for name in notice {
            it.hand.press(name)?;
            it.test.log.quiet(&it.test.dash, 250);
        }
        Ok(())
    };
    it.test.run(&["companion off"])?;
    show(it)?;
    it.try_out("the main menu", &["button:Menu"], "menu", "menu true")?;
    it.test.run(&["keys escape"])?;
    show(it)?;
    let there = it.there(WORDS)?;
    if !there {
        let names = it.hand.things()?;
        println!(
            "  {:?}",
            names.iter().map(|it| &it.name).collect::<Vec<_>>()
        );
    }
    it.check("a notice is there", there.to_string(), "true");
    it.hand.key(b'A'.into())?;
    let keys = typed(it);
    it.check("the page still has the keys", keys, "a");
    it.try_out("a tab", &["tab:Article"], "tab ", "tab 2 of 2")?;
    show(it)?;
    it.try_out("the downloads", &["button:Downloads"], "menu", "menu true")?;
    it.test.run(&["keys escape"])?;
    // A menu that is open stays when the time of the notice is over.
    show(it)?;
    it.hand.press("button:Menu")?;
    it.test.log.quiet(&it.test.dash, 3200);
    let open = it.test.is("menu")?;
    it.check("the menu stays open", open, "menu true");
    desk.end()
}

/// Nothing stays lit or moves only with the pointer once it has gone to the page.
fn lit(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article", "story"])?;
    let it = &mut desk;
    it.test.run(&["companion off", "sleep 1"])?;
    it.has_slept(1)?;
    it.test.log.quiet(&it.test.dash, 600);
    let tab = it.hand.find("tab:Article")?;
    let (x, y) = tab.middle();
    // Beside its name.
    let spot = (tab.place[0] + 40, tab.place[1] + 4);
    let page = it.hand.on_screen(600, 500)?;
    let calm = it.hand.color(spot.0, spot.1)?;
    it.hand.point(x - 3, y)?;
    it.hand.point(x, y)?;
    it.test.log.quiet(&it.test.dash, 1500);
    let is_lit = it.hand.color(spot.0, spot.1)? != calm;
    it.check("a tab lights up", is_lit.to_string(), "true");
    let windows = |it: &Desk| windows_of(&[it.test.dash.running.id()]).len();
    let bubble = windows(it);
    it.hand.jump_to(page.0, page.1)?;
    it.test.log.quiet(&it.test.dash, 700);
    let same = it.hand.color(spot.0, spot.1)? == calm;
    it.check("it is itself again", same.to_string(), "true");
    let gone = windows(it) < bubble;
    it.check("its bubble is gone", gone.to_string(), "true");

    it.test.run(&["select 2"])?;
    let button = it.hand.find("button:Downloads")?;
    let spot = (button.place[0] + 5, button.place[1] + 5);
    let calm = it.hand.color(spot.0, spot.1)?;
    it.test.tell("open HERE/slow")?;
    it.test.log.quiet(&it.test.dash, 1200);
    it.hand.press("button:Downloads")?;
    it.test.log.quiet(&it.test.dash, 400);
    it.hand.press("row:Downloads at once")?;
    it.test.log.quiet(&it.test.dash, 300);
    let things = it.hand.things()?;
    let row = things
        .iter()
        .find(|it| it.name.starts_with("Downloads at once"));
    let row = row.map_or("", |it| &it.name).to_owned();
    println!("  {row}");
    let five = row.ends_with('5');
    it.check("one press is one step", five.to_string(), "true");
    it.hand.press_at(page.0, page.1, Button::Left)?;
    it.hand.jump_to(page.0, page.1)?;
    it.test.log.quiet(&it.test.dash, 700);
    let same = it.hand.color(spot.0, spot.1)? == calm;
    it.check("the button is itself again", same.to_string(), "true");
    // The lowest part of the button. Asking for its name would make dash draw.
    let wide = (button.place[2] - button.place[0]) as usize;
    let bar = |it: &Desk| it.hand.colors(button.place[0], button.place[3] - 4, wide);
    let mut seen = vec![bar(it)?];
    for _ in 0..12 {
        std::thread::sleep(Duration::from_millis(500));
        let now = bar(it)?;
        if seen.last() != Some(&now) {
            seen.push(now);
        }
    }
    let moved = seen.len() - 1;
    println!("  the bar moved {moved} times in six seconds");
    it.check("its bar goes on", (moved > 3).to_string(), "true");
    it.test.run(&["download cancel 1"])?;
    desk.end()
}

/// A tab that wakes keeps its row while the pointer is there.
fn rows(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["article", "look", "keys", "story"])?;
    let it = &mut desk;
    it.test
        .run(&["companion off", "sleep 1", "sleep 2", "sleep 3"])?;
    for tab in 1..=3 {
        it.has_slept(tab)?;
    }
    it.test.log.quiet(&it.test.dash, 800);
    let names = ["tab:Article", "tab:look", "tab:keys", "tab:A story"];
    let places = |it: &Desk| -> Result<Vec<[i32; 4]>> {
        names
            .iter()
            .map(|name| Ok(it.hand.find(name)?.place))
            .collect()
    };
    let before = places(it)?;
    it.hand.press("tab:look")?;
    it.test.wait("woke 2")?;
    it.test.log.quiet(&it.test.dash, 900);
    let same = places(it)? == before;
    it.check("rows stay under the pointer", same.to_string(), "true");
    let page = it.hand.on_screen(600, 500)?;
    it.hand.jump_to(page.0, page.1)?;
    it.test.log.quiet(&it.test.dash, 400);
    let same = places(it)? == before;
    it.check("nor right after it has left", same.to_string(), "true");
    it.test.log.quiet(&it.test.dash, 2500);
    let moved = places(it)? != before;
    it.check("and go to their places later", moved.to_string(), "true");
    desk.end()
}

/// A turn of the wheel moves the tabs along the top smoothly.
fn wheel(port: u16) -> Result<Checks> {
    let mut desk = Desk::new(port, &["keys"])?;
    let it = &mut desk;
    it.test.run(&["companion off"])?;
    it.test.run(&["new-tab"; 4])?;
    it.test.run(&["open HERE/article"])?;
    it.test.run(&["new-tab"; 22])?;
    it.test.run(&["layout", "select 1"])?;
    it.test.log.quiet(&it.test.dash, 800);
    let tab = it.hand.find("tab:Article")?;
    let (x, y) = tab.middle();
    it.hand.point(x, y)?;
    it.test.log.quiet(&it.test.dash, 400);
    // Where its picture is, the only one of its color.
    let color = it.hand.color(tab.place[0] + 14, y)?;
    let far = (tab.place[0] - 300).max(it.hand.on_screen(2, 2)?.0);
    let at = |it: &Desk| -> Result<Option<usize>> {
        let row = it.hand.colors(far, y, 340)?;
        Ok(row.iter().position(|&other| other == color))
    };
    let mut seen = vec![at(it)?];
    it.hand.wheel(x, y, -120)?;
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_millis(500) {
        let now = at(it)?;
        if seen.last() != Some(&now) {
            seen.push(now);
        }
    }
    println!("  {seen:?}");
    it.check("it glides", (seen.len() > 3).to_string(), "true");
    desk.end()
}

fn probe(port: u16) -> Result<Checks> {
    let steps = std::env::var("DASH_PRESS_STEPS").unwrap_or_default();
    let mut steps = steps.split(";");
    let pages: Vec<&str> = steps.next().unwrap_or_default().split(" ").collect();
    let mut desk = Desk::new(port, &pages)?;
    let it = &mut desk;
    for step in steps {
        let from = it.test.log.0.len();
        let found = match step.split_at(1) {
            ("+", name) => format!("{:?}", it.hand.press(name)?),
            ("=", about) => it.test.is(about)?,
            ("#", key) => format!("{:?}", it.hand.key(key.parse()?)),
            ("?", name) => format!("{:?}", it.hand.look(name)?.map(|it| (it.name, it.place))),
            _ => {
                it.test.tell(step)?;
                String::new()
            }
        };
        it.test.log.quiet(&it.test.dash, 400);
        println!("{step}: {found}");
        for line in it.test.log.0[from..]
            .iter()
            .filter(|it| !it.starts_with("is "))
        {
            println!("    {line}");
        }
    }
    println!(
        "{}",
        it.test
            .dash
            .full_log()
            .lines()
            .filter(|it| !it.contains("cursor position"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    desk.end()
}
