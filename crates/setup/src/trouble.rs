//! What went wrong, in words that help.

use std::{
    io,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// The user has changed their mind.
    Stopped,
    /// dash is running.
    Open,
    /// Something reads or writes the data.
    DataOpen,
    Full(PathBuf),
    /// The safe copy of the data needs so many bytes.
    NoRoomForCopy(PathBuf, u64),
    /// dash should move to where it is.
    Same,
    /// A newer version is installed.
    Older,
    /// The new version did not start. The data is as before, and mostly the version too.
    DidNotStart {
        is_back: bool,
    },
    /// Neither did the way back work. Both copies are here.
    NoWayBack(PathBuf, String),
    Denied(PathBuf),
    Gone(PathBuf),
    /// Another program has this file open.
    Held(PathBuf),
    /// This program was not downloaded completely.
    Damaged,
    /// Something else has files with the same names there.
    Taken(PathBuf),
    /// What was typed is no folder on a drive.
    NoFolder,
    /// The data is out of the way, but not all of it could be deleted.
    Left(PathBuf, String),
    Other(String),
}

fn drive(place: &Path) -> String {
    let text = place.display().to_string();
    text.chars().take(2).collect()
}

impl Trouble {
    pub fn of(error: &io::Error, place: &Path) -> Self {
        let place = place.to_path_buf();
        match error.raw_os_error() {
            // The disk is full; a limit for this account is reached.
            Some(39 | 112 | 1295) => Self::Full(place),
            // No access; the disk is write protected.
            Some(5 | 19) => Self::Denied(place),
            Some(32 | 33) => Self::Held(place),
            // No such path, no such drive, or it is not ready.
            Some(3 | 15 | 21 | 53 | 67 | 1167) => Self::Gone(place),
            _ => Self::Other(error.to_string()),
        }
    }

    /// Whether another folder would help.
    pub fn is_about_the_folder(&self) -> bool {
        matches!(
            self,
            Self::Full(_) | Self::Denied(_) | Self::Gone(_) | Self::Taken(_)
        )
    }

    /// What happened, and what to do now. `can_move`: whether dash can still go elsewhere.
    pub fn words(&self, can_move: bool) -> (&'static str, String) {
        let or = |without: &str| {
            if can_move {
                "Choose another folder under “Options”.".to_owned()
            } else {
                without.to_owned()
            }
        };
        match self {
            Self::Stopped => ("Stopped", "Nothing on your PC was changed.".into()),
            Self::Open => (
                "dash is still open",
                "Close all windows of dash. Then press “Try again”.".into(),
            ),
            Self::NoRoomForCopy(place, bytes) => (
                "The disk is too full",
                format!(
                    "Before an update, dash makes a safe copy of your data. That needs about {} MB on \
                     drive {}. Delete something that you don't need, and try again.\nNothing was \
                     changed.",
                    bytes >> 20,
                    drive(place)
                ),
            ),
            Self::Older => (
                "You have a newer dash",
                "This setup is older than the dash on this PC, so nothing was changed.".into(),
            ),
            Self::DidNotStart { is_back: true } => (
                "The new version didn't start",
                "Your earlier version is back, with all your tabs and data as before the update.\n\
                 Please tell us on GitHub what happened."
                    .into(),
            ),
            Self::DidNotStart { is_back: false } => (
                "dash didn't start",
                "Your data is as before, and the dash that you used until now still works.\nPlease tell \
                 us on GitHub what happened."
                    .into(),
            ),
            Self::NoWayBack(place, why) => (
                "The update didn't work",
                format!(
                    "Your data is safe in this folder:\n{}\nDon't delete it. Close all programs and start \
                     this setup again. {why}",
                    place.display()
                ),
            ),
            Self::DataOpen => (
                "Your data is in use",
                "Close all windows of dash and wait a few seconds. Then press “Try again”.\n\
                 Nothing was removed."
                    .into(),
            ),
            Self::Full(place) => (
                "The disk is full",
                format!(
                    "There is not enough room on drive {}. dash needs about 30 MB. Delete something \
                     that you don't need{}.\nNothing was changed.",
                    drive(place),
                    if can_move {
                        ", or choose another folder under “Options”"
                    } else {
                        ""
                    }
                ),
            ),
            Self::Denied(place) => (
                "Windows doesn't allow it",
                format!(
                    "It lets dash change nothing here:\n{}\n{}",
                    place.display(),
                    or("Restart the PC, and try again.")
                ),
            ),
            Self::Gone(place) => (
                "The folder can't be reached",
                format!(
                    "{}\nIs the drive connected? {}",
                    place.display(),
                    or("Connect it, and try again.")
                ),
            ),
            Self::Held(place) => (
                "A file is in use",
                format!(
                    "Another program has this file open:\n{}\nClose that program, or restart the PC. \
                     Then press “Try again”.",
                    place.display()
                ),
            ),
            Self::Damaged => (
                "This setup file is damaged",
                "It was probably not downloaded completely. Get it again, and start the new file."
                    .into(),
            ),
            Self::Taken(place) => (
                "This folder is not empty",
                format!(
                    "{}\nFiles of something else are in there, and dash would replace them. Choose \
                     another folder under “Options”.",
                    place.display()
                ),
            ),
            Self::Same => (
                "dash is there already",
                "Choose another folder, or go back and update it where it is.".into(),
            ),
            Self::NoFolder => (
                "This is not a folder",
                "Write it with its drive, for example D:\\Programs\\dash.".into(),
            ),
            Self::Left(place, why) => (
                "dash is removed, some data is left",
                format!(
                    "Delete this folder yourself:\n{}\nWindows says: {why}",
                    place.display()
                ),
            ),
            Self::Other(why) => (
                "That didn't work",
                format!(
                    "Windows says: {why}\nTry again. If it stays like this, tell whoever gave you dash."
                ),
            ),
        }
    }
}
