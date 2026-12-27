//! Bookmarks from a file or from another browser, without those that the user has already.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::{Transaction, params};

use crate::{Bookmark, BookmarkId, database::Database};

/// What came of bringing bookmarks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Brought {
    /// Folders are not counted.
    pub added: usize,
    /// Left out: the same address is in the same folder.
    pub already: usize,
    /// The folder for new ones, if there is one now.
    pub folder: Option<BookmarkId>,
}

/// So many folders of the same name beside each other are compared.
const NAMESAKES: usize = 50;

/// A folder of the list.
struct Place<'a> {
    parent: usize,
    title: &'a str,
    added: i64,
    /// Folders here that are the same one. `None` is the top level.
    same: Vec<Option<i64>>,
    /// Where new ones go. It is made only when it is needed.
    there: Option<i64>,
}

/// What is here before anything is brought.
struct Shelf {
    folders: HashMap<(Option<i64>, String), Vec<i64>>,
    links: HashSet<(Option<i64>, String)>,
    /// The last position in each folder.
    last: HashMap<Option<i64>, i64>,
}

impl Shelf {
    fn read(change: &Transaction) -> Result<Self> {
        let mut shelf = Self {
            folders: HashMap::new(),
            links: HashSet::new(),
            last: HashMap::new(),
        };
        let mut query =
            change.prepare("SELECT id, folder, title, url, position FROM bookmarks ORDER BY id")?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let folder = row.get(1)?;
            match row.get(3)? {
                Some(url) => {
                    shelf.links.insert((folder, url));
                }
                None => {
                    let named = shelf.folders.entry((folder, row.get(2)?));
                    named.or_default().push(row.get(0)?);
                }
            }
            let last = shelf.last.entry(folder).or_default();
            *last = row.get::<_, i64>(4)?.max(*last);
        }
        Ok(shelf)
    }

    /// The folders of this name in one of those.
    fn named(&self, inside: &[Option<i64>], title: &str) -> Vec<Option<i64>> {
        let found = inside
            .iter()
            .filter_map(|it| self.folders.get(&(*it, title.to_owned())));
        found
            .flatten()
            .take(NAMESAKES)
            .map(|id| Some(*id))
            .collect()
    }

    fn insert(
        &mut self,
        change: &Transaction,
        folder: Option<i64>,
        title: &str,
        url: Option<&str>,
        added: i64,
    ) -> Result<i64> {
        let last = self.last.entry(folder).or_default();
        *last += 1;
        change
            .prepare_cached(
                "INSERT INTO bookmarks (folder, position, title, url, added)
                     VALUES (?, ?, ?, ?, ?)",
            )?
            .execute(params![folder, *last, title, url, added])?;
        Ok(change.last_insert_rowid())
    }

    /// The folder for new ones, made now if it is not there, with those around it.
    fn folder(
        &mut self,
        change: &Transaction,
        places: &mut [Place],
        wanted: usize,
    ) -> Result<Option<i64>> {
        let mut missing = Vec::new();
        let mut at = wanted;
        while places[at].there.is_none() {
            missing.push(at);
            if at == 0 {
                break;
            }
            at = places[at].parent;
        }
        for at in missing.into_iter().rev() {
            let inside = match at {
                0 => None,
                _ => places[places[at].parent].there,
            };
            let (title, added) = (places[at].title, places[at].added);
            let id = self.insert(change, inside, title, None, added)?;
            places[at].there = Some(id);
            places[at].same.push(Some(id));
        }
        Ok(places[wanted].there)
    }
}

/// Adds what is not here yet. A folder comes before what it contains, and what is in no known
/// folder goes into `top`. The same place in the user's own folders counts, and so does
/// the same place in what was brought before into a folder called `top`.
///
/// With `join`, new ones go into the `top` that is there. Without, into another one.
pub(crate) fn bring(
    change: &Transaction,
    top: (&str, i64),
    join: bool,
    marks: &[Bookmark],
) -> Result<Brought> {
    let mut shelf = Shelf::read(change)?;
    let before = shelf.named(&[None], top.0);
    let there = before.first().copied().flatten().filter(|_| join);
    let mut places = vec![Place {
        parent: 0,
        title: top.0,
        added: top.1,
        same: std::iter::once(None).chain(before).collect(),
        there,
    }];
    let mut numbers = HashMap::new();
    let mut brought = Brought::default();
    for mark in marks {
        let inside = mark.folder.and_then(|it| numbers.get(&it).copied());
        let inside = inside.unwrap_or(0);
        let Some(url) = &mark.url else {
            let same = shelf.named(&places[inside].same, &mark.title);
            let there = places[inside].there;
            let there = there.and_then(|it| shelf.named(&[Some(it)], &mark.title).first().copied());
            let new = same.is_empty();
            places.push(Place {
                parent: inside,
                title: &mark.title,
                added: mark.added,
                same,
                there: there.flatten(),
            });
            let number = places.len() - 1;
            numbers.insert(mark.id, number);
            if new {
                shelf.folder(change, &mut places, number)?;
            }
            continue;
        };
        let known = |folder: &Option<i64>| shelf.links.contains(&(*folder, url.clone()));
        if places[inside].same.iter().any(known) {
            brought.already += 1;
            continue;
        }
        let folder = shelf.folder(change, &mut places, inside)?;
        shelf.insert(change, folder, &mark.title, Some(url), mark.added)?;
        shelf.links.insert((folder, url.clone()));
        brought.added += 1;
    }
    brought.folder = places[0].there.map(BookmarkId);
    Ok(brought)
}

impl Database {
    /// Bookmarks from a file. See [`bring`].
    pub fn bring_bookmarks(
        &mut self,
        top: &str,
        added: i64,
        marks: &[Bookmark],
    ) -> Result<Brought> {
        let change = self.connection.transaction()?;
        let brought = bring(&change, (top, added), true, marks)?;
        change.commit()?;
        Ok(brought)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Folder;

    fn mark(id: i64, folder: Option<i64>, title: &str, url: Option<&str>) -> Bookmark {
        Bookmark {
            id: BookmarkId(id),
            folder: folder.map(BookmarkId),
            title: title.into(),
            url: url.map(Into::into),
            added: 1,
        }
    }

    fn tree(database: &Database) -> String {
        fn inside(all: &[Bookmark], folder: Option<BookmarkId>) -> String {
            let here = all.iter().filter(|it| it.folder == folder);
            let here = here.map(|it| match it.url {
                Some(_) => it.title.clone(),
                None => format!("{}[{}]", it.title, inside(all, Some(it.id))),
            });
            here.collect::<Vec<_>>().join(" ")
        }
        inside(&database.bookmarks().unwrap(), None)
    }

    fn file() -> Vec<Bookmark> {
        vec![
            mark(-2, None, "Work", None),
            mark(-3, Some(-2), "a", Some("https://a.example/")),
            mark(-4, None, "b", Some("https://b.example/")),
            mark(-5, None, "Empty", None),
        ]
    }

    #[test]
    fn the_same_file_twice_adds_nothing() {
        let folder = Folder::new("bring-twice");
        let (mut database, _) = Database::open(&folder.file()).unwrap();
        let first = database.bring_bookmarks("Imported", 5, &file()).unwrap();
        assert_eq!((first.added, first.already), (2, 0));
        assert_eq!(tree(&database), "Imported[Work[a] b Empty[]]");
        let before = database.bookmarks().unwrap();
        let again = database.bring_bookmarks("Imported", 9, &file()).unwrap();
        assert_eq!((again.added, again.already), (0, 2));
        assert_eq!(again.folder, first.folder);
        assert_eq!(database.bookmarks().unwrap(), before);
    }

    #[test]
    fn only_new_ones_come_and_what_the_user_has_stays() {
        let folder = Folder::new("bring-new");
        let (mut database, _) = Database::open(&folder.file()).unwrap();
        // The user's own names stay, also where the file has another one.
        database
            .add_bookmarks(&[
                mark(1, None, "Work", None),
                mark(2, Some(1), "my name", Some("https://a.example/")),
            ])
            .unwrap();
        let mut file = file();
        file.push(mark(-6, Some(-2), "c", Some("https://c.example/")));
        // Once more in the file itself, and the same address in another folder.
        file.push(mark(-7, Some(-2), "c again", Some("https://c.example/")));
        file.push(mark(-8, Some(-5), "a", Some("https://a.example/")));
        let brought = database.bring_bookmarks("Imported", 5, &file).unwrap();
        assert_eq!((brought.added, brought.already), (3, 2));
        assert_eq!(
            tree(&database),
            "Work[my name] Imported[b Empty[a] Work[c]]"
        );
        let brought = database.bring_bookmarks("Imported", 5, &file).unwrap();
        assert_eq!((brought.added, brought.already), (0, 5));
    }

    #[test]
    fn what_dash_wrote_itself_adds_nothing() {
        let folder = Folder::new("bring-own");
        let (mut database, _) = Database::open(&folder.file()).unwrap();
        database.bring_bookmarks("Imported", 5, &file()).unwrap();
        for _ in 0..3 {
            let own = database.bookmarks().unwrap();
            let brought = database.bring_bookmarks("Imported", 5, &own).unwrap();
            assert_eq!((brought.added, brought.already), (0, 2));
        }
        assert_eq!(database.bookmarks().unwrap().len(), 5);
    }

    #[test]
    fn many_and_deep_ones_do_not_take_long() {
        let folder = Folder::new("bring-many");
        let (mut database, _) = Database::open(&folder.file()).unwrap();
        let mut marks: Vec<_> = (0..25_000)
            .map(|at| mark(-1 - at, (at > 0).then_some(-at), "in", None))
            .collect();
        marks.extend((0..25_000).map(|at| {
            let url = format!("https://a.example/{at}");
            mark(-30_000 - at, None, "link", Some(&url))
        }));
        let start = std::time::Instant::now();
        let brought = database.bring_bookmarks("Imported", 5, &marks).unwrap();
        assert_eq!(brought.added, 25_000);
        let brought = database.bring_bookmarks("Imported", 5, &marks).unwrap();
        assert_eq!((brought.added, brought.already), (0, 25_000));
        assert!(start.elapsed().as_secs() < 10);
    }
}
