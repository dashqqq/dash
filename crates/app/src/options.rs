//! Command line. Everything except `--profile`, `--tab` and an address exists for tests and
//! measurements.
//!
//! Other programs open links with an address at the end. Whoever wrote that link may try to add
//! options to it, so an address stands alone: nothing but `--profile` goes with it.

use std::{path::PathBuf, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use ui::TestTimes;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackgroundState {
    /// Every tab stays visible to the engine.
    Awake,
    Hidden,
    HiddenLow,
    Suspended,
    Destroyed,
    /// Suspend, wait, then show again.
    SuspendResume,
}

/// Where test windows open. They do not take the keyboard, except with `Usual`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    /// Where the window was last time, like for everybody.
    #[default]
    Usual,
    /// Left, top, width and height, always.
    Fixed([i32; 4]),
    /// Like `Usual`, but the screens get this added to their names. With another number they
    /// are other screens for dash, as if the one from last time was gone.
    Remembered(u32),
}

impl Place {
    /// For example "-1080,40,1060,900".
    pub fn parse(text: &str) -> Result<Self> {
        let numbers = text.split(',').map(str::parse);
        let numbers: Vec<i32> = numbers.collect::<Result<_, _>>().context("not a place")?;
        let place = numbers
            .try_into()
            .ok()
            .context("a place has four numbers")?;
        Ok(Self::Fixed(place))
    }

    pub fn is_quiet(self) -> bool {
        self != Self::Usual && !crate::native::has_own_desktop()
    }

    pub fn to_args(self) -> Vec<String> {
        match self {
            Self::Usual => Vec::new(),
            Self::Fixed([left, top, width, height]) => {
                vec!["--at".into(), format!("{left},{top},{width},{height}")]
            }
            Self::Remembered(screens) => vec!["--remember".into(), screens.to_string()],
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Options {
    pub profile_dir: PathBuf,
    /// Opened in addition to the tabs from last time.
    pub tabs: Vec<String>,
    pub background: Option<BackgroundState>,
    pub status: bool,
    pub probe_requests: bool,
    pub fake_devices: bool,
    pub mute: bool,
    pub download_dir: Option<PathBuf>,
    /// Read commands from standard input.
    pub control: bool,
    pub test_times: TestTimes,
    /// Tests look for other browsers here, and never in the user's own folders.
    pub browsers_from: Option<PathBuf>,
    pub place: Place,
    /// A test window may be the active one, but never on the desktop of a user.
    pub keyboard: bool,
    /// A pretended GitHub for tests, and the key that counts there.
    pub updates_from: Option<(String, String)>,
}

impl Options {
    pub fn parse(
        args: impl IntoIterator<Item = String>,
        default_profile: Option<PathBuf>,
    ) -> Result<Self> {
        let mut profile_dir = default_profile;
        let mut tabs = Vec::new();
        let mut background = None;
        let mut status = false;
        let mut probe_requests = false;
        let mut fake_devices = false;
        let mut mute = false;
        let mut download_dir = None;
        let mut control = false;
        let mut browsers_from = None;
        let mut place = Place::default();
        let mut keyboard = false;
        let mut updates_from = None;
        let mut test_times = TestTimes::default();

        let mut only_profile = true;
        let mut link = false;
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            // Nothing may follow it.
            ensure!(!link, "dash opens one address at a time, without options");
            only_profile &= arg == "--profile" || !arg.starts_with('-');
            let mut value = || args.next().with_context(|| format!("{arg} needs a value"));
            match arg.as_str() {
                "--profile" => profile_dir = Some(value()?.into()),
                "--tab" => tabs.push(web_url(value()?)?),
                "--background" => background = Some(parse_background(&value()?)?),
                "--status" => status = true,
                "--probe-requests" => probe_requests = true,
                "--fake-devices" => fake_devices = true,
                "--mute" => mute = true,
                "--downloads" => download_dir = Some(value()?.into()),
                "--control" => control = true,
                "--browsers-from" => browsers_from = Some(value()?.into()),
                "--at" => place = Place::parse(&value()?)?,
                // For tests on a desktop of their own, where nobody works.
                "--keyboard" => keyboard = true,
                "--updates-from" => {
                    let server = value()?;
                    updates_from = Some((server, value()?));
                }
                "--remember" => {
                    place = Place::Remembered(value()?.parse().context("not a number")?);
                }
                "--suspend-after" => test_times.suspend = Some(seconds(&value()?)?),
                "--unload-after" => test_times.unload = Some(seconds(&value()?)?),
                _ if arg.starts_with('-') => bail!("unknown option {arg}"),
                _ => {
                    tabs.push(web_url(arg)?);
                    link = true;
                }
            }
        }
        ensure!(
            !link || only_profile || control,
            "dash opens one address at a time, without options"
        );
        // Whoever starts dash must not decide whose updates count.
        ensure!(
            updates_from.is_none() || control,
            "--updates-from is only for tests"
        );
        Ok(Self {
            profile_dir: profile_dir.context("LOCALAPPDATA is not set; use --profile")?,
            tabs,
            background,
            status,
            probe_requests,
            fake_devices,
            mute,
            download_dir,
            control,
            test_times,
            browsers_from,
            place,
            keyboard,
            updates_from,
        })
    }
}

impl Options {
    /// Where other browsers keep their profiles.
    pub fn browsers(&self) -> Option<ui::Places> {
        match &self.browsers_from {
            Some(folder) => Some(ui::Places {
                local: folder.join("Local"),
                roaming: folder.join("Roaming"),
            }),
            None if self.control => None,
            None => ui::Places::of_this_user(),
        }
    }
}

/// dash was started for a file, by "Open with" or by dropping it on its icon.
#[derive(Debug)]
pub struct IsFile;

impl std::fmt::Display for IsFile {
    fn fmt(&self, to: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(
            to,
            "{}.\n\nIt opens web addresses, which start with https:// or http://. The file was left alone.",
            ui::NO_FILES
        )
    }
}

impl std::error::Error for IsFile {}

fn web_url(url: String) -> Result<String> {
    if !is_web_address(&url) && (ui::is_on_this_pc(&url) || std::path::Path::new(&url).exists()) {
        return Err(IsFile.into());
    }
    ensure!(
        is_web_address(&url),
        "dash opens only web addresses, which start with https:// or http://"
    );
    Ok(url)
}

/// What another program may ask dash to open: a page of the web, and nothing that Windows or
/// the engine would take for something else.
pub fn is_web_address(url: &str) -> bool {
    /// Longer ones do not work in other browsers either.
    const LONGEST: usize = 32 * 1024;
    let rest = ["https://", "http://"].iter().find_map(|start| {
        let begin = url.get(..start.len())?;
        begin
            .eq_ignore_ascii_case(start)
            .then(|| &url[start.len()..])
    });
    let has_host =
        rest.is_some_and(|rest| !rest.is_empty() && !rest.starts_with(['/', '\\', '?', '#']));
    let is_plain = |it: char| !it.is_whitespace() && !it.is_control() && it != '"';
    has_host && url.len() <= LONGEST && url.chars().all(is_plain)
}

fn seconds(value: &str) -> Result<Duration> {
    let seconds = value.parse().context("not a number of seconds")?;
    Ok(Duration::from_secs(seconds))
}

fn parse_background(value: &str) -> Result<BackgroundState> {
    Ok(match value {
        "awake" => BackgroundState::Awake,
        "hidden" => BackgroundState::Hidden,
        "hidden-low" => BackgroundState::HiddenLow,
        "suspended" => BackgroundState::Suspended,
        "destroyed" => BackgroundState::Destroyed,
        "suspend-resume" => BackgroundState::SuspendResume,
        _ => bail!("unknown background state {value}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Options> {
        Options::parse(args.iter().map(|&arg| arg.into()), Some("p".into()))
    }

    #[test]
    fn a_file_is_refused_in_its_own_words() {
        let here = std::env::current_exe().unwrap();
        for file in [
            r"C:\x\a.pdf",
            r"\\server\a.pdf",
            "file:///C:/a.html",
            here.to_str().unwrap(),
        ] {
            let error = parse(&[file]).unwrap_err();
            assert!(error.is::<IsFile>(), "{file}");
            let words = crate::startup_words(&error);
            assert!(words.starts_with("dash can't open files yet."), "{words}");
            assert!(!words.contains("could not start"));
        }
        let error = parse(&["ftp://a.example"]).unwrap_err();
        assert!(crate::startup_words(&error).starts_with("dash could not start."));
    }

    #[test]
    fn nothing_is_needed() {
        let options = parse(&[]).unwrap();
        assert!(options.tabs.is_empty());
        assert!(!options.status);
    }

    #[test]
    fn options_are_read() {
        let options = parse(&["--tab", "http://a", "--background", "suspended"]).unwrap();
        assert_eq!(options.tabs, ["http://a"]);
        assert_eq!(options.background, Some(BackgroundState::Suspended));
    }

    #[test]
    fn a_link_stands_alone() {
        let link = "https://a.example/?q=--control";
        for args in [
            &[link][..],
            &["--profile", "p", link],
            &["--control", "--mute", link],
        ] {
            assert_eq!(parse(args).unwrap().tabs, [link]);
        }
        for args in [
            &[link, "--control"][..],
            &[link, link],
            &["--downloads", "c:/", link],
            &["--keyboard", link],
            &["--profile", link],
        ] {
            assert!(parse(args).is_err() || parse(args).unwrap().tabs.is_empty());
        }
    }

    #[test]
    fn only_pages_of_the_web_come_from_outside() {
        for good in [
            "https://a.example",
            "HTTP://a.example/ä",
            "https://[::1]:8/",
        ] {
            assert!(is_web_address(good), "{good}");
        }
        for bad in [
            "",
            "https://",
            "https:///x",
            "http://\\server\\share",
            "file:///c:/windows/win.ini",
            "javascript:alert(1)",
            "data:text/html,x",
            "blob:https://a.example/1",
            "about:blank",
            "edge://settings",
            "ms-settings:",
            "view-source:https://a.example",
            "c:\\windows\\system32\\calc.exe",
            "\\\\server\\share",
            " https://a.example",
            "https://a.example/\" --control",
            "https://a.example/ --control",
            "https://a.example/\r\nx",
            "https://a.example/\0",
            "höttps://a.example",
        ] {
            assert!(!is_web_address(bad), "{bad:?}");
        }
        assert!(!is_web_address(&format!(
            "https://a.example/{}",
            "x".repeat(40_000)
        )));
    }

    #[test]
    fn bad_input_is_rejected() {
        for args in [
            &["--tab"][..],
            &["--tab", "file:///c:/"],
            &["--what"],
            &["--at", "1,2,3"],
            &["--remember", "x"],
            &["--suspend-after", "x"],
        ] {
            assert!(parse(args).is_err());
        }
    }
}
