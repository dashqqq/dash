//! One tab's back/forward list, kept by dash.
//!
//! The engine forgets its list when a page is unloaded, and offers no way to put
//! it back. So dash remembers every address. The engine's own list is a window
//! into that: older entries lie before it and newer ones after it. Inside the
//! window the engine moves by itself, which keeps the page's state. Past its
//! edge, dash opens the remembered address.

/// The engine keeps this many too.
const LIMIT: usize = 50;

/// Longer addresses hold data rather than a place, and would be saved each time.
const LONGEST: usize = 8 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub url: String,
    /// Scroll position in page pixels.
    pub scroll: (i32, i32),
}

impl From<&str> for Entry {
    fn from(url: &str) -> Self {
        Self {
            url: url.to_owned(),
            scroll: (0, 0),
        }
    }
}

/// An entry the engine has. Its number stays the same while the page exists.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Live {
    /// `None` until the engine has reported it.
    key: Option<i64>,
    entry: Entry,
}

/// How to go back or forward.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Engine,
    Open(String),
}

/// Empty for a blank tab.
#[derive(Clone, Debug, Default)]
pub(crate) struct History {
    before: Vec<Entry>,
    live: Vec<Live>,
    at: usize,
    after: Vec<Entry>,
    /// Set while a remembered address is opening: what to return to if that fails.
    leaving: Option<Box<History>>,
    /// The engine was told to cut its list down to one entry. Until it has, its
    /// reports still describe the old list.
    cutting: bool,
    /// The next page should be scrolled to where it was.
    restoring: bool,
}

impl History {
    pub fn new(entries: Vec<Entry>, at: usize) -> Self {
        let mut history = Self::default();
        history.settle(entries, at);
        history
    }

    /// Everything, and the position of the current entry.
    pub fn all(&self) -> (Vec<Entry>, usize) {
        let live = self.live.iter().map(|live| &live.entry);
        let all = self.before.iter().chain(live).chain(&self.after);
        (all.cloned().collect(), self.before.len() + self.at)
    }

    /// Makes entry `at` the only one the engine is expected to have.
    fn settle(&mut self, mut entries: Vec<Entry>, at: usize) {
        *self = Self::default();
        if entries.is_empty() {
            return;
        }
        let at = at.min(entries.len() - 1);
        self.after = entries.split_off(at + 1);
        self.live = entries
            .pop()
            .map(|entry| Live { key: None, entry })
            .into_iter()
            .collect();
        self.before = entries;
    }

    /// The page is gone. Its entries stay.
    pub fn unload(&mut self) {
        let (entries, at) = self.all();
        self.settle(entries, at);
        self.restoring = true;
    }

    /// Drops the other entries that `gone` picks. The engine has dropped all of
    /// its own, so from here on dash opens the remaining ones itself.
    pub fn forget(&mut self, gone: impl Fn(&str) -> bool) {
        let (entries, at) = self.all();
        let kept = |(index, entry): &(usize, Entry)| *index == at || !gone(&entry.url);
        let entries: Vec<_> = entries.into_iter().enumerate().filter(kept).collect();
        let at = entries.iter().position(|(index, _)| *index == at);
        let entries = entries.into_iter().map(|(_, entry)| entry).collect();
        self.settle(entries, at.unwrap_or(0));
    }

    /// Opens a new address after the current one.
    pub fn push(&mut self, url: String) {
        let (mut entries, at) = self.all();
        entries.truncate(at + 1);
        entries.push(Entry::from(&*url));
        let last = entries.len() - 1;
        self.settle(entries, last);
        self.trim();
    }

    pub fn can_step(&self, forward: bool) -> bool {
        self.leaving.is_none()
            && if forward {
                self.at + 1 < self.live.len() || !self.after.is_empty()
            } else {
                self.at > 0 || !self.before.is_empty()
            }
    }

    pub fn step(&mut self, forward: bool) -> Option<Step> {
        if !self.can_step(forward) {
            return None;
        }
        let inside = if forward {
            self.at + 1 < self.live.len()
        } else {
            self.at > 0
        };
        if inside {
            return Some(Step::Engine);
        }
        let previous = Box::new(self.clone());
        let (entries, at) = self.all();
        self.settle(entries, if forward { at + 1 } else { at - 1 });
        self.leaving = Some(previous);
        self.restoring = true;
        self.live
            .first()
            .map(|live| Step::Open(live.entry.url.clone()))
    }

    /// New content is on screen. Returns true if the engine's list must be cut
    /// down to it, because dash opened a remembered address.
    pub fn arrived(&mut self) -> bool {
        self.cutting |= self.leaving.is_some();
        self.leaving.take().is_some()
    }

    /// Loading ended. If nothing arrived, for example because the address was a
    /// download, the old page is still there.
    pub fn finished(&mut self) {
        if let Some(previous) = self.leaving.take() {
            *self = *previous;
        }
        self.restoring = false;
    }

    /// The engine's own list, as entry numbers and addresses.
    pub fn report(&mut self, entries: Vec<(i64, String)>, at: usize) {
        if self.leaving.is_some() || at >= entries.len() {
            return;
        }
        if self.cutting && entries.len() > 1 {
            return;
        }
        self.cutting = false;
        // A new view starts with an empty entry before it opens anything.
        let unused = |url: &str| url.is_empty() || url == "about:blank";
        if let ([(_, url)], [only]) = (entries.as_slice(), self.live.as_slice())
            && unused(url)
            && !unused(&only.entry.url)
        {
            return;
        }
        let mut at = at;
        let mut live = Vec::new();
        for (index, (key, url)) in entries.into_iter().enumerate() {
            if url.len() > LONGEST && index != at {
                // `at` counts the entries that are kept.
                if index < at {
                    at -= 1;
                }
                continue;
            }
            let known = self.live.iter().find(|known| match known.key {
                Some(known) => known == key,
                None => index == 0,
            });
            let scroll = known.map_or((0, 0), |known| known.entry.scroll);
            live.push(Live {
                key: Some(key),
                entry: Entry { url, scroll },
            });
        }
        // Following a link drops everything that was ahead.
        if live.len() > 1 {
            self.after.clear();
        }
        self.at = at.min(live.len() - 1);
        self.live = live;
        self.trim();
    }

    fn trim(&mut self) {
        let total = self.before.len() + self.live.len() + self.after.len();
        let extra = total.saturating_sub(LIMIT);
        self.before.drain(..extra.min(self.before.len()));
    }

    /// Remembers the position of the entry with this address nearest to the
    /// current one. The page may have moved on since it was asked.
    pub fn set_scroll(&mut self, url: &str, scroll: (i32, i32)) {
        if self.restoring {
            // The page is still at its start, not where the user left it.
            return;
        }
        let current = self.before.len() + self.at;
        let live = self.live.iter_mut().map(|live| &mut live.entry);
        let all = self.before.iter_mut().chain(live).chain(&mut self.after);
        let nearest = all
            .enumerate()
            .filter(|(_, entry)| entry.url == url)
            .min_by_key(|(index, _)| index.abs_diff(current));
        if let Some((_, entry)) = nearest {
            entry.scroll = scroll;
        }
    }

    /// Where to scroll a page that has just been opened again. Answers once.
    pub fn take_scroll(&mut self) -> Option<(i32, i32)> {
        if !std::mem::take(&mut self.restoring) {
            return None;
        }
        let scroll = self.live.get(self.at)?.entry.scroll;
        (scroll != (0, 0)).then_some(scroll)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(urls: &[&str]) -> Vec<Entry> {
        urls.iter().map(|url| Entry::from(*url)).collect()
    }

    fn reported(urls: &[(i64, &str)]) -> Vec<(i64, String)> {
        urls.iter().map(|&(key, url)| (key, url.into())).collect()
    }

    fn urls(history: &History) -> (String, usize) {
        let (all, at) = history.all();
        (all.iter().map(|entry| entry.url.as_str()).collect(), at)
    }

    #[test]
    fn the_list_survives_unloading_and_goes_on() {
        let mut history = History::new(entries(&["a"]), 0);
        history.report(reported(&[(1, "a"), (2, "b"), (3, "c")]), 1);
        assert_eq!(history.step(false), Some(Step::Engine));
        history.unload();
        assert_eq!(urls(&history), ("abc".into(), 1));
        // The new page knows only itself.
        history.report(reported(&[(1, "b")]), 0);
        assert_eq!(urls(&history), ("abc".into(), 1));
        assert!(history.can_step(false) && history.can_step(true));
        // A link from here replaces what was ahead.
        history.report(reported(&[(1, "b"), (2, "d")]), 1);
        assert_eq!(urls(&history), ("abd".into(), 2));
        assert!(!history.can_step(true));
    }

    #[test]
    fn past_the_edge_the_address_is_opened() {
        let mut history = History::new(entries(&["a", "b", "c"]), 1);
        assert_eq!(history.step(false), Some(Step::Open("a".into())));
        // Until it arrives, the engine still talks about the old page.
        assert!(!history.can_step(true));
        history.report(reported(&[(1, "b"), (2, "a")]), 1);
        assert!(history.arrived());
        assert!(!history.arrived());
        // A report from before the engine's list was cut down.
        history.report(reported(&[(1, "b"), (2, "a")]), 1);
        history.report(reported(&[(2, "a")]), 0);
        assert_eq!(urls(&history), ("abc".into(), 0));
        assert_eq!(history.step(true), Some(Step::Open("b".into())));
    }

    #[test]
    fn a_failed_step_changes_nothing() {
        let mut history = History::new(entries(&["a", "b"]), 1);
        history.step(false);
        history.finished();
        assert_eq!(urls(&history), ("ab".into(), 1));
        assert!(history.can_step(false));
    }

    #[test]
    fn the_empty_start_of_a_view_is_ignored() {
        let mut history = History::new(entries(&["a", "b"]), 1);
        history.report(reported(&[(1, "")]), 0);
        history.report(reported(&[(1, "about:blank")]), 0);
        assert_eq!(urls(&history), ("ab".into(), 1));
    }

    #[test]
    fn scroll_positions_stay_with_their_pages() {
        let mut history = History::new(entries(&["a"]), 0);
        history.set_scroll("a", (0, 40));
        history.report(reported(&[(7, "a")]), 0);
        history.report(reported(&[(7, "a"), (8, "b")]), 1);
        history.set_scroll("b", (0, 90));
        history.set_scroll("elsewhere", (0, 5));
        assert_eq!(history.take_scroll(), None);
        history.unload();
        history.set_scroll("b", (0, 0));
        assert_eq!(history.take_scroll(), Some((0, 90)));
        assert_eq!(history.take_scroll(), None);
        history.step(false);
        assert_eq!(history.take_scroll(), Some((0, 40)));
    }

    #[test]
    fn the_list_has_limits() {
        let mut history = History::default();
        for number in 0..80 {
            history.push(number.to_string());
        }
        let (all, at) = history.all();
        assert_eq!((all.len(), at), (LIMIT, LIMIT - 1));
        assert_eq!(all[at].url, "79");

        let long = "x".repeat(LONGEST + 1);
        let mut history = History::new(entries(&["a"]), 0);
        history.report(reported(&[(1, &long), (2, "b")]), 1);
        assert_eq!(urls(&history), ("b".into(), 0));
    }
}
