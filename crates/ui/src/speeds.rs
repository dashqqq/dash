//! What dash knows about the speed of sites and of this network, and where it puts parts.

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    time::Duration,
};

use storage::Fetch;

/// A network can change without a word, so an old speed says nothing.
const LINE_KEPT: Duration = Duration::from_secs(60 * 60);

/// How much of the line downloads may use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pace {
    #[default]
    Full,
    Balanced,
    Background,
}

impl Pace {
    pub fn from_setting(name: Option<&String>) -> Option<Self> {
        match name?.as_str() {
            "full" => Some(Self::Full),
            "balanced" => Some(Self::Balanced),
            "background" => Some(Self::Background),
            _ => None,
        }
    }

    pub fn setting(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Balanced => "balanced",
            Self::Background => "background",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Full => "Full speed",
            Self::Balanced => "Balanced",
            Self::Background => "Background",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Full => Self::Balanced,
            Self::Balanced => Self::Background,
            Self::Background => Self::Full,
        }
    }

    /// The part of the line that all downloads together may use.
    fn part(self) -> Option<f64> {
        match self {
            Self::Full => None,
            Self::Balanced => Some(0.6),
            Self::Background => Some(0.2),
        }
    }

    /// Bytes per second for each of so many downloads. Without a known line there is no
    /// number to go by, so a modest one is taken.
    pub fn limit(self, line: Option<f64>, downloads: usize) -> Option<u64> {
        let all = self.part()? * line.unwrap_or(4e6);
        Some((all / downloads.max(1) as f64).max(100e3) as u64)
    }
}

/// Why downloads are slower than the user chose, for now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Yields {
    Call,
    Sound,
}

impl Yields {
    pub fn says(self) -> &'static str {
        match self {
            Self::Call => "Slower for now, so that your call has room.",
            Self::Sound => "A little slower for now, so that what you play does not stop.",
        }
    }

    /// Never faster than what the user chose.
    pub fn on(self, chosen: Pace) -> Pace {
        match (self, chosen) {
            (Self::Call, _) | (_, Pace::Background) => Pace::Background,
            (Self::Sound, _) => Pace::Balanced,
        }
    }
}

/// So many reports in a row, four of them in a second.
const STEADY: usize = 8;

pub struct Speeds {
    /// For the notes about unfinished files.
    folder: PathBuf,
    sites: HashMap<String, usize>,
    /// The most that any download reached, and when.
    line: Option<(f64, Duration)>,
    /// The last speeds. What comes in one burst is not what the line can do.
    recent: VecDeque<f64>,
    next: u64,
    pub day: Pace,
    /// From 23 to 7 o'clock, if that is not the same as by day.
    pub night: Option<Pace>,
    pub is_night: bool,
    pub yields: Option<Yields>,
    /// Only for a comparison.
    pub is_off: bool,
    /// What the engine was told last.
    pub told: Option<u64>,
}

impl Speeds {
    pub fn new(folder: PathBuf, sites: HashMap<String, usize>) -> Self {
        Self {
            folder,
            sites,
            line: None,
            recent: VecDeque::new(),
            next: 0,
            day: Pace::Full,
            night: None,
            is_night: false,
            yields: None,
            is_off: false,
            told: None,
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Different from those of earlier days, and from another window's.
    pub fn number(&mut self) -> String {
        self.next += 1;
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        format!("{:x}-{}", time / 1000, self.next)
    }

    /// Where the part of this file and the notes about it go. Both names are new.
    pub fn place(&mut self, path: &str) -> Fetch {
        let number = self.number();
        Fetch {
            part: part_of(path, &number),
            notes: self
                .folder
                .join(format!("{number}.notes"))
                .to_string_lossy()
                .into_owned(),
            page: String::new(),
        }
    }

    /// The user's own choice for this time of the day.
    pub fn chosen(&self) -> Pace {
        self.night.filter(|_| self.is_night).unwrap_or(self.day)
    }

    /// The next choice for the night: as by day, then each speed.
    pub fn next_night(&mut self) {
        self.night = match self.night {
            None => Some(Pace::Full),
            Some(Pace::Background) => None,
            Some(pace) => Some(pace.next()),
        };
    }

    pub fn pace(&self) -> Pace {
        let chosen = self.chosen();
        self.yields.map_or(chosen, |why| why.on(chosen))
    }

    pub fn of(&self, host: &str) -> Option<usize> {
        self.sites.get(host).copied()
    }

    pub fn learn(&mut self, host: &str, connections: usize) {
        self.sites.insert(host.to_owned(), connections);
    }

    pub fn saw(&mut self, speed: f64, now: Duration) {
        self.recent.push_back(speed);
        if self.recent.len() < STEADY {
            return;
        }
        let speed = self.recent.iter().copied().fold(f64::INFINITY, f64::min);
        self.recent.pop_front();
        let line = self.line(now).unwrap_or(0.);
        if speed > line {
            self.line = Some((speed, now));
        }
    }

    pub fn line(&self, now: Duration) -> Option<f64> {
        let fresh = |&(_, at): &(f64, Duration)| now.saturating_sub(at) < LINE_KEPT;
        self.line.filter(fresh).map(|(line, _)| line)
    }

    /// The history is deleted, so nothing says any more which sites were used.
    pub fn forget(&mut self) {
        self.sites.clear();
    }
}

/// The name of an unfinished file. The number is also that of its notes.
pub fn part_of(path: &str, number: &str) -> String {
    format!("{path}.{number}{}", storage::UNFINISHED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_speed_says_nothing() {
        let hour = Duration::from_secs(3600);
        let mut speeds = Speeds::new("C:\\notes".into(), HashMap::new());
        speeds.saw(50e6, hour);
        assert_eq!(speeds.line(hour), None);
        for _ in 0..STEADY {
            speeds.saw(5e6, hour);
        }
        for _ in 0..STEADY {
            speeds.saw(2e6, hour * 3 / 2);
        }
        assert_eq!(speeds.line(hour * 3 / 2), Some(5e6));
        assert_eq!(speeds.line(hour * 3), None);
    }

    #[test]
    fn the_night_is_like_the_day_until_the_user_says_otherwise() {
        let mut speeds = Speeds::new("C:\\notes".into(), HashMap::new());
        speeds.day = Pace::Background;
        speeds.is_night = true;
        assert_eq!(speeds.pace(), Pace::Background);
        speeds.next_night();
        assert_eq!(speeds.pace(), Pace::Full);
        speeds.is_night = false;
        assert_eq!(speeds.pace(), Pace::Background);
    }

    #[test]
    fn a_call_comes_first_and_nothing_makes_downloads_faster() {
        for chosen in [Pace::Full, Pace::Balanced, Pace::Background] {
            assert_eq!(Yields::Call.on(chosen), Pace::Background);
        }
        assert_eq!(Yields::Sound.on(Pace::Full), Pace::Balanced);
        assert_eq!(Yields::Sound.on(Pace::Background), Pace::Background);
        assert_eq!(Pace::Full.limit(Some(10e6), 1), None);
        assert_eq!(Pace::Balanced.limit(Some(10e6), 2), Some(3_000_000));
        // Never so slow that a server gives up.
        assert_eq!(Pace::Background.limit(Some(1e5), 3), Some(100_000));
    }

    #[test]
    fn no_two_parts_share_a_name() {
        let mut speeds = Speeds::new("C:\\notes".into(), HashMap::new());
        let (a, b) = (speeds.place("C:\\d\\a.zip"), speeds.place("C:\\d\\a.zip"));
        assert_ne!(a.part, b.part);
        assert_ne!(a.notes, b.notes);
        assert!(a.part.starts_with("C:\\d\\a.zip.") && a.part.ends_with(storage::UNFINISHED));
    }
}
