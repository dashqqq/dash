//! What the agent's window looks like: the page, the companion above it, and beside it what
//! the agent does, with the questions and the three buttons that are always there.

use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use gpui::{
    AnyElement, App, Bounds, ClickEvent, ClipboardItem, Context, FontWeight, Pixels, Role,
    SharedString, Window, WindowControlArea, canvas, div, point, prelude::*, px, size,
};

use super::{AgentWindow, Mark as LineMark, PANEL, Question, SETTLED, State, policy::plain};
use crate::{
    address,
    commands::{NextControl, PreviousControl},
    controls::{icon, icon_button, main_button, quiet_button, text_button, title},
    icons,
    motion::{self, surface},
    security::{self, Mark, Security},
    theme::{self, Theme},
};

const TAB: Pixels = px(150.);

/// Where the page is.
pub(super) fn page_area(window: &Window, has_ledge: bool) -> Bounds<Pixels> {
    let ledge = if has_ledge {
        theme::LEDGE_HEIGHT
    } else {
        px(0.)
    };
    let (left, top) = (theme::PAGE_EDGE, theme::TOOLBAR_HEIGHT + ledge);
    let view = window.viewport_size();
    let width = (view.width - left - PANEL).max(px(1.));
    let height = (view.height - top - theme::PAGE_EDGE).max(px(1.));
    Bounds::new(point(left, top), size(width, height))
}

/// Where the buttons were drawn, for tests that press them.
#[derive(Clone, Default)]
pub(super) struct Places(Rc<RefCell<BTreeMap<&'static str, Bounds<Pixels>>>>);

impl Places {
    pub fn all(&self) -> Vec<(&'static str, Bounds<Pixels>)> {
        let places = self.0.borrow();
        places.iter().map(|(&name, &place)| (name, place)).collect()
    }

    fn note(&self, name: &'static str) -> impl IntoElement + use<> {
        let places = self.0.clone();
        let note = move |place: Bounds<Pixels>, _: &mut Window, _: &mut App| {
            places.borrow_mut().insert(name, place);
        };
        canvas(note, |_, (), _, _| {}).absolute().inset_0()
    }
}

/// A site's name, with the part that says who it is standing out.
fn site(name: &str) -> impl IntoElement + use<> {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .child(SharedString::from(name.to_owned()))
}

impl AgentWindow {
    fn toolbar(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id("toolbar")
            .flex_none()
            .h(theme::TOOLBAR_HEIGHT)
            .pl(theme::PAGE_EDGE)
            .flex()
            .items_center()
            .gap(theme::SPACE_2)
            .window_control_area(WindowControlArea::Drag)
            .child(self.address(theme))
            .children((self.pages.len() > 1).then(|| self.tabs(theme, cx)))
            .child(div().flex_1())
            .child(window_buttons(theme, window))
            .into_any_element()
    }

    /// The page's real address, never something typed. The user cannot change it here.
    fn address(&self, theme: &'static Theme) -> AnyElement {
        let field = div()
            .id("address")
            .role(Role::Group)
            .occlude()
            .h(theme::CONTROL)
            .w(px(420.))
            .min_w_0()
            .px(theme::SPACE_3)
            .flex()
            .items_center()
            .gap(theme::SPACE_2)
            .rounded(theme.shape.radius)
            .bg(theme.raised)
            .border(theme.field_edge())
            .border_color(theme.field_line());
        let Some(tab) = self.active.and_then(|view| self.tab(view)) else {
            let text = div().text_color(theme.muted).child("No page is open");
            return field.child(text).into_any_element();
        };
        let mark = security::mark(&tab.url, &tab.url, &tab.arrived, &self.warned);
        let security = match mark {
            Mark::Page(security) => security,
            Mark::Search => Security::Neutral,
        };
        let sign = match security {
            Security::Encrypted => Some((icons::LOCK, theme.muted)),
            Security::NotSecure | Security::BadCertificate => Some((icons::WARNING, theme.warning)),
            Security::Neutral | Security::Local => None,
        };
        let host = address::authority(&tab.url);
        let rest = tab.url.split_once(host).map_or("", |(_, rest)| rest);
        let label = security.label();
        field
            .aria_label(format!("Address: {}. {label}", tab.url))
            .children(sign.map(|(name, color)| icon(name, color)))
            .when(!label.is_empty(), |field| {
                field.child(div().flex_none().text_color(theme.warning).child(label))
            })
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .child(div().flex_none().child(site(host)))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(theme.muted)
                            .child(plain(rest, 200)),
                    ),
            )
            .into_any_element()
    }

    fn tabs(&self, theme: &'static Theme, cx: &mut Context<Self>) -> AnyElement {
        let tabs = self.pages.iter().map(|tab| {
            let id = tab.id;
            let is_active = self.active == Some(id);
            let name = if tab.title.is_empty() {
                plain(address::short(&tab.url), 40)
            } else {
                plain(&tab.title, 40)
            };
            div()
                .id(("tab", id.0 as usize))
                .role(Role::Tab)
                .aria_label(name.clone())
                .aria_selected(is_active)
                .tab_index(0)
                .occlude()
                .relative()
                .h(theme::CONTROL)
                .w(TAB)
                .min_w_0()
                .px(theme::SPACE_2)
                .flex()
                .items_center()
                .rounded(theme.shape.radius)
                .border_2()
                .border_color(gpui::transparent_black())
                .focus_visible(|tab| tab.border_color(theme.accent))
                .when(is_active, |tab| tab.bg(theme.selected))
                .child(surface(theme.hover, theme.selected, theme.shape.radius))
                .child(div().relative().truncate().child(name))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.select(id);
                    cx.notify();
                }))
        });
        div()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .gap(theme::SPACE_1)
            .children(tabs)
            .into_any_element()
    }

    /// Where the page will be. A page covers it.
    fn behind_page(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let area = self.page_area(window);
        let place = div()
            .absolute()
            .left(area.left())
            .top(area.top())
            .w(area.size.width)
            .h(area.size.height)
            .overflow_hidden()
            .rounded(theme.shape.large)
            .bg(theme.page)
            .when(theme.is_flat() || theme.shape.pixels, |area| {
                area.border(theme.shape.edge).border_color(theme.border)
            });
        if !self.pages.is_empty() {
            return place.into_any_element();
        }
        let line = |text: &'static str| {
            div()
                .flex()
                .gap(theme::SPACE_3)
                .child(icon(icons::CHECK, theme.accent))
                .child(div().flex_1().min_w_0().child(text))
        };
        let copy = cx.listener(|this, _: &ClickEvent, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(this.command.to_string()));
            this.copied = true;
            cx.notify();
        });
        let connect =
            div()
                .flex()
                .flex_col()
                .gap(theme::SPACE_3)
                .child(
                    div()
                        .text_size(theme::TEXT_HEADING)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Connect Claude Code"),
                )
                .child(div().text_color(theme.muted).child(
                    "Run this once in a terminal. After that, it finds this window by itself.",
                ))
                .child(
                    div()
                        .p(theme::SPACE_3)
                        .rounded(theme.shape.radius)
                        .bg(theme.raised)
                        .border(theme.shape.edge)
                        .border_color(theme.border)
                        .font_family("Consolas")
                        .child(self.command.clone()),
                )
                .child(
                    div().flex().child(
                        main_button(
                            "copy-command",
                            if self.copied { "Copied" } else { "Copy" },
                            theme,
                        )
                        .on_click(copy),
                    ),
                );
        let column = div()
            .w_full()
            .max_w(px(520.))
            .flex()
            .flex_col()
            .gap(theme::SPACE_5)
            .child(title("A window for your agent", theme))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::SPACE_2)
                    .child(line(
                        "It has its own empty profile, which is deleted when you close it.",
                    ))
                    .child(line(
                        "It cannot see your tabs, history, passwords or files.",
                    ))
                    .child(line(
                        "It asks you before it sends, buys, deletes or downloads anything, and before it \
                         types what the site itself did not show.",
                    ))
                    .child(
                        div()
                            .flex()
                            .gap(theme::SPACE_3)
                            .child(icon(icons::WARNING, theme.warning))
                            .child(div().flex_1().min_w_0().child(
                                "Don't give the agent passwords, codes or private text. A bad \
                                 page could trick it into passing them on.",
                            )),
                    ),
            )
            .children((!self.connected && self.state != State::Stopped).then_some(connect))
            .children(self.connected.then(|| {
                div()
                    .text_color(theme.muted)
                    .child("The agent is here. Pages appear in this place.")
            }));
        place
            .id("welcome")
            .overflow_y_scroll()
            .p(theme::SPACE_6)
            .flex()
            .items_center()
            .justify_center()
            .child(column)
            .into_any_element()
    }

    fn panel(&self, theme: &'static Theme, cx: &mut Context<Self>) -> AnyElement {
        let status = self.company.it.as_ref().map(|it| it.status());
        let (heading, note) = match self.state {
            _ if self.question.is_some() => ("Your turn", "The agent waits for your answer."),
            State::Stopped => ("Stopped", "Close this window, or open a new one in dash."),
            State::Paused => ("Paused", "The agent waits until you let it go on."),
            State::TakenOver => (
                "You have the page",
                "The agent sees and does nothing until you hand it back.",
            ),
            State::Running if !self.connected => ("Waiting for an agent", ""),
            State::Running if self.answer.is_some() => ("At work", ""),
            State::Running => ("Ready", ""),
        };
        let note: SharedString = match status {
            Some(status) if note.is_empty() && self.connected => status.into(),
            _ => note.into(),
        };
        let lines = self.lines.iter().map(|line| {
            let dot = |color| {
                div()
                    .size(theme::ICON)
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().size(px(6.)).rounded_full().bg(color))
            };
            let (mark, color) = match line.mark {
                LineMark::Now => (dot(theme.accent).into_any_element(), theme.text),
                LineMark::Done => (
                    icon(icons::CHECK, theme.accent).into_any_element(),
                    theme.text,
                ),
                LineMark::Failed => (
                    icon(icons::WARNING, theme.warning).into_any_element(),
                    theme.text,
                ),
                LineMark::Note => (dot(theme.border).into_any_element(), theme.muted),
            };
            div()
                .flex()
                .gap(theme::SPACE_2)
                .child(div().h(theme::TEXT * 1.6).flex().items_center().child(mark))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(color)
                        .child(line.text.clone()),
                )
        });
        let steps = div()
            .id("steps")
            .role(Role::Log)
            .aria_label("What the agent does")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .gap(theme::SPACE_2)
            .children(lines);
        let area_top = theme::TOOLBAR_HEIGHT + theme::SPACE_3;
        div()
            .absolute()
            .top(area_top)
            .right_0()
            .bottom(theme::PAGE_EDGE)
            .w(PANEL)
            .px(theme::SPACE_4)
            .flex()
            .flex_col()
            .gap(theme::SPACE_4)
            .child(
                div()
                    .id("agent-status")
                    .role(Role::Status)
                    .flex_none()
                    .min_h(px(44.))
                    .child(
                        div()
                            .text_size(theme::TEXT_HEADING)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(heading),
                    )
                    .child(div().text_color(theme.muted).child(note)),
            )
            .children(self.question.as_ref().map(|asked| {
                let is_settled = asked.since.elapsed() >= SETTLED;
                self.card(&asked.question, is_settled, theme, cx)
            }))
            .child(steps)
            .children((self.state != State::Stopped).then(|| self.buttons(theme, cx)))
            .into_any_element()
    }

    /// Each button is always in the same place.
    fn buttons(&self, theme: &'static Theme, cx: &mut Context<Self>) -> AnyElement {
        let pause = cx.listener(|this, _: &ClickEvent, window, cx| this.pause(window, cx));
        let take = cx.listener(|this, _: &ClickEvent, window, cx| this.take_over(window, cx));
        let stop = cx.listener(|this, _: &ClickEvent, window, cx| this.stop(window, cx));
        let row = div().flex_none().flex().gap(theme::SPACE_2);
        let row = match self.state {
            // The question about it has the same button.
            State::TakenOver if self.question.is_some() => row,
            // Nobody is there yet who could be paused.
            State::Running if !self.connected => row,
            State::TakenOver => row.child(
                main_button("pause", "Hand it back", theme)
                    .on_click(pause)
                    .child(self.places.note("pause")),
            ),
            State::Paused => row
                .child(
                    main_button("pause", "Go on", theme)
                        .on_click(pause)
                        .child(self.places.note("pause")),
                )
                .child(
                    text_button("take-over", "Take over", theme)
                        .on_click(take)
                        .child(self.places.note("take-over")),
                ),
            _ => row
                .child(
                    text_button("pause", "Pause", theme)
                        .on_click(pause)
                        .child(self.places.note("pause")),
                )
                .child(
                    text_button("take-over", "Take over", theme)
                        .on_click(take)
                        .child(self.places.note("take-over")),
                ),
        };
        row.child(div().flex_1())
            .child(
                text_button("stop", "Stop", theme)
                    .on_click(stop)
                    .child(self.places.note("stop")),
            )
            .into_any_element()
    }

    /// The question. It is drawn beside the page, where no page can draw.
    fn card(
        &self,
        question: &Question,
        is_settled: bool,
        theme: &'static Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let no = cx.listener(|this, _: &ClickEvent, window, cx| this.answer(false, window, cx));
        let yes = cx.listener(|this, _: &ClickEvent, window, cx| this.answer(true, window, cx));
        let row = |name: &'static str, value: AnyElement| {
            div()
                .flex()
                .gap(theme::SPACE_2)
                .child(
                    div()
                        .w(px(56.))
                        .flex_none()
                        .text_color(theme.muted)
                        .child(name),
                )
                .child(div().flex_1().min_w_0().child(value))
        };
        let is_back = question.deed == super::Deed::HandBack;
        let title = match is_back {
            true => "Hand this page to the agent?".to_owned(),
            false => format!("The agent wants to {}", question.deed.words()),
        };
        let (stay, go) = match is_back {
            true => ("Keep it", "Hand it back"),
            false => ("Don't allow", "Allow once"),
        };
        let mut rows = vec![row("On", site(&question.site).into_any_element())];
        if !question.button.is_empty() {
            let button = SharedString::from(format!("“{}”", question.button));
            rows.push(row("Presses", button.into_any_element()));
        }
        if let Some(to) = &question.to {
            let to = div()
                .text_color(theme.warning)
                .child(site(to))
                .child("Another site");
            rows.push(row("Goes to", to.into_any_element()));
        }
        if let Some((into, text)) = &question.typed {
            let into = SharedString::from(into.clone());
            rows.push(row("Into", into.into_any_element()));
            let text = div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(SharedString::from(text.clone()));
            rows.push(row("Text", text.into_any_element()));
        }
        for (index, (name, value)) in question.fields.iter().enumerate() {
            let field = div()
                .child(
                    div()
                        .text_size(theme::TEXT_SMALL)
                        .text_color(theme.muted)
                        .child(SharedString::from(name.clone())),
                )
                .child(SharedString::from(value.clone()));
            let with = if index == 0 { "With" } else { "" };
            rows.push(row(with, field.into_any_element()));
        }
        let warning = question.is_disguised().then(|| {
            div()
                .flex()
                .gap(theme::SPACE_2)
                .text_color(theme.warning)
                .child(icon(icons::WARNING, theme.warning))
                .child(div().flex_1().min_w_0().child(
                    "This name is written with letters that can look like others. Check it.",
                ))
        });
        div()
            .id("question")
            .role(Role::AlertDialog)
            .aria_label(format!("{title} On {}", question.site))
            .flex_none()
            .p(theme::SPACE_4)
            .flex()
            .flex_col()
            .gap(theme::SPACE_3)
            .rounded(theme.shape.large)
            .bg(theme.raised)
            .border(theme.shape.edge)
            .border_color(theme.warning)
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            // Only this part scrolls. The answers are always in sight.
            .child(
                div()
                    .id("question-parts")
                    .max_h(px(280.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(theme::SPACE_1)
                    .children(rows)
                    .children((!question.note.is_empty()).then(|| {
                        div()
                            .text_color(theme.muted)
                            .child(SharedString::from(question.note.clone()))
                    })),
            )
            .children(warning)
            .child(
                div()
                    .flex()
                    .gap(theme::SPACE_2)
                    .child(
                        main_button("deny", stay, theme)
                            .on_click(no)
                            .child(self.places.note("deny")),
                    )
                    .child(
                        quiet_button("allow", go, theme)
                            .when(!is_settled, |button| button.opacity(0.45))
                            .on_click(yes)
                            .child(self.places.note("allow")),
                    ),
            )
            .into_any_element()
    }
}

fn window_buttons(theme: &'static Theme, window: &Window) -> AnyElement {
    let button = |id, name, label, area| {
        // Windows presses them itself. The click is only for screen readers.
        icon_button(id, name, label, theme)
            .w(theme::WINDOW_BUTTON)
            .h_full()
            .rounded_none()
            .occlude()
            .window_control_area(area)
    };
    let (name, label) = if window.is_maximized() {
        (icons::RESTORE, "Restore")
    } else {
        (icons::MAXIMIZE, "Maximize")
    };
    div()
        .flex_none()
        .h_full()
        .flex()
        .child(
            button(
                "minimize",
                icons::MINIMIZE,
                "Minimize",
                WindowControlArea::Min,
            )
            .on_click(|event, window, _| {
                if event.is_keyboard() {
                    window.minimize_window();
                }
            }),
        )
        .child(
            button("maximize", name, label, WindowControlArea::Max).on_click(|event, window, _| {
                if event.is_keyboard() {
                    window.zoom_window();
                }
            }),
        )
        .child(
            button(
                "close-window",
                icons::LEAVE,
                "Close",
                WindowControlArea::Close,
            )
            .on_click(|event, window, _| {
                if event.is_keyboard() {
                    window.remove_window();
                }
            }),
        )
        .into_any_element()
}

impl Render for AgentWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window);
        motion::begin(window);
        motion::set_still(self.reduced_motion);
        self.companion_frame(window, cx);
        self.places.0.borrow_mut().clear();
        div()
            .id("agent")
            .role(Role::Application)
            .aria_label("dash, agent window")
            .key_context("Agent")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.chrome)
            .text_color(theme.text)
            .text_size(theme::TEXT)
            .font_family(theme.shape.font)
            .capture_any_mouse_down(cx.listener(|this, _, _, _| {
                // Windows leaves the keyboard with the page otherwise.
                this.act(crate::Action::FocusHost(this.host));
            }))
            .on_action(cx.listener(|_, _: &NextControl, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &PreviousControl, window, cx| window.focus_prev(cx)))
            .child(self.toolbar(theme, window, cx))
            .child(self.behind_page(theme, window, cx))
            .child(self.panel(theme, cx))
            .children(self.companion(window))
    }
}
