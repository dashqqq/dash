//! Finds other browsers on this PC and reads what the user wants to bring to dash.
//!
//! It never writes to another browser. Databases are read from a copy in a folder of its own,
//! which is deleted afterwards. It does not look at passwords or cookies.

mod chromium;
mod firefox;
mod lz4;
mod snss;

use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

/// Larger files of settings, bookmarks or tabs are not what they seem.
const LARGEST_TEXT: u64 = 256 << 20;
const LARGEST_DATABASE: u64 = 4 << 30;
/// The newest pages. The address bar is measured with this many.
pub const MOST_PAGES: usize = 50_000;
pub const MOST_TABS: usize = 500;
const MOST_BOOKMARKS: usize = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Browser {
    Chrome,
    Edge,
    Brave,
    Opera,
    Vivaldi,
    Firefox,
}

impl Browser {
    pub fn name(self) -> &'static str {
        match self {
            Self::Chrome => "Chrome",
            Self::Edge => "Edge",
            Self::Brave => "Brave",
            Self::Opera => "Opera",
            Self::Vivaldi => "Vivaldi",
            Self::Firefox => "Firefox",
        }
    }
}

/// Where programs keep their files. Tests give folders of their own.
#[derive(Clone, Debug)]
pub struct Places {
    pub local: PathBuf,
    pub roaming: PathBuf,
}

impl Places {
    pub fn of_this_user() -> Option<Self> {
        let folder = |name| std::env::var_os(name).map(PathBuf::from);
        Some(Self {
            local: folder("LOCALAPPDATA")?,
            roaming: folder("APPDATA")?,
        })
    }
}

/// One profile of one browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub browser: Browser,
    /// As its user called it.
    pub profile: String,
    folder: PathBuf,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bookmark {
    pub title: String,
    /// `None` for a folder.
    pub url: Option<String>,
    /// In seconds since 1970. 0 if not known.
    pub added: i64,
    /// The place of its folder in the list, which is before its own.
    pub folder: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Visited {
    pub url: String,
    pub title: String,
    /// In seconds since 1970, the newest first.
    pub times: Vec<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenTab {
    pub url: String,
    pub title: String,
    pub pinned: bool,
}

/// Something could not be read, and why, for the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The other browser does not let anyone else read it now.
    InUse,
    /// It is not in a form that dash knows.
    Unknown,
}

pub type Part<T> = Result<T, Trouble>;

/// What there is to bring. An empty part was not there.
#[derive(Debug)]
pub struct Found {
    pub bookmarks: Part<Vec<Bookmark>>,
    pub history: Part<Vec<Visited>>,
    /// Older pages that were left out.
    pub older: usize,
    /// The address of a search, with `%s` for the words.
    pub engine: Part<Option<String>>,
    pub tabs: Part<Vec<OpenTab>>,
}

/// All profiles that have something in them.
pub fn detect(places: &Places) -> Vec<Source> {
    let mut found = chromium::detect(places);
    found.extend(firefox::detect(&places.roaming));
    found
}

/// Reads a profile. `scratch` is a folder of dash's own, for the copies.
pub fn read(source: &Source, scratch: &Path) -> Result<Found> {
    let copy = Copies::new(scratch)?;
    Ok(match source.browser {
        Browser::Firefox => firefox::read(&source.folder, &copy),
        browser => chromium::read(browser, &source.folder, &copy),
    })
}

/// Deletes copies that were left behind when dash or the PC was stopped by force.
pub fn clean(scratch: &Path) {
    let Ok(entries) = fs::read_dir(scratch) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(COPY) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

const COPY: &str = "moving-";

/// A folder for copies, which goes away with it.
struct Copies(PathBuf);

impl Copies {
    fn new(scratch: &Path) -> Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder = scratch.join(format!("{COPY}{}-{number}", std::process::id()));
        fs::create_dir_all(&folder)?;
        Ok(Self(folder))
    }

    /// Opens a copy of a database. What its browser has not merged into it yet lies next to
    /// it, and belongs to it.
    fn database(&self, original: &Path) -> Result<Connection> {
        let name = original.file_name().context("no name")?;
        let copy = self.0.join(name);
        // The other browser may be writing. A copy from the middle of that is noticed.
        let mut last = None;
        for _ in 0..3 {
            match self.copy_and_check(original, &copy) {
                Ok(connection) => return Ok(connection),
                Err(error) => last = Some(error),
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        Err(last.context("not tried")?)
    }

    fn copy_and_check(&self, original: &Path, copy: &Path) -> Result<Connection> {
        ensure!(
            fs::metadata(original)?.len() <= LARGEST_DATABASE,
            "too large"
        );
        for ending in ["", "-wal", "-journal"] {
            let with = |path: &Path| {
                let mut path = path.as_os_str().to_owned();
                path.push(ending);
                PathBuf::from(path)
            };
            let (from, to) = (with(original), with(copy));
            let _ = fs::remove_file(&to);
            match fs::copy(&from, &to) {
                Ok(_) => {}
                Err(error)
                    if error.kind() == std::io::ErrorKind::NotFound && !ending.is_empty() => {}
                Err(error) => return Err(error.into()),
            }
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let connection = Connection::open_with_flags(copy, flags)?;
        // The file is from another program: nothing in its definition may run.
        connection.pragma_update(None, "trusted_schema", false)?;
        let state: String = connection.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        ensure!(state == "ok", "the copy is not whole");
        Ok(connection)
    }
}

impl Drop for Copies {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Reads a whole file into memory. `None` if there is none.
fn bytes(path: &Path) -> Result<Option<Vec<u8>>> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(LARGEST_TEXT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LARGEST_TEXT {
        bail!("too large");
    }
    Ok(Some(bytes))
}

fn json(path: &Path) -> Result<Option<Value>> {
    let Some(bytes) = bytes(path)? else {
        return Ok(None);
    };
    Ok(Some(serde_json::from_slice(&bytes)?))
}

/// Another program holds the file.
fn trouble(error: &anyhow::Error) -> Trouble {
    const SHARING: i32 = 32;
    const LOCKED: i32 = 33;
    let code = error
        .downcast_ref::<std::io::Error>()
        .and_then(std::io::Error::raw_os_error);
    match code {
        Some(SHARING | LOCKED) => Trouble::InUse,
        _ => Trouble::Unknown,
    }
}

fn part<T>(read: Result<T>) -> Part<T> {
    read.map_err(|error| trouble(&error))
}

fn is_web(url: &str) -> bool {
    const LONGEST: usize = 32 * 1024;
    let start = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    (start.starts_with("https://") || start.starts_with("http://")) && url.len() <= LONGEST
}

/// One line without control characters.
fn clean_title(title: &str) -> String {
    const LONGEST: usize = 1000;
    let plain = title
        .chars()
        .map(|it| if it.is_control() { ' ' } else { it })
        .take(LONGEST);
    let plain: String = plain.collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Reads pages with the times of their visits. The rows are the address, the title and one
/// time, those of a page next to each other and the page that was used last first.
fn visited(
    connection: &Connection,
    query: &str,
    seconds: impl Fn(i64) -> i64,
) -> Result<(Vec<Visited>, usize)> {
    let mut pages: Vec<Visited> = Vec::new();
    let mut older = 0;
    let mut at = String::new();
    let mut query = connection.prepare(query)?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        // Text that is not text is left out, and the rest is still good.
        let (Ok(url), Ok(time)) = (row.get::<_, String>(0), row.get::<_, i64>(2)) else {
            continue;
        };
        if !is_web(&url) {
            continue;
        }
        let time = seconds(time);
        let new = url != at;
        if new {
            at.clone_from(&url);
        }
        if pages.len() >= MOST_PAGES && new {
            older += 1;
            continue;
        }
        match pages.last_mut().filter(|page| page.url == url) {
            Some(page) => page.times.push(time),
            None if older == 0 => {
                let title: Option<String> = row.get(1).ok();
                pages.push(Visited {
                    url,
                    title: clean_title(&title.unwrap_or_default()),
                    times: vec![time],
                });
            }
            None => {}
        }
    }
    Ok((pages, older))
}

/// For the fuzzer, see `fuzz/README.md`. Not in any normal build.
#[cfg(fuzzing)]
pub fn fuzz(data: &[u8]) {
    let _ = snss::read(data);
    let _ = lz4::unpack(data);
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = chromium::search_address(text);
    }
}
