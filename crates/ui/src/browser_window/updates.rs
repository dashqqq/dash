//! New versions of dash: when it looks for one, what it says about it, and starting its setup.
//!
//! dash looks at most once a day, and never before the user was told so. Nothing is fetched
//! before "Update now", and nothing is replaced before "Restart now".

use std::{
    collections::HashMap,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use futures::{StreamExt, channel::mpsc};
use gpui::{AnyElement, Context, Window, prelude::*};
use update::{Version, keys};

use super::{
    BrowserWindow, Notice,
    library::Screen,
    news::{self, Greeting, NewsStep},
    popup::Anchor,
    settings::{Section, section, warning_line},
};
use crate::{
    Action,
    controls::{main_button, switch, text_button},
    theme::Theme,
    until_free,
    updates::{Offer, Problem, Source, UpdatePlace},
};

/// "off" if dash must not look by itself.
const SETTING: &str = "updates";
/// When it looked last, in seconds since 1970. Written before it looks.
const LOOKED: &str = "updates-looked";
/// The newest version that was offered.
const SEEN: &str = "updates-seen";
/// When the user said "Later".
const LATER: &str = "updates-later";
/// The version that ran last. Without it nobody was told that dash looks for new ones.
const RAN: &str = "ran-version";

const DAY: u64 = 24 * 60 * 60;
const QUIET: u64 = 3 * DAY;
/// The start belongs to the user's pages.
const AFTER_START: Duration = Duration::from_secs(60);

/// Nobody types or moves the mouse for so long.
const RESTS: Duration = Duration::from_secs(3);

const LOOKS: &str = "Look for new versions";
const PRIVATE: &str = "Close your private windows first. Their tabs could not come back.";

static OWN: LazyLock<Version> =
    LazyLock::new(|| Version::parse(env!("CARGO_PKG_VERSION")).expect("the version of dash"));

#[derive(Debug, Default, PartialEq)]
enum State {
    #[default]
    Idle,
    Looking,
    /// The user asked, and there is nothing newer.
    Newest,
    Offered,
    Fetching(f32),
    /// Lies on the disk, whole and signed.
    Ready,
    /// The restart has to wait for private windows.
    Private,
    Trouble(Problem),
}

/// What the bar above the page is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum About {
    /// This version runs for the first time.
    Updated,
    /// The state of an update.
    News,
}

pub(super) struct Updates {
    /// Private windows and tests have nothing to look for.
    source: Option<Source>,
    installed: bool,
    on: bool,
    state: State,
    offer: Option<Offer>,
    /// The bar may show it as soon as nobody is disturbed.
    tells: bool,
    /// The first steps were on the screen, and say that dash looks for new versions.
    was_welcomed: bool,
    ran: Option<String>,
    /// What's new is on the screen now, or was, and will not come by itself again.
    greets: bool,
    stop: Arc<AtomicBool>,
    after_start: Duration,
    /// The window closes so that the setup can go on.
    pub installs: bool,
    /// For tests: so many seconds later than it is.
    pub ahead: u64,
}

impl Updates {
    pub fn new(place: Option<&UpdatePlace>, settings: &HashMap<String, String>) -> Self {
        let test = place.is_some_and(|it| it.test.is_some());
        Self {
            source: place.map(Source::new),
            installed: place.is_some_and(|it| it.installed),
            on: settings.get(SETTING).map(String::as_str) != Some("off"),
            state: State::Idle,
            offer: None,
            tells: false,
            was_welcomed: false,
            ran: settings.get(RAN).cloned(),
            greets: false,
            stop: Arc::default(),
            after_start: if test { Duration::ZERO } else { AFTER_START },
            installs: false,
            ahead: 0,
        }
    }

    fn now(&self) -> u64 {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        now.map_or(0, |it| it.as_secs()) + self.ahead
    }

    fn is_busy(&self) -> bool {
        matches!(self.state, State::Looking | State::Fetching(_))
    }
}

/// A clock that was wrong does not stop dash from looking for ever.
fn is_over(now: u64, since: Option<&String>, wait: u64) -> bool {
    let since: Option<u64> = since.and_then(|it| it.parse().ok());
    since.is_none_or(|since| now.abs_diff(since) >= wait)
}

impl BrowserWindow {
    pub(super) fn begin_updates(&mut self) {
        self.updates.was_welcomed = self.shows_welcome();
    }

    /// With every tick of the window.
    pub(super) fn tick_updates(
        &mut self,
        left_alone: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self.updates.source.clone() else {
            return;
        };
        let disturbs = self.would_disturb();
        if self.popup.is_at(Anchor::News) && disturbs {
            self.hide_popup(cx);
            // It was cut short, so it comes again if it was not there for a whole tick.
            self.updates.greets = false;
        }
        if let Some(Notice::Update(_)) = &self.notice {
            if disturbs {
                self.notice = None;
                self.place_page(window, cx);
                cx.notify();
            }
            return;
        }
        if self.updates.ran.as_deref() != Some(env!("CARGO_PKG_VERSION")) {
            if self.shows_welcome() {
                return;
            }
            if self.updates.was_welcomed {
                self.version_is_known();
                return;
            }
            let shown = self.settings.get(news::SHOWN).map(String::as_str);
            match news::greeting(self.updates.ran.as_deref(), shown, &OWN) {
                Greeting::Introduction if !disturbs => {
                    self.show_update(About::Updated, window, cx);
                }
                Greeting::News => {
                    // It was there for as long as one tick, so it was really seen.
                    if self.updates.greets {
                        self.version_is_known();
                        return;
                    }
                    let waits = disturbs
                        || left_alone < RESTS
                        || !self.is_focused(window)
                        || self.find.is_some()
                        || self.tab_search.open;
                    self.updates.greets = !waits && self.greet_with_news(window, cx);
                }
                Greeting::Nothing => self.version_is_known(),
                Greeting::Introduction => {}
            }
            return;
        }
        if self.updates.tells {
            // What this version has brought may still be on the screen: one thing at a time.
            if !disturbs && !self.popup.is_shown() {
                self.show_update(About::News, window, cx);
            }
            return;
        }
        let now = self.updates.now();
        let due = self.updates.on
            && !self.updates.is_busy()
            && self.schedule.now >= self.updates.after_start
            && !self.pc.is_playing()
            && is_over(now, self.settings.get(LOOKED), DAY);
        if due {
            self.look_for_update(source, false, cx);
        }
    }

    /// A game, a call, a film, or a question that is still open.
    fn would_disturb(&self) -> bool {
        let is_shown = |id| self.live.get(&id).is_some_and(|live| live.fullscreen);
        let mut tabs = self.tabs.list().iter();
        self.pc.fills_screen()
            || self.is_fullscreen()
            || self.active_live().is_some_and(|live| live.playing)
            || self.glow.as_ref().is_some_and(|glow| glow.is_playing())
            || tabs.any(|tab| tab.has_call() || is_shown(tab.id))
            || self.device_question().is_some()
            || self.leaving_text().is_some()
            || !matches!(self.notice, None | Some(Notice::Update(_)))
    }

    fn version_is_known(&mut self) {
        self.updates.ran = Some(env!("CARGO_PKG_VERSION").into());
        self.save_setting(RAN, env!("CARGO_PKG_VERSION"));
        // Not lower than what was seen before an older version came back.
        let shown = self.settings.get(news::SHOWN);
        if shown
            .and_then(|it| Version::parse(it))
            .is_none_or(|it| it < *OWN)
        {
            self.save_setting(news::SHOWN, env!("CARGO_PKG_VERSION"));
        }
    }

    fn show_update(&mut self, about: About, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = Some(Notice::Update(about));
        self.place_page(window, cx);
        cx.notify();
    }

    fn look_for_update(&mut self, source: Source, asked: bool, cx: &mut Context<Self>) {
        self.updates.state = State::Looking;
        // Before it looks, so that one that fails does not look again and again.
        self.save_setting(LOOKED, self.updates.now().to_string());
        let seen = self.settings.get(SEEN).and_then(|it| Version::parse(it));
        let looked = cx.background_spawn(async move {
            let found = source.look(&OWN, seen.as_ref());
            let failed = matches!(&found, Ok(Some(it)) if source.has_failed(&it.news.version));
            (found, failed)
        });
        let main = self.handle;
        cx.spawn(async move |this, cx| {
            let (found, failed) = looked.await;
            until_free(main, cx).await;
            let _ = this.update(cx, |this, cx| this.update_found(found, failed, asked, cx));
        })
        .detach();
        cx.notify();
    }

    /// `failed`: this version was here, did not start, and the one before came back.
    fn update_found(
        &mut self,
        found: Result<Option<Offer>, Problem>,
        failed: bool,
        asked: bool,
        cx: &mut Context<Self>,
    ) {
        let found = match found {
            Ok(Some(offer)) => {
                self.save_setting(SEEN, offer.news.version.to_string());
                let later = self.settings.get(LATER);
                let quiet = !is_over(self.updates.now(), later, QUIET);
                self.updates.offer = Some(offer);
                // Who asked reads it in the settings.
                self.updates.tells = !asked && !quiet && !failed;
                State::Offered
            }
            Ok(None) if asked => State::Newest,
            Err(problem) if asked => State::Trouble(problem),
            Ok(None) => State::Idle,
            Err(problem) => {
                tracing::info!(?problem, "no word about new versions");
                State::Idle
            }
        };
        self.updates.state = found;
        cx.notify();
    }

    pub(super) fn check_now(&mut self, cx: &mut Context<Self>) {
        if self.updates.is_busy() {
            return;
        }
        if let Some(source) = self.updates.source.clone() {
            self.look_for_update(source, true, cx);
        }
    }

    pub(super) fn look_by_itself(&mut self, on: bool, cx: &mut Context<Self>) {
        self.updates.on = on;
        self.save_setting(SETTING, if on { "on" } else { "off" });
        cx.notify();
    }

    /// "Update now".
    pub(super) fn get_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let source = self.updates.source.clone();
        let (Some(source), Some(offer)) = (source, self.updates.offer.clone()) else {
            return;
        };
        if self.updates.is_busy() {
            return;
        }
        if !self.updates.installed {
            // The rest is done there, by hand. The bar need not wait for that.
            self.update_later();
            if matches!(self.notice, Some(Notice::Update(About::News))) {
                self.notice = None;
            }
            self.open_tab(source.page, false, window, cx);
            return;
        }
        self.updates.state = State::Fetching(0.);
        self.updates.tells = false;
        let stop = Arc::new(AtomicBool::new(false));
        self.updates.stop = stop.clone();
        let (sender, mut parts) = mpsc::unbounded();
        let done = cx.background_spawn(async move {
            let mut shown = 0;
            source.fetch(&offer, |part| {
                let percent = (part * 100.) as u32;
                if percent > shown {
                    shown = percent;
                    let _ = sender.unbounded_send(part);
                }
                !stop.load(Ordering::Relaxed)
            })
        });
        let main = self.handle;
        cx.spawn(async move |this, cx| {
            while let Some(part) = parts.next().await {
                until_free(main, cx).await;
                let _ = this.update(cx, |this, cx| {
                    if matches!(this.updates.state, State::Fetching(_)) {
                        this.updates.state = State::Fetching(part);
                        cx.notify();
                    }
                });
            }
            let done = done.await;
            until_free(main, cx).await;
            let _ = this.update(cx, |this, cx| {
                this.updates.tells = done != Err(Problem::Stopped);
                this.updates.state = match done {
                    Ok(()) => State::Ready,
                    Err(Problem::Stopped) => State::Offered,
                    Err(problem) => State::Trouble(problem),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn stop_update(&self) {
        self.updates.stop.store(true, Ordering::Relaxed);
    }

    /// "Later", in either bar.
    pub(super) fn update_later(&mut self) {
        self.updates.tells = false;
        self.save_setting(LATER, self.updates.now().to_string());
    }

    /// "Restart now". The window asks its pages, calls and downloads as always.
    pub(super) fn install_update(&mut self) {
        self.updates.tells = false;
        self.updates.installs = true;
        self.send(Action::AskRestart(self.host));
    }

    /// The restart would take private windows with it.
    pub(super) fn update_must_wait(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.updates.installs) {
            self.updates.state = State::Private;
            // The user has just pressed the button and waits for a word.
            if self.notice.is_none() {
                self.show_update(About::News, window, cx);
            }
        }
    }

    pub(super) fn answer_update(
        &mut self,
        about: About,
        accepted: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (about, &self.updates.state) {
            (About::Updated, _) => {
                self.version_is_known();
                if !accepted {
                    self.show_updates(window, cx);
                }
            }
            (About::News, State::Ready | State::Private) if accepted => self.install_update(),
            (About::News, _) if accepted => self.get_update(window, cx),
            // Seen is enough. "Check now" and the next day try again.
            (About::News, State::Trouble(_)) => self.updates.tells = false,
            (About::News, _) => self.update_later(),
        }
    }

    pub(super) fn show_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_screen(Screen::Settings, window, cx);
        self.show_section(Section::Start, window, cx);
        self.reveal_row(LOOKS, window, cx);
    }

    pub(super) fn drop_safe_copy(&self, cx: &mut Context<Self>) {
        if let Some(source) = self.updates.source.clone() {
            cx.background_spawn(async move { source.drop_copy() })
                .detach();
        }
    }

    fn new_version(&self) -> String {
        let offer = self.updates.offer.as_ref();
        offer.map_or("the new version".into(), |it| {
            format!("dash {}", it.news.version)
        })
    }

    /// The title, what is new, and the words on both buttons.
    pub(super) fn update_words(
        &self,
        about: About,
    ) -> (String, Vec<String>, &'static str, &'static str) {
        if about == About::Updated {
            let title = format!("This is dash {} now. Your things are all here.", *OWN);
            let looks = "Once a day it looks on its page at GitHub for a newer version.";
            let lines = if self.updates.on {
                vec![looks.into()]
            } else {
                vec![]
            };
            return (title, lines, "OK", "Settings");
        }
        let new = self.new_version();
        match &self.updates.state {
            State::Ready => (
                format!("{new} is ready. dash starts again, and your tabs come back."),
                vec![],
                "Restart now",
                "Later",
            ),
            State::Private => (PRIVATE.into(), vec![], "Restart now", "Later"),
            State::Trouble(problem) => (problem.text().into(), vec![], "Try again", "Close"),
            _ => {
                let lines = self.updates.offer.as_ref();
                let lines = lines.map(|it| it.news.lines.clone()).unwrap_or_default();
                let get = if self.updates.installed {
                    "Update now"
                } else {
                    "Open its page"
                };
                (format!("{new} is here"), lines, get, "Later")
            }
        }
    }

    /// For tests: the state, and what the bar says.
    pub fn describe_updates(&self) -> String {
        let bar = match &self.notice {
            Some(Notice::Update(about)) => {
                let (title, lines, yes, no) = self.update_words(*about);
                format!("{title} | {} | {yes} | {no}", lines.join(" / "))
            }
            _ => "nothing".into(),
        };
        format!("{:?} on {}, bar {bar}", self.updates.state, self.updates.on)
    }

    pub(super) fn updates_section(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        self.updates.source.as_ref()?;
        let on = self.updates.on;
        let about = "Once a day, on dash's page at GitHub, which sees your internet address as \
                     every website does. dash sends nothing about you or this PC.";
        let section = section("Updates", theme).child(self.row(LOOKS, about, theme, cx).child(
            switch("updates", LOOKS, on, theme).on_click(Self::on_click(cx, move |this, _, cx| {
                this.look_by_itself(!on, cx)
            })),
        ));
        if let State::Fetching(part) = self.updates.state {
            let words = format!("Downloading {}…", self.new_version());
            let stop = text_button("update-stop", "Stop", theme)
                .on_click(Self::on_click(cx, |this, _, _| this.stop_update()));
            return Some(
                section
                    .child(super::moving::working(
                        &words,
                        (part > 0.).then_some(part),
                        theme,
                        window,
                    ))
                    .child(gpui::div().flex().child(stop)),
            );
        }
        let by_hand = "This dash was not put here by its setup, so it is replaced by hand. Its \
                       page says how.";
        let (words, button): (String, AnyElement) = match &self.updates.state {
            State::Offered | State::Ready | State::Private => {
                let ready = self.updates.state != State::Offered;
                let (_, lines, yes, _) = self.update_words(About::News);
                let words = match (ready, self.updates.installed) {
                    (true, _) => format!("{} is ready. Your tabs come back.", self.new_version()),
                    (_, false) => format!("{} is here. {by_hand}", self.new_version()),
                    _ => format!("{} is here. {}", self.new_version(), lines.join(". ")),
                };
                let button = main_button("update-get", yes, theme).on_click(Self::on_click(
                    cx,
                    |this, window, cx| match this.updates.state {
                        State::Ready | State::Private => this.install_update(),
                        _ => this.get_update(window, cx),
                    },
                ));
                (words, button.into_any_element())
            }
            state => {
                let words = match state {
                    State::Looking => "Looking…",
                    State::Newest => "This is the newest version.",
                    _ => "",
                };
                let button = text_button("update-check", "Check now", theme)
                    .on_click(Self::on_click(cx, |this, _, cx| this.check_now(cx)));
                (words.into(), button.into_any_element())
            }
        };
        let trouble = match &self.updates.state {
            State::Trouble(problem) => Some(problem.text()),
            State::Private => Some(PRIVATE),
            _ => None,
        };
        let warning = keys::has_test_key().then_some(
            "This build accepts updates signed with the test key. It must not be given to anyone.",
        );
        Some(
            section
                .child(
                    self.row(format!("dash {}", *OWN), words, theme, cx)
                        .child(
                            text_button("news", "What's new", theme)
                                .on_click(Self::on_click(cx, |this, window, cx| {
                                    this.news_step(NewsStep::Show, window, cx)
                                })),
                        )
                        .child(button),
                )
                .children(trouble.map(|it| warning_line(it, theme)))
                .children(warning.map(|it| warning_line(it, theme))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_is_a_day_whatever_the_clock_did() {
        let at = |it: u64| Some(it.to_string());
        let now = 1_000 * DAY;
        assert!(is_over(now, None, DAY));
        assert!(is_over(now, at(now - DAY).as_ref(), DAY));
        assert!(!is_over(now, at(now - DAY + 1).as_ref(), DAY));
        // Set back a little, and set back by years.
        assert!(!is_over(now, at(now + 60).as_ref(), DAY));
        assert!(is_over(now, at(now + 400 * DAY).as_ref(), DAY));
        assert!(is_over(now, Some(&"nonsense".into()), DAY));
    }

    #[test]
    fn nobody_looks_without_a_source() {
        let updates = Updates::new(None, &HashMap::new());
        assert!(updates.source.is_none() && updates.on);
        let off = HashMap::from([(SETTING.to_owned(), "off".to_owned())]);
        assert!(!Updates::new(None, &off).on);
    }
}
