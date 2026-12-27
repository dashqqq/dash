//! What came from another browser, and how to take it out again.

use anyhow::Result;
use rusqlite::{OptionalExtension, params};

use crate::{
    Bookmark, BookmarkId,
    bring::{Brought, bring},
    database::Database,
    host,
    passing::{is_check, lasting},
};

/// Added without a new version of the format, like the parts of downloads.
pub const TABLES: &str = "
CREATE TABLE IF NOT EXISTS moves (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    folder INTEGER,
    engine TEXT,
    new_engine TEXT,
    tabs TEXT NOT NULL DEFAULT ''
) STRICT;
CREATE TABLE IF NOT EXISTS moved_visits (
    move INTEGER NOT NULL,
    page INTEGER NOT NULL,
    time INTEGER NOT NULL,
    PRIMARY KEY (move, page, time)
) STRICT, WITHOUT ROWID;
";

/// History that was deleted must not come back, or take others with it.
pub const FORGET_PAGES: &str = "
DELETE FROM moved_visits WHERE page NOT IN (SELECT id FROM history);
";

/// A page that another browser had visited.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OldPage {
    pub url: String,
    pub title: String,
    pub times: Vec<i64>,
}

/// Something that was brought over and can be taken out again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Move {
    pub id: i64,
    /// Where from.
    pub name: String,
    /// The search before it, and the one that it brought.
    pub engine: Option<(String, String)>,
    /// The addresses of the tabs that it opened.
    pub tabs: Vec<String>,
}

impl Database {
    /// The newest that was not undone.
    pub fn last_move(&self) -> Result<Option<Move>> {
        let read = |row: &rusqlite::Row| {
            let (old, new): (Option<String>, Option<String>) = (row.get(2)?, row.get(3)?);
            let tabs: String = row.get(4)?;
            Ok(Move {
                id: row.get(0)?,
                name: row.get(1)?,
                engine: old.zip(new),
                tabs: tabs.lines().map(str::to_owned).collect(),
            })
        };
        Ok(self
            .connection
            .query_row(
                "SELECT id, name, engine, new_engine, tabs FROM moves ORDER BY id DESC LIMIT 1",
                [],
                read,
            )
            .optional()?)
    }

    /// Begins one. What is written with its number can be undone from then on, also if
    /// dash is stopped by force before the rest is there.
    pub fn begin_move(&mut self, name: &str) -> Result<i64> {
        self.connection
            .execute("INSERT INTO moves (name) VALUES (?)", [name])?;
        Ok(self.connection.last_insert_rowid())
    }

    /// Remembers what was changed outside of this file.
    pub fn note_move(&mut self, done: &Move) -> Result<()> {
        let (old, new) = done.engine.clone().unzip();
        self.connection.execute(
            "UPDATE moves SET engine = ?, new_engine = ?, tabs = ? WHERE id = ?",
            params![old, new, done.tabs.join("\n"), done.id],
        )?;
        Ok(())
    }

    /// Adds visits, but none twice. Returns how many pages had a new one.
    pub fn move_history(&mut self, number: i64, pages: &[OldPage]) -> Result<usize> {
        self.recall = None;
        let change = self.connection.transaction()?;
        let mut new = 0;
        {
            let mut add = change.prepare_cached(
                "INSERT INTO history (url, host, title, visits, last) VALUES (?, ?, ?, 0, 0)
                 ON CONFLICT (url) DO UPDATE SET title = iif(title = '', excluded.title, title)
                 RETURNING id",
            )?;
            let mut visit = change.prepare_cached(
                "INSERT INTO visits SELECT ?1, ?2 WHERE NOT EXISTS
                     (SELECT 1 FROM visits WHERE page = ?1 AND time = ?2)",
            )?;
            let mut note =
                change.prepare_cached("INSERT OR IGNORE INTO moved_visits VALUES (?, ?, ?)")?;
            let mut count = change.prepare_cached(
                "UPDATE history SET visits = visits + ?, last = max(last, ?) WHERE id = ?",
            )?;
            let real = |page: &&OldPage| !page.times.is_empty() && !is_check(&page.title);
            for page in pages.iter().filter(real) {
                let url = lasting(&page.url);
                let id: i64 =
                    add.query_row(params![url, host(&url), page.title], |row| row.get(0))?;
                let mut added = 0;
                for time in &page.times {
                    if visit.execute([id, *time])? > 0 {
                        note.execute([number, id, *time])?;
                        added += 1;
                    }
                }
                let last = page.times.iter().max().copied().unwrap_or_default();
                count.execute([added, last, id])?;
                new += usize::from(added > 0);
            }
        }
        change.commit()?;
        Ok(new)
    }

    /// Puts bookmarks into a new folder of their own. Their numbers are only used among
    /// themselves, and folders come before what they contain.
    pub fn move_bookmarks(
        &mut self,
        number: i64,
        folder: &str,
        added: i64,
        bookmarks: &[Bookmark],
    ) -> Result<Brought> {
        let change = self.connection.transaction()?;
        // A folder of its own, so that undoing it takes nothing else away.
        let brought = bring(&change, (folder, added), false, bookmarks)?;
        change.execute(
            "UPDATE moves SET folder = ? WHERE id = ?",
            params![brought.folder.map(|it| it.0), number],
        )?;
        change.commit()?;
        Ok(brought)
    }

    /// Takes out what one brought. What the user did since then stays.
    pub fn undo_move(&mut self, number: i64) -> Result<()> {
        self.recall = None;
        let folder: Option<i64> = self
            .connection
            .query_row("SELECT folder FROM moves WHERE id = ?", [number], |row| {
                row.get(0)
            })
            .optional()?
            .flatten();
        if let Some(folder) = folder {
            self.delete_bookmark(BookmarkId(folder))?;
        }
        let change = self.connection.transaction()?;
        change.execute(
            "DELETE FROM visits WHERE rowid IN (SELECT visits.rowid FROM moved_visits
                 JOIN visits ON visits.page = moved_visits.page
                     AND visits.time = moved_visits.time
                 WHERE moved_visits.move = ?)",
            [number],
        )?;
        change.execute(
            "UPDATE history SET
                 visits = (SELECT count(*) FROM visits WHERE page = history.id),
                 last = (SELECT coalesce(max(time), 0) FROM visits WHERE page = history.id)
             WHERE id IN (SELECT DISTINCT page FROM moved_visits WHERE move = ?)",
            [number],
        )?;
        change.execute_batch("DELETE FROM history WHERE visits = 0")?;
        change.execute("DELETE FROM moved_visits WHERE move = ?", [number])?;
        change.execute("DELETE FROM moves WHERE id = ?", [number])?;
        change.execute_batch(FORGET_PAGES)?;
        change.commit()?;
        self.scrub()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Span, tests::Folder};

    fn page(url: &str, times: &[i64]) -> OldPage {
        OldPage {
            url: url.into(),
            title: "Old".into(),
            times: times.into(),
        }
    }

    fn state(database: &Database) -> Vec<(String, String, u32, i64)> {
        let pages = database.search_history("").unwrap();
        pages
            .into_iter()
            .map(|it| (it.url, it.title, it.visits, it.last))
            .collect()
    }

    fn mark(id: i64, folder: Option<i64>, url: Option<&str>) -> Bookmark {
        Bookmark {
            id: BookmarkId(id),
            folder: folder.map(BookmarkId),
            title: format!("mark {id}"),
            url: url.map(Into::into),
            added: 1,
        }
    }

    #[test]
    fn undoing_leaves_exactly_what_was_there_before() {
        let folder = Folder::new("undo-move");
        let (mut database, _) = Database::open(&folder.file()).unwrap();
        database
            .add_visit("https://both.example/", "Mine", 50)
            .unwrap();
        database
            .add_visit("https://mine.example/", "Mine", 60)
            .unwrap();
        database
            .add_bookmarks(&[mark(1, None, Some("https://own.example/"))])
            .unwrap();
        let before = (state(&database), database.bookmarks().unwrap());

        let number = database.begin_move("Firefox").unwrap();
        let old = [
            page("https://both.example/", &[50, 40, 10]),
            page("https://old.example/", &[30, 20]),
            page("https://never.example/", &[]),
        ];
        assert_eq!(database.move_history(number, &old).unwrap(), 2);
        // The same again adds nothing.
        assert_eq!(database.move_history(number, &old).unwrap(), 0);
        let marks = [
            mark(1, None, None),
            mark(2, Some(1), Some("https://a.example/")),
            mark(3, None, Some("https://b.example/")),
        ];
        database
            .move_bookmarks(number, "From Firefox", 70, &marks)
            .unwrap();
        let now = state(&database);
        assert_eq!(now.len(), 3);
        assert!(now.contains(&("https://both.example/".into(), "Mine".into(), 3, 50)));
        assert!(now.contains(&("https://old.example/".into(), "Old".into(), 2, 30)));
        let all = database.bookmarks().unwrap();
        let top = all.iter().find(|it| it.title == "From Firefox").unwrap();
        let first = all
            .iter()
            .find(|it| it.title == "mark 1" && it.url.is_none());
        let first = first.unwrap();
        assert_eq!(first.folder, Some(top.id));
        let deep = all.iter().find(|it| it.title == "mark 2").unwrap();
        assert_eq!(deep.folder, Some(first.id));

        // The same browser again: only what is new, and undoing it leaves the first alone.
        let first = database.bookmarks().unwrap();
        let second = database.begin_move("Firefox").unwrap();
        let mut more = marks.to_vec();
        more.push(mark(4, Some(1), Some("https://c.example/")));
        let brought = database.move_bookmarks(second, "From Firefox", 80, &more);
        let brought = brought.unwrap();
        assert_eq!((brought.added, brought.already), (1, 2));
        database.undo_move(second).unwrap();
        assert_eq!(database.bookmarks().unwrap(), first);

        database.undo_move(number).unwrap();
        assert_eq!((state(&database), database.bookmarks().unwrap()), before);
        assert_eq!(database.last_move().unwrap(), None);
    }

    #[test]
    fn what_the_user_did_since_then_stays() {
        let folder = Folder::new("undo-later");
        let (mut database, _) = Database::open(&folder.file()).unwrap();
        let number = database.begin_move("Edge").unwrap();
        let old = [
            page("https://again.example/", &[10]),
            page("https://gone.example/", &[20]),
        ];
        database.move_history(number, &old).unwrap();
        database
            .add_visit("https://again.example/", "New", 90)
            .unwrap();
        // The number of a deleted page can be given to another one.
        database
            .delete_history(&Span::Site("gone.example".into()))
            .unwrap();
        database.add_visit("https://next.example/", "", 20).unwrap();
        database.undo_move(number).unwrap();
        let mut left = state(&database);
        left.sort();
        assert_eq!(
            left,
            [
                ("https://again.example/".into(), "New".into(), 1, 90),
                ("https://next.example/".into(), String::new(), 1, 20),
            ]
        );
    }

    #[test]
    fn the_last_one_is_known_after_a_restart() {
        let folder = Folder::new("last-move");
        let mut done = Move {
            name: "Opera".into(),
            engine: Some(("a".into(), "b".into())),
            tabs: vec!["https://a.example/".into(), "https://b.example/".into()],
            ..Move::default()
        };
        {
            let (mut database, _) = Database::open(&folder.file()).unwrap();
            database.begin_move("Chrome").unwrap();
            done.id = database.begin_move("Opera").unwrap();
            database.note_move(&done).unwrap();
        }
        let (mut database, _) = Database::open(&folder.file()).unwrap();
        assert_eq!(database.last_move().unwrap(), Some(done));
        // Addresses of tabs are history too.
        database.delete_history(&Span::Everything).unwrap();
        assert!(database.last_move().unwrap().unwrap().tabs.is_empty());
    }
}
