//! Which pages stay in the history: not those that were there only for a moment, on the way
//! to another one. Reads dash's own file after it has ended.

use anyhow::Result;

use crate::{
    Profile,
    choices::Test,
    leave::{Checks, print},
};

pub fn run(port: u16) -> Result<()> {
    let home = Profile::new()?;
    let mut test = Test::start(port, &home.0, &["look"])?;
    // The user goes on quickly: both are pages that the user wanted.
    test.run(&["go HERE/article?by-the-user"])?;
    for (page, end) in [
        ("check", "/article?behind-the-check"),
        ("hop", "/article?behind-the-hop"),
        ("soon", "/soon"),
    ] {
        test.tell(&format!("open HERE/{page}"))?;
        test.log.quiet(&test.dash, 3500);
        println!("  {page}: {} ({end})", test.is("at ")?);
    }
    test.tell("open HERE/article?__cf_chl_tk=abc&word=a%20b")?;
    test.log.quiet(&test.dash, 1500);
    // Codes that a site made up may be needed.
    test.tell("open HERE/article?code=1&state=2")?;
    test.log.quiet(&test.dash, 1500);
    test.end(&home.0)?;

    let file = home.0.join("data/dash.db");
    let database = rusqlite::Connection::open(file)?;
    let has = |page: &str| -> Result<String> {
        let sql = "SELECT count(*) FROM history WHERE url = ?";
        let url = format!("http://127.0.0.1:{port}/{page}");
        let count: i64 = database.query_row(sql, [url], |row| row.get(0))?;
        Ok(if count == 1 { "kept" } else { "not there" }.into())
    };
    let mut checks = Checks::new();
    for (what, page, wanted) in [
        ("the first page", "look", "kept"),
        ("the next, soon after", "article?by-the-user", "kept"),
        ("a check", "check", "not there"),
        ("the page behind it", "article?behind-the-check", "kept"),
        ("a page that goes on by itself", "hop", "not there"),
        ("where it goes", "article?behind-the-hop", "kept"),
        ("a page that brings a file", "soon", "kept"),
        (
            "a one-time code",
            "article?__cf_chl_tk=abc&word=a%20b",
            "not there",
        ),
        ("the same page without it", "article?word=a%20b", "kept"),
        ("a site's own code", "article?code=1&state=2", "kept"),
    ] {
        checks.push((what, has(page)?, wanted));
    }
    print(checks)
}
