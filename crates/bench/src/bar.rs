//! Checks that the address bar claims something only beside the page's own address: every
//! way out of the bar brings the address back, and typed text has a search icon.

use anyhow::Result;

use crate::{
    Profile,
    choices::Test,
    leave::{Checks, print},
};

const TYPED: &str = "Search r";

/// The mark at the start of the bar, and its text.
fn bar(test: &mut Test) -> Result<String> {
    let mark = test.is("bar ")?;
    let shown = test.is("shown")?;
    let mark = mark.trim_start_matches("bar ");
    let port = format!(":{}", test.port());
    Ok(format!("{mark} {}", shown.trim_start_matches("shown").trim_start()).replace(&port, ""))
}

pub fn run(port: u16) -> Result<()> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let mut test = Test::start(port, &home.0, &["look", "guarded"])?;
    let (look, guarded) = (
        "Page(Local) http://127.0.0.1/look",
        "Page(Local) http://127.0.0.1/guarded",
    );
    macro_rules! seen {
        ($what:expr, $expected:expr) => {{
            let bar = bar(&mut test)?;
            checks.push(($what, bar, $expected));
        }};
    }
    // Types, looks, then leaves the bar in some way.
    macro_rules! leaves {
        ($what:expr, $commands:expr, $expected:expr) => {{
            test.run(&["address r"])?;
            seen!("typing", TYPED);
            test.run($commands)?;
            seen!($what, $expected);
        }};
    }
    test.run(&["select 1"])?;
    seen!("a page", look);
    leaves!("another tab", &["select 2"], guarded);
    leaves!("the first again", &["select 1"], look);
    leaves!("the next tab by key", &["keys ctrl-tab"], guarded);
    test.run(&["select 1"])?;
    leaves!("Escape twice", &["keys escape", "keys escape"], look);
    leaves!("the main menu", &["menu"], look);
    test.run(&["keys escape"])?;
    leaves!("the menu of a tab", &["tab-menu 1"], look);
    test.run(&["keys escape"])?;
    leaves!("find", &["keys ctrl-f"], look);
    test.run(&["keys escape"])?;
    leaves!("Tab", &["keys escape", "keys tab"], look);
    // GPUI tells dash about a lost focus only while its window is the active one. All of the
    // above passed although typed text stayed when another program was in front.
    let process = test.dash.running.id();
    crate::place::deactivate(process);
    leaves!("find, behind another program", &["keys ctrl-f"], look);
    let list = test.is("menu ")?;
    checks.push(("its suggestions went too", list, "menu false"));
    test.run(&["keys escape"])?;
    leaves!("a menu, behind another program", &["menu"], look);
    test.run(&["keys escape"])?;
    crate::place::activate(process);
    test.run(&["select 1"])?;
    leaves!("the history", &["history"], "Search ");
    test.run(&["select 1"])?;
    seen!("back from it", look);
    leaves!("a click in the page", &["focus-page"], look);

    // Another page in the same tab.
    test.run(&["go HERE/article"])?;
    leaves!("back", &["back"], look);
    leaves!(
        "forward",
        &["forward"],
        "Page(Local) http://127.0.0.1/article"
    );
    leaves!(
        "reload",
        &["keys f5"],
        "Page(Local) http://127.0.0.1/article"
    );
    test.run(&["address r", "go http://localhost:PORT/look"])?;
    test.log.quiet(&test.dash, 800);
    seen!("the page changes while I type", TYPED);
    test.run(&["keys escape", "keys escape"])?;
    seen!("then I leave the bar", "Page(Local) http://localhost/look");
    test.run(&["keys ctrl-l", "go HERE/look"])?;
    test.log.quiet(&test.dash, 800);
    seen!("it changes and I have not typed", look);
    test.run(&["address r", "go HERE/moved"])?;
    test.log.quiet(&test.dash, 800);
    seen!("a redirect while I type", TYPED);
    test.run(&["select 2", "select 1"])?;
    seen!("after the redirect", "Page(Local) http://127.0.0.1/article");

    // Asleep, unloaded and awake.
    test.run(&["address r", "select 2"])?;
    test.tell("sleep 1")?;
    test.wait("slept 1")?;
    test.run(&["address r", "select 1"])?;
    test.log.quiet(&test.dash, 1200);
    seen!("a tab that slept", "Page(Local) http://127.0.0.1/article");

    // Nothing answers there.
    test.run(&["address r", "go http://127.0.0.1:9/nothing"])?;
    test.log.quiet(&test.dash, 3500);
    seen!("a load that fails while I type", TYPED);
    test.run(&["keys escape", "keys escape"])?;
    seen!("its address", "Page(Local) http://127.0.0.1:9/nothing");

    // A new tab says nothing about itself.
    test.run(&["new-tab"])?;
    seen!("a new tab", "Search ");
    leaves!(
        "closing it",
        &["keys ctrl-w", "select 1"],
        "Page(Local) http://127.0.0.1:9/nothing"
    );

    // A private window looks after its own bar. Its commands start with "private".
    test.tell("private-window")?;
    test.wait("private window")?;
    test.run(&["private open HERE/look", "private address r"])?;
    test.log.quiet(&test.dash, 600);
    seen!(
        "the other window, meanwhile",
        "Page(Local) http://127.0.0.1:9/nothing"
    );
    test.tell("private describe")?;
    let private = test.wait("is ")?;
    let typed = private.contains("bar Search, shown r");
    checks.push(("typing in a private window", typed.to_string(), "true"));
    test.run(&["private menu"])?;
    test.tell("private describe")?;
    let private = test.wait("is ")?;
    let back = private.contains("bar Page(Local), shown http");
    checks.push(("then its menu", back.to_string(), "true"));
    test.run(&["private quit"])?;
    test.close()?;
    print(checks)
}
