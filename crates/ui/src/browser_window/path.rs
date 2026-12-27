//! "Why won't it load?": the way from this PC to a site, with the broken step marked.
//!
//! The work is done by the `netcheck` crate on a thread of its own, and only after a click.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use futures::{StreamExt, channel::mpsc};
use gpui::{
    AnyElement, ClipboardItem, Context, FontWeight, Rgba, Role, SharedString, Task, Window, div,
    prelude::*, px,
};
use netcheck::{Event, Finding, OTHER_SERVICE, Other, State, Step, Stop, Target, Verdict};
use tabs::TabId;

use super::{BrowserEvent, BrowserWindow, library::Screen};
use crate::{
    commands::Command,
    controls::{icon, main_button, quiet_button, text_button, title as page_title},
    icons, motion,
    theme::{self, Theme},
    until_free,
};

/// What another name service says.
enum Asked {
    /// The user has not agreed.
    No,
    Waiting,
    Said(Other),
}

pub(super) struct Path {
    /// The tab whose site this is about.
    tab: TabId,
    target: Target,
    now: Option<Step>,
    found: Vec<Finding>,
    verdict: Option<Verdict>,
    asked: Asked,
    details: bool,
    stop: Stop,
    _listening: Task<()>,
}

impl Drop for Path {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Path {
    /// For someone who helps. Everything in it is about this PC's network and this site.
    fn report(&self) -> String {
        let port = self.target.port;
        let mut lines = vec![format!(
            "dash network check: {}, port {port}",
            self.target.host
        )];
        for it in &self.found {
            let state = match it.state {
                State::Good => "ok",
                State::Unsure => "odd",
                State::Broken => "BROKEN",
                State::Skipped => "skipped",
            };
            let mut line = format!("{} [{state}] {}", it.step.title(), it.note);
            if !it.detail.is_empty() {
                line += &format!("\n    {}", it.detail.replace('\n', "\n    "));
            }
            lines.push(line);
        }
        if let Asked::Said(other) = &self.asked {
            lines.push(format!("{}: {other:?}", OTHER_SERVICE.1));
        }
        if let Some(verdict) = &self.verdict {
            lines.push(format!("{}. {}", verdict.title, verdict.answer));
        }
        lines.join("\n")
    }

    /// For tests.
    pub fn summary(&self) -> String {
        let marks: String = self
            .found
            .iter()
            .map(|it| match it.state {
                State::Good => '+',
                State::Unsure => '?',
                State::Broken => 'x',
                State::Skipped => '-',
            })
            .collect();
        let at = self.verdict.as_ref().and_then(|it| it.at);
        let other = match &self.asked {
            Asked::Said(other) => format!(" {other:?}"),
            _ => String::new(),
        };
        format!("{marks} {at:?}{other}")
    }
}

impl BrowserWindow {
    /// For the selected tab: on its error page, or for a page that is there, on a page of
    /// its own.
    pub(super) fn find_out_why(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = match &self.path {
            // Once more, from the page with the result.
            Some(path) if self.screen() == Some(Screen::Path) => path.tab,
            _ => self.tabs.active().id,
        };
        let Some(target) = self.tabs.get(id).and_then(|tab| Target::of(&tab.url)) else {
            return;
        };
        if self.problem().is_none() {
            self.open_screen(Screen::Path, window, cx);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (sender, mut events) = mpsc::unbounded();
        let (asked, stopped) = (target.clone(), stop.clone());
        let started = std::thread::Builder::new()
            .name("network check".into())
            .spawn(move || {
                netcheck::check(&asked, &stopped, |event| {
                    // The window may be gone. The flag ends the rest.
                    let _ = sender.unbounded_send(event);
                });
            });
        if let Err(error) = started {
            tracing::error!(%error, "the network check did not start");
            return;
        }
        let listening = cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.next().await {
                until_free(cx.window_handle(), cx).await;
                let _ = this.update(cx, |this, cx| this.path_event(event, cx));
            }
        });
        self.path = Some(Path {
            tab: id,
            target,
            now: None,
            found: Vec::new(),
            verdict: None,
            asked: Asked::No,
            details: false,
            stop,
            _listening: listening,
        });
        cx.notify();
    }

    fn path_event(&mut self, event: Event, cx: &mut Context<Self>) {
        let Some(path) = &mut self.path else { return };
        match event {
            Event::Began(step) => path.now = Some(step),
            Event::Found(finding) => path.found.push(finding),
            Event::Done(verdict) => {
                path.now = None;
                path.verdict = Some(verdict);
                cx.emit(BrowserEvent::PathKnown(path.summary()));
            }
        }
        cx.notify();
    }

    /// The user agreed to ask this other company.
    pub(super) fn ask_other_service(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.as_mut() else {
            return;
        };
        if path.verdict.is_none() || !matches!(path.asked, Asked::No) {
            return;
        }
        path.asked = Asked::Waiting;
        let host = path.target.host.clone();
        let work = cx.background_executor();
        let answer = work.spawn(async move { netcheck::compare(&host) });
        path._listening = cx.spawn_in(window, async move |this, cx| {
            let other = answer.await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(path) = &mut this.path {
                    path.asked = Asked::Said(other);
                    cx.emit(BrowserEvent::PathKnown(path.summary()));
                    cx.notify();
                }
            });
        });
        cx.notify();
    }

    /// A page that arrived, or another one, needs no answer.
    pub(super) fn forget_path(&mut self, tab: TabId) {
        let shown = self.library.shows(Screen::Path);
        if !shown && self.path.as_ref().is_some_and(|path| path.tab == tab) {
            self.path = None;
        }
    }

    pub(super) fn copy_path(&self, cx: &mut Context<Self>) {
        if let Some(path) = &self.path {
            cx.write_to_clipboard(ClipboardItem::new_string(path.report()));
        }
    }

    // How it looks

    /// What the check found out, for the head of the error page. It knows more than the
    /// engine's own reason.
    pub(super) fn path_verdict(&self) -> Option<&Verdict> {
        let path = self.path.as_ref()?;
        (path.tab == self.tabs.active().id).then_some(path.verdict.as_ref()?)
    }

    /// Under the error page of a tab, once the user has asked.
    pub(super) fn path_below(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let path = self.path.as_ref()?;
        (path.tab == self.tabs.active().id).then(|| self.path_view(path, theme, window, cx))
    }

    /// A page of its own, opened from the menu.
    pub(super) fn path_page(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content = match &self.path {
            Some(path) => {
                let about = format!("The way from this PC to {}", path.target.host);
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::SPACE_4)
                    .child(div().text_color(theme.muted).child(about))
                    .child(self.path_view(path, theme, window, cx))
            }
            None => div()
                .text_color(theme.muted)
                .child("Open a site, then choose this in the menu."),
        };
        let smooth = self.library.place(Screen::Path, None);
        smooth.step(window);
        let page = div()
            .id("path-page")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(smooth.handle())
            .child(
                div()
                    .w_full()
                    .max_w(px(520.) + theme::SPACE_6 * 2.)
                    .mx_auto()
                    .p(theme::SPACE_6)
                    .flex()
                    .flex_col()
                    .gap(theme::SPACE_3)
                    .child(page_title("Why won't it load?", theme))
                    .child(content),
            );
        div()
            .relative()
            .size_full()
            .child(page)
            .child(smooth.bar(theme))
            .into_any_element()
    }

    fn path_view(
        &self,
        path: &Path,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let steps = Step::ALL.into_iter().enumerate().map(|(index, step)| {
            let found = path.found.iter().find(|finding| finding.step == step);
            let blamed = path.verdict.as_ref().is_some_and(|it| it.at == Some(step));
            let last = index + 1 == Step::ALL.len();
            step_line(
                step,
                found,
                path.now == Some(step),
                blamed,
                last,
                theme,
                window,
            )
        });
        let steps: Vec<_> = steps.collect();
        let answer = path
            .verdict
            .as_ref()
            .and_then(|it| self.path_answer(path, it, theme, cx));
        let more = path.verdict.is_some();
        let more = more.then(|| self.path_more(path, theme, cx));
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::SPACE_4)
            // First what to do. The steps are the reason for it.
            .children(answer)
            .child(
                div()
                    .id("path")
                    .role(Role::List)
                    .aria_label("Steps on the way to the site")
                    .flex()
                    .flex_col()
                    .children(steps),
            )
            .children(more)
            .when(path.details, |view| {
                view.child(
                    div()
                        .id("path-details")
                        .p(theme::SPACE_3)
                        .rounded(theme.shape.radius)
                        .bg(theme.raised)
                        .text_size(theme::TEXT_SMALL)
                        .children(
                            path.report()
                                .lines()
                                .map(|line| div().child(line.to_owned()))
                                .collect::<Vec<_>>(),
                        ),
                )
            })
            .into_any_element()
    }

    fn path_answer(
        &self,
        path: &Path,
        verdict: &Verdict,
        theme: &'static Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let other: Option<AnyElement> = match &path.asked {
            Asked::No if verdict.ask_other => Some(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(theme::SPACE_2)
                    .child(div().text_color(theme.muted).child(format!(
                        "dash can ask another name service whether it knows this site. {} would \
                         learn its name.",
                        OTHER_SERVICE.1
                    )))
                    .child(
                        text_button("ask-other", "Ask it", theme)
                            .on_click(Self::on_click(cx, |this, window, cx| {
                                this.ask_other_service(window, cx)
                            })),
                    )
                    .into_any_element(),
            ),
            Asked::No => None,
            Asked::Waiting => Some(
                div()
                    .text_color(theme.muted)
                    .child("Asking…")
                    .into_any_element(),
            ),
            Asked::Said(other) => {
                let own = path.found.iter();
                let own = own
                    .filter(|it| it.step == Step::Dns)
                    .any(|it| it.state == State::Good);
                Some(div().child(other.explain(own)).into_any_element())
            }
        };
        let again = self.screen() == Some(Screen::Path);
        let has_other = other.is_some();
        let view = div()
            .flex()
            .flex_col()
            .gap(theme::SPACE_2)
            // The error page has said it at its head.
            .when(again, |view| {
                view.child(
                    div()
                        .id("path-answer")
                        .role(Role::Alert)
                        .aria_label(format!(
                            "{}. {} {}",
                            verdict.title, verdict.answer, verdict.fix
                        ))
                        .flex()
                        .flex_col()
                        .gap(theme::SPACE_2)
                        .child(
                            div()
                                .text_size(theme::TEXT_HEADING)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(verdict.title),
                        )
                        .child(div().text_color(theme.muted).child(verdict.answer.clone()))
                        .child(verdict.fix.clone()),
                )
            })
            .children(other)
            .when(again, |view| {
                let again = main_button("path-again", "Check again", theme);
                view.child(div().flex().child(again.on_click(Self::on_click(
                    cx,
                    |this, window, cx| {
                        this.run(Command::WhyNot, window, cx);
                    },
                ))))
            })
            .into_any_element();
        (again || has_other).then_some(view)
    }

    /// For someone who helps, so below everything else.
    fn path_more(&self, path: &Path, theme: &'static Theme, cx: &mut Context<Self>) -> AnyElement {
        let on = |id, label: &'static str| quiet_button(id, label, theme);
        let details = if path.details {
            "Hide the measurements"
        } else {
            "Show the measurements"
        };
        div()
            .flex()
            .gap(theme::SPACE_1)
            // The words start where the text above them starts.
            .ml(-theme::SPACE_3)
            .child(
                on("path-more", details).on_click(Self::on_click(cx, |this, _, cx| {
                    if let Some(path) = &mut this.path {
                        path.details = !path.details;
                    }
                    cx.notify();
                })),
            )
            .child(
                on("path-copy", "Copy them")
                    .on_click(Self::on_click(cx, |this, _, cx| this.copy_path(cx))),
            )
            .into_any_element()
    }
}

/// A dot on the way, its name and what is there.
fn step_line(
    step: Step,
    found: Option<&Finding>,
    running: bool,
    blamed: bool,
    last: bool,
    theme: &'static Theme,
    window: &Window,
) -> AnyElement {
    const DOT: f32 = 20.;
    let seen = motion::to(
        window,
        ("path-step", step as usize),
        f32::from(found.is_some()),
        motion::PANEL,
    );
    let state = found.map(|finding| finding.state);
    let bad = blamed || state == Some(State::Broken);
    let plate: Rgba = match state {
        _ if blamed => theme.danger,
        Some(State::Good) => theme.selected,
        _ => theme.hover,
    };
    let sign = match state {
        Some(State::Good) if !blamed => Some((icons::CHECK, theme.text)),
        Some(State::Broken) => Some((icons::CLOSE, if blamed { theme.page } else { theme.danger })),
        Some(State::Unsure) => Some((
            icons::WARNING,
            if blamed { theme.page } else { theme.warning },
        )),
        _ => None,
    };
    let note: SharedString = match found {
        Some(finding) => finding.note.clone().into(),
        None if running => "Checking…".into(),
        None => "".into(),
    };
    let name = step.title();
    div()
        .id(name)
        .role(Role::ListItem)
        .aria_label(format!("{name}: {note}"))
        .flex()
        .gap(theme::SPACE_3)
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .child(
                    div()
                        .size(px(DOT))
                        .flex_none()
                        .rounded(theme.shape.radius)
                        .bg(plate)
                        .flex()
                        .items_center()
                        .justify_center()
                        .children(sign.map(|(name, color)| icon(name, color))),
                )
                .when(!last, |rail| {
                    rail.child(div().w(px(2.)).flex_1().min_h(px(8.)).bg(theme.selected))
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .min_h(px(DOT))
                .pb(if last { px(0.) } else { theme::SPACE_3 })
                .flex()
                .flex_wrap()
                .gap_x(theme::SPACE_3)
                .child(
                    div()
                        .w(px(140.))
                        .flex_none()
                        .when(found.is_none() && !running, |text| {
                            text.text_color(theme.muted)
                        })
                        .when(bad, |text| text.font_weight(FontWeight::SEMIBOLD))
                        .child(name),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(160.))
                        .opacity(if running { 1. } else { seen })
                        .text_color(if bad { theme.text } else { theme.muted })
                        .child(note),
                ),
        )
        .into_any_element()
}
