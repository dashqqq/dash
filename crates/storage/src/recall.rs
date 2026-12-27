//! The history in memory, for suggestions while the user types.
//!
//! Reading 50,000 pages from the database takes longer than a letter may take to
//! show its matches. This holds the text that is searched, and nothing else.

use std::cmp::Reverse;

use memchr::memmem::Finder;

struct Known {
    id: i64,
    /// The address and the title with small English letters.
    text: Box<str>,
    /// Where the host is in `text`.
    host: (u32, u32),
    visits: u32,
    last: i64,
}

/// Every page of the history.
#[derive(Default)]
pub struct Recall {
    list: Vec<Known>,
}

impl Known {
    fn new(id: i64, url: &str, title: &str, visits: u32, last: i64) -> Self {
        let mut text = format!("{url}\n{title}");
        text.make_ascii_lowercase();
        let start = url.find("://").map_or(0, |at| at + 3);
        let host = crate::host(url);
        // A name and a password can come before the host.
        let start = start + url[start..].find(host).unwrap_or(0);
        Self {
            id,
            text: text.into(),
            host: (start as u32, (start + host.len()) as u32),
            visits,
            last,
        }
    }

    fn host(&self) -> &str {
        &self.text[self.host.0 as usize..self.host.1 as usize]
    }
}

impl Recall {
    pub fn add(&mut self, id: i64, url: &str, title: &str, visits: u32, last: i64) {
        self.list.push(Known::new(id, url, title, visits, last));
    }

    /// Replaces what is known about a page, or adds it.
    pub fn set(&mut self, id: i64, url: &str, title: &str, visits: u32, last: i64) {
        let new = Known::new(id, url, title, visits, last);
        match self.list.iter_mut().find(|known| known.id == id) {
            Some(known) => *known = new,
            None => self.list.push(new),
        }
    }

    /// The best matches first: sites whose name starts with the text, then what was
    /// visited often and lately. Every word must be in the address or the title.
    pub fn search(&self, text: &str, limit: usize, now: i64) -> Vec<i64> {
        const WEEK: f64 = 604_800.;
        let text = text.trim().to_ascii_lowercase();
        let words: Vec<Finder> = text
            .split_whitespace()
            .take(crate::library::WORDS)
            .map(Finder::new)
            .collect();
        if words.is_empty() {
            return Vec::new();
        }
        let found = self.list.iter().filter(|known| {
            let place = known.text.as_bytes();
            words.iter().all(|word| word.find(place).is_some())
        });
        let mut found: Vec<_> = found
            .map(|known| {
                let host = known.host();
                let name = host.strip_prefix("www.").unwrap_or(host);
                let begins = host.starts_with(&text) || name.starts_with(&text);
                let weeks = (now - known.last).max(0) as f64 / WEEK;
                let often = f64::from(known.visits) / (1. + weeks.floor());
                (begins, often, known.last, known.id)
            })
            .collect();
        let order = |a: &(bool, f64, i64, i64), b: &(bool, f64, i64, i64)| {
            let first = (Reverse(a.0), Reverse(a.2)).cmp(&(Reverse(b.0), Reverse(b.2)));
            Reverse(a.0)
                .cmp(&Reverse(b.0))
                .then(b.1.total_cmp(&a.1))
                .then(first)
        };
        if found.len() > limit {
            found.select_nth_unstable_by(limit, order);
            found.truncate(limit);
        }
        found.sort_by(order);
        found.into_iter().map(|(.., id)| id).collect()
    }
}
