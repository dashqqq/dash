//! The task manager: what each tab uses, with a way to put it to sleep or close it.

use std::collections::HashMap;

use engine::{Part, Usage, ViewId};
use gpui::{
    AnyElement, Context, FontWeight, Pixels, Role, SharedString, Window, div, prelude::*, px,
};
use tabs::{Page, TabId};

use super::{BrowserWindow, library::Screen, sleep::busy_label, tab_label};
use crate::{
    controls::{quiet_button, title as page_title},
    motion::surface,
    popup::TabAction,
    theme::{self, Theme},
};

const SLEEP: Pixels = px(64.);
const CLOSE: Pixels = px(64.);
const BUTTONS: Pixels = px(64. + 64. + 8.);

#[derive(Default)]
pub(super) struct Tasks {
    tabs: HashMap<TabId, Usage>,
    /// Pages of other windows, together.
    others: Option<Usage>,
    parts: Vec<(Part, Usage)>,
}

fn add(sum: Usage, more: Usage) -> Usage {
    Usage {
        mb: sum.mb + more.mb,
        cpu: match (sum.cpu, more.cpu) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or_default() + b.unwrap_or_default()),
        },
    }
}

fn part_name(part: Part) -> &'static str {
    match part {
        Part::Dash => "dash itself",
        Part::Engine => "Page engine",
        Part::Graphics => "Graphics",
        Part::Helpers => "Network, sound and other helpers",
        Part::Hidden => "Pages without a tab, such as the ad blocker",
    }
}

fn cpu(usage: Usage) -> String {
    match usage.cpu {
        None => "–".into(),
        Some(cpu) => format!("{cpu:.1} %"),
    }
}

impl BrowserWindow {
    pub(super) fn usage_measured(
        &mut self,
        pages: &[(ViewId, Usage)],
        mut parts: Vec<(Part, Usage)>,
    ) {
        let mut tasks = Tasks::default();
        let kept = |usage: Usage, last: Option<Usage>| Usage {
            // Measured too soon after the last time, whose figure still stands.
            cpu: usage.cpu.or(last.and_then(|it| it.cpu)),
            ..usage
        };
        for &(id, usage) in pages {
            let id = TabId(id.0);
            let usage = kept(usage, self.tasks.tabs.get(&id).copied());
            if self.tabs.get(id).is_some() {
                tasks.tabs.insert(id, usage);
            } else {
                tasks.others = Some(add(tasks.others.unwrap_or_default(), usage));
            }
        }
        for (part, usage) in &mut parts {
            let last = self.tasks.parts.iter().find(|(it, _)| it == part);
            *usage = kept(*usage, last.map(|&(_, usage)| usage));
        }
        parts.sort_unstable_by_key(|&(part, _)| part);
        tasks.parts = parts;
        self.tasks = tasks;
    }

    /// Whether anyone looks at the numbers.
    pub(super) fn shows_tasks(&self) -> bool {
        self.screen() == Some(Screen::Tasks)
    }

    fn task_line(
        name: impl Into<SharedString>,
        state: impl Into<SharedString>,
        usage: Option<Usage>,
        theme: &'static Theme,
    ) -> gpui::Div {
        let (name, state) = (name.into(), state.into());
        let number = |text: String| {
            div()
                .w(px(76.))
                .flex_none()
                .text_right()
                .whitespace_nowrap()
                .child(text)
        };
        let muted = |text| {
            div()
                .text_size(theme::TEXT_SMALL)
                .text_color(theme.muted)
                .child(text)
        };
        div()
            .w_full()
            .min_h(px(44.))
            .px(theme::SPACE_2)
            .py(theme::SPACE_1)
            .relative()
            .flex()
            .items_center()
            .gap(theme::SPACE_2)
            .child(surface(theme.hover, theme.hover, theme.shape.radius))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(name))
                    .when(!state.is_empty(), |text| {
                        text.child(muted(state).truncate())
                    }),
            )
            .child(number(
                usage.map_or("–".into(), |usage| format!("{} MB", usage.mb)),
            ))
            .child(number(usage.map_or("–".into(), cpu)))
    }

    pub(super) fn tasks_page(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = self.tabs.active().id;
        let tabs = self.tabs.list().iter().filter(|tab| tab.id != active);
        let tabs = tabs.map(|tab| {
            let id = tab.id;
            let blocker = self.tabs.busy(id);
            let state = match (tab.page, tab.is_asleep(), blocker) {
                (Page::Unloaded, ..) if tab.url.is_empty() => "No page",
                (Page::Unloaded, ..) => "Asleep, page closed",
                (_, true, _) => "Asleep",
                (Page::Crashed { .. }, ..) => "Stopped working",
                (Page::Loaded, _, Some(busy)) => busy_label(busy),
                (Page::Loaded, ..) => "Awake",
            };
            let can_sleep = tab.page == Page::Loaded
                && !tab.is_asleep()
                && self.tabs.sleep_blocker(id).is_none();
            let steered = self.steer.tab() == Some(id);
            let name: SharedString = tab_label(tab).to_owned().into();
            let usage = self.tasks.tabs.get(&id).copied();
            let spoken = match usage {
                Some(usage) => {
                    format!("{name}, {state}, {} MB, processor {}", usage.mb, cpu(usage))
                }
                None => format!("{name}, {state}"),
            };
            let button = |kind: &'static str, label: &'static str| {
                quiet_button(kind, label, theme)
                    .id((kind, id.0 as usize))
                    .aria_label(format!("{label}: {name}"))
            };
            Self::task_line(name.clone(), state, usage, theme)
                .id(("task", id.0))
                .role(Role::ListItem)
                .aria_label(spoken)
                .rounded(theme.shape.radius)
                .child(
                    div()
                        .w(SLEEP)
                        .flex_none()
                        .flex()
                        .justify_end()
                        .when(steered, |place| {
                            place.child(button("stop-steering", "Stop").on_click(cx.listener(
                                |this, _, window, cx| this.stop_steering(None, window, cx),
                            )))
                        })
                        .when(can_sleep && !steered, |place| {
                            place.child(button("sleep", "Sleep").on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.change_tab(id, TabAction::SleepNow, window, cx);
                                    cx.notify();
                                },
                            )))
                        }),
                )
                .child(button("close-task", "Close").w(CLOSE).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.close_tab(id, window, cx);
                        cx.notify();
                    },
                )))
                .into_any_element()
        });
        let tabs: Vec<_> = tabs.collect();
        let title = |text: &'static str| {
            div()
                .px(theme::SPACE_2)
                .pt(theme::SPACE_5)
                .pb(theme::SPACE_1)
                .text_size(theme::TEXT_HEADING)
                .font_weight(FontWeight::SEMIBOLD)
                .child(text)
        };
        let part = |name: &'static str, usage: Usage| {
            Self::task_line(name, "", Some(usage), theme)
                .id(name)
                .role(Role::ListItem)
                .aria_label(format!("{name}, {} MB, processor {}", usage.mb, cpu(usage)))
                // The room that the buttons of a tab take, so that figures line up.
                .child(div().w(BUTTONS).flex_none())
        };
        let others = self
            .tasks
            .others
            .map(|usage| part("Tabs of other windows", usage));
        let parts = self.tasks.parts.iter();
        let parts: Vec<_> = parts
            .map(|&(it, usage)| part(part_name(it), usage))
            .collect();
        let all = self.tasks.tabs.values().chain(&self.tasks.others);
        let all = all.chain(self.tasks.parts.iter().map(|(_, usage)| usage));
        let all = all.fold(Usage::default(), |sum, usage| add(sum, *usage));
        let smooth = self.library.place(Screen::Tasks, None);
        smooth.step(window);
        let page = div()
            .id("tasks")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(smooth.handle())
            .child(
                div()
                    .w_full()
                    .max_w(theme::COLUMN + theme::SPACE_6 * 2.)
                    .mx_auto()
                    .p(theme::SPACE_6)
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px(theme::SPACE_2)
                            .child(page_title("Task manager", theme)),
                    )
                    .child(
                        div()
                            .px(theme::SPACE_2)
                            .pt(theme::SPACE_2)
                            .text_color(theme.muted)
                            .child(
                                "Memory in RAM, and the share of this PC's processor. Pages can \
                                 share a process, so the numbers of tabs are estimates.",
                            ),
                    )
                    .child(title("Tabs"))
                    .when(tabs.is_empty(), |page| {
                        page.child(
                            div()
                                .px(theme::SPACE_2)
                                .text_color(theme.muted)
                                .child("No other tab is open."),
                        )
                    })
                    .children(tabs)
                    .children(others)
                    .child(title("Everything else"))
                    .children(parts)
                    .child(
                        part("All of dash", all)
                            .mt(theme::SPACE_2)
                            .border_t_1()
                            .border_color(theme.border)
                            .font_weight(FontWeight::SEMIBOLD),
                    ),
            );
        div()
            .relative()
            .size_full()
            .child(page)
            .child(smooth.bar(theme))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_share_does_not_hide_a_known_one() {
        let usage = |mb, cpu| Usage { mb, cpu };
        assert_eq!(add(usage(1, None), usage(2, None)), usage(3, None));
        assert_eq!(add(usage(1, Some(2.)), usage(2, None)), usage(3, Some(2.)));
        assert_eq!(cpu(usage(1, Some(1.26))), "1.3 %");
    }
}
