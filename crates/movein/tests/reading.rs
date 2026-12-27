//! Reads profiles that were made up for this.

mod made_up;

use std::{
    fs,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::SystemTime,
};

use made_up::THEN;
use movein::{Browser, Places, Trouble, detect, read};

/// A folder that is removed afterwards.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("dash-movein-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn places(&self) -> Places {
        Places {
            local: self.0.join("Local"),
            roaming: self.0.join("Roaming"),
        }
    }

    fn scratch(&self) -> PathBuf {
        self.0.join("scratch")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Every file with its size and the time it was written.
fn files(folder: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap().flatten() {
        let about = entry.metadata().unwrap();
        if about.is_dir() {
            found.extend(files(&entry.path()));
        } else {
            found.push((entry.path(), about.len(), about.modified().unwrap()));
        }
    }
    found.sort();
    found
}

#[test]
fn a_browser_that_is_open_is_read_and_not_touched() {
    let folder = Folder::new("chromium");
    let user_data = folder.0.join("Local/Google/Chrome/User Data");
    // Stays open: what it wrote is still in its log.
    let _open = made_up::chromium(&user_data, 120);
    let before = files(&user_data);
    let sources = detect(&folder.places());
    let names: Vec<_> = sources
        .iter()
        .map(|it| (it.browser, &*it.profile))
        .collect();
    assert_eq!(
        names,
        [(Browser::Chrome, "Home"), (Browser::Chrome, "Work")]
    );

    let found = read(&sources[0], &folder.scratch()).unwrap();
    let marks = found.bookmarks.unwrap();
    let marks: Vec<_> = marks
        .iter()
        .map(|it| (&*it.title, it.url.as_deref(), it.folder))
        .collect();
    assert_eq!(
        marks,
        [
            ("Bookmarks bar", None, None),
            ("First", Some("https://first.example/"), Some(0)),
            ("Recipes", None, Some(0)),
            (
                "Soup & bread",
                Some("https://soup.example/?a=1&b=2"),
                Some(2)
            ),
            ("Other bookmarks", None, None),
            ("Third", Some("http://third.example/"), Some(4)),
        ]
    );
    let pages = found.history.unwrap();
    assert_eq!((pages.len(), found.older), (120, 0));
    assert_eq!(pages[0].url, "https://old20.example/page/120");
    assert_eq!(pages[0].times, [THEN + 7200, THEN + 7170]);
    assert_eq!(
        found.engine.unwrap().as_deref(),
        Some("https://www.startpage.com/sp/search?query=%s&pg=0")
    );
    let tabs = found.tabs.unwrap();
    let tabs: Vec<_> = tabs.iter().map(|it| &*it.title).collect();
    assert_eq!(tabs, ["One", "Two"]);

    assert_eq!(files(&user_data), before);
    assert!(fs::read_dir(folder.scratch()).unwrap().next().is_none());

    // A profile without history is one without history.
    let work = read(&sources[1], &folder.scratch()).unwrap();
    assert!(work.history.unwrap().is_empty() && work.tabs.unwrap().is_empty());
}

#[test]
fn firefox_is_read() {
    let folder = Folder::new("firefox");
    let roaming = folder.0.join("Roaming");
    let _open = made_up::firefox(&roaming);
    let before = files(&roaming);
    let sources = detect(&folder.places());
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].profile, "default-release");
    let found = read(&sources[0], &folder.scratch()).unwrap();
    let marks = found.bookmarks.unwrap();
    let marks: Vec<_> = marks
        .iter()
        .map(|it| (&*it.title, it.url.as_deref(), it.folder))
        .collect();
    assert_eq!(
        marks,
        [
            ("Bookmarks toolbar", None, None),
            ("Folder", None, Some(0)),
            ("Saved", Some("https://saved.example/"), Some(1)),
        ]
    );
    let pages = found.history.unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].times, [THEN, THEN - 60]);
    assert_eq!(
        found.engine.unwrap().as_deref(),
        Some("https://duckduckgo.com/?q=%s")
    );
    let tabs = found.tabs.unwrap();
    assert_eq!(tabs.len(), 1);
    assert!(tabs[0].pinned && tabs[0].url == "https://fox.example/now");
    assert_eq!(files(&roaming), before);
}

#[test]
fn a_locked_or_broken_file_costs_only_its_own_part() {
    let folder = Folder::new("locked");
    let user_data = folder.0.join("Local/Microsoft/Edge/User Data");
    drop(made_up::chromium(&user_data, 5));
    let profile = user_data.join("Default");
    let source = &detect(&folder.places())[0];
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(profile.join("History"))
        .unwrap();
    fs::write(profile.join("Preferences"), "{ not json").unwrap();
    let found = read(source, &folder.scratch()).unwrap();
    assert_eq!(found.history.unwrap_err(), Trouble::InUse);
    assert_eq!(found.engine.unwrap_err(), Trouble::Unknown);
    assert_eq!(found.bookmarks.unwrap().len(), 6);
    drop(lock);
    fs::write(profile.join("History"), vec![7; 9000]).unwrap();
    let found = read(source, &folder.scratch()).unwrap();
    assert_eq!(found.history.unwrap_err(), Trouble::Unknown);
    assert!(fs::read_dir(folder.scratch()).unwrap().next().is_none());
}

#[test]
fn nothing_is_found_where_nothing_is() {
    let folder = Folder::new("nothing");
    assert!(detect(&folder.places()).is_empty());
}
