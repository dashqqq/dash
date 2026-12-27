//! Checks "Why won't it load?" and saving pages as Markdown.

use std::{fs, path::Path, thread};

use anyhow::{Result, anyhow, ensure};

use crate::{
    Profile,
    choices::Test,
    leave::{Checks, print},
};

/// The longest that a check of the way to a site may take.
const LONGEST: u64 = 60;

pub fn run(port: u16) -> Result<()> {
    let checks = thread::scope(|scope| {
        let tests = [ways, saving].map(|test| scope.spawn(move || test(port)));
        let mut checks = Checks::new();
        for test in tests {
            match test.join().map_err(|_| anyhow!("a test panicked"))? {
                Ok(results) => checks.extend(results),
                Err(error) => checks.push(("a whole test", format!("{error:?}"), "an end")),
            }
        }
        anyhow::Ok(checks)
    })?;
    print(checks)
}

/// Asks why, and returns the blamed step.
fn why(test: &mut Test) -> Result<String> {
    test.tell("why")?;
    let line = test.log.wait_long(&test.dash, "path ", LONGEST)?;
    println!("  {line}");
    Ok(line.splitn(3, ' ').nth(2).unwrap_or_default().to_owned())
}

/// The steps before the site are those of this PC, so only the blamed step is compared.
fn ways(port: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let mut test = Test::start(port, &home.0, &["untouched"])?;
    checks.push(("a site that works", why(&mut test)?, "None"));
    test.tell("open HERE/broken")?;
    test.wait("loaded 3")?;
    checks.push(("an overloaded site", why(&mut test)?, "Some(Answer)"));
    // Nobody listens on this port.
    test.tell("open http://127.0.0.1:9/")?;
    test.log.quiet(&test.dash, 4000);
    checks.push(("a closed door", why(&mut test)?, "Some(Site)"));
    test.tell("open http://no-such-site.invalid/")?;
    test.log.quiet(&test.dash, 4000);
    checks.push(("a wrong name", why(&mut test)?, "Some(Dns)"));
    // Ending dash while it looks must not hold it up.
    test.tell("why")?;
    test.log.quiet(&test.dash, 200);
    test.close()?;
    checks.push(("closed while looking", "closed".into(), "closed"));
    Ok(checks)
}

fn saving(port: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut checks = Checks::new();
    let mut test = Test::start(port, &home.0, &["story"])?;
    let page = home.0.join("page.md");
    let some = home.0.join("some.md");
    let text = save(&mut test, "save-markdown", &page)?;
    println!("{text}");
    let here = format!("http://127.0.0.1:{port}");
    for (what, words) in [
        (
            "title and address",
            format!("# A story\n\nSource: <{here}/story>"),
        ),
        ("full links", format!("[a link]({here}/other?a=1)")),
        (
            "table",
            "| Name | Count |\n| --- | --- |\n| a \\| b | 2 |".into(),
        ),
        ("list", "- one".into()),
    ] {
        checks.push((what, text.contains(&words).to_string(), "true"));
    }
    // With a backslash before it, it is text.
    let text = text.replace("\\<", "");
    for (what, words) in [
        ("menus are left out", "Navigation"),
        ("hidden text", "SECRET-HIDDEN"),
        ("fields", "SECRET-TYPED"),
        ("scripts", "SECRET-SCRIPT"),
        ("script links", "javascript:"),
        ("live HTML", "<img"),
    ] {
        checks.push((what, text.contains(words).to_string(), "false"));
    }
    let chosen = save(&mut test, "save-selection", &some)?;
    checks.push(("selection", chosen.trim().into(), "Only **this** part."));

    test.tell("open HERE/untouched")?;
    test.wait("loaded 2")?;
    test.tell(&format!("save-selection {}", some.display()))?;
    checks.push(("nothing selected", test.wait("markdown")?, "markdown none"));
    test.close()?;
    Ok(checks)
}

fn save(test: &mut Test, command: &str, path: &Path) -> Result<String> {
    test.tell(&format!("{command} {}", path.display()))?;
    test.wait("markdown")?;
    test.log.quiet(&test.dash, 500);
    ensure!(path.exists(), "no file was written");
    Ok(fs::read_to_string(path)?)
}
