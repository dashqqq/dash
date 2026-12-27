//! The tables and the statements that use them.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, ErrorCode, OpenFlags, params};
use tabs::{Draft, Entry, SavedTab, Session};

use crate::{Permission, Saved, library, moves, recall::Recall};

const VERSION: i32 = 3;

/// Each step upgrades the version before it.
const UPGRADES: [&str; VERSION as usize] = [VERSION_1, VERSION_2, library::TABLES];

const VERSION_1: &str = "
CREATE TABLE tabs (
    position INTEGER PRIMARY KEY,
    url TEXT NOT NULL,
    title TEXT NOT NULL,
    pinned INTEGER NOT NULL,
    muted INTEGER NOT NULL,
    active INTEGER NOT NULL
) STRICT;
CREATE TABLE settings (name TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;
CREATE TABLE run (
    only_row INTEGER PRIMARY KEY CHECK (only_row = 1),
    closed INTEGER NOT NULL,
    crashes INTEGER NOT NULL
) STRICT;
INSERT INTO run VALUES (1, 1, 0);
";

/// Back/forward lists, estimated memory, and camera and microphone choices.
const VERSION_2: &str = "
ALTER TABLE tabs ADD COLUMN awake_mb INTEGER;
ALTER TABLE tabs ADD COLUMN history_position INTEGER NOT NULL DEFAULT 0;
CREATE TABLE tab_history (
    tab INTEGER NOT NULL,
    entry INTEGER NOT NULL,
    url TEXT NOT NULL,
    scroll_x INTEGER NOT NULL,
    scroll_y INTEGER NOT NULL,
    PRIMARY KEY (tab, entry)
) STRICT, WITHOUT ROWID;
CREATE TABLE permissions (
    origin TEXT NOT NULL,
    device TEXT NOT NULL,
    allowed INTEGER NOT NULL,
    PRIMARY KEY (origin, device)
) STRICT, WITHOUT ROWID;
";

pub struct Database {
    pub(crate) connection: Connection,
    /// `None` until the user types, and again after something was deleted.
    pub(crate) recall: Option<Recall>,
    pub(crate) path: PathBuf,
    /// What the last safe copy holds, and how many changes there were at the last look.
    pub(crate) copied: Option<u64>,
    pub(crate) changes: u64,
}

impl Database {
    /// Opens the file and reads it, or sets a damaged one aside and starts a new one, with what
    /// the safe copy has.
    pub fn open(path: &Path) -> Result<(Self, Saved)> {
        let read = |is_new: bool| {
            let mut database = Self::connect(path)?;
            let mishap = is_new.then(|| database.restore());
            // Damage may show only in what is read.
            let mut saved = database.start().map_err(|error| {
                // Its tables were made by dash, and are not as dash made them.
                match code_of(&error) {
                    Some(ErrorCode::Unknown) => error.context(OddTables),
                    _ => error,
                }
            })?;
            saved.mishap = mishap;
            anyhow::Ok((database, saved))
        };
        // SQLite takes an empty file for a new one. dash never leaves one, but a power cut may.
        let is_empty = std::fs::metadata(path).is_ok_and(|it| it.len() == 0);
        if !path.exists() && path.with_extension("copy.db").exists() {
            tracing::error!("the database is gone; starting a new one");
            forget_changes(path);
            return read(true);
        }
        let first = match is_empty {
            true => Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_NOTADB),
                Some("it is empty".into()),
            )
            .into()),
            false => read(false),
        };
        match first {
            Err(error) if is_damaged(&error) => {
                tracing::error!(%error, "the database is damaged; starting a new one");
                // Kept, so that its contents could still be rescued.
                let target = (1..)
                    .map(|number| match number {
                        1 => path.with_extension("damaged.db"),
                        _ => path.with_extension(format!("damaged-{number}.db")),
                    })
                    .find(|target| !target.exists())
                    .context("no free name")?;
                std::fs::rename(path, target)?;
                forget_changes(path);
                read(true)
            }
            result => result,
        }
    }

    fn connect(path: &Path) -> Result<Self> {
        let mut connection = Connection::open(path)?;
        connection.busy_timeout(Duration::from_secs(2))?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        // Safe against crashes. A power cut may lose the last second, not the file.
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        library::forget_securely(&connection)?;
        library::read_quickly(&connection)?;
        let version: i32 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        ensure!(
            version <= VERSION,
            "this profile was used by a newer version of dash"
        );
        let done = usize::try_from(version).context("unreadable version")?;
        if done < UPGRADES.len() {
            if done > 0 {
                back_up(&connection, path, version).context("backing up before an upgrade")?;
            }
            let change = connection.transaction()?;
            for upgrade in &UPGRADES[done..] {
                change.execute_batch(upgrade)?;
            }
            change.pragma_update(None, "user_version", VERSION)?;
            change.commit()?;
        }
        connection.execute_batch(library::PARTS)?;
        connection.execute_batch(moves::TABLES)?;
        Ok(Self {
            connection,
            recall: None,
            path: path.to_owned(),
            copied: None,
            changes: 0,
        })
    }

    /// Reads everything, and records that dash is running.
    fn start(&mut self) -> Result<Saved> {
        let change = self.connection.transaction()?;
        change.execute(
            "UPDATE run SET crashes = iif(closed, 0, crashes + 1), closed = 0",
            [],
        )?;
        let crashes = change.query_row("SELECT crashes FROM run", [], |row| {
            Ok(row.get(0).unwrap_or(0))
        })?;
        change.commit()?;

        let mut session = Session::default();
        let mut query = self.connection.prepare(
            "SELECT url, title, pinned, muted, active, awake_mb, history_position, position
             FROM tabs ORDER BY position",
        )?;
        let mut entries = self.connection.prepare(
            "SELECT url, scroll_x, scroll_y FROM tab_history WHERE tab = ? ORDER BY entry",
        )?;
        let mut drafts = self
            .connection
            .prepare("SELECT address, search FROM drafts WHERE tab = ?")?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let history = entries.query_map([row.get::<_, i64>(7)?], |row| {
                Ok(Entry {
                    url: row.get(0)?,
                    scroll: (row.get(1)?, row.get(2)?),
                })
            })?;
            // Without its address a tab is nothing. Everything else can be done without.
            let Ok(url) = row.get::<_, String>(0) else {
                tracing::warn!("a tab in the database cannot be read");
                continue;
            };
            let draft = drafts.query_row([row.get::<_, i64>(7)?], |row| {
                Ok(Draft {
                    address: row.get(0)?,
                    search: row.get(1)?,
                })
            });
            let draft = draft.unwrap_or_default();
            // It was only kept for the text in it, which is not in the safe copy.
            if url.is_empty() && draft.is_empty() {
                continue;
            }
            if row.get(4).unwrap_or(false) {
                session.active = session.tabs.len();
            }
            session.tabs.push(SavedTab {
                url,
                title: row.get(1).unwrap_or_default(),
                pinned: row.get(2).unwrap_or_default(),
                muted: row.get(3).unwrap_or_default(),
                history: readable(history)?,
                position: usize::try_from(row.get(6).unwrap_or(0_i64)).unwrap_or(0),
                awake_mb: row.get(5).unwrap_or_default(),
                draft,
            });
        }
        let mut query = self
            .connection
            .prepare("SELECT name, value FROM settings")?;
        let settings = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let settings = readable(settings).context("reading settings")?;
        let mut query = self
            .connection
            .prepare("SELECT origin, device, allowed FROM permissions")?;
        let permissions = query.query_map([], |row| {
            Ok(Permission {
                origin: row.get(0)?,
                device: row.get(1)?,
                allowed: row.get(2)?,
            })
        })?;
        let permissions = readable(permissions).context("reading permissions")?;
        let downloads = self.downloads().context("reading downloads")?;
        let parts = self.parts().context("reading downloads")?;
        let fetches = self.fetches().context("reading downloads")?;
        let speeds = self.speeds(crate::now()).context("reading speeds")?;
        Ok(Saved {
            session,
            fetches,
            speeds,
            downloads,
            parts,
            settings,
            permissions,
            crashes,
            mishap: None,
        })
    }

    pub fn save_session(&mut self, session: &Session) -> Result<()> {
        let change = self.connection.transaction()?;
        change.execute_batch("DELETE FROM tabs; DELETE FROM tab_history; DELETE FROM drafts;")?;
        {
            let mut insert =
                change.prepare_cached("INSERT INTO tabs VALUES (?, ?, ?, ?, ?, ?, ?, ?)")?;
            let mut insert_entry =
                change.prepare_cached("INSERT INTO tab_history VALUES (?, ?, ?, ?, ?)")?;
            let mut insert_draft = change.prepare_cached("INSERT INTO drafts VALUES (?, ?, ?)")?;
            for (index, tab) in session.tabs.iter().enumerate() {
                insert.execute(params![
                    index as i64,
                    tab.url,
                    tab.title,
                    tab.pinned,
                    tab.muted,
                    index == session.active,
                    tab.awake_mb,
                    tab.position as i64,
                ])?;
                if !tab.draft.is_empty() {
                    insert_draft.execute(params![
                        index as i64,
                        tab.draft.address,
                        tab.draft.search
                    ])?;
                }
                for (number, entry) in tab.history.iter().enumerate() {
                    let (x, y) = entry.scroll;
                    insert_entry.execute(params![index as i64, number as i64, entry.url, x, y])?;
                }
            }
        }
        change.commit()?;
        Ok(())
    }

    pub fn save_setting(&mut self, name: &str, value: &str) -> Result<()> {
        self.connection.execute(
            "INSERT INTO settings VALUES (?, ?)
             ON CONFLICT (name) DO UPDATE SET value = excluded.value",
            [name, value],
        )?;
        Ok(())
    }

    pub fn save_permission(&mut self, permission: &Permission) -> Result<()> {
        self.connection.execute(
            "INSERT INTO permissions VALUES (?, ?, ?)
             ON CONFLICT (origin, device) DO UPDATE SET allowed = excluded.allowed",
            params![permission.origin, permission.device, permission.allowed],
        )?;
        Ok(())
    }

    pub fn forget_permission(&mut self, origin: &str, device: &str) -> Result<()> {
        self.connection.execute(
            "DELETE FROM permissions WHERE origin = ? AND device = ?",
            [origin, device],
        )?;
        Ok(())
    }

    pub fn forget_permissions(&mut self) -> Result<()> {
        self.connection.execute("DELETE FROM permissions", [])?;
        Ok(())
    }

    pub fn mark_stable(&mut self) -> Result<()> {
        self.connection.execute("UPDATE run SET crashes = 0", [])?;
        Ok(())
    }

    pub fn mark_closed(&mut self) -> Result<()> {
        self.connection
            .execute("UPDATE run SET closed = 1, crashes = 0", [])?;
        Ok(())
    }
}

impl Database {
    /// Copies from before an upgrade hold browsing data too.
    pub fn delete_backups(&self) -> Result<()> {
        let name = |path: &Path| Some(path.file_stem()?.to_str()?.to_owned());
        let own = name(&self.path).context("unreadable file name")?;
        let folder = self.path.parent().context("no folder")?;
        for file in std::fs::read_dir(folder)?.flatten() {
            let file = file.path();
            let is_copy = name(&file)
                .and_then(|name| {
                    name.strip_prefix(&own)?
                        .strip_prefix(".v")
                        .map(str::to_owned)
                })
                .is_some_and(|rest| {
                    let (version, rest) = rest.split_once('-').unwrap_or_default();
                    version.parse::<i32>().is_ok() && rest.starts_with("backup")
                });
            let is_damaged = name(&file)
                .and_then(|name| {
                    name.strip_prefix(&own)?
                        .strip_prefix(".damaged")
                        .map(str::to_owned)
                })
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'));
            if is_copy || is_damaged {
                std::fs::remove_file(file)?;
            }
        }
        Ok(())
    }

    /// Makes up a history, so that tests can measure a large one.
    pub fn fill_for_test(&mut self, pages: u32) -> Result<()> {
        self.recall = None;
        let change = self.connection.transaction()?;
        change.execute(
            "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?)
             INSERT INTO history (url, host, title, visits, last)
             SELECT 'https://www.site' || (i % 1000) || '.example/wiki/some/longer/path/' || i
                     || '?view=full&id=' || (i * 7919),
                 'www.site' || (i % 1000) || '.example',
                 'A made-up page number ' || i || ' about topic ' || (i % 97),
                 1 + i % 5, 1700000000 - i * 60
             FROM n",
            [pages],
        )?;
        change.execute_batch("INSERT INTO visits SELECT id, last FROM history")?;
        change.commit()?;
        Ok(())
    }
}

/// What was still waiting to go into a file that is not there any more.
fn forget_changes(path: &Path) {
    for suffix in ["-wal", "-shm"] {
        let mut extra = path.as_os_str().to_owned();
        extra.push(suffix);
        let _ = std::fs::remove_file(extra);
    }
}

/// Saves a complete copy next to the file, such as "dash.v1-backup.db". An
/// earlier copy is never replaced. If this fails, there is no upgrade.
fn back_up(connection: &Connection, path: &Path, version: i32) -> Result<()> {
    let name = |number: u32| match number {
        1 => format!("v{version}-backup.db"),
        _ => format!("v{version}-backup-{number}.db"),
    };
    let target = (1..)
        .map(|number| path.with_extension(name(number)))
        .find(|target| !target.exists())
        .context("no free name")?;
    // A copy that was cut short must not look like a good one.
    let unfinished = path.with_extension("backup-unfinished");
    match std::fs::remove_file(&unfinished) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
        _ => {}
    }
    let text = unfinished.to_str().context("unreadable folder name")?;
    // This also contains changes that are still in the write-ahead log.
    connection.execute("VACUUM INTO ?", [text])?;
    let copy = Connection::open_with_flags(&unfinished, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let state: String = copy.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    ensure!(state == "ok", "the copy is not usable: {state}");
    drop(copy);
    std::fs::rename(&unfinished, &target)?;
    tracing::info!(version, "backed up the profile before upgrading it");
    Ok(())
}

/// Everything that makes sense. One odd value in a damaged file must not keep dash from starting.
pub(crate) fn readable<T, C: Default + Extend<T>>(
    rows: impl Iterator<Item = rusqlite::Result<T>>,
) -> rusqlite::Result<C> {
    use rusqlite::Error;
    let mut found = C::default();
    let mut odd = 0;
    for row in rows {
        match row {
            Ok(row) => found.extend([row]),
            Err(
                Error::FromSqlConversionFailure(..)
                | Error::IntegralValueOutOfRange(..)
                | Error::InvalidColumnType(..),
            ) => odd += 1,
            Err(error) => return Err(error),
        }
    }
    if odd > 0 {
        tracing::warn!(odd, "some lines of the database cannot be read");
    }
    Ok(found)
}

/// A damaged letter in the name of a table or a column. SQLite does not see it as damage.
#[derive(Debug)]
struct OddTables;

impl std::fmt::Display for OddTables {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a table is not as dash made it")
    }
}

fn code_of(error: &anyhow::Error) -> Option<ErrorCode> {
    match error.downcast_ref::<rusqlite::Error>()? {
        rusqlite::Error::SqlInputError { error, .. } => Some(error.code),
        error => error.sqlite_error_code(),
    }
}

fn is_damaged(error: &anyhow::Error) -> bool {
    error.downcast_ref::<OddTables>().is_some()
        || matches!(
            code_of(error),
            Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt)
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{Folder, session};

    #[test]
    fn values_that_make_no_sense_do_not_stop_the_start() {
        let folder = Folder::new("odd");
        let path = folder.0.join("dash.db");
        let (mut database, _) = Database::open(&path).unwrap();
        database.save_session(&session(&["a", "b"])).unwrap();
        drop(database);
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "UPDATE tabs SET awake_mb = -7 WHERE position = 0;
                 UPDATE tabs SET awake_mb = 9223372036854775807, history_position = -1 WHERE position = 1;
                 UPDATE run SET crashes = -9, closed = 0;
                 INSERT INTO settings VALUES ('look', 'paper');
",
            )
            .unwrap();
        drop(connection);
        let (_, saved) = Database::open(&path).unwrap();
        assert_eq!(saved.session.tabs.len(), 2);
        assert_eq!(
            saved.settings.get("look").map(String::as_str),
            Some("paper")
        );
        assert!(!folder.0.join("dash.damaged.db").exists());
    }

    #[test]
    fn half_typed_text_is_kept_until_it_is_deleted() {
        let folder = Folder::new("drafts");
        let (mut database, _) = Database::open(&folder.file()).unwrap();
        let mut session = crate::tests::session(&["a"]);
        session.tabs.push(SavedTab {
            draft: Draft {
                address: "exam".into(),
                search: "SECRETDRAFT".into(),
            },
            ..Default::default()
        });
        session.active = 1;
        database.save_session(&session).unwrap();
        drop(database);
        let (mut database, saved) = Database::open(&folder.file()).unwrap();
        assert_eq!(saved.session, session);

        database.copy().unwrap();
        database.forget_drafts().unwrap();
        for file in std::fs::read_dir(&folder.0).unwrap() {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            assert!(!bytes.windows(11).any(|it| it == b"SECRETDRAFT"));
        }
        drop(database);
        let (_, saved) = Database::open(&folder.file()).unwrap();
        assert_eq!(saved.session.tabs, session.tabs[..1]);
    }

    #[test]
    fn crashes_in_a_row_are_counted() {
        let folder = Folder::new("crashes");
        let start = || {
            let (database, saved) = Database::open(&folder.file()).unwrap();
            (database, saved.crashes)
        };
        assert_eq!(start().1, 0);
        assert_eq!(start().1, 1);
        let (mut database, crashes) = start();
        assert_eq!(crashes, 2);
        database.mark_stable().unwrap();
        drop(database);
        let (mut database, crashes) = start();
        assert_eq!(crashes, 1);
        database.mark_closed().unwrap();
        drop(database);
        assert_eq!(start().1, 0);
    }

    #[test]
    fn an_unfinished_save_keeps_the_old_session() {
        let folder = Folder::new("atomic");
        let (mut database, _) = Database::open(&folder.file()).unwrap();
        database.save_session(&session(&["a", "b"])).unwrap();
        let change = database.connection.transaction().unwrap();
        change.execute("DELETE FROM tabs", []).unwrap();
        drop(change);
        assert_eq!(database.start().unwrap().session, session(&["a", "b"]));
    }

    /// Seen on 26 December: one byte of the file was another one, and dash did not start.
    #[test]
    fn a_damaged_name_of_a_column_is_damage() {
        for (good, bad) in [
            ("muted", "luted"),
            ("CREATE TABLE tabs", "CREATE TABLE tabz"),
        ] {
            let folder = Folder::new("odd-tables");
            let path = folder.0.join("dash.db");
            drop(Database::open(&path).unwrap());
            let mut bytes = std::fs::read(&path).unwrap();
            let mut found = 0;
            for at in 0..bytes.len() - good.len() {
                if bytes[at..].starts_with(good.as_bytes()) {
                    bytes[at..at + good.len()].copy_from_slice(bad.as_bytes());
                    found += 1;
                }
            }
            assert!(found > 0, "{good}");
            std::fs::write(&path, bytes).unwrap();
            let (_, saved) = Database::open(&path).unwrap();
            assert!(saved.mishap.is_some());
            assert!(folder.0.join("dash.damaged.db").exists());
        }
    }

    #[test]
    fn a_damaged_file_is_kept_and_replaced() {
        let folder = Folder::new("damaged");
        let garbage = "not a database, but long enough to look like one".repeat(50);
        std::fs::write(folder.file(), &garbage).unwrap();
        let (_, saved) = Database::open(&folder.file()).unwrap();
        let nothing = Saved {
            mishap: Some(crate::Mishap::Lost),
            ..Saved::default()
        };
        assert_eq!(saved, nothing);
        let kept = std::fs::read_to_string(folder.0.join("dash.damaged.db")).unwrap();
        assert_eq!(kept, garbage);
    }

    #[test]
    fn damage_inside_the_file_does_not_stop_dash() {
        use std::io::{Seek, SeekFrom, Write};

        let folder = Folder::new("damaged-inside");
        for kept in ["dash.damaged.db", "dash.damaged-2.db"] {
            let (mut database, _) = Database::open(&folder.file()).unwrap();
            database.save_setting("layout", "horizontal").unwrap();
            let read = |sql| {
                let read = |row: &rusqlite::Row| row.get::<_, i64>(0);
                database.connection.query_row(sql, [], read).unwrap()
            };
            let size = read("PRAGMA page_size");
            let page = read("SELECT rootpage FROM sqlite_schema WHERE name = 'settings'");
            drop(database);
            let mut file = std::fs::File::options()
                .write(true)
                .open(folder.file())
                .unwrap();
            file.seek(SeekFrom::Start(((page - 1) * size) as u64))
                .unwrap();
            file.write_all(&vec![0xff; size as usize]).unwrap();
            drop(file);

            let (_, saved) = Database::open(&folder.file()).unwrap();
            assert!(saved.settings.is_empty() && saved.mishap.is_some());
            assert!(folder.0.join(kept).exists(), "{kept}");
        }
        // They hold browsing data, so they go with the history.
        let (database, _) = Database::open(&folder.file()).unwrap();
        database.delete_backups().unwrap();
        let files = std::fs::read_dir(&folder.0).unwrap().flatten();
        let mut names = files.map(|file| file.file_name().into_string().unwrap());
        assert!(names.all(|name| !name.contains("damaged")));
    }

    #[test]
    fn a_profile_from_phase_2_keeps_its_tabs() {
        let folder = Folder::new("upgrade");
        let old = Connection::open(folder.file()).unwrap();
        old.execute_batch(VERSION_1).unwrap();
        old.execute_batch(
            "INSERT INTO tabs VALUES (0, 'a', 'Title of a', 1, 0, 0);
             INSERT INTO tabs VALUES (1, 'b', 'Title of b', 0, 1, 1);
             INSERT INTO settings VALUES ('tab-layout', 'horizontal');
             PRAGMA user_version = 1;",
        )
        .unwrap();
        drop(old);
        let earlier = folder.0.join("dash.v1-backup.db");
        std::fs::write(&earlier, "an earlier backup").unwrap();
        for _ in 0..2 {
            let saved = Database::open(&folder.file()).unwrap().1;
            assert_eq!(saved.settings["tab-layout"], "horizontal");
            assert_eq!(saved.session.active, 1);
            let titles: Vec<_> = saved.session.tabs.iter().map(|tab| &tab.title).collect();
            assert_eq!(titles, ["Title of a", "Title of b"]);
            assert!(saved.session.tabs[0].pinned && saved.session.tabs[0].history.is_empty());
        }

        // One copy, still in the old format, and nothing overwritten.
        let earlier = std::fs::read_to_string(earlier).unwrap();
        assert_eq!(earlier, "an earlier backup");
        let copy = Connection::open(folder.0.join("dash.v1-backup-2.db")).unwrap();
        let read = |sql| {
            copy.query_row(sql, [], |row| row.get::<_, String>(0))
                .unwrap()
        };
        assert_eq!(
            read("SELECT user_version || '' FROM pragma_user_version"),
            "1"
        );
        assert_eq!(read("SELECT group_concat(url) FROM tabs"), "a,b");
        assert!(!folder.0.join("dash.v1-backup-3.db").exists());
        assert!(!folder.0.join("dash.backup-unfinished").exists());
    }

    #[test]
    fn a_profile_from_phase_3_is_backed_up_and_keeps_its_data() {
        let folder = Folder::new("upgrade-3");
        let old = Connection::open(folder.file()).unwrap();
        old.execute_batch(VERSION_1).unwrap();
        old.execute_batch(VERSION_2).unwrap();
        old.execute_batch(
            "INSERT INTO tabs VALUES (0, 'a', 'Title of a', 1, 0, 1, 80, 0);
             INSERT INTO tab_history VALUES (0, 0, 'a', 0, 900);
             INSERT INTO permissions VALUES ('https://a.example', 'camera', 1);
             PRAGMA user_version = 2;",
        )
        .unwrap();
        drop(old);
        let (mut database, saved) = Database::open(&folder.file()).unwrap();
        assert_eq!(saved.session.tabs[0].awake_mb, Some(80));
        assert_eq!(saved.session.tabs[0].history[0].scroll, (0, 900));
        assert!(saved.permissions[0].allowed);
        database.add_visit("https://a.example/", "", 1).unwrap();

        let backup = folder.0.join("dash.v2-backup.db");
        let copy = Connection::open(&backup).unwrap();
        let version: i32 = copy
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 2);
        drop(copy);

        // Deleting all history deletes such copies, and nothing else.
        let other = folder.0.join("dash.v2-notes.db");
        std::fs::write(&other, "").unwrap();
        database.delete_backups().unwrap();
        assert!(!backup.exists() && other.exists() && folder.file().exists());
    }

    #[test]
    fn without_a_backup_there_is_no_upgrade() {
        let folder = Folder::new("no-backup");
        let old = Connection::open(folder.file()).unwrap();
        old.execute_batch(VERSION_1).unwrap();
        old.pragma_update(None, "user_version", 1).unwrap();
        // Something that cannot be replaced is in the way of the copy.
        std::fs::create_dir(folder.0.join("dash.backup-unfinished")).unwrap();
        assert!(Database::open(&folder.file()).is_err());
        let version: i32 = old
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 1);
    }

    #[test]
    fn a_new_profile_needs_no_backup() {
        let folder = Folder::new("fresh");
        drop(Database::open(&folder.file()).unwrap());
        let files = std::fs::read_dir(&folder.0).unwrap().flatten();
        let mut names = files.map(|file| file.file_name().into_string().unwrap());
        assert!(names.all(|name| !name.contains("backup")));
    }

    #[test]
    fn a_newer_profile_is_not_touched() {
        let folder = Folder::new("newer");
        let (database, _) = Database::open(&folder.file()).unwrap();
        database
            .connection
            .pragma_update(None, "user_version", VERSION + 1)
            .unwrap();
        drop(database);
        assert!(Database::open(&folder.file()).is_err());
        assert!(folder.file().exists());
    }
}
