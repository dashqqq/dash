//! dash's own pages for a page that did not load, and for the first start.

use engine::{EngineCommand, LoadProblem, ViewCommand};
use gpui::{AnyElement, Context, FontWeight, Pixels, Role, Window, div, prelude::*, px};
use tabs::TabId;

use super::{
    BrowserWindow,
    new_tab::stage_dot,
    settings::{LOOK_HEIGHT, card_dot, cards_in_rows},
};
use crate::{
    Action, address,
    commands::Command,
    companion::Kind,
    controls::{icon, main_button, quiet_button, text_button, title as page_title},
    icons,
    motion::{self, surface},
    theme::{self, Look, Theme},
};

const WELCOME: &str = "welcome";

fn text(problem: LoadProblem, host: &str) -> (&'static str, String) {
    let site = if host.is_empty() { "this site" } else { host };
    match problem {
        LoadProblem::Offline => (
            "You are offline",
            "This PC has no connection. Check the network cable or Wi-Fi, then try again.".into(),
        ),
        LoadProblem::NotFound => (
            "This site was not found",
            format!(
                "There is no server called {site}. Check the address for a typing mistake. If \
                 it is right, your network's name service may not be working."
            ),
        ),
        LoadProblem::Refused => (
            "This site cannot be reached",
            format!("{site} did not accept the connection. It may be down for a while."),
        ),
        LoadProblem::Interrupted => (
            "The connection was lost",
            format!("{site} took too long to answer, or the connection broke."),
        ),
        LoadProblem::Answer(404 | 410) => (
            "This page is not there",
            format!("{site} has no page at this address. It may have moved."),
        ),
        LoadProblem::Answer(number) => (
            "This site has a problem",
            format!("{site} answered with error {number} and sent no page. Try again later."),
        ),
        LoadProblem::Circles => (
            "This site goes in circles",
            format!(
                "{site} sends dash from one address to the next without an end. Deleting what \
                 this site saved often helps."
            ),
        ),
        LoadProblem::Nonsense => (
            "This site gave no proper answer",
            format!("{site} sent nothing that dash can show. Try again later."),
        ),
        LoadProblem::Blocked => (
            "The ad blocker stopped this page",
            "To see it anyway, turn the ad blocker off for this site in the menu.".into(),
        ),
        LoadProblem::Other => (
            "This page could not be opened",
            format!(
                "Something went wrong between dash and {site}. Check the address, or try again."
            ),
        ),
        LoadProblem::Certificate => (
            "dash cannot tell whether this is the real site",
            format!(
                "The certificate of {site} is not valid. Someone could be reading or changing \
                 what you send. If this is a site you know, a wrong date on this PC can also be \
                 the cause."
            ),
        ),
    }
}

impl BrowserWindow {
    /// A page did not load. Without a known reason the engine's own page stays.
    pub(super) fn load_failed(
        &mut self,
        id: TabId,
        problem: Option<LoadProblem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(live) = self.live.get_mut(&id) else {
            return;
        };
        let host = match problem {
            Some(LoadProblem::Certificate) => &live.untrusted,
            _ => "",
        };
        // The user wanted to see the engine's own warning.
        if self.warning_wanted.contains(host) {
            return;
        }
        live.problem = problem;
        if problem.is_some() && self.tabs.active().id == id {
            self.command_page(id, ViewCommand::SetVisible(false));
            if self.page_has_focus {
                self.take_focus(window, cx);
                window.focus(&self.library.page, cx);
            }
        }
    }

    /// A real page has arrived.
    pub(super) fn problem_over(&mut self, id: TabId) {
        self.forget_path(id);
        let Some(live) = self.live.get_mut(&id) else {
            return;
        };
        if live.problem.take().is_some() && self.tabs.active().id == id {
            self.command_page(id, ViewCommand::SetVisible(true));
        }
    }

    pub(super) fn problem(&self) -> Option<LoadProblem> {
        self.active_live()?.problem
    }

    /// The engine explains the danger, and only there the user can go on.
    pub(super) fn show_certificate_warning(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.tabs.active().id;
        let Some(live) = self.live.get_mut(&id) else {
            return;
        };
        let host = live.untrusted.clone();
        if live.problem != Some(LoadProblem::Certificate) || host.is_empty() {
            return;
        }
        live.problem = None;
        self.warning_wanted.insert(host.clone());
        self.send(Action::Engine(EngineCommand::ShowCertificateWarning(host)));
        self.load_again();
        self.command_page(id, ViewCommand::SetVisible(true));
        self.focus_page(window, cx);
    }

    /// For a page that never arrived.
    pub(super) fn load_again(&self) {
        let tab = self.tabs.active();
        self.command_page(tab.id, ViewCommand::Navigate(tab.url.clone()));
    }

    /// The parts of the page that takes the place of one that did not load.
    pub(super) fn problem_page(
        &self,
        problem: LoadProblem,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let live = self.active_live();
        let url = &self.tabs.active().url;
        let host = match (problem, live) {
            (LoadProblem::Certificate, Some(live)) => &live.untrusted,
            _ => address::authority(url),
        };
        let (mut title, mut about) = text(problem, host);
        // One explanation at a time: what the check found takes the place of the guess.
        let mut fix = None;
        if let Some(verdict) = self.path_verdict() {
            title = verdict.title;
            about.clone_from(&verdict.answer);
            fix = Some(verdict.fix.clone());
        }
        let said = [Some(title), Some(&about), fix.as_deref()];
        let said = said.into_iter().flatten().collect::<Vec<_>>().join(". ");
        let certificate = problem == LoadProblem::Certificate;
        let loading = live.is_some_and(|live| live.loading);
        let command = |id, label, command, cx: &mut Context<Self>| {
            text_button(id, label, theme).on_click(Self::on_click(cx, move |this, window, cx| {
                this.run(command, window, cx);
            }))
        };
        let label = if loading { "Trying…" } else { "Try again" };
        let retry = main_button("retry", label, theme)
            .on_click(Self::on_click(cx, move |this, window, cx| {
                this.run(Command::Reload, window, cx)
            }));
        let back = command("go-back", "Go back", Command::Back, cx);
        let can_go_back = self.tabs.can_step(false);
        let path = self.path_below(theme, window, cx);
        let why = path.is_none().then(|| {
            quiet_button("why", "Find out why", theme)
                .on_click(Self::on_click(cx, |this, window, cx| {
                    this.run(Command::WhyNot, window, cx)
                }))
        });
        let page = div()
            .w_full()
            .max_w(px(520.))
            .mx_auto()
            .px(theme::SPACE_5)
            .py(theme::SPACE_6)
            .flex()
            .flex_col()
            .gap(theme::SPACE_4)
            .when(certificate, |page| {
                page.child(crate::controls::icon(icons::WARNING, theme.warning))
            })
            .child(
                div()
                    .id("problem")
                    .role(Role::Alert)
                    .aria_label(said)
                    .child(page_title(title, theme)),
            )
            .child(div().text_color(theme.muted).child(about))
            .children(fix.map(|fix| div().child(fix)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(theme::SPACE_2)
                    .child(retry)
                    .when(can_go_back, |row| row.child(back))
                    .children(why)
                    .when(certificate, |row| {
                        row.child(
                            quiet_button("show-warning", "See the details", theme).on_click(
                                Self::on_click(cx, |this, window, cx| {
                                    this.show_certificate_warning(window, cx);
                                }),
                            ),
                        )
                    }),
            )
            .children(path);
        // In the middle, or from the top if the window is too low for it.
        let smooth = &self.library.problem_scroll;
        smooth.step(window);
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id("problem-page")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(smooth.handle())
                    .flex()
                    .flex_col()
                    .child(div().flex_1())
                    .child(page.flex_none())
                    .child(div().flex_1()),
            )
            .child(smooth.bar(theme))
            .into_any_element()
    }

    // The first start

    pub(super) fn shows_welcome(&self) -> bool {
        !self.private && !self.settings.contains_key(WELCOME)
    }

    pub(super) fn end_welcome(&mut self) {
        if self.shows_welcome() {
            self.save_setting(WELCOME, "seen");
        }
    }

    /// Where its panel is in the page area. The companion stands on it.
    pub(super) fn welcome_place(&self, window: &Window) -> Panel {
        let (width, height) = self.page_area(window);
        Panel::in_area(width, height)
    }

    /// Three short steps, and what everybody should know at the foot of each.
    pub(super) fn welcome(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let place = self.welcome_place(window);
        let step = self.choices.step.min(STEPS - 1);
        let facts = self.choices.facts;
        let (title, about) = match (facts, step) {
            (true, _) => ("What Microsoft receives", ""),
            (_, 0) => (
                "Choose a companion",
                "It lives beside your tabs, brings your downloads and looks after memory.",
            ),
            (_, 1) => (
                "Choose a look",
                "You can change it at any time in Settings.",
            ),
            (_, ADS) => (
                "Block ads and trackers?",
                "With uBlock Origin Lite, a free blocker by Raymond Hill and others.",
            ),
            _ => self.moving.head(),
        };
        let inside = match (facts, step) {
            (true, _) => self.welcome_facts(theme).into_any_element(),
            (_, 0) => {
                let (width, height) = place.half(theme);
                let dot = card_dot(width, height);
                let rows = Kind::ALL.chunks(2).map(|kinds| {
                    let cards = kinds.iter().map(|&kind| {
                        self.companion_card(kind, dot, Some(height), theme, window, cx)
                            .into_any_element()
                    });
                    div()
                        .flex()
                        .gap(theme::SPACE_2)
                        .children(cards.collect::<Vec<_>>())
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::SPACE_2)
                    .children(rows.collect::<Vec<_>>())
                    .into_any_element()
            }
            (_, 1) => {
                let cards = Look::FIRST.into_iter();
                let cards: Vec<_> = cards
                    .map(|look| {
                        let height = (place.half(theme).1 - LOOK_WORDS).max(LOOK_HEIGHT);
                        self.look_card(look, height, None, theme, window, cx)
                            .into_any_element()
                    })
                    .collect();
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::SPACE_2)
                    .children(cards_in_rows(cards, 3))
                    .into_any_element()
            }
            (_, ADS) => self.ads_choice(theme, window, cx).into_any_element(),
            _ => div()
                .flex()
                .flex_col()
                .gap(theme::SPACE_3)
                .children(self.ads_state(theme, cx))
                .child(self.moving_view(theme, window, cx))
                .into_any_element(),
        };
        let go = |to: usize| {
            move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.choices.facts = false;
                this.choices.step = to;
                if to == STEPS - 1 {
                    this.look_for_browsers(window, cx);
                }
                window.focus(&this.library.page, cx);
            }
        };
        let end = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.end_welcome();
            this.focus_tab(window, cx);
        };
        let marks = (0..STEPS).map(|index| {
            let on = f32::from(index == step);
            let on = motion::to(window, ("step", index), on, motion::MARK).clamp(0., 1.);
            div()
                .h(px(6.))
                .w(px(6. + 14. * on))
                .rounded(theme.shape.small.min(px(3.)))
                .bg(theme::mix(theme.border, theme.accent, on))
        });
        let marks: Vec<_> = marks.collect();
        let buttons = div()
            .flex_none()
            .h(px(44.))
            .flex()
            .items_center()
            .gap(theme::SPACE_2)
            .child(
                div()
                    .id("steps")
                    .role(Role::Group)
                    .aria_label(format!("Step {} of {STEPS}", step + 1))
                    .flex_1()
                    .flex()
                    .gap(px(5.))
                    .children(marks),
            )
            .when(facts, |row| {
                row.child(
                    main_button("facts-end", "Back", theme).on_click(Self::on_click(cx, go(step))),
                )
            })
            .when(!facts, |row| {
                let last = step == STEPS - 1;
                row.when(!last, |row| {
                    row.child(
                        quiet_button("welcome-skip", "Skip", theme)
                            .on_click(Self::on_click(cx, end)),
                    )
                })
                .when(step > 0, |row| {
                    row.child(
                        text_button("welcome-back", "Back", theme)
                            .on_click(Self::on_click(cx, go(step.saturating_sub(1)))),
                    )
                })
                .child(if last && self.moving_waits() {
                    // Bringing it over is what this step is for.
                    text_button("welcome-later", "Skip", theme).on_click(Self::on_click(cx, end))
                } else if last {
                    main_button("welcome-end", "Start browsing", theme)
                        .on_click(Self::on_click(cx, end))
                } else {
                    let next = go(step + 1);
                    main_button("welcome-next", "Next", theme).on_click(Self::on_click(
                        cx,
                        move |this, window, cx| {
                            if step == ADS {
                                this.answer_ads(cx);
                            }
                            next(this, window, cx);
                        },
                    ))
                })
            });
        let smooth = &self.library.welcome_scroll;
        smooth.step(window);
        // Microsoft asks for this notice while its SmartScreen is on.
        let notice = div()
            .flex_none()
            .pt(theme::SPACE_2)
            .border_t_1()
            .border_color(theme.border)
            .flex()
            .items_center()
            .gap(theme::SPACE_3)
            .text_size(theme::TEXT_SMALL)
            .text_color(theme.muted)
            .child(div().flex_1().min_w_0().child(
                "dash collects nothing about you and needs no account. To warn about dangerous \
                 sites and files, Microsoft is told which addresses you open and what you \
                 download.",
            ))
            .when(!facts, |row| {
                row.child(
                    quiet_button("welcome-details", "Details", theme)
                        .text_color(theme.accent)
                        .on_click(Self::on_click(cx, |this, _, _| this.choices.facts = true)),
                )
            });
        div()
            .id("welcome")
            .role(Role::Group)
            .aria_label(title)
            .absolute()
            .left(place.left)
            .top(place.top)
            .w(place.width)
            .h(place.height)
            .p(theme::SPACE_4)
            .flex()
            .flex_col()
            .gap(theme::SPACE_3)
            .rounded(theme.shape.large)
            .bg(theme.page)
            .border(theme.shape.edge)
            .border_color(theme.border)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(theme::SPACE_3)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(page_title(title, theme))
                            .when(!about.is_empty(), |head| {
                                head.child(div().text_color(theme.muted).child(about))
                            }),
                    )
                    .when(step == 1 && !facts, |head| {
                        head.child(self.side_choice(theme, cx))
                    }),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("welcome-step")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(smooth.handle())
                            .flex()
                            .flex_col()
                            // This list can be longer than the panel, and the bar lies over it.
                            .when(step == STEPS - 1 && !facts, |list| list.pr(theme::SPACE_3))
                            .child(inside),
                    )
                    .child(smooth.bar(theme)),
            )
            .child(buttons)
            .child(notice)
            .into_any_element()
    }

    /// Whether to block ads. Nothing is downloaded before the user goes on from here.
    fn ads_choice(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let card = |yes: bool, title: &'static str, about: &'static str| {
            let on = self.choices.ads == yes;
            let part = motion::to(
                window,
                ("ads", usize::from(yes)),
                f32::from(on),
                motion::MARK,
            );
            let sign = if yes {
                icons::SHIELD
            } else {
                icons::SHIELD_OFF
            };
            div()
                .id(if yes { "ads-yes" } else { "ads-no" })
                .role(Role::RadioButton)
                .aria_label(format!("{title}. {about}"))
                .aria_selected(on)
                .relative()
                .w_full()
                .p(theme::SPACE_3)
                .flex()
                .items_center()
                .gap(theme::SPACE_3)
                .rounded(theme.shape.large)
                .tab_index(0)
                .border_2()
                .border_color(gpui::Rgba {
                    a: part.clamp(0., 1.),
                    ..theme.accent
                })
                .focus_visible(|card| card.border_color(theme.text))
                .child(surface(theme.hover, theme.selected, theme.shape.large).grow(px(2.)))
                .child(icon(sign, if on { theme.accent } else { theme.muted }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(div().text_color(theme.muted).child(about)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.choices.ads = yes;
                    cx.notify();
                }))
        };
        div()
            .flex()
            .flex_col()
            .gap(theme::SPACE_2)
            .child(card(
                true,
                "Yes, block them",
                "\"Next\" downloads 9 MB from uBlock's official page on GitHub. dash checks that \
                 it is exactly the file it was tested with.",
            ))
            .child(card(
                false,
                "No, leave pages as they are",
                "You can turn it on at any time in Settings.",
            ))
            .child(
                div()
                    .pt(theme::SPACE_1)
                    .text_size(theme::TEXT_SMALL)
                    .text_color(theme.muted)
                    .child(
                        "github.com/uBlockOrigin/uBOL-home. Licence: GPL-3.0. It is not part of dash.",
                    ),
            )
    }

    /// What came of the answer, on the step after it.
    fn ads_state(
        &self,
        theme: &'static Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if !self.choices.ads_answered {
            return None;
        }
        let words = match self.blocker.trouble() {
            Some(trouble) => format!("Ad blocking is off. {trouble} It is in Settings too."),
            None => format!("Ad blocking: {}", self.blocker.status()),
        };
        let again = self.blocker.trouble().map(|_| {
            text_button("ads-again", "Try again", theme)
                .on_click(Self::on_click(cx, |this, _, cx| this.want_blocking(cx)))
        });
        Some(
            div()
                .id("ads-state")
                .role(Role::Status)
                .aria_label(words.clone())
                .flex()
                .items_center()
                .gap(theme::SPACE_2)
                .text_color(theme.muted)
                .child(icon(icons::SHIELD, theme.muted))
                .child(div().flex_1().min_w_0().child(words))
                .children(again),
        )
    }

    fn welcome_facts(&self, theme: &'static Theme) -> gpui::Div {
        let point = |title: &'static str, about: &'static str| {
            div()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(div().text_color(theme.muted).child(about))
        };
        div()
            .flex()
            .flex_col()
            .gap(theme::SPACE_4)
            .child(point(
                "Addresses and downloads",
                "Pages are shown by Microsoft WebView2. Its SmartScreen sends Microsoft addresses \
                 you open and details of downloads, and warns you if they are known to be \
                 dangerous.",
            ))
            .child(point(
                "How WebView2 works",
                "It also reports to Microsoft about itself, such as when it crashes. Windows \
                 settings for diagnostic data decide how much.",
            ))
            .child(point(
                "What stays here",
                "History, bookmarks and cookies are only on this PC. dash has no servers.",
            ))
            .child(point(
                "New versions",
                "Once a day dash looks for one on its page at GitHub, and sends nothing about you. \
                 You can turn this off in Settings.",
            ))
    }
}

/// The words below the picture of a theme, and what is around both.
const LOOK_WORDS: Pixels = px(62.);

/// How many first steps there are.
const STEPS: usize = 4;
/// Which of them asks about ads.
const ADS: usize = 2;

/// The panel of the first steps inside the page area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Panel {
    pub left: Pixels,
    pub top: Pixels,
    pub width: Pixels,
    pub height: Pixels,
    /// The size of the companion above it, if there is room.
    pub dot: Option<f32>,
}

impl Panel {
    const HIGHEST: Pixels = px(568.);
    /// The title, the buttons, the notice and what is between them.
    const AROUND: Pixels = px(222.);
    /// Everything can be reached in this much, by scrolling.
    const LOWEST: Pixels = px(400.);

    /// The size of a card if there are two rows of two.
    fn half(&self, theme: &Theme) -> (Pixels, Pixels) {
        // Its wide letters need another line for the notice.
        let more = if theme.shape.pixels { px(28.) } else { px(0.) };
        let wide = self.width - theme::SPACE_4 * 2. - px(2.) - theme::SPACE_2;
        let high = self.height - Self::AROUND - more - theme::SPACE_2;
        ((wide / 2.).floor(), (high / 2.).floor().max(px(96.)))
    }

    fn in_area(width: Pixels, height: Pixels) -> Self {
        let edge = theme::SPACE_3;
        let wide = (width - edge * 2.).clamp(px(160.), px(700.));
        let room = height - edge * 2.;
        // As high as the panel wants to be, or a lower one if that makes room.
        let dot = stage_dot(wide, room - Self::HIGHEST)
            .or(stage_dot(wide, room - Self::LOWEST).map(|_| 4.));
        let above = dot.map_or(px(0.), |dot| px(dot * 31.));
        let high = (room - above).min(Self::HIGHEST).max(px(120.));
        Self {
            left: (width - wide) / 2.,
            top: edge + above + ((room - above - high) / 2.).max(px(0.)),
            width: wide,
            height: high,
            dot,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_steps_fit_into_small_windows() {
        for (width, height, has_room) in [
            (500., 300., false),
            (700., 640., true),
            (2000., 1200., true),
        ] {
            let panel = Panel::in_area(px(width), px(height));
            assert!(panel.top + panel.height <= px(height));
            assert!(panel.left + panel.width <= px(width));
            assert_eq!(panel.dot.is_some(), has_room, "{width} {height}");
        }
    }

    #[test]
    fn each_problem_names_the_site_or_the_pc() {
        for problem in [
            LoadProblem::NotFound,
            LoadProblem::Refused,
            LoadProblem::Interrupted,
            LoadProblem::Certificate,
        ] {
            assert!(text(problem, "a.example").1.contains("a.example"));
            assert!(text(problem, "").1.contains("this site"));
        }
        assert!(text(LoadProblem::Offline, "").1.contains("This PC"));
    }
}
