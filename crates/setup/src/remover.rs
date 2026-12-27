//! What the uninstaller shows and does.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
    thread,
};

use crate::{
    Trouble, UNINSTALLER, bo, data, found, remove, usual_folder,
    window::{Event, Reporter, View, Window},
};

#[derive(Debug)]
pub enum News {
    Progress(u32),
    Removed(Result<(), Trouble>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Start,
    Working(u32),
    Failed(Trouble),
    Done,
}

pub struct Remover {
    pub folder: PathBuf,
    pub data: Vec<PathBuf>,
    pub with_data: bool,
    pub step: Step,
}

impl Remover {
    pub fn new() -> Result<Self, Trouble> {
        Ok(Self {
            folder: found().map_or_else(usual_folder, |it| Ok(it.folder))?,
            data: data(),
            with_data: false,
            step: Step::Start,
        })
    }

    pub fn view(&self) -> View {
        let some = |text: &str| Some(text.to_owned());
        let bare = View::default();
        match &self.step {
            Step::Start if self.data.is_empty() => View {
                title: "Remove dash?".into(),
                text: "Files that you have downloaded stay.".into(),
                main: some("Remove"),
                other: some("Cancel"),
                ..bare
            },
            Step::Start => View {
                title: "Remove dash?".into(),
                main: some(if self.with_data {
                    "Remove dash and delete my data"
                } else {
                    "Remove dash, keep my data"
                }),
                is_danger: self.with_data,
                other: some("Cancel"),
                choice: Some((
                    [
                        "Keep my data\nIt is there again when you install dash the next time".into(),
                        "Delete my data\nTabs, history, passwords and settings. This can't be undone"
                            .into(),
                    ],
                    self.with_data.into(),
                )),
                ..bare
            },
            Step::Working(progress) => View {
                title: "Removing dash".into(),
                progress: Some(*progress),
                ..bare
            },
            Step::Failed(trouble) => {
                let (title, text) = trouble.words(false);
                let is_over = matches!(trouble, Trouble::Left(..));
                View {
                    bo: bo::SORRY,
                    title: title.into(),
                    text,
                    main: some(if is_over { "Close" } else { "Try again" }),
                    other: (!is_over).then(|| "Close".into()),
                    ..bare
                }
            }
            Step::Done => View {
                bo: bo::WAVES,
                title: "dash is removed".into(),
                text: match (self.data.first(), self.with_data) {
                    (None, _) => "Goodbye from Bo.".into(),
                    (_, true) => "Your data is deleted too. Goodbye from Bo.".into(),
                    (Some(place), false) => format!(
                        "Your data waits here, if you come back:\n{}",
                        place.parent().unwrap_or(place).display()
                    ),
                },
                main: some("Close"),
                ..bare
            },
        }
    }

    fn begin(&mut self, reporter: Reporter<News>) {
        self.step = Step::Working(0);
        let (folder, data) = (self.folder.clone(), self.to_delete());
        thread::spawn(move || {
            let progress = |part| reporter.send(News::Progress(part));
            reporter.send(News::Removed(take_away(&folder, &data, &progress)));
        });
    }

    fn to_delete(&self) -> Vec<PathBuf> {
        if self.with_data {
            self.data.clone()
        } else {
            Vec::new()
        }
    }

    /// Returns whether the window stays open.
    pub fn on(&mut self, window: &Window<News>, event: Event<News>) -> bool {
        match (event, self.step.clone()) {
            // It is over in a moment, and half of it helps nobody.
            (Event::Close | Event::Other, Step::Working(_)) => return true,
            (Event::Close | Event::Other, _) => return false,
            (Event::Chosen(which), Step::Start) => self.with_data = which == 1,
            (Event::Main, Step::Start | Step::Failed(_))
                if !matches!(self.step, Step::Failed(Trouble::Left(..))) =>
            {
                self.begin(window.reporter());
            }
            (Event::Main, _) => return false,
            (Event::News(News::Progress(part)), _) => self.step = Step::Working(part),
            (Event::News(News::Removed(Ok(()))), _) => self.step = Step::Done,
            (Event::News(News::Removed(Err(trouble))), _) => self.step = Step::Failed(trouble),
            _ => return true,
        }
        window.show(self.view());
        true
    }
}

/// Removes dash. This program lies in its folder and cannot be deleted while it runs, only moved.
/// Windows cleans the folder where it goes.
pub fn take_away(folder: &Path, data: &[PathBuf], progress: &dyn Fn(u32)) -> Result<(), Trouble> {
    let own = env::current_exe().map_err(|error| Trouble::Other(error.to_string()))?;
    let inside = own.parent().is_some_and(|it| same(it, folder));
    let moved = elsewhere();
    if inside {
        fs::rename(&own, &moved).map_err(|error| Trouble::of(&error, &moved))?;
    }
    let done = remove(folder, data, &|done, total| {
        progress((done as u64 * 1000 / total.max(1) as u64) as u32);
    });
    // The data is out of the way in that case, and dash is gone.
    if done.is_err() && inside && folder.is_dir() && !matches!(done, Err(Trouble::Left(..))) {
        // So that the user can try again.
        let _ = fs::rename(&moved, &own);
    }
    done
}

fn same(one: &Path, two: &Path) -> bool {
    one.as_os_str().eq_ignore_ascii_case(two.as_os_str())
}

fn elsewhere() -> PathBuf {
    env::temp_dir().join(format!("dash-uninstall-{}.exe", std::process::id()))
}

/// A program can only be moved within its drive. So if dash is on another one than the folder for
/// temporary files, a copy there takes over. Returns whether it has.
pub fn hand_over(words: &[String]) -> io::Result<bool> {
    let own = env::current_exe()?;
    let copy = elsewhere();
    let is_ours = own
        .file_name()
        .is_some_and(|it| it.eq_ignore_ascii_case(UNINSTALLER));
    let drive = |it: &Path| {
        it.components()
            .next()
            .map(|it| it.as_os_str().to_ascii_lowercase())
    };
    if !is_ours || drive(&own) == drive(&copy) {
        return Ok(false);
    }
    fs::copy(&own, &copy)?;
    Command::new(&copy).args(words).spawn()?;
    Ok(true)
}
