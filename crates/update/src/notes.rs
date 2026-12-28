//! Where an update keeps what it needs: beside the profile, so that nothing of it is in the way of
//! dash, and a safe copy of the profile is not a copy of itself.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::Version;

/// The folder of all of it.
pub struct Place(PathBuf);

/// How far an update got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The safe copy is complete, and the files of dash are changing.
    Changing,
    /// The new version is in place. Whether it starts is not known yet.
    Placed,
    /// It has started.
    Good,
    /// It did not, and the way back is not finished. The safe copy is all there is.
    Returning,
    /// The earlier version is back.
    Back,
}

/// What the setup writes down before each step, so that whoever comes next knows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Journal {
    /// Nothing, if only the portable dash was there.
    pub from: Option<Version>,
    pub to: Version,
    pub stage: Stage,
}

impl Journal {
    fn text(&self) -> String {
        let from = self.from.map_or("nothing".into(), |it| it.to_string());
        let stage = match self.stage {
            Stage::Changing => "changing",
            Stage::Placed => "placed",
            Stage::Good => "good",
            Stage::Returning => "returning",
            Stage::Back => "back",
        };
        format!("from {from}\nto {}\nstage {stage}\n", self.to)
    }

    fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let from = lines.next()?.strip_prefix("from ")?;
        let to = Version::parse(lines.next()?.strip_prefix("to ")?)?;
        let stage = match lines.next()?.strip_prefix("stage ")? {
            "changing" => Stage::Changing,
            "placed" => Stage::Placed,
            "good" => Stage::Good,
            "returning" => Stage::Returning,
            "back" => Stage::Back,
            _ => return None,
        };
        Some(Self {
            from: Version::parse(from),
            to,
            stage,
        })
    }
}

impl Place {
    pub fn of(profile: &Path) -> Self {
        Self(profile.with_extension("update"))
    }

    pub fn folder(&self) -> &Path {
        &self.0
    }

    /// The setup that dash has fetched, and the signed note about it.
    pub fn setup(&self) -> PathBuf {
        self.0.join("dash-setup.exe")
    }

    pub fn note(&self) -> PathBuf {
        self.0.join("dash-update.txt")
    }

    /// The profile as it was before the new version started.
    pub fn copy(&self) -> PathBuf {
        self.0.join("data-before")
    }

    /// The files of the version before.
    pub fn program(&self) -> PathBuf {
        self.0.join("dash-before")
    }

    pub fn journal_file(&self) -> PathBuf {
        self.0.join("journal.txt")
    }

    /// Written by dash once its window is there and it has answered for a moment.
    fn started_file(&self) -> PathBuf {
        self.0.join("started.txt")
    }

    pub fn journal(&self) -> Option<Journal> {
        Journal::parse(&fs::read_to_string(self.journal_file()).ok()?)
    }

    pub fn write_journal(&self, journal: &Journal) -> io::Result<()> {
        fs::create_dir_all(&self.0)?;
        write_whole(&self.journal_file(), journal.text().as_bytes())
    }

    /// Before the setup starts a version and waits for it.
    pub fn forget_start(&self) {
        // Mostly there is none.
        let _ = fs::remove_file(self.started_file());
    }

    /// Only during an update does anybody want to know.
    pub fn note_start(&self, version: &Version) -> io::Result<()> {
        match self.journal() {
            Some(it) if it.stage == Stage::Placed && it.to == *version => {
                write_whole(&self.started_file(), version.to_string().as_bytes())
            }
            _ => Ok(()),
        }
    }

    pub fn has_started(&self, version: &Version) -> bool {
        let text = fs::read_to_string(self.started_file()).unwrap_or_default();
        Version::parse(&text) == Some(*version)
    }

    /// The setup and its note are only needed once.
    pub fn drop_setup(&self) {
        for file in [self.setup(), self.note()] {
            let _ = fs::remove_file(file);
        }
    }

    /// Also when the user deletes data: nothing of it may stay in a copy.
    pub fn drop_copy(&self) -> io::Result<()> {
        drop_folder(&self.copy())?;
        drop_folder(&self.program())
    }

    /// Nothing was changed, so nothing has to be known. A setup that dash has fetched stays.
    pub fn forget(&self) {
        let _ = self.drop_copy();
        let _ = fs::remove_file(self.journal_file());
        // Fails if something else is in there.
        let _ = fs::remove_dir(&self.0);
    }

    /// How long ago the last step of an update was.
    pub fn age(&self) -> Option<std::time::Duration> {
        let changed = fs::metadata(self.journal_file()).ok()?.modified().ok()?;
        changed.elapsed().ok()
    }
}

pub fn drop_folder(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// The file is either as before or complete, also after a power cut.
pub fn write_whole(file: &Path, data: &[u8]) -> io::Result<()> {
    let new = file.with_extension("new");
    let mut target = fs::File::create(&new)?;
    io::Write::write_all(&mut target, data)?;
    target.sync_all()?;
    drop(target);
    fs::rename(&new, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_journal_is_read_as_it_was_written() {
        let profile = std::env::temp_dir().join(format!("dash-update-{}", std::process::id()));
        let place = Place::of(&profile);
        let version = |it| Version::parse(it).unwrap();
        assert_eq!(place.journal(), None);
        place.note_start(&version("0.1.0-beta.2")).unwrap();
        assert!(!place.folder().exists());
        for (from, stage) in [
            (Some(version("0.1.0-beta.1")), Stage::Changing),
            (None, Stage::Good),
            (None, Stage::Back),
            (None, Stage::Returning),
            (Some(version("0.1.0-beta.1")), Stage::Placed),
        ] {
            let to = version("0.1.0-beta.2");
            let journal = Journal { from, to, stage };
            place.write_journal(&journal).unwrap();
            assert_eq!(place.journal(), Some(journal));
        }
        // Only the version that the setup waits for counts.
        place.note_start(&version("0.1.0-beta.1")).unwrap();
        assert!(!place.has_started(&version("0.1.0-beta.1")));
        place.note_start(&version("0.1.0-beta.2")).unwrap();
        assert!(place.has_started(&version("0.1.0-beta.2")));
        place.forget_start();
        assert!(!place.has_started(&version("0.1.0-beta.2")));
        fs::remove_dir_all(place.folder()).unwrap();
    }
}
