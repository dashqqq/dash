//! Downloads of private windows that dash could not end itself, after a crash or a power cut.
//!
//! While such a download runs, dash keeps a small note about it. The note says in which folder
//! to look, and how to know the file again. It never says the name of the file, the site or
//! the time, and it goes when the download ends. What is left at the next start is deleted,
//! but only if one of these proves that it is dash's own:
//!
//! - It has the number in its name that dash made up for this one download.
//! - It is the very file that the engine was writing. See [`crate::parts`].

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::{
    UNFINISHED,
    parts::{self, Seen},
};

const KIND: &str = "private";
const FIRST_LINE: &str = "dash 1";

/// What to know a file by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Known {
    /// By the number in its name, which is also that of the note.
    Name,
    /// By what dash saw of it while the engine had it open.
    Seen(Seen),
}

/// A note about one file.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Note {
    folder: PathBuf,
    known: Known,
}

impl Note {
    fn write(&self) -> String {
        let folder = self.folder.to_string_lossy();
        match self.known {
            Known::Name => format!("{FIRST_LINE}\n{folder}\n"),
            Known::Seen(it) => format!(
                "{FIRST_LINE}\n{folder}\n{} {} {} {} {}\n",
                it.volume, it.file, it.changed, it.at, it.total
            ),
        }
    }

    fn read(text: &str) -> Option<Self> {
        // Without the last line break it was only half written.
        let mut lines = text.strip_suffix('\n')?.split('\n');
        if lines.next()? != FIRST_LINE {
            return None;
        }
        let folder = PathBuf::from(lines.next()?);
        let known = match lines.next() {
            None => Known::Name,
            Some(line) => {
                let mut numbers = line.split(' ');
                let seen = Seen {
                    volume: numbers.next()?.parse().ok()?,
                    file: numbers.next()?.parse().ok()?,
                    changed: numbers.next()?.parse().ok()?,
                    at: numbers.next()?.parse().ok()?,
                    total: numbers.next()?.parse().ok()?,
                };
                if numbers.next().is_some() {
                    return None;
                }
                Known::Seen(seen)
            }
        };
        (folder.is_absolute() && lines.next().is_none()).then_some(Self { folder, known })
    }
}

fn place(notes: &Path, number: &str) -> PathBuf {
    notes.join(format!("{number}.{KIND}"))
}

/// Only what dash makes up itself: digits, letters up to f, and a dash.
fn is_number(number: &str) -> bool {
    let fits = |it: u8| it.is_ascii_hexdigit() || it == b'-';
    number.len() >= 8 && number.contains('-') && number.bytes().all(fits)
}

/// Remembers a file in `folder`, or in one of the folders in there that dash makes. `number`
/// must be new for each file. Not on the UI thread.
pub fn note_private(notes: &Path, number: &str, folder: &Path, known: Known) -> io::Result<()> {
    debug_assert!(is_number(number));
    let note = Note {
        folder: folder.to_owned(),
        known,
    };
    fs::create_dir_all(notes)?;
    // The old one stays until the new one is on the disk.
    let new = notes.join(format!("{number}.{KIND}-new"));
    let mut file = fs::File::create(&new)?;
    io::Write::write_all(&mut file, note.write().as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(new, place(notes, number))
}

/// Its download is over, and there is nothing left to delete.
pub fn forget_private(notes: &Path, number: &str) {
    let gone = fs::remove_file(place(notes, number));
    if let Err(error) = gone
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(kind = ?error.kind(), "a note about a private file stays");
    }
}

pub fn has_private_note(notes: &Path, number: &str) -> bool {
    place(notes, number).exists()
}

/// All notes that are there. Call at the start, before any private window opens.
pub fn private_notes(notes: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for file in fs::read_dir(notes).into_iter().flatten().flatten() {
        let path = file.path();
        let number = path.file_stem().and_then(|it| it.to_str());
        let Some(number) = number.filter(|it| is_number(it)) else {
            continue;
        };
        match path.extension().and_then(|it| it.to_str()) {
            Some(KIND) => found.push(number.to_owned()),
            // The power went while it was being written. The one before it is still there.
            Some(kind) if kind.strip_suffix("-new") == Some(KIND) => _ = fs::remove_file(path),
            _ => {}
        }
    }
    found
}

/// Deletes what these downloads left, and the notes. `inner` are the folders that dash makes
/// in the one for downloads. Returns how many could not be settled: they get another try at
/// the next start. Not on the UI thread.
pub fn drop_private(notes: &Path, numbers: &[String], inner: &[&str]) -> usize {
    numbers
        .iter()
        .filter(|number| !settle(notes, number, inner))
        .count()
}

/// Returns whether nothing is left to do.
fn settle(notes: &Path, number: &str, inner: &[&str]) -> bool {
    let Ok(text) = fs::read_to_string(place(notes, number)) else {
        return true;
    };
    let Some(note) = Note::read(&text) else {
        // Without knowing the file, dash must not delete any.
        forget_private(notes, number);
        return true;
    };
    if !note.folder.is_dir() {
        // On a drive that is not there now.
        return false;
    }
    let folders = inner.iter().map(|name| note.folder.join(name));
    let mut settled = true;
    for folder in std::iter::once(note.folder.clone()).chain(folders) {
        for file in fs::read_dir(folder).into_iter().flatten().flatten() {
            settled &= match note.known {
                Known::Name => drop_named(&file.path(), number),
                Known::Seen(seen) => parts::drop_part(&file.path(), seen),
            };
        }
    }
    if settled {
        if note.known == Known::Name {
            let _ = fs::remove_file(notes.join(format!("{number}.notes")));
        }
        forget_private(notes, number);
    }
    settled
}

/// Returns whether it is gone, or was never meant.
fn drop_named(path: &Path, number: &str) -> bool {
    let end = format!(".{number}{UNFINISHED}");
    let name = path.file_name().and_then(|it| it.to_str());
    if !name.is_some_and(|name| name.ends_with(&end)) {
        return true;
    }
    // A film is a folder with its pieces.
    let gone = match path.is_dir() {
        true => fs::remove_dir_all(path),
        false => fs::remove_file(path),
    };
    gone.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Folder;

    const NUMBER: &str = "64a1b2c3d4e5f-1";

    fn seen_of(path: &Path, total: i64) -> Seen {
        let open = fs::File::options().read(true).open(path).unwrap();
        let seen = parts::look(path.to_str().unwrap(), total, std::process::id(), None);
        drop(open);
        seen.unwrap()
    }

    fn names(folder: &Path) -> Vec<String> {
        let files = fs::read_dir(folder).unwrap().flatten();
        let mut names: Vec<_> = files
            .map(|it| it.file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn only_the_file_with_the_number_goes() {
        let folder = Folder::new("private-name");
        let (notes, files) = (folder.0.join("notes"), folder.0.join("files"));
        fs::create_dir_all(files.join("Videos")).unwrap();
        let part = format!("a.zip.{NUMBER}{UNFINISHED}");
        for name in [
            &part,
            "a.zip",
            "a.zip.unfinished",
            "a.zip.64a1b2c3d4e5f-2.unfinished",
        ] {
            fs::write(files.join(name), "it").unwrap();
        }
        let film = files
            .join("Videos")
            .join(format!("b.mp4.{NUMBER}{UNFINISHED}"));
        fs::create_dir_all(&film).unwrap();
        fs::write(film.join("video"), "it").unwrap();
        note_private(&notes, NUMBER, &files, Known::Name).unwrap();
        fs::write(notes.join(format!("{NUMBER}.notes")), "pieces").unwrap();
        // Nothing of the name of the file is in it.
        let note = fs::read_to_string(place(&notes, NUMBER)).unwrap();
        assert!(!note.contains("a.zip"), "{note}");
        let found = private_notes(&notes);
        assert_eq!(found, [NUMBER]);
        assert_eq!(drop_private(&notes, &found, &["Videos"]), 0);
        assert_eq!(
            names(&files),
            [
                "Videos",
                "a.zip",
                "a.zip.64a1b2c3d4e5f-2.unfinished",
                "a.zip.unfinished"
            ]
        );
        assert!(names(&files.join("Videos")).is_empty());
        assert!(names(&notes).is_empty());
    }

    #[test]
    fn only_the_file_that_the_engine_wrote_goes() {
        let folder = Folder::new("private-seen");
        let (notes, files) = (folder.0.join("notes"), folder.0.join("files"));
        fs::create_dir_all(&files).unwrap();
        for name in ["part.zip", "mine.zip"] {
            fs::write(files.join(name), "half").unwrap();
        }
        let seen = seen_of(&files.join("part.zip"), 100);
        note_private(&notes, NUMBER, &files, Known::Seen(seen)).unwrap();
        assert_eq!(drop_private(&notes, &[NUMBER.into()], &[]), 0);
        assert_eq!(names(&files), ["mine.zip"]);
        assert!(names(&notes).is_empty());
    }

    #[test]
    fn a_file_that_is_complete_or_changed_stays() {
        let folder = Folder::new("private-stays");
        let (notes, files) = (folder.0.join("notes"), folder.0.join("files"));
        fs::create_dir_all(&files).unwrap();
        let path = files.join("whole.zip");
        fs::write(&path, "whole").unwrap();
        // As large as the server said.
        let whole = seen_of(&path, 5);
        // Someone has written into it long after dash last looked.
        let mut changed = seen_of(&path, 100);
        changed.changed -= 1_000_000_000;
        changed.at -= 1_000_000_000;
        // Another file with the same name.
        let mut other = seen_of(&path, 100);
        other.file += 1;
        for seen in [whole, changed, other] {
            note_private(&notes, NUMBER, &files, Known::Seen(seen)).unwrap();
            assert_eq!(drop_private(&notes, &[NUMBER.into()], &[]), 0);
            assert_eq!(names(&files), ["whole.zip"]);
        }
        // The size was never known, but it has the mark of a complete download.
        fs::write(files.join("whole.zip:Zone.Identifier"), "[ZoneTransfer]").unwrap();
        let marked = seen_of(&path, i64::MAX);
        note_private(&notes, NUMBER, &files, Known::Seen(marked)).unwrap();
        drop_private(&notes, &[NUMBER.into()], &[]);
        assert_eq!(names(&files), ["whole.zip"]);
    }

    #[test]
    fn a_note_waits_for_its_drive_and_a_broken_one_goes() {
        let folder = Folder::new("private-notes");
        let gone = folder.0.join("gone");
        note_private(&folder.0, NUMBER, &gone, Known::Name).unwrap();
        assert_eq!(drop_private(&folder.0, &[NUMBER.into()], &[]), 1);
        assert_eq!(private_notes(&folder.0), [NUMBER]);
        for broken in [
            "",
            "dash 1\nC:\\a",
            "dash 2\nC:\\a\n",
            "dash 1\nrelative\n",
            "dash 1\nC:\\a\n1 2 3\n",
            "dash 1\nC:\\a\n1 2 3 4 5 6\n",
        ] {
            fs::write(place(&folder.0, NUMBER), broken).unwrap();
            assert_eq!(drop_private(&folder.0, &[NUMBER.into()], &[]), 0);
            assert!(private_notes(&folder.0).is_empty(), "{broken:?}");
        }
    }

    #[test]
    fn notes_come_back_as_they_were() {
        let seen = Seen {
            volume: u64::MAX,
            file: u128::MAX - 1,
            changed: -1,
            at: 2,
            total: i64::MAX,
        };
        for known in [Known::Name, Known::Seen(seen)] {
            let folder = PathBuf::from("C:\\a folder\\\u{fc}");
            let note = Note { folder, known };
            assert_eq!(Note::read(&note.write()), Some(note));
        }
    }
}
