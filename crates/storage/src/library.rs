//! Statements for history, bookmarks, downloads and the sites of a new tab.

use std::{collections::HashMap, sync::Arc};

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::database::readable;
use crate::{
    Bookmark, BookmarkId, Download, DownloadState, Fetch, LISTED, Page, Seen, Site, Sites, Span,
    database::Database, host, moves, passing::lasting, recall::Recall,
};

/// History, bookmarks, downloads, and choices about the sites of a new tab.
/// Times are seconds since 1970.
pub const TABLES: &str = "
CREATE TABLE history (
    id INTEGER PRIMARY KEY,
    url TEXT NOT NULL UNIQUE,
    host TEXT NOT NULL,
    title TEXT NOT NULL,
    visits INTEGER NOT NULL,
    last INTEGER NOT NULL
) STRICT;
CREATE INDEX history_last ON history (last);
CREATE INDEX history_host ON history (host, visits);
CREATE TABLE visits (
    page INTEGER NOT NULL,
    time INTEGER NOT NULL
) STRICT;
CREATE INDEX visits_page ON visits (page);
CREATE INDEX visits_time ON visits (time);
CREATE TABLE bookmarks (
    id INTEGER PRIMARY KEY,
    folder INTEGER,
    position INTEGER NOT NULL,
    title TEXT NOT NULL,
    url TEXT,
    added INTEGER NOT NULL
) STRICT;
CREATE TABLE downloads (
    id INTEGER PRIMARY KEY,
    url TEXT NOT NULL,
    path TEXT NOT NULL,
    state INTEGER NOT NULL,
    received INTEGER NOT NULL,
    total INTEGER,
    added INTEGER NOT NULL
) STRICT;
CREATE TABLE sites (
    host TEXT PRIMARY KEY,
    url TEXT NOT NULL,
    place INTEGER
) STRICT;
";

/// Added without a new version of the format: an older dash simply does not look at it.
pub const PARTS: &str = "
CREATE TABLE IF NOT EXISTS parts (
    download INTEGER PRIMARY KEY,
    volume INTEGER NOT NULL,
    file BLOB NOT NULL,
    changed INTEGER NOT NULL,
    at INTEGER NOT NULL,
    total INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS fetches (
    download INTEGER PRIMARY KEY,
    part TEXT NOT NULL,
    notes TEXT NOT NULL,
    page TEXT NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS speeds (
    host TEXT PRIMARY KEY,
    connections INTEGER NOT NULL,
    time INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS drafts (
    tab INTEGER PRIMARY KEY,
    address TEXT NOT NULL,
    search TEXT NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS icons (host TEXT PRIMARY KEY, png BLOB NOT NULL) STRICT;
";

/// Icons go with the last page of their site. Without "www.", as in `sites`.
const DROP_ICONS: &str = "
DELETE FROM speeds WHERE NOT EXISTS
    (SELECT 1 FROM history WHERE history.host IN (speeds.host, 'www.' || speeds.host));
DELETE FROM icons WHERE host NOT IN (SELECT host FROM sites WHERE place IS NOT NULL)
    AND NOT EXISTS (SELECT 1 FROM history WHERE history.host IN (icons.host, 'www.' || icons.host));
";
/// 30 days, in seconds.
const SPEED_KEPT: i64 = 30 * 24 * 60 * 60;
/// Larger icons are not worth their place.
const ICON_LIMIT: usize = 64 * 1024;

impl Database {
    // History

    pub fn add_visit(&mut self, url: &str, title: &str, now: i64) -> Result<()> {
        let url = &lasting(url);
        let change = self.connection.transaction()?;
        let page: i64 = change
            .prepare_cached(
                "INSERT INTO history (url, host, title, visits, last) VALUES (?, ?, ?, 1, ?)
                 ON CONFLICT (url) DO UPDATE SET visits = visits + 1, last = excluded.last,
                     title = iif(excluded.title = '', title, excluded.title)
                 RETURNING id",
            )?
            .query_row(params![url, host(url), title, now], |row| row.get(0))?;
        change
            .prepare_cached("INSERT INTO visits VALUES (?, ?)")?
            .execute([page, now])?;
        change.commit()?;
        self.remember(url)
    }

    /// Titles arrive after the address. A page that was deleted stays deleted.
    pub fn set_title(&mut self, url: &str, title: &str) -> Result<()> {
        let url = &lasting(url);
        self.connection
            .prepare_cached("UPDATE history SET title = ? WHERE url = ?")?
            .execute([title, url])?;
        self.remember(url)
    }

    /// The history in memory. Read from the disk the first time.
    pub fn recall(&mut self) -> Result<&Recall> {
        if self.recall.is_none() {
            let mut recall = Recall::default();
            let mut query = self
                .connection
                .prepare("SELECT id, url, title, visits, last FROM history")?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                let (url, title) = (row.get_ref(1)?.as_str()?, row.get_ref(2)?.as_str()?);
                recall.add(row.get(0)?, url, title, row.get(3)?, row.get(4)?);
            }
            self.recall = Some(recall);
        }
        self.recall.as_ref().context("just read")
    }

    /// The best matches first. See [`Recall::search`].
    pub fn suggest(&mut self, text: &str, limit: u32, now: i64) -> Result<Vec<Page>> {
        let found = self.recall()?.search(text, limit as usize, now);
        let mut query = self.connection.prepare_cached(
            "SELECT id, url, title, visits, last, '', '' FROM history WHERE id = ?",
        )?;
        let pages = found.iter().map(|id| query.query_row([id], page));
        Ok(readable(pages)?)
    }

    /// Brings one page in memory up to date.
    pub(crate) fn remember(&mut self, url: &str) -> Result<()> {
        let Some(recall) = &mut self.recall else {
            return Ok(());
        };
        let mut query = self
            .connection
            .prepare_cached("SELECT id, title, visits, last FROM history WHERE url = ?")?;
        let known = query
            .query_row([url], |row| {
                Ok((
                    row.get(0)?,
                    row.get::<_, String>(1)?,
                    row.get(2)?,
                    row.get(3)?,
                ))
            })
            .optional()?;
        if let Some((id, title, visits, last)) = known {
            recall.set(id, url, &title, visits, last);
        }
        Ok(())
    }

    /// The latest pages, or those that contain every word.
    pub fn search_history(&self, text: &str) -> Result<Vec<Page>> {
        let (condition, values) = matching(text).unwrap_or(("1".into(), Vec::new()));
        let sql = format!(
            "SELECT id, url, title, visits, last,
                 CASE date(last, 'unixepoch', 'localtime')
                     WHEN date('now', 'localtime') THEN 'Today'
                     WHEN date('now', 'localtime', '-1 day') THEN 'Yesterday'
                     ELSE date(last, 'unixepoch', 'localtime') END,
                 strftime('%H:%M', last, 'unixepoch', 'localtime')
             FROM history WHERE {condition}
             ORDER BY last DESC, id DESC LIMIT {LISTED}"
        );
        let mut query = self.connection.prepare_cached(&sql)?;
        let pages = query.query_map(rusqlite::params_from_iter(values), page)?;
        Ok(readable(pages)?)
    }

    pub fn delete_history(&mut self, span: &Span) -> Result<()> {
        self.recall = None;
        let change = self.connection.transaction()?;
        match span {
            Span::Page(id) => {
                change.execute("DELETE FROM visits WHERE page = ?", [id])?;
                change.execute("DELETE FROM history WHERE id = ?", [id])?;
            }
            Span::Site(site) => {
                // With and without "www.", as one site.
                let hosts = [site.clone(), format!("www.{site}")];
                change.execute(
                    "DELETE FROM visits WHERE page IN
                         (SELECT id FROM history WHERE host IN (?, ?))",
                    hosts.clone(),
                )?;
                change.execute("DELETE FROM history WHERE host IN (?, ?)", hosts)?;
                change.execute("DELETE FROM sites WHERE host = ? AND place IS NULL", [site])?;
            }
            Span::Since(time) => {
                change.execute(
                    "CREATE TEMP TABLE changed AS
                         SELECT DISTINCT page FROM visits WHERE time >= ?",
                    [time],
                )?;
                change.execute("DELETE FROM visits WHERE time >= ?", [time])?;
                change.execute_batch(
                    "UPDATE history SET
                         visits = (SELECT count(*) FROM visits WHERE page = history.id),
                         last = (SELECT coalesce(max(time), 0) FROM visits WHERE page = history.id)
                     WHERE id IN (SELECT page FROM changed);
                     DELETE FROM history WHERE visits = 0;
                     DROP TABLE changed;",
                )?;
            }
            Span::Everything => change.execute_batch(
                "DELETE FROM visits; DELETE FROM history;
                 DELETE FROM sites WHERE place IS NULL;
                 UPDATE moves SET tabs = '';",
            )?,
        }
        change.execute_batch(DROP_ICONS)?;
        change.execute_batch(moves::FORGET_PAGES)?;
        change.commit()?;
        self.scrub()
    }

    /// Removes deleted text from the write-ahead log as well.
    /// What was half typed in new tabs. Their rows go with the next session.
    pub fn forget_drafts(&mut self) -> Result<()> {
        self.connection.execute("DELETE FROM drafts", [])?;
        self.scrub()
    }

    pub(crate) fn scrub(&self) -> Result<()> {
        let sql = "PRAGMA wal_checkpoint(TRUNCATE)";
        self.connection.query_row(sql, [], |_| Ok(()))?;
        Ok(())
    }

    // Sites of a new tab

    /// Pinned sites in their order, then the ones visited most.
    pub fn top_sites(&self, limit: usize) -> Result<Sites> {
        let mut query = self
            .connection
            .prepare_cached("SELECT host, url FROM sites WHERE place IS NOT NULL ORDER BY place")?;
        let mut sites = query
            .query_map([], |row| {
                Ok(Site {
                    host: row.get(0)?,
                    url: row.get(1)?,
                    pinned: true,
                    titles: Vec::new(),
                    home: None,
                    icon: None,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        // The sums come from the index alone. Only the few best are then looked up.
        let mut query = self.connection.prepare_cached(
            "WITH hosts AS MATERIALIZED (
                 SELECT host, sum(visits) AS visits FROM history WHERE host <> '' GROUP BY host
             ), totals AS MATERIALIZED (
                 SELECT iif(substr(host, 1, 4) = 'www.', substr(host, 5), host) AS site,
                     sum(visits) AS total
                 FROM hosts GROUP BY site HAVING site NOT IN (SELECT host FROM sites)
             ), best AS MATERIALIZED (
                 SELECT site, total FROM totals WHERE total >= (
                     SELECT min(total) FROM (
                         SELECT total FROM totals ORDER BY total DESC LIMIT ?1))
             )
             SELECT site, (
                 SELECT url FROM history WHERE host IN (site, 'www.' || site)
                 ORDER BY visits DESC, last DESC LIMIT 1)
             FROM best ORDER BY total DESC, (
                 SELECT max(last) FROM history WHERE host IN (site, 'www.' || site)) DESC
             LIMIT ?1",
        )?;
        let missing = limit.saturating_sub(sites.len()) as i64;
        let visited = query.query_map([missing], |row| {
            Ok(Site {
                host: row.get(0)?,
                url: row.get(1)?,
                pinned: false,
                titles: Vec::new(),
                home: None,
                icon: None,
            })
        })?;
        for site in visited {
            sites.push(site?);
        }
        sites.truncate(limit);
        for site in &mut sites {
            (site.titles, site.home) = self.titles(&site.host)?;
            site.icon = self.icon(&site.host)?.map(Arc::from);
        }
        let hidden = self.connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM sites WHERE place IS NULL)",
            [],
            |row| row.get(0),
        )?;
        Ok(Sites {
            list: sites,
            hidden,
        })
    }

    /// Titles of the pages that were visited most, for the name of the site.
    fn titles(&self, site: &str) -> Result<(Vec<String>, Option<String>)> {
        let mut query = self.connection.prepare_cached(
            "SELECT title, url FROM history WHERE host IN (?1, 'www.' || ?1) AND title <> ''
             ORDER BY visits DESC LIMIT 8",
        )?;
        let pages = query.query_map([site], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let pages: Vec<(String, String)> = readable(pages)?;
        let is_first = |url: &str| url.ends_with('/') && url.matches('/').count() == 3;
        let home = pages.iter().find(|(_, url)| is_first(url));
        let home = home.map(|(title, _)| title.clone());
        Ok((pages.into_iter().map(|(title, _)| title).collect(), home))
    }

    fn icon(&self, site: &str) -> Result<Option<Vec<u8>>> {
        let mut query = self
            .connection
            .prepare_cached("SELECT png FROM icons WHERE host = ?")?;
        Ok(query.query_row([site], |row| row.get(0)).optional()?)
    }

    pub fn icons(&self, sites: Vec<String>) -> Result<Vec<(String, Vec<u8>)>> {
        let mut found = Vec::new();
        for site in sites {
            if let Some(png) = self.icon(&site)? {
                found.push((site, png));
            }
        }
        Ok(found)
    }

    /// Only for a site in the history, so that nothing stays of a deleted one.
    pub fn save_icon(&mut self, url: &str, png: &[u8]) -> Result<()> {
        let host = crate::host(url);
        let host = host.strip_prefix("www.").unwrap_or(host);
        if png.len() > ICON_LIMIT || self.icon(host)?.is_some_and(|known| known == png) {
            return Ok(());
        }
        self.connection
            .prepare_cached(
                "INSERT INTO icons SELECT ?1, ?2
                 WHERE EXISTS (SELECT 1 FROM history WHERE host IN (?1, 'www.' || ?1))
                 ON CONFLICT (host) DO UPDATE SET png = excluded.png",
            )?
            .execute((host, png))?;
        Ok(())
    }

    pub fn pin_site(&mut self, site: &Site, pinned: bool) -> Result<()> {
        if pinned {
            self.connection.execute(
                "INSERT INTO sites VALUES (?, ?, (SELECT coalesce(max(place), 0) + 1 FROM sites))
                 ON CONFLICT (host) DO UPDATE SET url = excluded.url, place = excluded.place",
                [&site.host, &site.url],
            )?;
        } else {
            self.connection
                .execute("DELETE FROM sites WHERE host = ?", [&site.host])?;
        }
        Ok(())
    }

    /// Keeps the site away until its history is deleted.
    pub fn hide_site(&mut self, site: &Site) -> Result<()> {
        self.connection.execute(
            "INSERT INTO sites VALUES (?, ?, NULL)
             ON CONFLICT (host) DO UPDATE SET place = NULL",
            [&site.host, &site.url],
        )?;
        Ok(())
    }

    pub fn show_hidden_sites(&mut self) -> Result<()> {
        self.connection
            .execute("DELETE FROM sites WHERE place IS NULL", [])?;
        Ok(())
    }

    // Bookmarks

    pub fn bookmarks(&self) -> Result<Vec<Bookmark>> {
        let mut query = self.connection.prepare_cached(
            "SELECT id, folder, title, url, added FROM bookmarks ORDER BY position, id",
        )?;
        let bookmarks = query.query_map([], |row| {
            Ok(Bookmark {
                id: BookmarkId(row.get(0)?),
                folder: row.get::<_, Option<i64>>(1)?.map(BookmarkId),
                title: row.get(2)?,
                url: row.get(3)?,
                added: row.get(4)?,
            })
        })?;
        Ok(readable(bookmarks)?)
    }

    /// Adds bookmarks in this order. Their numbers are only used among
    /// themselves: folders come before what they contain.
    pub fn add_bookmarks(&mut self, new: &[Bookmark]) -> Result<()> {
        let change = self.connection.transaction()?;
        let mut numbers = std::collections::HashMap::new();
        for bookmark in new {
            let folder = bookmark
                .folder
                .map(|folder| numbers.get(&folder).copied().unwrap_or(folder.0));
            numbers.insert(bookmark.id, insert(&change, bookmark, folder)?);
        }
        change.commit()?;
        Ok(())
    }

    pub fn change_bookmark(&mut self, changed: &Bookmark) -> Result<()> {
        let change = self.connection.transaction()?;
        let id = changed.id.0;
        let folder = changed.folder.map(|folder| folder.0);
        let before: Option<Option<i64>> = change
            .query_row("SELECT folder FROM bookmarks WHERE id = ?", [id], |row| {
                row.get(0)
            })
            .optional()?;
        change.execute(
            "UPDATE bookmarks SET title = ?, url = ? WHERE id = ?",
            params![changed.title, changed.url, id],
        )?;
        if before.is_some_and(|before| before != folder) {
            change.execute(
                "UPDATE bookmarks SET folder = ?1, position =
                     (SELECT coalesce(max(position), 0) + 1 FROM bookmarks WHERE folder IS ?1)
                 WHERE id = ?2",
                params![folder, id],
            )?;
        }
        change.commit()?;
        Ok(())
    }

    /// Also deletes what is inside a folder.
    pub fn delete_bookmark(&mut self, id: BookmarkId) -> Result<()> {
        // UNION ends even if two folders contained each other.
        self.connection.execute(
            "WITH RECURSIVE gone (id) AS (
                 SELECT ? UNION
                 SELECT bookmarks.id FROM bookmarks JOIN gone ON bookmarks.folder = gone.id
             ) DELETE FROM bookmarks WHERE id IN (SELECT id FROM gone)",
            [id.0],
        )?;
        Ok(())
    }

    // Downloads

    /// The newest first.
    pub fn downloads(&self) -> Result<Vec<Download>> {
        let mut query = self.connection.prepare(
            "SELECT id, url, path, state, received, total, added FROM downloads
             ORDER BY id DESC LIMIT 100",
        )?;
        let downloads = query.query_map([], |row| {
            Ok(Download {
                id: row.get(0)?,
                url: row.get(1)?,
                path: row.get(2)?,
                state: DownloadState::from_number(row.get(3)?),
                received: row.get(4)?,
                total: row.get(5)?,
                added: row.get(6)?,
            })
        })?;
        Ok(readable(downloads)?)
    }

    pub fn save_download(&mut self, download: &Download) -> Result<()> {
        self.connection
            .prepare_cached("INSERT OR REPLACE INTO downloads VALUES (?, ?, ?, ?, ?, ?, ?)")?
            .execute(params![
                download.id,
                download.url,
                download.path,
                download.state as i64,
                download.received,
                download.total,
                download.added
            ])?;
        if download.state != DownloadState::Unfinished {
            self.connection
                .execute("DELETE FROM parts WHERE download = ?", [download.id])?;
        }
        // What failed or was cut off can go on from its part.
        if matches!(
            download.state,
            DownloadState::Done | DownloadState::Cancelled
        ) {
            self.connection
                .execute("DELETE FROM fetches WHERE download = ?", [download.id])?;
        }
        Ok(())
    }

    /// Remembers where the part of a download is that dash itself fetches.
    pub fn save_fetch(&mut self, download: i64, fetch: &Fetch) -> Result<()> {
        self.connection.execute(
            "INSERT OR REPLACE INTO fetches VALUES (?, ?, ?, ?)",
            params![download, fetch.part, fetch.notes, fetch.page],
        )?;
        Ok(())
    }

    pub fn fetches(&self) -> Result<HashMap<i64, Fetch>> {
        let mut query = self.connection.prepare(
            "SELECT download, part, notes, page FROM fetches JOIN downloads ON id = download",
        )?;
        let fetches = query.query_map([], |row| {
            let fetch = Fetch {
                part: row.get(1)?,
                notes: row.get(2)?,
                page: row.get(3)?,
            };
            Ok((row.get(0)?, fetch))
        })?;
        Ok(readable(fetches)?)
    }

    /// Remembers how many connections were best for a site.
    pub fn save_speed(&mut self, host: &str, connections: usize, now: i64) -> Result<()> {
        self.connection.execute(
            "INSERT OR REPLACE INTO speeds VALUES (?, ?, ?)",
            params![host, connections as i64, now],
        )?;
        Ok(())
    }

    /// What is older is forgotten.
    pub fn speeds(&self, now: i64) -> Result<HashMap<String, usize>> {
        self.connection
            .execute("DELETE FROM speeds WHERE time < ?", [now - SPEED_KEPT])?;
        let mut query = self
            .connection
            .prepare("SELECT host, connections FROM speeds")?;
        let speeds =
            query.query_map([], |row| Ok((row.get(0)?, row.get::<_, i64>(1)? as usize)))?;
        Ok(readable(speeds)?)
    }

    /// Ignored if the download is over meanwhile.
    pub fn save_part(&mut self, download: i64, seen: Seen) -> Result<()> {
        self.connection
            .prepare_cached(
                "INSERT OR REPLACE INTO parts SELECT id, ?, ?, ?, ?, ? FROM downloads
                 WHERE id = ? AND state = ?",
            )?
            .execute(params![
                seen.volume as i64,
                seen.file.to_le_bytes(),
                seen.changed,
                seen.at,
                seen.total,
                download,
                DownloadState::Unfinished as i64
            ])?;
        Ok(())
    }

    pub fn parts(&self) -> Result<HashMap<i64, Seen>> {
        let mut query = self.connection.prepare(
            "SELECT download, volume, file, changed, at, parts.total FROM parts
             JOIN downloads ON id = download WHERE state = ?",
        )?;
        let parts = query.query_map([DownloadState::Unfinished as i64], |row| {
            let seen = Seen {
                volume: row.get::<_, i64>(1)? as u64,
                file: u128::from_le_bytes(row.get(2)?),
                changed: row.get(3)?,
                at: row.get(4)?,
                total: row.get(5)?,
            };
            Ok((row.get(0)?, seen))
        })?;
        Ok(readable(parts)?)
    }

    pub fn forget_downloads(&mut self, ids: &[i64]) -> Result<()> {
        let change = self.connection.transaction()?;
        for id in ids {
            change.execute("DELETE FROM downloads WHERE id = ?", [id])?;
            change.execute("DELETE FROM parts WHERE download = ?", [id])?;
            change.execute("DELETE FROM fetches WHERE download = ?", [id])?;
        }
        change.commit()?;
        self.scrub()
    }
}

pub fn insert(change: &Transaction, bookmark: &Bookmark, folder: Option<i64>) -> Result<i64> {
    change
        .prepare_cached(
            "INSERT INTO bookmarks (folder, position, title, url, added) VALUES (?1,
                 (SELECT coalesce(max(position), 0) + 1 FROM bookmarks WHERE folder IS ?1),
                 ?2, ?3, ?4)",
        )?
        .execute(params![
            folder,
            bookmark.title,
            bookmark.url,
            bookmark.added
        ])?;
    Ok(change.last_insert_rowid())
}

fn page(row: &Row) -> rusqlite::Result<Page> {
    Ok(Page {
        id: row.get(0)?,
        url: row.get(1)?,
        title: row.get(2)?,
        visits: row.get(3)?,
        last: row.get(4)?,
        day: row.get(5)?,
        time: row.get(6)?,
    })
}

/// More words than this are ignored.
pub const WORDS: usize = 8;

/// A condition that every word is in the address or the title. `None` without
/// words. Upper and lower case are the same only for English letters.
fn matching(text: &str) -> Option<(String, Vec<String>)> {
    let words: Vec<&str> = text.split_whitespace().take(WORDS).collect();
    if words.is_empty() {
        return None;
    }
    let one = "(url LIKE ? ESCAPE '\\' OR title LIKE ? ESCAPE '\\')";
    let condition = vec![one; words.len()].join(" AND ");
    let values = words.iter().flat_map(|word| {
        let value = format!("%{}%", escape(word));
        [value.clone(), value]
    });
    Some((condition, values.collect()))
}

fn escape(text: &str) -> String {
    let mut escaped = String::new();
    for letter in text.chars() {
        if matches!(letter, '%' | '_' | '\\') {
            escaped.push('\\');
        }
        escaped.push(letter);
    }
    escaped
}

/// Searching reads the whole history. Mapping the file saves a copy of each page,
/// a third of the time, and does not count as private memory.
pub fn read_quickly(connection: &Connection) -> Result<()> {
    const LARGEST: i64 = 256 * 1024 * 1024;
    connection
        .query_row(&format!("PRAGMA mmap_size = {LARGEST}"), [], |_| Ok(()))
        .context("mapping the profile file")
}

/// Deleted text is overwritten with zeros, not only unlinked.
pub fn forget_securely(connection: &Connection) -> Result<()> {
    connection
        .query_row("PRAGMA secure_delete = ON", [], |_| Ok(()))
        .context("turning on secure deletion")
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::tests::Folder;

    fn open(name: &str) -> (Folder, Database) {
        let folder = Folder::new(name);
        let (database, _) = Database::open(&folder.file()).unwrap();
        (folder, database)
    }

    fn urls(pages: &[Page]) -> Vec<&str> {
        pages.iter().map(|page| page.url.as_str()).collect()
    }

    #[test]
    fn history_is_found_by_words_and_ranked() {
        let (_folder, mut database) = open("find");
        let week = 604_800;
        for time in 0..9 {
            database
                .add_visit("https://news.example/rust", "Rust news", time)
                .unwrap();
        }
        database
            .add_visit("https://www.rust.example/", "Home 100%", 9)
            .unwrap();
        database
            .add_visit("https://c.example/a_b", "Other", 10)
            .unwrap();
        database
            .set_title("https://c.example/a_b", "Better title")
            .unwrap();

        // A site that starts with the text comes before a page visited more.
        let found = database.suggest("rust", 5, 10).unwrap();
        let expected = ["https://www.rust.example/", "https://news.example/rust"];
        assert_eq!(urls(&found), expected);
        assert_eq!(found[1].visits, 9);
        assert_eq!(
            urls(&database.suggest("NEWS rust", 5, 10).unwrap()),
            [expected[1]]
        );
        assert_eq!(database.suggest("news", 5, 10 + week).unwrap().len(), 1);
        // These letters mean something to LIKE.
        assert_eq!(urls(&database.suggest("%", 5, 10).unwrap()), [expected[0]]);
        assert_eq!(database.suggest("a_b", 5, 10).unwrap().len(), 1);
        assert_eq!(database.suggest("axb", 5, 10).unwrap().len(), 0);
        assert!(database.suggest("  ", 5, 10).unwrap().is_empty());

        let all = database.search_history("").unwrap();
        assert_eq!(all[0].title, "Better title");
        assert!(all[0].day.starts_with("19") && all[0].time.contains(':'));
        database
            .add_visit("https://c.example/a_b", "", crate::now())
            .unwrap();
        let all = database.search_history("").unwrap();
        assert_eq!((all[0].day.as_str(), all[0].visits), ("Today", 2));
        assert_eq!(all[0].title, "Better title");
        assert_eq!(all.len(), 3);
        assert_eq!(database.search_history("better").unwrap().len(), 1);
        // What is in memory follows every change.
        let found = database.suggest("better", 5, crate::now()).unwrap();
        assert_eq!((found.len(), found[0].visits), (1, 2));
        database.set_title(&found[0].url, "Renamed").unwrap();
        assert!(database.suggest("better", 5, 10).unwrap().is_empty());
        database.delete_history(&Span::Page(found[0].id)).unwrap();
        assert!(database.suggest("renamed", 5, 10).unwrap().is_empty());
    }

    #[test]
    fn history_is_deleted_by_page_site_time_and_completely() {
        let (folder, mut database) = open("delete");
        let old = "https://secret-page.example/old";
        for (url, time) in [
            (old, 10),
            (old, 500),
            ("https://b.example/1", 500),
            ("https://www.b.example/2", 20),
            ("https://sub.b.example/", 20),
        ] {
            database.add_visit(url, "", time).unwrap();
        }
        // The last hour goes; an earlier visit to the same page stays.
        database.delete_history(&Span::Since(400)).unwrap();
        let left = database.search_history("").unwrap();
        assert_eq!(left.len(), 3);
        let old = left.iter().find(|page| page.url == old).unwrap();
        assert_eq!((old.visits, old.last), (1, 10));

        database
            .delete_history(&Span::Site("b.example".into()))
            .unwrap();
        assert_eq!(database.search_history("").unwrap().len(), 2);
        database.delete_history(&Span::Page(old.id)).unwrap();
        let left = database.search_history("").unwrap();
        assert_eq!(urls(&left), ["https://sub.b.example/"]);
        database.delete_history(&Span::Everything).unwrap();
        assert!(database.search_history("").unwrap().is_empty());

        // Nothing of it is left in the files either.
        for file in std::fs::read_dir(&folder.0).unwrap().flatten() {
            let bytes = std::fs::read(file.path()).unwrap();
            let found = bytes.windows(11).any(|part| part == b"secret-page");
            assert!(!found, "{:?}", file.file_name());
        }
    }

    #[test]
    fn deleting_a_page_also_deletes_its_title_from_disk() {
        let (folder, mut database) = open("traces");
        for number in 0..300 {
            let url = format!("https://a.example/{number}");
            database.add_visit(&url, "private-title", number).unwrap();
        }
        let pages = database.search_history("").unwrap();
        for page in &pages {
            database.delete_history(&Span::Page(page.id)).unwrap();
        }
        database.delete_history(&Span::Since(0)).unwrap();
        for file in std::fs::read_dir(&folder.0).unwrap().flatten() {
            let bytes = std::fs::read(file.path()).unwrap();
            assert!(!bytes.windows(13).any(|part| part == b"private-title"));
        }
    }

    #[test]
    fn a_new_tab_shows_pinned_then_visited_sites() {
        let (_folder, mut database) = open("sites");
        for (url, visits) in [
            ("https://a.example/", 1),
            ("https://www.b.example/start", 3),
            ("https://b.example/other", 1),
            ("https://c.example/", 2),
        ] {
            for time in 0..visits {
                database.add_visit(url, "", time).unwrap();
            }
        }
        let hosts = |database: &Database, limit| {
            let sites = database.top_sites(limit).unwrap().list;
            let hosts: Vec<_> = sites.into_iter().map(|site| site.host).collect();
            hosts.join(" ")
        };
        assert_eq!(hosts(&database, 8), "b.example c.example a.example");
        let sites = database.top_sites(8).unwrap().list;
        assert_eq!(sites[0].url, "https://www.b.example/start");
        database.pin_site(&sites[2], true).unwrap();
        assert_eq!(hosts(&database, 2), "a.example b.example");
        database.hide_site(&sites[0]).unwrap();
        assert_eq!(hosts(&database, 8), "a.example c.example");
        database.pin_site(&sites[2], false).unwrap();
        assert_eq!(hosts(&database, 8), "c.example a.example");
        assert!(database.top_sites(8).unwrap().hidden);
        database.show_hidden_sites().unwrap();
        assert!(!database.top_sites(8).unwrap().hidden);
        assert_eq!(hosts(&database, 1), "b.example");
    }

    #[test]
    fn bookmarks_keep_folders_and_order() {
        let (_folder, mut database) = open("bookmarks");
        let new = |id, folder: Option<i64>, title: &str, url: Option<&str>| Bookmark {
            id: BookmarkId(id),
            folder: folder.map(BookmarkId),
            title: title.into(),
            url: url.map(str::to_owned),
            added: 5,
        };
        // Numbers from an import have nothing to do with those in the file.
        database
            .add_bookmarks(&[new(70, None, "first", Some("https://a.example/"))])
            .unwrap();
        database
            .add_bookmarks(&[
                new(-1, None, "folder", None),
                new(-2, Some(-1), "inner", None),
                new(-3, Some(-2), "deep", Some("https://b.example/")),
                new(-4, None, "last", Some("https://c.example/")),
            ])
            .unwrap();
        let all = database.bookmarks().unwrap();
        let find = |title: &str| all.iter().find(|it| it.title == title).unwrap().clone();
        assert_eq!(find("deep").folder, Some(find("inner").id));
        assert_eq!(find("inner").folder, Some(find("folder").id));

        let mut moved = find("first");
        moved.folder = Some(find("inner").id);
        moved.title = "renamed".into();
        database.change_bookmark(&moved).unwrap();
        let titles: Vec<_> = database.bookmarks().unwrap();
        let titles: Vec<_> = titles
            .iter()
            .filter(|it| it.folder == moved.folder)
            .map(|it| it.title.as_str())
            .collect();
        assert_eq!(titles, ["deep", "renamed"]);

        database.delete_bookmark(find("folder").id).unwrap();
        let left = database.bookmarks().unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].title, "last");
    }

    #[test]
    fn what_dash_saw_of_a_file_is_kept_until_the_download_is_over() {
        let (folder, mut database) = open("downloads");
        let mut download = Download {
            id: 1,
            url: "https://a.example/x.zip".into(),
            path: "C:\\x.zip".into(),
            state: DownloadState::Unfinished,
            received: 5,
            total: Some(10),
            added: 3,
        };
        database.save_download(&download).unwrap();
        download.id = 2;
        download.state = DownloadState::Done;
        database.save_download(&download).unwrap();
        let seen = Seen {
            volume: u64::MAX - 3,
            file: 7 << 90,
            changed: 11,
            at: 12,
            total: 10,
        };
        // The second is over, and there is no third.
        for id in 1..=3 {
            database.save_part(id, seen).unwrap();
        }
        drop(database);
        let (mut database, saved) = Database::open(&folder.file()).unwrap();
        let states: Vec<_> = saved.downloads.iter().map(|it| it.state).collect();
        assert_eq!(states, [DownloadState::Done, DownloadState::Unfinished]);
        assert_eq!(saved.parts, HashMap::from([(1, seen)]));
        (download.id, download.state) = (1, DownloadState::LostUnsure);
        database.save_download(&download).unwrap();
        assert!(database.parts().unwrap().is_empty());
        assert_eq!(database.downloads().unwrap()[1], download);
        database.forget_downloads(&[1, 2]).unwrap();
        assert!(database.downloads().unwrap().is_empty());
    }

    #[test]
    fn icons_stay_only_as_long_as_the_history() {
        let (_folder, mut database) = open("icons");
        database.save_icon("https://a.example/", &[1]).unwrap();
        assert_eq!(database.icon("a.example").unwrap(), None);
        for url in ["https://www.a.example/", "https://b.example/"] {
            database.add_visit(url, "A page", 1).unwrap();
            database.save_icon(url, &[1]).unwrap();
            database.save_icon(url, &[2]).unwrap();
            database.save_icon(url, &[0; ICON_LIMIT + 1]).unwrap();
        }
        let sites = database.top_sites(8).unwrap().list;
        assert!(
            sites
                .iter()
                .all(|site| site.icon.as_deref() == Some(&[2][..]))
        );
        assert_eq!(sites[0].titles, ["A page"]);
        assert_eq!(sites[0].home.as_deref(), Some("A page"));
        let site = Span::Site("a.example".into());
        database.delete_history(&site).unwrap();
        assert_eq!(database.icon("a.example").unwrap(), None);
        assert!(database.icon("b.example").unwrap().is_some());
        database.delete_history(&Span::Everything).unwrap();
        assert_eq!(database.icon("b.example").unwrap(), None);
    }

    /// The limit is 50 ms on screen. This is the part that grows with history.
    #[test]
    fn a_large_history_is_searched_quickly() {
        let (_folder, mut database) = open("large");
        database.fill_for_test(50_000).unwrap();
        // Unoptimized builds are slower, and other tests run beside this one.
        let limit = if cfg!(debug_assertions) { 400 } else { 40 };
        for text in ["e", "wiki page", "site499", "nothing like this"] {
            let start = Instant::now();
            database.suggest(text, 6, 1_700_000_000).unwrap();
            let time = start.elapsed().as_millis();
            assert!(time < limit, "{text}: {time} ms");
        }
        let start = Instant::now();
        assert_eq!(database.top_sites(8).unwrap().list.len(), 8);
        let time = start.elapsed().as_millis();
        println!("top sites: {time} ms");
        assert!(time < limit, "top sites: {time} ms");
    }
}
