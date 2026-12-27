//! Pages that nobody wants to find again: checks that a site shows for a moment before the
//! real page, and codes in addresses that are used once.

use anyhow::Result;
use rusqlite::params;

use crate::{database::Database, host};

/// Titles of such checks, in lower case. Only whole titles: an article may be called
/// "Just a moment, please: a history of waiting".
const CHECKS: &[&str] = &[
    "just a moment...",
    "just a moment…",
    "nur einen moment...",
    "nur einen moment…",
    "un instant...",
    "un instant…",
    "un momento...",
    "un momento…",
    "attention required! | cloudflare",
    "checking your browser before accessing",
    "checking your browser...",
    "checking if the site connection is secure",
    "verifying you are human",
    "verify you are human",
    "ddos-guard",
    "one moment, please...",
    "security checkpoint",
    "vercel security checkpoint",
];

/// Whether a page with this title only looks whether a person is there.
pub fn is_check(title: &str) -> bool {
    let title = title.trim().to_lowercase();
    CHECKS.contains(&title.as_str())
}

/// Adds a code for one visit or one click to any address, so every site works without it.
/// Codes that a site made up itself, as in "code=" or "token=", stay: only the site knows
/// whether the page needs them.
fn is_one_time(name: &str) -> bool {
    name.starts_with("__cf_chl_")
        || ["fbclid", "gclid", "gbraid", "wbraid", "dclid", "msclkid"].contains(&name)
}

/// The address without such codes. The rest stays letter by letter.
pub fn lasting(url: &str) -> String {
    let (before, fragment) = match url.find('#') {
        Some(at) => url.split_at(at),
        None => (url, ""),
    };
    let Some((page, query)) = before.split_once('?') else {
        return url.into();
    };
    let is_code = |part: &&str| is_one_time(part.split('=').next().unwrap_or_default());
    if !query.split('&').any(|part| is_code(&part)) {
        return url.into();
    }
    let kept: Vec<_> = query.split('&').filter(|part| !is_code(part)).collect();
    match kept.is_empty() {
        true => format!("{page}{fragment}"),
        false => format!("{page}?{}{fragment}", kept.join("&")),
    }
}

/// Set once the history from before these rules is clean.
const DONE: &str = "history-without-checks";

impl Database {
    /// Takes back the latest visit of a page that was only on the way to another.
    pub fn drop_visit(&mut self, url: &str) -> Result<()> {
        let url = lasting(url);
        let change = self.connection.transaction()?;
        change.execute(
            "DELETE FROM visits WHERE rowid = (SELECT visits.rowid FROM visits
                 JOIN history ON history.id = page WHERE url = ? ORDER BY time DESC LIMIT 1)",
            [&url],
        )?;
        change.execute(
            "UPDATE history SET visits = visits - 1,
                 last = (SELECT coalesce(max(time), 0) FROM visits WHERE page = history.id)
             WHERE url = ?",
            [&url],
        )?;
        let gone = change.execute("DELETE FROM history WHERE url = ? AND visits < 1", [&url])?;
        change.commit()?;
        if gone > 0 {
            self.recall = None;
        }
        self.remember(&url)
    }

    /// Does the same for everything from before. Once for each profile.
    pub fn drop_checks(&mut self) -> Result<()> {
        let done = "SELECT EXISTS (SELECT 1 FROM settings WHERE name = ?)";
        if self.connection.query_row(done, [DONE], |row| row.get(0))? {
            return Ok(());
        }
        let change = self.connection.transaction()?;
        {
            let mut all = change.prepare("SELECT id, url, title FROM history")?;
            let mut rows = all.query([])?;
            let (mut checks, mut codes) = (Vec::new(), Vec::new());
            while let Some(row) = rows.next()? {
                let (id, url): (i64, &str) = (row.get(0)?, row.get_ref(1)?.as_str()?);
                if is_check(row.get_ref(2)?.as_str()?) {
                    checks.push(id);
                } else if lasting(url) != url {
                    codes.push((id, lasting(url)));
                }
            }
            for id in checks {
                change.execute("DELETE FROM visits WHERE page = ?", [id])?;
                change.execute("DELETE FROM history WHERE id = ?", [id])?;
            }
            for (id, url) in codes {
                // The page may be there without its code as well, or twice with one.
                change.execute(
                    "INSERT INTO history (url, host, title, visits, last)
                         SELECT ?1, ?2, title, 0, 0 FROM history WHERE id = ?3
                     ON CONFLICT (url) DO NOTHING",
                    params![url, host(&url), id],
                )?;
                let new: i64 =
                    change.query_row("SELECT id FROM history WHERE url = ?", [&url], |row| {
                        row.get(0)
                    })?;
                change.execute("UPDATE visits SET page = ? WHERE page = ?", [new, id])?;
                change.execute(
                    "UPDATE OR IGNORE moved_visits SET page = ? WHERE page = ?",
                    [new, id],
                )?;
                change.execute("DELETE FROM moved_visits WHERE page = ?", [id])?;
                change.execute(
                    "UPDATE history SET visits = history.visits + old.visits,
                         last = max(history.last, old.last)
                     FROM (SELECT visits, last FROM history WHERE id = ?) AS old
                     WHERE history.id = ?",
                    [id, new],
                )?;
                change.execute("DELETE FROM history WHERE id = ?", [id])?;
            }
        }
        change.execute(
            "INSERT OR REPLACE INTO settings (name, value) VALUES (?, 'on')",
            [DONE],
        )?;
        change.commit()?;
        self.recall = None;
        self.scrub()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Folder;

    #[test]
    fn only_whole_titles_are_checks() {
        for check in [
            "Just a moment...",
            " just a moment... ",
            "Nur einen Moment…",
        ] {
            assert!(is_check(check), "{check}");
        }
        for page in ["", "Just a moment... in time", "Moment", "Cloudflare"] {
            assert!(!is_check(page), "{page}");
        }
    }

    #[test]
    fn only_codes_that_no_site_needs_are_removed() {
        for (url, wanted) in [
            ("https://a/b?__cf_chl_tk=x1", "https://a/b"),
            (
                "https://a/b?q=1&__cf_chl_rt_tk=x&r=%20#c",
                "https://a/b?q=1&r=%20#c",
            ),
            ("https://a/?fbclid=1&gclid=2", "https://a/"),
        ] {
            assert_eq!(lasting(url), wanted);
        }
        for same in [
            "https://a/?code=1&state=2",
            "https://a/?token=1",
            "https://a/?",
            "https://a/?a&&b=",
            "https://a/#?fbclid=1",
            "https://a/?mygclid=1",
        ] {
            assert_eq!(lasting(same), same);
        }
    }

    fn urls(database: &mut Database, text: &str) -> Vec<(String, u32)> {
        let found = database.suggest(text, 9, 100).unwrap().into_iter();
        let mut found: Vec<_> = found.map(|page| (page.url, page.visits)).collect();
        found.sort();
        found
    }

    #[test]
    fn a_page_on_the_way_is_forgotten_and_older_visits_stay() {
        let folder = Folder::new("passing");
        let (mut database, _) = Database::open(&folder.file()).unwrap();
        database.add_visit("https://a.example/", "A", 1).unwrap();
        database.add_visit("https://a.example/", "A", 9).unwrap();
        database
            .add_visit("https://a.example/way", "Way", 10)
            .unwrap();
        assert_eq!(urls(&mut database, "a.ex").len(), 2);
        database.drop_visit("https://a.example/way").unwrap();
        database.drop_visit("https://a.example/").unwrap();
        database.drop_visit("https://never.example/").unwrap();
        assert_eq!(
            urls(&mut database, "a.ex"),
            [("https://a.example/".into(), 1)]
        );
        assert_eq!(database.search_history("").unwrap()[0].last, 1);
    }

    #[test]
    fn the_history_from_before_is_cleaned_once() {
        let folder = Folder::new("cleaned");
        let (mut database, _) = Database::open(&folder.file()).unwrap();
        // As an older dash wrote them.
        for (id, url, title, visits) in [
            (1, "https://a.example/x?gclid=1", "X", 2),
            (2, "https://a.example/x?gclid=2", "X", 1),
            (3, "https://a.example/y", "Just a moment...", 1),
            (4, "https://a.example/z", "Z", 1),
        ] {
            let sql = "INSERT INTO history VALUES (?, ?, 'a.example', ?, ?, ?)";
            database
                .connection
                .execute(sql, params![id, url, title, visits, id])
                .unwrap();
            for _ in 0..visits {
                let sql = "INSERT INTO visits VALUES (?1, ?1)";
                database.connection.execute(sql, [id]).unwrap();
            }
        }
        let clean = [
            ("https://a.example/x".into(), 3),
            ("https://a.example/z".into(), 1),
        ];
        database.drop_checks().unwrap();
        assert_eq!(urls(&mut database, "a.ex"), clean);
        let lost = "SELECT count(*) FROM visits WHERE page NOT IN (SELECT id FROM history)";
        let lost: i64 = database
            .connection
            .query_row(lost, [], |row| row.get(0))
            .unwrap();
        assert_eq!(lost, 0);
        database.drop_checks().unwrap();
        assert_eq!(urls(&mut database, "a.ex"), clean);
    }
}
