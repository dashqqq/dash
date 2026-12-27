//! Remembers which bytes are safely on the disk.
//!
//! The order is what makes it safe: first the bytes are written, then Windows is asked to
//! bring them to the disk, and only when it has done so the note about them is written. After
//! a power cut the note may be a few seconds old, but it never promises bytes that are not
//! there. The note has two places that take turns, each with a checksum. If the power goes
//! while one is being written, the other still holds.

use std::{
    fs::{File, OpenOptions},
    io,
    os::windows::{
        fs::{FileExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

use windows::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ},
    System::{IO::DeviceIoControl, Ioctl::FSCTL_SET_SPARSE},
};

use crate::{Version, plan::Pieces};

/// Where a download is written. Tests have one that loses its power.
pub trait Store: Send + Sync {
    /// Makes room for a file of this size, or of an unknown one.
    fn prepare(&self, size: Option<u64>) -> io::Result<()>;
    fn write(&self, at: u64, bytes: &[u8]) -> io::Result<()>;
    /// Returns when everything written so far would survive a power cut.
    fn settle(&self) -> io::Result<()>;
    /// Remembers this, so that it survives a power cut as well.
    fn note(&self, journal: &Journal) -> io::Result<()>;
}

/// What was there at the last note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Journal {
    pub version: Version,
    pub(crate) pieces: Pieces,
}

const MAGIC: &[u8; 8] = b"dashdl1\n";
/// Room for each of the two places. A few hundred pieces fit, and there are never so many.
const PLACE: usize = 16 << 10;

/// FNV-1a. It finds a note that was only half written, and is no protection from people.
fn sum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |sum, byte| {
        (sum ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3)
    })
}

impl Journal {
    /// Where each piece begins, and the byte after its last.
    pub fn pieces(&self) -> &[(u64, u64)] {
        self.pieces.list()
    }

    fn pack(&self, number: u64) -> io::Result<Vec<u8>> {
        let mark = self.version.mark.as_bytes();
        let mut out = MAGIC.to_vec();
        out.extend(number.to_le_bytes());
        out.extend(self.version.size.to_le_bytes());
        out.extend((mark.len() as u32).to_le_bytes());
        out.extend(mark);
        out.extend((self.pieces.list().len() as u32).to_le_bytes());
        for (from, to) in self.pieces.list() {
            out.extend(from.to_le_bytes());
            out.extend(to.to_le_bytes());
        }
        out.extend(sum(&out).to_le_bytes());
        match out.len() <= PLACE {
            true => Ok(out),
            false => Err(io::Error::other("too much to note")),
        }
    }

    fn unpack(bytes: &[u8]) -> Option<(u64, Self)> {
        fn take<'a>(rest: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
            let (part, after) = rest.split_at_checked(count)?;
            *rest = after;
            Some(part)
        }
        let long = |rest: &mut &[u8]| Some(u64::from_le_bytes(take(rest, 8)?.try_into().ok()?));
        let short = |rest: &mut &[u8]| Some(u32::from_le_bytes(take(rest, 4)?.try_into().ok()?));
        let mut rest = bytes;
        if take(&mut rest, 8)? != MAGIC {
            return None;
        }
        let number = long(&mut rest)?;
        let size = long(&mut rest)?;
        let length = short(&mut rest)? as usize;
        let mark = std::str::from_utf8(take(&mut rest, length)?)
            .ok()?
            .to_owned();
        let count = short(&mut rest)?;
        let mut list = Vec::new();
        for _ in 0..count {
            list.push((long(&mut rest)?, long(&mut rest)?));
        }
        let used = bytes.len() - rest.len();
        if long(&mut rest)? != sum(&bytes[..used]) {
            return None;
        }
        let pieces = Pieces::of(list)?;
        let inside = pieces.list().last().is_none_or(|it| it.1 <= size);
        let version = Version { mark, size };
        inside.then_some((number, Self { version, pieces }))
    }

    /// The newer of the notes that are whole.
    pub(crate) fn newest(places: &[u8]) -> Option<(u64, Self)> {
        places
            .chunks(PLACE)
            .filter_map(Self::unpack)
            .max_by_key(|(number, _)| *number)
    }
}

/// The real one: the unfinished file, and the note beside dash's own data.
pub struct Disk {
    file: File,
    notes: File,
    number: AtomicU64,
}

impl Disk {
    /// Also says what is there from an earlier time.
    pub fn open(file: &Path, notes: &Path) -> io::Result<(Self, Option<Journal>)> {
        // Others may look at an unfinished file, but not change it.
        let share = FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0;
        let open = |path: &Path| {
            let mut options = OpenOptions::new();
            options
                .read(true)
                .write(true)
                .create(true)
                .share_mode(share);
            options.open(path)
        };
        let (file, notes) = (open(file)?, open(notes)?);
        let mut places = vec![0; PLACE * 2];
        let mut there = 0;
        while there < places.len() {
            match notes.seek_read(&mut places[there..], there as u64)? {
                0 => break,
                count => there += count,
            }
        }
        let found = Journal::newest(&places[..there]);
        let number = found.as_ref().map_or(0, |(number, _)| *number);
        // Somebody may have replaced the file.
        let size = file.metadata()?.len();
        let journal = found
            .map(|(_, journal)| journal)
            .filter(|it| it.version.size == size);
        let disk = Self {
            file,
            notes,
            number: AtomicU64::new(number),
        };
        Ok((disk, journal))
    }
}

/// How much of a file is there, by its notes. Changes nothing.
pub fn kept(notes: &Path) -> Option<u64> {
    let (_, journal) = Journal::newest(&std::fs::read(notes).ok()?)?;
    Some(journal.pieces.sum())
}

impl Store for Disk {
    fn prepare(&self, size: Option<u64>) -> io::Result<()> {
        // Otherwise Windows writes zeros up to wherever the last part begins.
        // SAFETY: An open file of this value, and a call without buffers.
        unsafe {
            let handle = HANDLE(self.file.as_raw_handle());
            // It only saves time, and not every disk can do it.
            let _ = DeviceIoControl(handle, FSCTL_SET_SPARSE, None, 0, None, 0, None, None);
        }
        self.file.set_len(size.unwrap_or(0))
    }

    fn write(&self, at: u64, bytes: &[u8]) -> io::Result<()> {
        let mut there = 0;
        while there < bytes.len() {
            there += self.file.seek_write(&bytes[there..], at + there as u64)?;
        }
        Ok(())
    }

    fn settle(&self) -> io::Result<()> {
        self.file.sync_all()
    }

    fn note(&self, journal: &Journal) -> io::Result<()> {
        let number = self.number.fetch_add(1, Ordering::Relaxed) + 1;
        let bytes = journal.pack(number)?;
        let at = (number % 2) * PLACE as u64;
        let mut there = 0;
        while there < bytes.len() {
            there += self.notes.seek_write(&bytes[there..], at + there as u64)?;
        }
        self.notes.sync_all()
    }
}

/// For the fuzzer, see `fuzz/README.md`. Not in any normal build.
#[cfg(fuzzing)]
pub fn fuzz(data: &[u8]) {
    let _ = Journal::newest(data);
    // With the right sum, so that what is behind it is reached too.
    let mut data = data.to_vec();
    data.extend(sum(&data).to_le_bytes());
    if let Some((number, journal)) = Journal::unpack(&data) {
        let again = Journal::unpack(&journal.pack(number).unwrap_or_default());
        assert!(again.is_none_or(|it| it == (number, journal)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn journal(end: u64) -> Journal {
        Journal {
            version: Version {
                mark: "\"abc\"".into(),
                size: 1000,
            },
            pieces: Pieces::of(vec![(0, 10), (20, end)]).unwrap(),
        }
    }

    #[test]
    fn a_half_written_note_does_not_count() {
        let bytes = journal(500).pack(7).unwrap();
        assert_eq!(Journal::unpack(&bytes), Some((7, journal(500))));
        for end in 0..bytes.len() {
            assert_eq!(Journal::unpack(&bytes[..end]), None, "{end}");
            let mut wrong = bytes.clone();
            wrong[end] ^= 4;
            assert_eq!(Journal::unpack(&wrong), None, "{end}");
        }
        // Pieces beyond the end of the file.
        assert_eq!(Journal::unpack(&journal(1001).pack(1).unwrap()), None);
    }

    #[test]
    fn the_newest_whole_note_wins() {
        let folder = std::env::temp_dir().join(format!("dash-speed-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (file, notes) = (folder.join("a"), folder.join("a.note"));
        let (disk, found) = Disk::open(&file, &notes).unwrap();
        assert_eq!(found, None);
        disk.prepare(Some(1000)).unwrap();
        for end in [100, 200, 300] {
            disk.note(&journal(end)).unwrap();
        }
        drop(disk);
        assert_eq!(Disk::open(&file, &notes).unwrap().1, Some(journal(300)));
        // The power went while the last one, in the second place, was written.
        let mut bytes = std::fs::read(&notes).unwrap();
        bytes[PLACE + 40] ^= 1;
        std::fs::write(&notes, &bytes).unwrap();
        let (disk, found) = Disk::open(&file, &notes).unwrap();
        assert_eq!(found, Some(journal(200)));
        drop(disk);
        // Another file has taken its place.
        std::fs::write(&file, b"short").unwrap();
        assert_eq!(Disk::open(&file, &notes).unwrap().1, None);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
