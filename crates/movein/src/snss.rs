//! The list of open tabs that browsers built on Chromium keep. The form is that of the
//! public source of Chromium: a mark, a version, and commands that each change one thing.

use std::collections::BTreeMap;

use anyhow::{Result, ensure};

use crate::{MOST_TABS, OpenTab, clean_title, is_web};

const SET_TAB_WINDOW: u8 = 0;
const SET_TAB_INDEX: u8 = 2;
const UPDATE_NAVIGATION: u8 = 6;
const SELECTED_NAVIGATION: u8 = 7;
const SET_PINNED: u8 = 12;
const TAB_CLOSED: u8 = 16;
const WINDOW_CLOSED: u8 = 17;

#[derive(Default)]
struct Tab {
    window: i32,
    index: i32,
    pinned: bool,
    at: i32,
    pages: BTreeMap<i32, (String, String)>,
}

/// Reads numbers and text in the way that Chromium writes them.
struct Words<'a>(&'a [u8]);

impl<'a> Words<'a> {
    fn number(&mut self) -> Option<i32> {
        let (number, rest) = self.0.split_first_chunk::<4>()?;
        self.0 = rest;
        Some(i32::from_le_bytes(*number))
    }

    /// Everything is filled up to four bytes.
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let taken = self.0.get(..length)?;
        self.0 = self.0.get(length.next_multiple_of(4)..).unwrap_or_default();
        Some(taken)
    }

    fn text(&mut self) -> Option<String> {
        let length = usize::try_from(self.number()?).ok()?;
        String::from_utf8(self.take(length)?.to_vec()).ok()
    }

    fn wide_text(&mut self) -> Option<String> {
        let length = usize::try_from(self.number()?).ok()?.checked_mul(2)?;
        let units = self.take(length)?.as_chunks::<2>().0.iter();
        let units: Vec<u16> = units.map(|it| u16::from_le_bytes(*it)).collect();
        Some(String::from_utf16_lossy(&units))
    }
}

pub fn read(file: &[u8]) -> Result<Vec<OpenTab>> {
    ensure!(
        file.len() >= 8 && file.starts_with(b"SNSS"),
        "not a list of tabs"
    );
    let version = i32::from_le_bytes([file[4], file[5], file[6], file[7]]);
    // 2 and 4 are encrypted.
    ensure!(version == 1 || version == 3, "version {version}");
    let mut tabs: BTreeMap<i32, Tab> = BTreeMap::new();
    let mut rest = &file[8..];
    // The browser may be adding to it: a command that is not whole ends the list.
    while let Some((size, after)) = rest.split_first_chunk::<2>() {
        let size = u16::from_le_bytes(*size) as usize;
        let Some(command) = after.get(..size) else {
            break;
        };
        rest = &after[size..];
        if let Some((&kind, content)) = command.split_first() {
            // One that makes no sense changes nothing.
            let _ = run(kind, content, &mut tabs);
        }
    }
    let mut tabs: Vec<Tab> = tabs.into_values().collect();
    tabs.sort_by_key(|tab| (tab.window, tab.index));
    let tabs = tabs.into_iter().filter_map(|tab| {
        let last = tab.pages.last_key_value().map(|(_, page)| page);
        let (url, title) = tab.pages.get(&tab.at).or(last)?;
        is_web(url).then(|| OpenTab {
            url: url.clone(),
            title: clean_title(title),
            pinned: tab.pinned,
        })
    });
    Ok(tabs.take(MOST_TABS).collect())
}

fn run(kind: u8, content: &[u8], tabs: &mut BTreeMap<i32, Tab>) -> Option<()> {
    let mut words = Words(content);
    match kind {
        SET_TAB_WINDOW => {
            let window = words.number()?;
            tabs.entry(words.number()?).or_default().window = window;
        }
        SET_TAB_INDEX => {
            let tab = words.number()?;
            tabs.entry(tab).or_default().index = words.number()?;
        }
        UPDATE_NAVIGATION => {
            // It begins with its own length.
            words.number()?;
            let (tab, index) = (words.number()?, words.number()?);
            let page = (words.text()?, words.wide_text().unwrap_or_default());
            tabs.entry(tab).or_default().pages.insert(index, page);
        }
        SELECTED_NAVIGATION => {
            let tab = words.number()?;
            tabs.entry(tab).or_default().at = words.number()?;
        }
        SET_PINNED => {
            let tab = words.number()?;
            tabs.entry(tab).or_default().pinned = *words.0.first()? != 0;
        }
        TAB_CLOSED => {
            tabs.remove(&words.number()?);
        }
        WINDOW_CLOSED => {
            let window = words.number()?;
            tabs.retain(|_, tab| tab.window != window);
        }
        _ => {}
    }
    Some(())
}

/// Writes such a file, for tests.
#[cfg(test)]
pub fn write(commands: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut out = b"SNSS".to_vec();
    out.extend(3_i32.to_le_bytes());
    for (kind, content) in commands {
        out.extend((content.len() as u16 + 1).to_le_bytes());
        out.push(*kind);
        out.extend(content);
    }
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn numbers(list: &[i32]) -> Vec<u8> {
        list.iter().flat_map(|it| it.to_le_bytes()).collect()
    }

    pub fn page(tab: i32, index: i32, url: &str, title: &str) -> (u8, Vec<u8>) {
        let mut content = numbers(&[tab, index, url.len() as i32]);
        content.extend(url.bytes());
        content.resize(content.len().next_multiple_of(4), 0);
        let title: Vec<u16> = title.encode_utf16().collect();
        content.extend((title.len() as i32).to_le_bytes());
        content.extend(title.iter().flat_map(|it| it.to_le_bytes()));
        content.resize(content.len().next_multiple_of(4), 0);
        let mut whole = numbers(&[content.len() as i32]);
        whole.extend(content);
        (UPDATE_NAVIGATION, whole)
    }

    #[test]
    fn the_tabs_that_are_open_now_come_in_order() {
        let mut pinned = numbers(&[11]);
        pinned.push(1);
        let file = write(&[
            (SET_TAB_WINDOW, numbers(&[1, 10])),
            (SET_TAB_INDEX, numbers(&[10, 1])),
            page(10, 0, "https://a.example/", "A"),
            page(10, 1, "https://a.example/now", "Grüße\n"),
            page(10, 2, "https://a.example/later", "Later"),
            (SELECTED_NAVIGATION, numbers(&[10, 1])),
            (SET_TAB_WINDOW, numbers(&[1, 11])),
            (SET_TAB_INDEX, numbers(&[11, 0])),
            page(11, 4, "http://b.example/", "B"),
            (SET_PINNED, pinned),
            page(12, 0, "https://closed.example/", ""),
            (TAB_CLOSED, numbers(&[12, 0, 0])),
            page(13, 0, "chrome://settings/", "Settings"),
            (SET_TAB_WINDOW, numbers(&[2, 14])),
            page(14, 0, "https://closed.example/2", ""),
            (WINDOW_CLOSED, numbers(&[2, 0, 0])),
        ]);
        let tabs = read(&file).unwrap();
        let seen: Vec<_> = tabs
            .iter()
            .map(|it| (it.url.as_str(), it.title.as_str(), it.pinned))
            .collect();
        assert_eq!(
            seen,
            [
                ("http://b.example/", "B", true),
                ("https://a.example/now", "Grüße", false),
            ]
        );
        // Wherever it ends, reading does.
        for end in 8..file.len() {
            read(&file[..end]).unwrap();
        }
    }

    #[test]
    fn other_files_are_refused() {
        assert!(read(b"").is_err());
        assert!(read(b"SNSS\x02\0\0\0").is_err());
        assert!(read(b"SNSS\x04\0\0\0abc").is_err());
        // Lengths that lie.
        let lies = [
            (UPDATE_NAVIGATION, numbers(&[9, 1, 0, i32::MAX, 0])),
            (UPDATE_NAVIGATION, numbers(&[9, 1, 0, -5])),
        ];
        assert!(read(&write(&lies)).unwrap().is_empty());
    }
}
