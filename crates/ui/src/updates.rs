//! Looks on dash's page at GitHub for a new version, and fetches it. Everything in here waits for
//! the network or the disk, so none of it may run on the UI thread.

use std::{fs, io, path::PathBuf};

use update::{
    FILES, Key, LARGEST, News, PAGE, RELEASES, Refusal, Version, keys, notes, notes::Place,
};

/// A list of ten releases has about 100 KB.
const LARGEST_LIST: usize = 4 << 20;
const LARGEST_NOTE: usize = 64 << 10;

/// What the app knows about its own place.
#[derive(Clone, Debug)]
pub struct UpdatePlace {
    pub profile: PathBuf,
    /// Its own setup has put dash where it is. A portable one is replaced by hand.
    pub installed: bool,
    /// This is the first start after an update.
    pub is_first: bool,
    /// A pretended GitHub, and whose word counts there.
    pub test: Option<(String, Key)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Connection,
    /// Not signed, changed on the way, or older than what is here.
    Refused(Refusal),
    NoRoom,
    Disk,
    Stopped,
}

impl Problem {
    pub fn text(self) -> &'static str {
        match self {
            Self::Connection => "GitHub could not be reached. Check the connection and try again.",
            Self::Refused(Refusal::Signature) => {
                "The update was refused: it is not signed by the maker of dash. Nothing was changed."
            }
            Self::Refused(Refusal::Changed) => {
                "The update was refused: the file is damaged or not the right one. Nothing was \
                 changed."
            }
            Self::Refused(Refusal::Old) => {
                "The update was refused: it is older than what was offered before. Nothing was \
                 changed."
            }
            Self::Refused(Refusal::Unreadable) => {
                "This dash cannot read what is on its page. Look at the page yourself."
            }
            Self::NoRoom => "There is not enough room on the disk for the update.",
            Self::Disk => "The update could not be saved. Nothing was changed.",
            Self::Stopped => "Stopped. Nothing was changed.",
        }
    }
}

impl From<netcheck::Trouble> for Problem {
    fn from(trouble: netcheck::Trouble) -> Self {
        match trouble {
            netcheck::Trouble::Stopped => Self::Stopped,
            netcheck::Trouble::TooLarge => Self::Refused(Refusal::Changed),
            _ => Self::Connection,
        }
    }
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::NoRoom,
            _ => Self::Disk,
        }
    }
}

/// Where new versions come from and go to.
#[derive(Clone)]
pub struct Source {
    profile: PathBuf,
    list: String,
    files: String,
    /// For people.
    pub page: String,
    keys: Vec<Key>,
}

/// A version that may be fetched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub news: News,
    tag: String,
    note: Vec<u8>,
}

impl Source {
    pub fn new(place: &UpdatePlace) -> Self {
        let (list, files, page, keys) = match &place.test {
            Some((server, key)) => (
                format!("{server}/list"),
                format!("{server}/files"),
                format!("{server}/page"),
                vec![*key],
            ),
            None => (RELEASES.into(), FILES.into(), PAGE.into(), keys::trusted()),
        };
        Self {
            profile: place.profile.clone(),
            list,
            files,
            page,
            keys,
        }
    }

    fn place(&self) -> Place {
        Place::of(&self.profile)
    }

    /// `None` if there is nothing newer. `seen` is the newest version that was offered before.
    pub fn look(&self, own: &Version, seen: Option<&Version>) -> Result<Option<Offer>, Problem> {
        let list = netcheck::fetch(&self.list, LARGEST_LIST, |_, _| true)?;
        let list = String::from_utf8_lossy(&list);
        let Some((tag, version)) = update::newest(&list) else {
            // A page without a single version is not dash's page.
            return Err(Problem::Connection);
        };
        if version <= *own {
            return Ok(None);
        }
        let address = format!("{}/{tag}/{}", self.files, update::note_name(&version));
        let note = netcheck::fetch(&address, LARGEST_NOTE, |_, _| true)?;
        let news = News::read(&note, &self.keys).map_err(Problem::Refused)?;
        news.is_newer(own, seen).map_err(Problem::Refused)?;
        if news.version != version {
            return Err(Problem::Refused(Refusal::Changed));
        }
        Ok(Some(Offer { news, tag, note }))
    }

    /// `tell` gets the part that is there, from 0 to 1, and ends it by returning `false`.
    pub fn fetch(&self, offer: &Offer, mut tell: impl FnMut(f32) -> bool) -> Result<(), Problem> {
        let (place, news) = (self.place(), &offer.news);
        if self.is_waiting(&news.version) {
            return Ok(());
        }
        let name = update::setup_name(&news.version);
        let address = format!("{}/{}/{name}", self.files, offer.tag);
        let whole = news.size.min(LARGEST);
        let setup = netcheck::fetch(&address, whole, |there, _| {
            tell(there as f32 / whole.max(1) as f32)
        })?;
        news.fits(&setup).map_err(Problem::Refused)?;
        let save = || -> io::Result<()> {
            fs::create_dir_all(place.folder())?;
            place.drop_setup();
            notes::write_whole(&place.setup(), &setup)?;
            // Last, because without it the setup does not count.
            notes::write_whole(&place.note(), &offer.note)
        };
        save().map_err(|error| {
            place.drop_setup();
            tracing::warn!(kind = ?error.kind(), "the update could not be saved");
            error.into()
        })
    }

    /// Whether this version lies on the disk, whole and signed.
    fn is_waiting(&self, version: &Version) -> bool {
        update::waiting(&self.place(), &self.keys).is_ok_and(|(news, _)| news.version == *version)
    }

    /// Whether the last try to update to this version has ended with the way back.
    pub fn has_failed(&self, version: &Version) -> bool {
        let journal = self.place().journal();
        journal.is_some_and(|it| it.stage == notes::Stage::Back && it.to == *version)
    }

    /// The user deletes data. Nothing of it may stay in a copy.
    pub fn drop_copy(&self) {
        if let Err(error) = self.place().drop_copy() {
            tracing::error!(%error, "the safe copy of an update could not be deleted");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_disk_is_called_that() {
        // As Windows says it: no room, a full quota, no access.
        for (code, wanted) in [
            (112, Problem::NoRoom),
            (1295, Problem::NoRoom),
            (5, Problem::Disk),
        ] {
            assert_eq!(Problem::from(io::Error::from_raw_os_error(code)), wanted);
        }
    }
}
