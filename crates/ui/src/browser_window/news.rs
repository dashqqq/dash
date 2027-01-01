//! "What's new": once after an update, and always in the menu. Everything it says is in this
//! file, so nothing is fetched for it, and it cannot name what this version does not have.

use gpui::{Context, Window};
use update::Version;

use super::{BrowserWindow, popup::Anchor, settings::Section};
use crate::{
    commands::Command,
    icons,
    popup::{Choice, Row},
};

/// The version that these words are about. A test fails when dash has another one.
#[cfg(test)]
const ABOUT: &str = "0.1.0-beta.4";

/// The newest version whose news were on the screen.
pub(super) const SHOWN: &str = "news-shown";

/// Everything that changed, for "All changes".
const CHANGES: [&str; 8] = [
    "Ten new themes: Gothic Midnight, Berry Post, After Hours, Neon Circuit, Sakura Station, \
     Meadow Mail, Frostline, Orbit, Lagoon and Velvet Library. Your own theme stays until you \
     keep another one.",
    "Themes are in a gallery, where you can try one in the real window. Arrow keys work there.",
    "Your companion sits on something different in each theme, and is glad when you finish your \
     steps. Usual, Quiet or Off: you choose how lively it is.",
    "Give to your companion also works with a right click on a picture among the selected steps, \
     and keeps a warning together with its step.",
    "Closing a window with unfinished steps asks once.",
    "After the warning about a file that is not commonly downloaded, the next shortcut works. \
     It was lost before, also the one for a private window.",
    "\"Show the safety warning\" no longer closes a warning that is open.",
    "Settings are complete when dash starts with them: other browsers under Moving in, and the \
     name of your companion.",
];

/// The version before this one, for somebody who has left it out.
const BEFORE: &str = "0.1.0-beta.3";
const CHANGES_BEFORE: [&str; 9] = [
    "Video shortcuts: one key shows the last ten seconds again, another one plays or pauses, \
     also while another program is in front. Some games keep all keys for themselves. In the \
     menu, under Page tools.",
    "Give to your companion: it holds the steps of a guide, one at a time.",
    "Find a tab, with Ctrl+Shift+A.",
    "Ctrl+F looks for the words that you have selected.",
    "Tabs in the sidebar change places only while the pointer rests elsewhere, and a mark shows \
     that the list goes on.",
    "A private window no longer names downloads of normal windows when it asks about a file \
     that is not commonly downloaded.",
    "The setup says where dash is, and offers to update or to move it.",
    "A download shows no percentage before its size is known.",
    "A path among other words in the address bar stays on this PC.",
];

const SAMPLE: [&str; 3] = [
    "Fill the lantern with starlight, up to the line.",
    "Follow the second frog. The first one is only going home.",
    "Knock twice on the round door, and mind the cat.",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewsStep {
    Show,
    Shortcuts,
    /// The gallery in the settings.
    Themes,
    Companion,
    /// What the version before this one has brought.
    Before,
    /// Of a guide that belongs to nobody. The user's own steps stay as they are.
    Sample(usize),
    All,
}

/// What to say when this version runs for the first time in this profile.
#[derive(Debug, PartialEq)]
pub(super) enum Greeting {
    /// It is unknown which one ran before, so the user is told what dash does by itself.
    Introduction,
    News,
    /// After an older version came back, and when the news were there already.
    Nothing,
}

pub(super) fn greeting(ran: Option<&str>, shown: Option<&str>, own: &Version) -> Greeting {
    let Some(ran) = ran.and_then(Version::parse) else {
        return Greeting::Introduction;
    };
    let seen = shown.and_then(Version::parse).is_some_and(|it| it >= *own);
    if ran < *own && !seen {
        Greeting::News
    } else {
        Greeting::Nothing
    }
}

impl BrowserWindow {
    fn news_rows(&self) -> Vec<Row> {
        let go = |label: &'static str, step| Row::new(label, "›", Choice::News(step));
        let who = match &self.company.it {
            Some(it) => format!("{} sits on something different in each theme.", it.name),
            None => "Your companion is off. If you like, it comes back here.".into(),
        };
        vec![
            Row::Title(format!("What's new in dash {}", env!("CARGO_PKG_VERSION")).into()),
            Row::Separator,
            Row::Title("Ten new themes".into()),
            Row::Note(
                "Small worlds in pixels, each light and dark. Try one in the real window, then \
                 keep it or go back. Nothing changes by itself."
                    .into(),
            ),
            go("Look at the themes", NewsStep::Themes),
            Row::Separator,
            Row::Title("Your companion".into()),
            Row::Note(format!("{who} Usual, Quiet or Off: you choose how lively it is.").into()),
            go("Choose how lively", NewsStep::Companion),
            Row::Separator,
            go("All changes", NewsStep::All),
            go("What came before, in beta.3", NewsStep::Before),
            Row::new("Done", "", Choice::Nothing).icon(icons::CHECK),
        ]
    }

    /// After an update, without taking the keyboard from the page. Returns whether it is there.
    pub(super) fn greet_with_news(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.popup.is_open() || self.popup.pressing {
            return false;
        }
        let rows = self.news_rows();
        self.show_popup(Anchor::News, rows, None, window, cx);
        true
    }

    pub(super) fn news_step(
        &mut self,
        step: NewsStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let back = Row::new("Back", "", Choice::News(NewsStep::Show)).icon(icons::BACK);
        let done = Row::new("Done", "", Choice::Nothing).icon(icons::CHECK);
        let rows = match step {
            NewsStep::Show => self.news_rows(),
            NewsStep::Shortcuts => {
                let tab = self.tabs.active().id;
                self.steer_step(crate::VideoStep::Show(tab), window, cx);
                return;
            }
            NewsStep::Themes | NewsStep::Companion => {
                let section = match step {
                    NewsStep::Themes => Section::Look,
                    _ => Section::Companion,
                };
                self.run(Command::Settings, window, cx);
                self.show_section(section, window, cx);
                return;
            }
            NewsStep::Before => {
                let go = |label: &'static str, step| Row::new(label, "›", Choice::News(step));
                let mut rows = vec![Row::Title(format!("New in dash {BEFORE}").into())];
                rows.extend(CHANGES_BEFORE.map(|it| Row::Note(it.into())));
                rows.extend([
                    Row::Separator,
                    go("Set up video shortcuts", NewsStep::Shortcuts),
                    go("Try steps with a sample", NewsStep::Sample(0)),
                    Row::new("Find a tab", "Ctrl+Shift+A", Choice::Run(Command::FindTab)),
                    back,
                    done,
                ]);
                rows
            }
            NewsStep::Sample(at) => {
                let all = SAMPLE.len();
                let mut rows = vec![Row::Title("A sample, not your own steps".into())];
                match SAMPLE.get(at) {
                    Some(&step) => rows.extend([
                        Row::Note(format!("{} of {all}", at + 1).into()),
                        Row::Note(step.into()),
                        Row::Separator,
                        Row::new("Next step", "", Choice::News(NewsStep::Sample(at + 1))),
                    ]),
                    None => rows.extend([
                        Row::Note(
                            "That is all. Select steps on a page and right-click to give them."
                                .into(),
                        ),
                        Row::Separator,
                    ]),
                }
                rows.extend([back, done]);
                rows
            }
            NewsStep::All => {
                let title = format!("All changes in dash {}", env!("CARGO_PKG_VERSION"));
                let mut rows = vec![Row::Title(title.into())];
                rows.extend(CHANGES.map(|it| Row::Note(it.into())));
                rows.extend([Row::Separator, back, done]);
                rows
            }
        };
        self.focus_for_menu(window, cx);
        self.show_popup(Anchor::MainMenu, rows, None, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_are_about_this_version() {
        assert_eq!(ABOUT, env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn only_an_update_has_news_and_only_once() {
        let own = Version::parse("0.1.0-beta.4").unwrap();
        for (ran, shown, wanted) in [
            // Somebody from beta.1, or a file that cannot be read.
            (None, None, Greeting::Introduction),
            (Some("nonsense"), None, Greeting::Introduction),
            (Some("0.1.0-beta.2"), None, Greeting::News),
            // One was left out.
            (Some("0.1.0-beta.1"), None, Greeting::News),
            (Some("0.1.0-beta.3"), Some("0.1.0-beta.3"), Greeting::News),
            (Some("0.1.0-beta.1"), Some("0.1.0-beta.2"), Greeting::News),
            (
                Some("0.1.0-beta.2"),
                Some("0.1.0-beta.4"),
                Greeting::Nothing,
            ),
            (
                Some("0.1.0-beta.2"),
                Some("0.1.0-beta.5"),
                Greeting::Nothing,
            ),
            // The same again, and an older one that came back.
            (Some("0.1.0-beta.4"), None, Greeting::Nothing),
            (Some("0.1.0-beta.5"), None, Greeting::Nothing),
            (Some("0.1.0"), Some("0.1.0"), Greeting::Nothing),
        ] {
            assert_eq!(greeting(ran, shown, &own), wanted, "{ran:?} {shown:?}");
        }
    }
}
