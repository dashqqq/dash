//! A second, small file with what the user cannot get back otherwise: bookmarks, open tabs and
//! settings. It is made while dash runs, and used if `dash.db` is damaged or gone.
//!
//! A new copy is made beside the old one, read again, and only then takes its place. So there
//! is always a good one, also after a power cut.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, types::ValueRef};

use crate::{Mishap, database::Database};

const KEPT: [&str; 4] = ["bookmarks", "tabs", "tab_history", "settings"];

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// So much later than a change there is a new copy.
pub const LATER: Duration = Duration::from_secs(60);

fn place(path: &Path) -> PathBuf {
    path.with_extension("copy.db")
}

/// Opens it only for reading, and only if all of it is in order.
fn open_whole(path: &Path) -> Result<Connection> {
    let copy = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let state: String = copy.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    ensure!(state == "ok", "it is damaged");
    Ok(copy)
}

/// Everything that a copy holds, as one number.
fn summed(connection: &Connection) -> Result<u64> {
    let mut sum = DefaultHasher::new();
    for table in KEPT {
        let mut query = connection.prepare(&format!("SELECT * FROM {table} ORDER BY 1, 2"))?;
        let columns = query.column_count();
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            for column in 0..columns {
                match row.get_ref(column)? {
                    ValueRef::Null => 0.hash(&mut sum),
                    ValueRef::Integer(it) => (1, it).hash(&mut sum),
                    ValueRef::Real(it) => (2, it.to_bits()).hash(&mut sum),
                    ValueRef::Text(it) | ValueRef::Blob(it) => (3, it).hash(&mut sum),
                }
            }
        }
        table.hash(&mut sum);
    }
    Ok(sum.finish())
}

impl Database {
    /// Whether anything has been written since this was asked last.
    pub fn has_changed(&mut self) -> bool {
        let now = self.connection.total_changes();
        std::mem::replace(&mut self.changes, now) != now
    }

    /// Makes a new copy, if there is anything new. If this fails, the old one stays.
    pub fn copy(&mut self) -> Result<()> {
        for table in KEPT {
            let check = format!("PRAGMA quick_check('{table}')");
            let state: String = self.connection.query_row(&check, [], |row| row.get(0))?;
            ensure!(state == "ok", "{table} is damaged, so it is not copied");
        }
        let sum = summed(&self.connection)?;
        let place = place(&self.path);
        if self.copied == Some(sum) && place.exists() {
            return Ok(());
        }
        let new = self.path.with_extension("copy-new.db");
        remove(&new)?;
        self.connection
            .execute("ATTACH ? AS copy", [new.to_str().context("odd name")?])?;
        let made = self.fill_copy();
        self.connection.execute("DETACH copy", [])?;
        made?;
        let read = open_whole(&new)?;
        ensure!(summed(&read)? == sum, "the copy is not the same");
        drop(read);
        std::fs::rename(&new, &place)?;
        self.copied = Some(sum);
        Ok(())
    }

    fn fill_copy(&mut self) -> Result<()> {
        let change = self.connection.transaction()?;
        for table in KEPT {
            let sql: String = change.query_row(
                "SELECT sql FROM main.sqlite_schema WHERE type = 'table' AND name = ?",
                [table],
                |row| row.get(0),
            )?;
            let columns = sql.split_once('(').context("odd table")?.1;
            change.execute_batch(&format!(
                "CREATE TABLE copy.{table} ({columns};
                 INSERT INTO copy.{table} SELECT * FROM main.{table};"
            ))?;
        }
        change.commit()?;
        Ok(())
    }

    /// After something was deleted, it must not live on here.
    pub fn renew_copy(&mut self) -> Result<()> {
        self.copied = None;
        remove(&place(&self.path))?;
        remove(&self.path.with_extension("copy-new.db"))?;
        self.copy()
    }

    /// Fills a new file from the copy. Says what became of the user's things.
    pub(crate) fn restore(&mut self) -> Mishap {
        let place = place(&self.path);
        if !place.exists() {
            return Mishap::Lost;
        }
        let made = std::fs::metadata(&place).and_then(|it| it.modified()).ok();
        match self.take_from(&place) {
            Ok(()) => Mishap::Restored(self.in_words(made).unwrap_or_default()),
            Err(error) => {
                tracing::error!(%error, "the safe copy cannot be used");
                // Perhaps it can be read another time. The next copy must not replace it.
                let kept = (1..)
                    .map(|number| format!("damaged-copy-{number}.db"))
                    .map(|name| self.path.with_extension(name))
                    .find(|it| !it.exists());
                if let Some(Err(error)) = kept.map(|kept| std::fs::rename(&place, kept)) {
                    tracing::error!(%error, "the unusable copy could not be set aside");
                }
                Mishap::Lost
            }
        }
    }

    fn in_words(&self, time: Option<std::time::SystemTime>) -> Option<String> {
        let time = time?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
        let sql = "SELECT strftime('%d %m %H:%M', ?, 'unixepoch', 'localtime')";
        let read = |row: &rusqlite::Row| row.get(0);
        let text: String = self.connection.query_row(sql, [time], read).ok()?;
        let mut words = text.split(' ');
        let day = words.next()?.trim_start_matches('0');
        let month = MONTHS.get(words.next()?.parse::<usize>().ok()? - 1)?;
        Some(format!("{day} {month}, {}", words.next()?))
    }

    fn take_from(&mut self, place: &Path) -> Result<()> {
        drop(open_whole(place)?);
        self.connection
            .execute("ATTACH ? AS copy", [place.to_str().context("odd name")?])?;
        let taken = self.take_rows();
        self.connection.execute("DETACH copy", [])?;
        taken
    }

    fn take_rows(&mut self) -> Result<()> {
        let change = self.connection.transaction()?;
        for table in KEPT {
            // A copy of an older dash may have fewer columns.
            let columns: String = change.query_row(
                "SELECT group_concat(name) FROM pragma_table_info(?1, 'main')
                 WHERE name IN (SELECT name FROM pragma_table_info(?1, 'copy'))",
                [table],
                |row| row.get(0),
            )?;
            change.execute_batch(&format!(
                "INSERT INTO main.{table} ({columns}) SELECT {columns} FROM copy.{table};"
            ))?;
        }
        change.commit()?;
        Ok(())
    }
}

fn remove(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::*;
    use crate::{
        Bookmark, BookmarkId, Saved, Span,
        tests::{Folder, session},
    };

    fn bookmark(title: &str) -> Bookmark {
        Bookmark {
            id: BookmarkId(1),
            folder: None,
            title: title.into(),
            url: Some("https://a.example/".into()),
            added: 5,
        }
    }

    fn filled(folder: &Folder) -> Database {
        let (mut database, saved) = Database::open(&folder.file()).unwrap();
        assert_eq!(saved.mishap, None);
        database.save_session(&session(&["a", "b"])).unwrap();
        database.save_setting("look", "dusk").unwrap();
        database.add_bookmarks(&[bookmark("kept")]).unwrap();
        database
    }

    fn damage(path: &Path) {
        fs::write(
            path,
            "no database, but long enough to look like one".repeat(99),
        )
        .unwrap();
        for more in ["-wal", "-shm"] {
            let _ = fs::remove_file(format!("{}{more}", path.display()));
        }
    }

    fn is_all_there(folder: &Folder) -> (Database, Saved) {
        let (database, saved) = Database::open(&folder.file()).unwrap();
        assert!(matches!(&saved.mishap, Some(Mishap::Restored(time)) if time.contains(':')));
        assert_eq!(saved.session, session(&["a", "b"]));
        assert_eq!(saved.settings["look"], "dusk");
        assert_eq!(database.bookmarks().unwrap()[0].title, "kept");
        (database, saved)
    }

    #[test]
    fn a_damaged_file_gets_everything_back() {
        let folder = Folder::new("copy-back");
        filled(&folder).copy().unwrap();
        damage(&folder.file());
        drop(is_all_there(&folder));
        assert!(folder.0.join("dash.damaged.db").exists());
        // Only once: the next start is an ordinary one.
        assert_eq!(Database::open(&folder.file()).unwrap().1.mishap, None);
        // A file that is empty after a power cut, and one that is gone.
        fs::write(folder.file(), "").unwrap();
        drop(is_all_there(&folder));
        fs::remove_file(folder.file()).unwrap();
        drop(is_all_there(&folder));
    }

    #[test]
    fn a_damaged_file_is_never_copied() {
        use std::io::{Seek, SeekFrom, Write};
        let folder = Folder::new("copy-damage");
        let mut database = filled(&folder);
        database.copy().unwrap();
        let good = fs::read(place(&folder.file())).unwrap();
        let read = |sql| {
            let read = |row: &rusqlite::Row| row.get::<_, i64>(0);
            database.connection.query_row(sql, [], read).unwrap()
        };
        let size = read("PRAGMA page_size");
        let page = read("SELECT rootpage FROM sqlite_schema WHERE name = 'bookmarks'");
        drop(database);
        // Open it before the damage, as when a disk fails while dash runs.
        let mut file = fs::File::options().write(true).open(folder.file()).unwrap();
        file.seek(SeekFrom::Start(((page - 1) * size) as u64))
            .unwrap();
        file.write_all(&vec![0x7f; size as usize]).unwrap();
        drop(file);
        let (mut database, _) = Database::open(&folder.file()).unwrap();
        database.save_setting("look", "ink").unwrap();
        assert!(database.copy().is_err());
        assert!(fs::read(place(&folder.file())).unwrap() == good);
    }

    #[test]
    fn a_copy_that_was_cut_short_is_not_used() {
        let folder = Folder::new("copy-cut");
        filled(&folder).copy().unwrap();
        // The power went while a second one was made.
        fs::write(folder.0.join("dash.copy-new.db"), "half").unwrap();
        damage(&folder.file());
        let (mut database, _) = is_all_there(&folder);
        database.save_setting("look", "ink").unwrap();
        database.copy().unwrap();
        assert!(!folder.0.join("dash.copy-new.db").exists());
    }

    #[test]
    fn a_damaged_copy_is_set_aside() {
        let folder = Folder::new("copy-bad");
        filled(&folder).copy().unwrap();
        damage(&place(&folder.file()));
        damage(&folder.file());
        let (mut database, saved) = Database::open(&folder.file()).unwrap();
        assert_eq!(saved.mishap, Some(Mishap::Lost));
        assert!(saved.session.tabs.is_empty());
        database.copy().unwrap();
        assert!(folder.0.join("dash.damaged-copy-1.db").exists());
    }

    #[test]
    fn what_is_deleted_does_not_live_on_in_the_copy() {
        let folder = Folder::new("copy-delete");
        let mut database = filled(&folder);
        database
            .save_session(&session(&["https://secret.example/"]))
            .unwrap();
        database.copy().unwrap();
        let has = |word: &str| {
            let files = fs::read_dir(&folder.0).unwrap().flatten();
            let mut copies = files.filter(|it| it.file_name().to_string_lossy().contains("copy"));
            copies.any(|it| {
                let bytes = fs::read(it.path()).unwrap();
                bytes.windows(word.len()).any(|it| it == word.as_bytes())
            })
        };
        assert!(has("secret.example"));
        fs::write(folder.0.join("dash.damaged-copy-1.db"), "secret.example").unwrap();
        // The tab was closed. Then the user deletes the history.
        database.save_session(&session(&["b"])).unwrap();
        database.delete_history(&Span::Everything).unwrap();
        database.delete_backups().unwrap();
        database.renew_copy().unwrap();
        assert!(!has("secret.example"));
        assert!(has("a.example"), "bookmarks stay");
    }

    #[test]
    fn nothing_new_means_no_new_copy() {
        let folder = Folder::new("copy-same");
        let mut database = filled(&folder);
        assert!(database.has_changed() && !database.has_changed());
        database.copy().unwrap();
        let made = || {
            fs::metadata(place(&folder.file()))
                .unwrap()
                .modified()
                .unwrap()
        };
        let first = made();
        database.add_visit("https://a.example/", "", 1).unwrap();
        assert!(database.has_changed());
        database.copy().unwrap();
        assert_eq!(made(), first);
        database.save_setting("look", "ink").unwrap();
        database.copy().unwrap();
        assert!(made() > first);
    }
}
