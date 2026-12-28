//! What the installer shows and does, one step after the other.

use std::{
    fs, io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use windows::{
    Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    core::{HSTRING, PCWSTR, w},
};

use crate::{
    Found, Job, Trouble, VERSION, Wishes, bo,
    careful::{self, Phase},
    engine, folder_from, folder_in, found,
    pack::Packed,
    running,
    window::{Event, Options, Reporter, View, Window},
};

/// What the installer needs from outside. Only `setup-pictures` has another one than the real one.
#[derive(Clone, Copy)]
pub struct World {
    pub files: &'static [Packed],
    pub write: fn(&mut fs::File, &[u8]) -> io::Result<()>,
    pub has_engine: fn() -> bool,
    pub engine_address: &'static str,
}

#[derive(Debug)]
pub enum News {
    /// Whether dash has closed.
    Closed(bool),
    Progress(Phase, u32),
    Installed(Result<Option<String>, Trouble>),
    /// Nothing: Microsoft's installer works, and does not say how far it is.
    Engine(Option<u32>),
    GotEngine(Result<(), String>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Start,
    /// With what is wrong with them.
    Options(Option<Trouble>),
    /// dash is open and may be asking something.
    Closing,
    Working(Phase, u32),
    Failed(Trouble),
    /// With what did not work.
    Done(Option<String>),
    EngineMissing,
    GettingEngine(Option<u32>),
    NoEngine(String),
}

pub struct Installer {
    world: World,
    pub wishes: Wishes,
    pub found: Option<Found>,
    /// dash was open, and is again afterwards.
    pub is_open: bool,
    pub step: Step,
    note: Option<String>,
    stop: Arc<AtomicBool>,
    ask_again: Arc<AtomicBool>,
}

impl Installer {
    pub fn new(world: World) -> Result<Self, Trouble> {
        let found = found();
        let wishes = Wishes::new(found.as_ref())?;
        Ok(Self {
            world,
            is_open: running::is_open(&wishes.folder, wishes.data.as_deref()),
            wishes,
            found,
            step: Step::Start,
            note: None,
            stop: Arc::default(),
            ask_again: Arc::default(),
        })
    }

    pub fn view(&self) -> View {
        let is_update = self.found.is_some();
        let some = |text: &str| Some(text.to_owned());
        let bare = View::default();
        match &self.step {
            Step::Start if is_update => {
                let old = self.found.as_ref().and_then(|it| it.version.as_deref());
                let first = match old {
                    Some(VERSION) => {
                        format!("Version {VERSION} is here already, and is put in place again.")
                    }
                    Some(old) => format!("Version {VERSION} replaces {old}."),
                    None => format!("Version {VERSION} replaces the one that you have."),
                };
                View {
                    title: "Update dash".into(),
                    text: format!("{first}\nYour tabs, history, passwords and settings all stay."),
                    main: some(if self.is_open {
                        "Close dash and update"
                    } else {
                        "Update"
                    }),
                    ..bare
                }
            }
            Step::Start => View {
                title: "Install dash".into(),
                text: if self.wishes.data.is_some() {
                    "You have used dash on this PC before, perhaps the portable one. Its tabs, \
                     bookmarks, passwords and settings are taken over."
                        .into()
                } else {
                    "A small web browser, with Bo beside your tabs.".into()
                },
                main: some(if self.is_open {
                    "Close dash and install"
                } else {
                    "Install"
                }),
                other: some("Options"),
                ..bare
            },
            Step::Options(trouble) => {
                let (title, text) = trouble
                    .as_ref()
                    .map_or(("Options", String::new()), |it| it.words(true));
                View {
                    title: title.into(),
                    text,
                    main: some("Done"),
                    other: some("Back"),
                    options: Some(Options {
                        folder: self.wishes.folder.display().to_string(),
                        fixed: is_update,
                        start_menu: self.wishes.start_menu,
                        desktop: self.wishes.desktop,
                    }),
                    ..bare
                }
            }
            Step::Closing => View {
                title: "Closing dash".into(),
                text: "If a page, a call or a download needs you, dash asks first. Answer in its \
                       window. Nothing is closed by force."
                    .into(),
                main: some("Ask dash again"),
                other: some("Cancel"),
                ..bare
            },
            Step::Working(Phase::Starting, _) => View {
                bo: bo::BRINGS,
                title: "Starting dash".into(),
                text: "If the new version has a problem, the earlier one comes back.".into(),
                ..bare
            },
            Step::Working(phase, progress) => View {
                bo: bo::BRINGS,
                title: if is_update {
                    "Updating dash"
                } else {
                    "Installing dash"
                }
                .into(),
                text: if *phase == Phase::Copying {
                    "Making a safe copy of your data…".into()
                } else {
                    String::new()
                },
                other: some("Cancel"),
                progress: Some(*progress),
                ..bare
            },
            Step::Failed(trouble) => {
                let can_move = !is_update;
                let (title, text) = trouble.words(can_move);
                let (main, other) = match trouble {
                    Trouble::Damaged | Trouble::Older | Trouble::NoWayBack(..) => ("Close", None),
                    Trouble::DidNotStart { is_back: true } => ("Start dash", some("Close")),
                    Trouble::DidNotStart { is_back: false } => ("Close", None),
                    Trouble::Open => ("Close dash and go on", some("Close")),
                    Trouble::Stopped => ("Start again", some("Close")),
                    it if can_move && it.is_about_the_folder() => ("Try again", some("Options")),
                    _ => ("Try again", some("Close")),
                };
                View {
                    bo: if *trouble == Trouble::Stopped {
                        bo::SITS
                    } else {
                        bo::SORRY
                    },
                    title: title.into(),
                    text,
                    main: some(main),
                    other,
                    ..bare
                }
            }
            Step::Done(note) => View {
                bo: bo::GLAD,
                title: if is_update {
                    "dash is up to date"
                } else {
                    "dash is installed"
                }
                .into(),
                text: note.clone().unwrap_or_else(|| self.where_it_is()),
                main: some("Start dash"),
                other: some("Close"),
                ..bare
            },
            Step::EngineMissing => View {
                title: "One part is missing".into(),
                text:
                    "dash is installed. To show web pages, it also needs Microsoft WebView2, which \
                       this PC doesn't have. It is free. Getting it takes a few minutes."
                        .into(),
                main: some("Get it from Microsoft"),
                other: some("Close"),
                ..bare
            },
            Step::GettingEngine(Some(progress)) => View {
                bo: bo::BRINGS,
                title: "Getting WebView2".into(),
                text: "Microsoft's installer is on its way.".into(),
                other: some("Close"),
                progress: Some(*progress),
                ..bare
            },
            Step::GettingEngine(None) => View {
                bo: bo::BRINGS,
                title: "Installing WebView2".into(),
                text:
                    "Microsoft's installer is working. It doesn't say how far it is, and can take \
                       a few minutes."
                        .into(),
                other: some("Close"),
                ..bare
            },
            Step::NoEngine(why) => View {
                bo: bo::SORRY,
                title: "WebView2 is still missing".into(),
                text: format!(
                    "{why}\nTry again, or get it yourself: on Microsoft's page, press “Download” \
                     under “Evergreen Bootstrapper”, and start that file."
                ),
                main: some("Open Microsoft's page"),
                other: some("Try again"),
                ..bare
            },
        }
    }

    fn where_it_is(&self) -> String {
        match (self.wishes.start_menu, self.wishes.desktop) {
            (true, true) => "You find it in the Start menu and on the desktop.".into(),
            (true, false) => "You find it in the Start menu.".into(),
            (false, true) => "You find it on the desktop.".into(),
            (false, false) => format!("You find it here:\n{}", self.wishes.folder.display()),
        }
    }

    /// Whether dash starts by itself at the end, so that it can be seen whether it does.
    fn starts_dash(&self) -> bool {
        self.found.is_some() || self.is_open
    }

    /// Closes dash first, if it is open.
    fn begin(&mut self, reporter: Reporter<News>) {
        self.stop = Arc::default();
        let (wishes, stop) = (self.wishes.clone(), self.stop.clone());
        let data = wishes.data.as_deref();
        if running::is_open(&wishes.folder, data) {
            self.is_open = true;
            self.step = Step::Closing;
            let again = self.ask_again.clone();
            thread::spawn(move || {
                let data = wishes.data.as_deref();
                let closed = running::ask_to_close(&wishes.folder, data, &stop, &again);
                reporter.send(News::Closed(closed));
            });
            return;
        }
        let first = match data {
            Some(_) => Phase::Copying,
            None => Phase::Installing,
        };
        self.step = Step::Working(first, 0);
        let (world, found, starts) = (self.world, self.found.clone(), self.starts_dash());
        thread::spawn(move || {
            let tell = |phase, part| reporter.send(News::Progress(phase, part));
            let done = put(&world, found.as_ref(), &wishes, &stop, &tell);
            let done = done.and_then(|note| {
                if starts && (world.has_engine)() {
                    careful::first_start(&wishes, &tell)?;
                }
                Ok(note)
            });
            reporter.send(News::Installed(done));
        });
    }

    /// dash itself has started this setup after its own questions, and is closing.
    pub fn go_on(&mut self, window: &Window<News>) {
        self.is_open = true;
        self.begin(window.reporter());
        window.show(self.view());
    }

    fn get_engine(&mut self, reporter: Reporter<News>) {
        self.step = Step::GettingEngine(Some(0));
        let address = self.world.engine_address;
        thread::spawn(move || {
            let done = engine::get(address, &|part| reporter.send(News::Engine(part)));
            reporter.send(News::GotEngine(done));
        });
    }

    fn finish(&mut self) {
        self.step = if (self.world.has_engine)() {
            Step::Done(self.note.clone())
        } else {
            Step::EngineMissing
        };
    }

    /// Returns whether the window stays open.
    pub fn on(&mut self, window: &Window<News>, event: Event<News>) -> bool {
        match (event, self.step.clone()) {
            // Now it is dash's turn, and it takes a moment only.
            (Event::Close | Event::Other, Step::Working(Phase::Starting, _)) => return true,
            (Event::Close | Event::Other, Step::Closing) => {
                self.stop.store(true, Ordering::Relaxed);
                self.step = Step::Start;
            }
            (Event::Main, Step::Closing) => {
                self.ask_again.store(true, Ordering::Relaxed);
                return true;
            }
            (Event::Close | Event::Other, Step::Working(..)) => {
                // The answer comes as soon as everything is as before.
                self.stop.store(true, Ordering::Relaxed);
                return true;
            }
            (Event::Close, _) => return false,

            (Event::Main, Step::Start) => self.begin(window.reporter()),
            (Event::Other, Step::Start) if self.found.is_none() => {
                self.step = Step::Options(None);
            }
            // Escape on the page with one button.
            (Event::Other, Step::Start) => return false,

            (Event::Change, Step::Options(_)) => {
                if let Some(folder) = window.pick_folder() {
                    window.set_folder(&folder_in(&folder).display().to_string());
                }
                return true;
            }
            (Event::Main, Step::Options(_)) => {
                let options = window.options();
                self.wishes.start_menu = options.start_menu;
                self.wishes.desktop = options.desktop;
                self.step = match folder_from(&options.folder) {
                    _ if options.fixed => Step::Start,
                    Ok(folder) => {
                        self.wishes.folder = folder;
                        Step::Start
                    }
                    Err(trouble) => {
                        let mut view = Self::view(self);
                        let (title, text) = trouble.words(true);
                        (view.title, view.text) = (title.into(), text);
                        // What was typed stays, to be corrected.
                        view.options = Some(options);
                        window.show(view);
                        return true;
                    }
                };
            }
            (Event::Other, Step::Options(_)) => self.step = Step::Start,

            (Event::Main, Step::Failed(Trouble::DidNotStart { is_back: true })) => {
                // The earlier one. It has nobody to report to.
                let _ = careful::start(&self.wishes.folder);
                return false;
            }
            (
                Event::Main,
                Step::Failed(
                    Trouble::Damaged
                    | Trouble::Older
                    | Trouble::NoWayBack(..)
                    | Trouble::DidNotStart { .. },
                ),
            ) => return false,
            (Event::Main, Step::Failed(_)) => self.begin(window.reporter()),
            (Event::Other, Step::Failed(trouble)) => {
                if self.found.is_some() || !trouble.is_about_the_folder() {
                    return false;
                }
                self.step = Step::Options(None);
            }

            (Event::Main, Step::Done(_)) => {
                let (reporter, wishes) = (window.reporter(), self.wishes.clone());
                self.step = Step::Working(Phase::Starting, 0);
                self.note = None;
                self.is_open = true;
                thread::spawn(move || {
                    let done = careful::first_start(&wishes, &|_, _| {});
                    reporter.send(News::Installed(done.map(|()| None)));
                });
            }
            (Event::Other, Step::Done(_) | Step::EngineMissing | Step::GettingEngine(_)) => {
                return false;
            }
            (Event::Main, Step::EngineMissing) => self.get_engine(window.reporter()),
            (Event::Main, Step::NoEngine(_)) => {
                open_page(window);
                return true;
            }
            (Event::Other, Step::NoEngine(_)) => {
                if (self.world.has_engine)() {
                    self.finish();
                } else {
                    self.get_engine(window.reporter());
                }
            }

            (Event::News(News::Closed(true)), Step::Closing) => self.begin(window.reporter()),
            (Event::News(News::Progress(phase, part)), Step::Working(..)) => {
                self.step = Step::Working(phase, part);
            }
            (Event::News(News::Installed(Ok(note))), _) => {
                // dash is on the screen and has the word.
                if self.starts_dash() && note.is_none() && (self.world.has_engine)() {
                    return false;
                }
                self.note = note;
                self.finish();
            }
            (Event::News(News::Installed(Err(trouble))), _) => self.step = Step::Failed(trouble),
            (Event::News(News::Engine(part)), _) => self.step = Step::GettingEngine(part),
            (Event::News(News::GotEngine(Ok(()))), _) => self.finish(),
            (Event::News(News::GotEngine(Err(why))), _) => self.step = Step::NoEngine(why),
            _ => return true,
        }
        window.show(self.view());
        true
    }
}

/// Installs, and says in thousandths how much is written.
pub fn put(
    world: &World,
    found: Option<&Found>,
    wishes: &Wishes,
    stop: &AtomicBool,
    tell: &dyn Fn(Phase, u32),
) -> Result<Option<String>, Trouble> {
    careful::replace(
        found,
        wishes,
        &Job {
            files: world.files,
            progress: &|done, total| {
                let part = (done as u64 * 1000 / total.max(1) as u64) as u32;
                tell(Phase::Installing, part);
            },
            stop,
            write: &world.write,
        },
        tell,
    )
}

fn open_page(window: &Window<News>) {
    // SAFETY: Fixed words, and an address of Microsoft that is written in this program.
    unsafe {
        ShellExecuteW(
            Some(window.handle()),
            w!("open"),
            &HSTRING::from(engine::PAGE),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, sync::atomic::AtomicUsize};

    use super::*;
    use crate::{PROGRAM, pack, write_all};

    /// Presses "Install" in a hidden window, and says how it ended.
    fn install_with(write: fn(&mut fs::File, &[u8]) -> io::Result<()>, stop: bool) -> Step {
        static NUMBER: AtomicUsize = AtomicUsize::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = format!("dash-setup-window-{}-{number}", std::process::id());
        let folder: PathBuf = std::env::temp_dir().join(name);
        let data: Vec<u8> = (0..1_000_000_u32).flat_map(u32::to_le_bytes).collect();
        let file = Packed {
            name: PROGRAM,
            size: data.len(),
            hash: pack::hash(&data),
            parts: vec![&*pack::pack(&data).unwrap().leak()].leak(),
        };
        let mut installer = Installer::new(World {
            files: vec![file].leak(),
            write,
            has_engine: || true,
            engine_address: "",
        })
        .unwrap();
        installer.found = None;
        installer.is_open = false;
        // Never the data of whoever runs the tests.
        assert_eq!(installer.wishes.data, None);
        installer.wishes.folder = folder.clone();
        installer.wishes.start_menu = false;
        let window = Window::new("a test", None).unwrap();
        window.show(installer.view());
        assert!(installer.on(&window, Event::Main));
        assert_eq!(installer.step, Step::Working(Phase::Installing, 0));
        if stop {
            assert!(installer.on(&window, Event::Other));
        }
        window.run(|window, event| {
            assert!(installer.on(window, event));
            matches!(installer.step, Step::Working(..))
        });
        assert!(!folder.exists());
        installer.step
    }

    #[test]
    fn the_window_says_that_the_disk_is_full() {
        static LEFT: AtomicUsize = AtomicUsize::new(3_000_000);
        let step = install_with(
            |file, data| {
                if LEFT.fetch_sub(data.len(), Ordering::Relaxed) < 600_000 {
                    // As Windows says it.
                    return Err(io::Error::from_raw_os_error(112));
                }
                write_all(file, data)
            },
            false,
        );
        assert!(matches!(step, Step::Failed(Trouble::Full(_))), "{step:?}");
    }

    #[test]
    fn cancel_in_the_window_stops_it() {
        let step = install_with(
            |file, data| {
                thread::sleep(std::time::Duration::from_millis(20));
                write_all(file, data)
            },
            true,
        );
        assert_eq!(step, Step::Failed(Trouble::Stopped));
    }
}
