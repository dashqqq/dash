//! Whether the graphics card draws websites, and starting dash again for that to count.

use std::{
    collections::HashMap,
    sync::OnceLock,
    time::{Duration, Instant},
};

use gpui::{Context, Window, prelude::*};

use super::{
    BrowserWindow, Notice,
    settings::{Section, section, warning_line},
};
use crate::{
    Action,
    controls::{switch, text_button},
    theme::Theme,
};

/// Kept as "off" by those who turned it off.
pub const SETTING: &str = "graphics-card";
/// The tabs come back this once, whatever dash usually starts with.
const AGAIN: &str = "starts-again";
/// The suggestion was seen.
const SUGGESTED: &str = "graphics-suggested";

/// So many failures in this time are more than bad luck.
const MANY: usize = 3;
const WITHIN: Duration = Duration::from_secs(10 * 60);

pub(super) const SUGGESTION: &str = "What draws websites has failed several times. If pages \
                                     flicker or stay black, turn off the graphics card for them.";
const PRIVATE: &str = "Close your private windows first. Their tabs could not come back.";
const NOT_USED: &str = "The graphics card is not being used for websites right now, although this \
                        is on.";

const NAME: &str = "Use the graphics card for websites";

/// What the engine was started with. It reads that only once.
static IN_FORCE: OnceLock<bool> = OnceLock::new();

/// For the start of the engine.
pub fn wanted_at_start(setting: impl Fn(&str) -> Option<String>) -> bool {
    *IN_FORCE.get_or_init(|| is_wanted(setting(SETTING).as_deref()))
}

fn is_wanted(setting: Option<&str>) -> bool {
    setting != Some("off")
}

#[derive(Default)]
pub(super) struct Graphics {
    wanted: bool,
    /// Whether the engine really uses it. `None` before the first page.
    pub card: Option<bool>,
    failures: Vec<Instant>,
    suggested: bool,
    /// The window closes because dash is to start again.
    pub restarts: bool,
    /// Restarting is not possible because of private windows.
    refused: bool,
}

impl Graphics {
    pub fn new(settings: &HashMap<String, String>) -> Self {
        let get = |name: &str| settings.get(name).map(String::as_str);
        Self {
            wanted: is_wanted(get(SETTING)),
            suggested: get(SUGGESTED).is_some(),
            ..Self::default()
        }
    }

    fn in_force() -> bool {
        IN_FORCE.get().copied().unwrap_or(true)
    }

    /// Whether this failure is the one after which to say something.
    fn is_too_much(&mut self, now: Instant) -> bool {
        self.failures
            .retain(|&failure| now.duration_since(failure) < WITHIN);
        self.failures.push(now);
        self.failures.len() >= MANY && self.wanted && Self::in_force() && !self.suggested
    }
}

/// What a restart cuts off for a moment or for good, for the bar that asks.
fn ends_text(calls: &[&str], downloads: &[String]) -> String {
    let more = |count: usize, one: &str, many: &str| match count {
        0 | 1 => String::new(),
        2 => format!(" and 1 other {one}"),
        count => format!(" and {} other {many}", count - 1),
    };
    let mut text = String::new();
    if let Some(call) = calls.first() {
        let others = more(calls.len(), "tab", "tabs");
        text += &format!("The call or recording in “{call}”{others} would end. ");
    }
    if let Some(name) = downloads.first() {
        let others = more(downloads.len(), "download", "downloads");
        text += &format!("“{name}”{others} would pause and go on afterwards. ");
    }
    text
}

impl BrowserWindow {
    pub(super) fn use_graphics_card(&mut self, on: bool, cx: &mut Context<Self>) {
        self.graphics.wanted = on;
        self.graphics.refused = false;
        self.save_setting(SETTING, if on { "on" } else { "off" });
        cx.notify();
    }

    pub(super) fn graphics_failed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        tracing::warn!("the graphics process of the engine failed");
        // Another question goes first. The next failure is soon enough.
        if self.private || self.notice.is_some() || !self.graphics.is_too_much(Instant::now()) {
            return;
        }
        self.graphics.suggested = true;
        self.save_setting(SUGGESTED, "yes");
        self.notice = Some(Notice::Graphics);
        self.place_page(window, cx);
        cx.notify();
    }

    /// How it stands, for the tests.
    pub fn describe_graphics(&self) -> String {
        let seen = match self.graphics.card {
            Some(true) => "used",
            Some(false) => "not used",
            None => "unknown",
        };
        format!(
            "card {} {} {seen}",
            self.graphics.wanted,
            Graphics::in_force()
        )
    }

    pub(super) fn show_graphics(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_screen(super::library::Screen::Settings, window, cx);
        self.show_section(Section::Memory, window, cx);
        self.reveal_row(NAME, window, cx);
    }

    /// Whether dash was started by "Restart now". Only true once.
    pub(super) fn starts_again(&mut self) -> bool {
        let again = !self.private && self.settings.get(AGAIN).is_some_and(|it| it == "yes");
        if again {
            self.save_setting(AGAIN, "no");
        }
        again
    }

    /// The answer to `Action::AskRestart`.
    pub fn restart(&mut self, private: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.graphics.refused = private;
        if !private {
            self.graphics.restarts = true;
            self.quit(window, cx);
        } else {
            self.update_must_wait(window, cx);
        }
        cx.notify();
    }

    /// Nothing can stop the window from closing any more.
    pub(super) fn will_start_again(&mut self) {
        if self.graphics.restarts {
            self.save_setting(AGAIN, "yes");
            self.send(match self.updates.installs {
                true => Action::Install,
                false => Action::StartAgain,
            });
        }
    }

    /// What a restart interrupts, besides what closing the window would lose as well.
    pub(super) fn restart_ends(&self) -> String {
        if !self.graphics.restarts {
            return String::new();
        }
        let calls = self.tabs.list().iter();
        let calls = calls.filter(|tab| tab.capture().is_any());
        let calls: Vec<&str> = calls.map(super::tab_label).collect();
        ends_text(&calls, &self.downloads.that_go_on())
    }

    pub(super) fn graphics_section(
        &self,
        theme: &'static Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let on = self.graphics.wanted;
        let changed = on != Graphics::in_force();
        let about = "Turn off only if pages flicker or stay black.";
        section("Graphics", theme)
            .child(
                self.row(NAME, about, theme, cx).child(
                    switch("graphics-card", NAME, on, theme)
                        .on_click(Self::on_click(cx, move |this, _, cx| {
                            this.use_graphics_card(!on, cx)
                        })),
                ),
            )
            .when(!changed && on && self.graphics.card == Some(false), |it| {
                it.child(warning_line(NOT_USED, theme))
            })
            .when(changed, |it| {
                let row = self.row(
                    "This counts after a restart",
                    "Your tabs come back.",
                    theme,
                    cx,
                );
                it.child(
                    row.child(text_button("restart", "Restart now", theme).on_click(
                        Self::on_click(cx, |this, _, _| {
                            this.send(Action::AskRestart(this.host));
                        }),
                    )),
                )
                .when(self.graphics.refused, |it| {
                    it.child(warning_line(PRIVATE, theme))
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_off_turns_it_off() {
        assert!(is_wanted(None));
        assert!(is_wanted(Some("on")));
        assert!(!is_wanted(Some("off")));
    }

    #[test]
    fn it_is_suggested_only_after_several_failures_close_together() {
        let mut graphics = Graphics::new(&HashMap::new());
        let start = Instant::now();
        let apart = WITHIN / 2;
        // Never three in ten minutes.
        for number in 0..6 {
            assert!(!graphics.is_too_much(start + apart * number));
        }
        let later = start + WITHIN * 10;
        let soon = Duration::from_secs(5);
        assert!(!graphics.is_too_much(later));
        assert!(!graphics.is_too_much(later + soon));
        assert!(graphics.is_too_much(later + soon * 2));
        graphics.suggested = true;
        assert!(!graphics.is_too_much(later + soon * 3));
    }

    #[test]
    fn it_says_what_a_restart_interrupts() {
        assert_eq!(ends_text(&[], &[]), "");
        assert_eq!(
            ends_text(&["Meeting"], &["film.mp4".into(), "a.zip".into()]),
            "The call or recording in “Meeting” would end. “film.mp4” and 1 other download would \
             pause and go on afterwards. "
        );
    }
}
