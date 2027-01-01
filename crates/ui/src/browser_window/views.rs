//! Draws the main window.

use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyElement, App, ClickEvent, Context, Corners, DragMoveEvent,
    FontWeight, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Render, Rgba, Role,
    SharedString, Stateful, Window, WindowControlArea, canvas, div, img, point, prelude::*,
    pulsating_between, px, svg,
};
use tabs::{Ask, Page, Tab, TabId};

use super::{
    Answer, BrowserWindow, Live, Notice,
    geometry::Layout,
    popup::Anchor,
    sleep::capture_label,
    strip::{self, fading},
    tab_label,
};
use crate::{
    address,
    commands::{self, Command, Run},
    controls,
    controls::{icon, icon_button, main_button, quiet_button, small_button, text_button},
    icons,
    motion::{self, glide, surface},
    popup::TabAction,
    scene::paint_frame,
    security::{Mark, Security},
    site_icon::SiteIcon,
    site_name::site_name,
    theme::{self, Theme},
    until_free,
};

// The address field is placed by hand, because the suggestion list lines up
// with it in another window.
pub(super) const ADDRESS_LEFT: Pixels = px(112.);
pub(super) const ADDRESS_RIGHT: Pixels = px(80.);

/// How much of its icon a sleeping tab keeps.
const ASLEEP: f32 = 0.45;
/// One line about a new version.
const UPDATE_LINE: Pixels = px(20.);
const PULSE_STEP: Duration = Duration::from_millis(33);

/// A tab being dragged, and what follows the pointer.
#[derive(Clone)]
struct DraggedTab {
    id: TabId,
    label: SharedString,
    offset: gpui::Point<Pixels>,
}

impl Render for DraggedTab {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window);
        div().pl(self.offset.x).pt(self.offset.y).child(
            div()
                .max_w(px(200.))
                .px(theme::SPACE_2)
                .py(theme::SPACE_1)
                .rounded(theme.shape.radius)
                .bg(theme.raised)
                .shadow_md()
                .border(theme.shape.edge)
                .border_color(theme.border)
                .text_size(theme::TEXT)
                .text_color(theme.text)
                .truncate()
                .child(self.label.clone()),
        )
    }
}

impl Layout {
    pub(super) fn switch_label(self) -> &'static str {
        match self {
            Self::Vertical => "Show tabs along the top",
            Self::Horizontal => "Show tabs in a sidebar",
        }
    }
}

/// A site's own icon, on a plate where it would not be seen otherwise.
pub(super) fn site_picture(icon: &SiteIcon, theme: &'static Theme) -> AnyElement {
    let image = img(icon.image.clone()).flex_none();
    match icon.plate(theme) {
        None => image.size(theme::ICON).into_any_element(),
        Some(plate) => div()
            .size(theme::ICON)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .bg(plate)
            .child(image.size(px(12.)))
            .into_any_element(),
    }
}

/// The first letter of a site's name, in the site's color.
pub(super) fn letter_tile(url: &str, size: Pixels) -> gpui::Div {
    letter_box(url, size)
        .bg(theme::tile(site_of(url)))
        .text_color(gpui::white())
}

fn letter_box(url: &str, size: Pixels) -> gpui::Div {
    // "W" for en.wikipedia.org.
    let name = site_name(site_of(url), &[], None);
    let letter = name.chars().next();
    div()
        .size(size)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .text_size(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .children(letter.map(|letter| letter.to_uppercase().to_string()))
}

pub(super) fn site_of(url: &str) -> &str {
    address::authority(url).trim_start_matches("www.")
}

impl BrowserWindow {
    /// Sees each press before anything else does. The handlers of an element do not hear of one
    /// on something that covers what lies behind it, such as the button of the main menu.
    fn every_press(cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let listen = move |_, (), window: &mut Window, _: &mut App| {
            let this = view.clone();
            window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                if phase.capture() {
                    this.update(cx, |this, cx| this.pressed(cx));
                }
            });
            let this = view.clone();
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                if phase.capture() {
                    this.update(cx, |this, cx| {
                        this.popup.pressing = false;
                        cx.notify();
                    });
                }
            });
        };
        canvas(|_, _, _| {}, listen).absolute().size_0()
    }

    fn pressed(&mut self, cx: &mut Context<Self>) {
        self.popup.pressing = true;
        self.popup.page_waits |= self.page_has_focus;
        self.page_has_focus = false;
        self.close_popup_on_press(cx);
        // Windows leaves the keyboard with the page when dash's own area is pressed.
        self.send(crate::Action::FocusHost(self.host));
        cx.notify();
    }

    pub(super) fn on_click(
        cx: &mut Context<Self>,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _, window, cx| {
            run(this, window, cx);
            cx.notify();
        })
    }

    // Tabs

    /// The dots of loading tabs change slowly, so they do not need every refresh of a fast
    /// screen. A page can load for a long time.
    pub(super) fn pulse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let loads = self.live.values().any(|live| live.loading);
        if self.pulses || self.reduced_motion || !loads {
            return;
        }
        self.pulses = true;
        let timer = cx.background_executor().timer(PULSE_STEP);
        cx.spawn_in(window, async move |this, cx| {
            timer.await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update(cx, |this, cx| {
                this.pulses = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// The page's icon, a loading mark, or the first letter of its name if it has no
    /// icon. Asleep it is dimmed, and carries a small moon.
    fn tab_icon(&self, tab: &Tab, live: Option<&Live>, theme: &'static Theme) -> AnyElement {
        if live.is_some_and(|live| live.loading) {
            let dot = div()
                .size(px(8.))
                .m(px(4.))
                .flex_none()
                .rounded_full()
                .bg(theme.accent);
            if self.reduced_motion {
                return dot.into_any_element();
            }
            let round = self.started.elapsed().as_secs_f32() / theme::PULSE.as_secs_f32();
            let amount = pulsating_between(0.25, 1.)(round.fract());
            return dot.opacity(amount).into_any_element();
        }
        let resting = self.resting.get(&tab.id);
        let known = || self.tab_icons.get(site_of(&tab.url))?.as_ref();
        let own = match (live, resting) {
            (Some(live), _) => live.icon.as_ref(),
            (None, Some(resting)) => resting.icon.as_ref().or_else(known),
            (None, None) => known(),
        };
        let picture = own.map(|icon| site_picture(icon, theme));
        if tab.is_asleep() {
            let picture = picture.unwrap_or_else(|| {
                let letter = letter_box(&tab.url, theme::ICON);
                letter.bg(theme.selected).into_any_element()
            });
            return div()
                .relative()
                .size(theme::ICON)
                .flex_none()
                .child(div().opacity(ASLEEP).child(picture))
                .child(
                    div()
                        .absolute()
                        .right(px(-4.))
                        .bottom(px(-3.))
                        .size(px(10.))
                        .rounded_full()
                        .bg(Rgba {
                            a: 1.,
                            ..theme.chrome
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(svg().path(icons::MOON).size(px(9.)).text_color(theme.muted)),
                )
                .into_any_element();
        }
        if let Some(picture) = picture {
            return picture;
        }
        if tab.url.is_empty() {
            if let Some(screen) = self.screen_of(tab) {
                return icon(screen.icon(), theme.accent).into_any_element();
            }
            // Not a site, so dash's own mark.
            return div()
                .size(theme::ICON)
                .flex_none()
                .rounded(px(4.))
                .border_2()
                .border_color(theme.accent)
                .into_any_element();
        }
        letter_tile(&tab.url, theme::ICON).into_any_element()
    }

    fn tab(
        &self,
        tab: &Tab,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = tab.id;
        let live = self.live.get(&id);
        let active = self.tabs.active().id == id;
        let label: SharedString = tab_label(tab).to_owned().into();
        let dragged = DraggedTab {
            id,
            label: label.clone(),
            offset: Default::default(),
        };
        let asleep = tab.is_asleep();
        let marked = self.marked_tab(window) == Some(id);
        let menu_place = self.tab_place.clone();
        let radius = theme.shape.radius;
        let grouped = self.layout == Layout::Vertical;
        // In the strip only the upper corners are round.
        let strip_corners = Corners {
            bottom_left: px(0.),
            bottom_right: px(0.),
            ..theme.shape.tab
        };
        let spoken: SharedString = if asleep {
            match tab.saved_mb() {
                Some(mb) => format!("{label}, asleep, about {mb} MB").into(),
                None => format!("{label}, asleep").into(),
            }
        } else if let Some(uses) = capture_label(tab.capture()) {
            format!("{label}, {uses}").into()
        } else {
            label.clone()
        };
        let captures = match tab.capture() {
            uses if uses.camera => Some(icons::CAMERA),
            uses if uses.screen => Some(icons::SCREEN),
            uses if uses.microphone => Some(icons::MICROPHONE),
            _ => None,
        };
        let (wide, has_name) = self.strip_width(id, window);
        let is_small = !tab.pinned && if grouped { self.is_slim() } else { !has_name };
        let high = match (grouped, self.is_low(tab)) {
            (true, false) => theme::TAB_AWAKE,
            (true, true) => theme::TAB_ASLEEP,
            (false, _) => theme::STRIP_TAB,
        };
        let row = div()
            .id(("tab", id.0))
            .group("tab")
            // Not the wheel, which scrolls the row.
            .block_mouse_except_scroll()
            .relative()
            .role(Role::Tab)
            .aria_label(spoken)
            .aria_selected(active)
            .h(high)
            .flex()
            .items_center()
            .gap(theme::SPACE_2)
            .rounded(theme.shape.radius)
            // It joins the toolbar below.
            .when(active && !grouped, |row| {
                row.bg(self.lit_toolbar(theme))
                    .rounded_tl(strip_corners.top_left)
                    .rounded_tr(strip_corners.top_right)
                    .rounded_b_none()
            })
            .when(asleep && !active, |row| row.text_color(theme.muted))
            .border_1()
            .border_color(if active && theme.is_high_contrast() {
                theme.border.into()
            } else {
                gpui::transparent_black()
            })
            .when(marked, |row| {
                // For the menu that the keyboard opens.
                let note = move |bounds: gpui::Bounds<Pixels>, _: &mut Window, _: &mut App| {
                    menu_place.set(Some(bounds.bottom_left()));
                };
                row.border_color(theme.accent)
                    .aria_active_descendant()
                    .child(canvas(note, |_, _, _, _| {}).absolute().size_full())
            })
            .on_drag(dragged, |dragged, offset, _, cx| {
                let dragged = DraggedTab {
                    offset,
                    ..dragged.clone()
                };
                cx.new(|_| dragged)
            })
            .on_drag_move(cx.listener(
                move |this, event: &DragMoveEvent<DraggedTab>, window, cx| {
                    let dragged = event.drag(cx).id;
                    this.drag_past(dragged, id, event.bounds, event.event.position, window, cx);
                },
            ))
            .on_hover(cx.listener(move |this, over: &bool, window, cx| {
                this.tab_pointed(id, *over, window, cx);
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.tabs.active().id == id {
                    this.focus_tab(window, cx);
                } else {
                    this.select_tab(id, window, cx);
                }
            }))
            .on_aux_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.is_middle_click() {
                    this.close_tab(id, window, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.show_tab_menu(id, event.position, window, cx);
                }),
            )
            .child(
                surface(theme.hover, theme.selected, radius)
                    .corners(if grouped {
                        theme.shape.tab
                    } else {
                        strip_corners
                    })
                    .chosen((active && grouped).then_some(theme.selected))
                    .grow(px(1.)),
            )
            .children((active && theme.shape.bar).then(|| {
                let bar = div().absolute().bg(theme.accent).rounded(px(1.5));
                if grouped {
                    bar.left(px(0.)).top(px(9.)).bottom(px(9.)).w(px(3.))
                } else {
                    bar.top(px(0.)).left(px(10.)).right(px(10.)).h(px(2.))
                }
            }))
            .map(|row| {
                // Along the top there may be room for one picture only.
                let sounds = tab.muted || live.is_some_and(|live| live.playing);
                if let Some(name) = captures.filter(|_| is_small || tab.pinned) {
                    // It matters more than which page it is, and its place tells that.
                    row.child(icon(name, theme.danger))
                } else if is_small && self.steer.tab() == Some(tab.id) {
                    row.child(icon(icons::AGAIN, theme.text))
                } else if is_small && sounds {
                    let name = if tab.muted {
                        icons::MUTED
                    } else {
                        icons::SOUND
                    };
                    row.child(icon(name, theme.text))
                } else {
                    row.child(self.tab_icon(tab, live, theme))
                }
            });
        // A tab that has just opened grows, and its neighbours make room. Those from last
        // time are simply there.
        let start = f32::from(self.started.elapsed() < motion::TAB * 4);
        let here = motion::from(window, ("tab-in", id.0), start, 1., motion::TAB);
        let row = row.when(here < 1., |row| {
            let here = here.clamp(0., 1.);
            row.opacity(here * here)
                .overflow_hidden()
                .h(high * here)
                .self_end()
        });
        self.tab_names.borrow_mut().insert(id.0, label.clone());
        let place = move |row: Stateful<gpui::Div>| {
            let name = if grouped { "tab-row" } else { "tab-column" };
            glide((name, id.0), row)
                .noting(&self.tab_places, id.0)
                .into_any_element()
        };
        if tab.pinned {
            return place(row.w(theme::PINNED_TAB).flex_none().justify_center());
        }
        if is_small {
            return place(match self.layout {
                Layout::Vertical => row.w_full().flex_none().justify_center(),
                Layout::Horizontal => row.w(wide).flex_none().justify_center(),
            });
        }

        let saved = tab.saved_mb().filter(|_| asleep && grouped).map(|mb| {
            div()
                .flex_none()
                .pr(px(5.))
                .text_size(theme::TEXT_SMALL)
                // The close button takes its place.
                .group_hover("tab", |memory| memory.invisible())
                .child(format!("~{mb} MB"))
        });
        let playing = live.is_some_and(|live| live.playing);
        let muted = tab.muted;
        let has_sound = muted || playing;
        let sound = has_sound.then(|| {
            let (name, label) = if muted {
                (icons::MUTED, "Unmute tab")
            } else {
                (icons::SOUND, "Mute tab")
            };
            small_button("sound", name, label, theme)
                .tab_stop(false)
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.change_tab(id, TabAction::Mute(!muted), window, cx);
                }))
        });
        let steered = (self.steer.tab() == Some(id)).then(|| {
            small_button("steered", icons::AGAIN, "Stop video shortcuts", theme)
                .tab_stop(false)
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.stop_steering(None, window, cx);
                }))
        });
        let close = small_button("close", icons::CLOSE, "Close tab", theme)
            .tab_stop(false)
            .when(!active, |button| {
                // Not `invisible`: a click can arrive together with the pointer, before the
                // next picture, and then nothing would be there to take it.
                button
                    .opacity(0.)
                    .group_hover("tab", |button| button.opacity(1.))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.close_tab(id, window, cx);
            }));
        let row = row
            .pl(theme::SPACE_2)
            .pr(px(3.))
            .child(div().flex_1().min_w_0().h_full().child(fading(&label)))
            .children(self.perch(tab))
            .children(saved)
            .children(captures.map(|name| icon(name, theme.danger)))
            .children(steered)
            .children(sound)
            // It covers the end of the name instead of keeping room for itself.
            .child(
                if !active && (asleep || !grouped || !has_sound) && captures.is_none() {
                    div()
                        .absolute()
                        .right(px(3.))
                        .rounded(theme.shape.small)
                        .group_hover("tab", |button| {
                            button.bg(theme::over(theme.hover, theme.chrome))
                        })
                        .child(close)
                        .into_any_element()
                } else {
                    close.into_any_element()
                },
            );
        place(match self.layout {
            Layout::Vertical => row.w_full().flex_none(),
            Layout::Horizontal => row.w(wide).flex_none(),
        })
    }

    /// Tabs that have just closed, fading where they were.
    fn ghosts(&self, theme: &'static Theme, window: &Window) -> Vec<AnyElement> {
        if !self.ghosts.is_empty() {
            window.request_animation_frame();
        }
        let ghosts = self.ghosts.iter().map(|ghost| {
            let gone = ghost.since.elapsed().as_secs_f32() / motion::MARK.as_secs_f32();
            let gone = gone.min(1.);
            let place = ghost.place;
            div()
                .absolute()
                .left(place.left() - px(18.) * gone)
                .top(place.top())
                .w(place.size.width)
                .h(place.size.height)
                .flex()
                .items_center()
                .rounded(theme.shape.radius)
                .opacity((1. - gone) * (1. - gone))
                .bg(theme.hover)
                .when(!self.is_slim(), |ghost_of| {
                    let label = ghost.label.clone();
                    ghost_of.pl(theme::SPACE_6).truncate().child(label)
                })
                .into_any_element()
        });
        ghosts.collect()
    }

    fn slim_button(
        slim: bool,
        theme: &'static Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui::Div> {
        let label = if slim {
            "Show the names of tabs"
        } else {
            "Show icons only"
        };
        icon_button("sidebar-width", icons::SIDEBAR, label, theme)
            .occlude()
            .on_click(Self::on_click(cx, |this, window, cx| {
                this.run(Command::SwitchSidebar, window, cx);
            }))
    }

    fn new_tab_button(theme: &'static Theme, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        icon_button("new-tab", icons::PLUS, "New tab", theme)
            .occlude()
            .on_click(Self::on_click(cx, |this, window, cx| {
                this.run(Command::NewTab, window, cx);
            }))
    }

    fn some_tabs(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
        shown: impl Fn(&Tab) -> bool,
    ) -> Vec<AnyElement> {
        let tabs = self.tabs.list().iter().filter(|tab| shown(tab));
        tabs.map(|tab| self.tab(tab, theme, window, cx)).collect()
    }

    /// The heading above sleeping tabs, with what they save together.
    fn asleep_heading(&self, theme: &'static Theme) -> impl IntoElement {
        let asleep = || {
            let tabs = self.tabs.list().iter();
            tabs.filter(|tab| !tab.pinned && self.is_low(tab))
        };
        // Tabs that were never measured are left out of the total.
        let saved: u32 = asleep().filter_map(Tab::saved_mb).sum();
        let count = asleep().count();
        let slim = self.is_slim();
        let total = match (slim, saved) {
            // In the width of an icon.
            (true, 1000..) => format!("{:.1} GB", f64::from(saved) / 1024.),
            (true, _) => format!("{saved} MB"),
            _ => format!("~{saved} MB saved"),
        };
        div()
            .id("asleep")
            .role(Role::Group)
            .aria_label(format!("{count} asleep, about {saved} MB saved"))
            .flex()
            .flex_none()
            .text_size(theme::TEXT_SMALL)
            .text_color(theme.muted)
            .map(|heading| {
                if slim {
                    let line = div().w_full().h(px(1.)).bg(theme.border);
                    return heading
                        .flex_col()
                        .items_center()
                        .gap(px(3.))
                        .pt(theme::SPACE_2)
                        .pb(px(3.))
                        .text_size(px(10.))
                        .child(line)
                        .when(saved > 0, |heading| {
                            heading.child(div().whitespace_nowrap().child(total))
                        });
                }
                heading
                    .justify_between()
                    .gap(theme::SPACE_2)
                    .pt(theme::SPACE_3)
                    .pb(theme::SPACE_1)
                    .px(theme::SPACE_2)
                    .child("Asleep")
                    .when(saved > 0, |heading| {
                        heading.child(div().min_w_0().truncate().child(total))
                    })
            })
    }

    fn sidebar(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let pinned = self.some_tabs(theme, window, cx, |tab| tab.pinned);
        let awake = self.some_tabs(theme, window, cx, |tab| !tab.pinned && !self.is_low(tab));
        let asleep = self.some_tabs(theme, window, cx, |tab| !tab.pinned && self.is_low(tab));
        let slim = self.is_slim();
        div()
            .id("sidebar")
            .relative()
            .key_context("List")
            .track_focus(&self.tab_list)
            .role(Role::TabList)
            .aria_label("Tabs")
            .w(self.side_width)
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(theme::SPACE_1)
            .px(theme::SPACE_2)
            // First, so that everything else is in front of it.
            .children(self.ledge_scene(theme))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .h(theme::TOOLBAR_HEIGHT)
                    .window_control_area(WindowControlArea::Drag)
                    .items_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(slim, |head| head.justify_center())
                    // At the same place in both, to go there and back without moving.
                    .child(Self::slim_button(slim, theme, cx))
                    .when(!slim, |head| {
                        let name = if self.private { "Private" } else { "dash" };
                        head.child(div().flex_1().pl(theme::SPACE_1).child(name))
                            .child(Self::new_tab_button(theme, cx))
                    }),
            )
            .when(slim, |bar| {
                let row = div().flex().flex_none().justify_center();
                bar.child(row.child(Self::new_tab_button(theme, cx)))
            })
            .when(!pinned.is_empty(), |bar| {
                bar.child(
                    div()
                        .id("pinned")
                        .flex()
                        .flex_none()
                        .flex_wrap()
                        .gap(theme::SPACE_1)
                        // One below the other, they must not push the other tabs out.
                        .when(slim, |all| {
                            all.max_h(gpui::relative(0.4)).overflow_y_scroll()
                        })
                        .children(pinned),
                )
            })
            .child(
                div()
                    .id("tab-list")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .overflow_y_scroll()
                    .track_scroll(&self.tab_scroll)
                    .children(awake)
                    .when(!asleep.is_empty(), |list| {
                        list.child(self.asleep_heading(theme)).children(asleep)
                    }),
            )
            // Only over the list, so that the wheel does nothing elsewhere.
            .child(
                self.tab_smooth
                    .wheel(cx.listener(|this, (), _, cx| this.tabs_scrolled(cx))),
            )
            .child(self.tab_smooth.mark(theme))
            .children(self.guide_paper(theme, window, cx))
            .children(self.sidebar_ledge(theme, cx))
            .child(Self::rows_held(cx))
            .child(self.side_edge(theme, cx))
    }

    fn strip(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let pinned = self.some_tabs(theme, window, cx, |tab| tab.pinned);
        let others = self.some_tabs(theme, window, cx, |tab| !tab.pinned);
        div()
            .id("strip")
            .key_context("List Strip")
            .track_focus(&self.tab_list)
            .role(Role::TabList)
            .aria_label("Tabs")
            .h(theme::STRIP_HEIGHT)
            .w_full()
            .when_some(self.lit_strip(theme), |strip, light| strip.bg(light))
            .flex_none()
            .flex()
            .items_end()
            .gap(px(2.))
            .pl(theme::SPACE_2)
            .when(self.private, |strip| {
                let label = div().flex_none().h_full().flex().items_center();
                strip.child(
                    label
                        .w(strip::PRIVATE)
                        .window_control_area(WindowControlArea::Drag)
                        .px(theme::SPACE_2)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Private"),
                )
            })
            .children(pinned)
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w(px(self.strip_shape(window).view))
                    .child(
                        div()
                            .id("tab-list")
                            .w_full()
                            .flex()
                            .gap(px(strip::GAP))
                            .overflow_x_scroll()
                            .track_scroll(&self.tab_scroll)
                            .children(others),
                    )
                    .child(
                        self.strip_smooth
                            .wheel(cx.listener(|this, (), _, cx| this.tabs_scrolled(cx))),
                    )
                    .children(self.strip_edges(theme, window)),
            )
            .child(
                div()
                    .flex_none()
                    .h_full()
                    .pl(theme::SPACE_1)
                    .flex()
                    .items_center()
                    .child(Self::new_tab_button(theme, cx)),
            )
            .children(self.strip_ledge(theme, window, cx))
            // Always leaves something to drag the window by. Windows takes a press on it, so it
            // must not reach below the tabs: whatever lies on such an area is never pressed.
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .min_w(strip::DRAG)
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(Self::window_buttons(theme, window, cx))
    }

    // The title bar, which dash draws itself

    /// The space that the window's own buttons take from the toolbar.
    pub(super) fn beside_toolbar(&self) -> Pixels {
        match self.layout {
            Layout::Vertical if !self.is_fullscreen() => theme::WINDOW_BUTTON * 3.,
            _ => px(0.),
        }
    }

    /// Minimize, maximize and close. Windows presses them itself: it is told where they
    /// are, which also brings its snap layouts.
    fn window_buttons(theme: &'static Theme, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let is_active = window.is_window_active();
        let button = |id, name, label: &'static str, area| {
            let is_close = area == WindowControlArea::Close;
            let (hover, press) = if is_close && !theme.is_high_contrast() {
                (gpui::rgb(0xc42b1c), gpui::rgb(0xb3271a))
            } else {
                (theme.hover, theme.selected)
            };
            let color = if is_active { theme.text } else { theme.muted };
            div()
                .id(id)
                .group(id)
                .role(Role::Button)
                .aria_label(label)
                .occlude()
                .window_control_area(area)
                .relative()
                .w(theme::WINDOW_BUTTON)
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .child(surface(hover, press, px(0.)))
                .child(
                    svg()
                        .relative()
                        .path(name)
                        .size(theme::ICON)
                        .text_color(color)
                        .when(is_close && !theme.is_high_contrast(), |icon| {
                            icon.group_hover(id, |icon| icon.text_color(gpui::white()))
                        }),
                )
        };
        // Only for screen readers. A click never comes here, because Windows takes it.
        let spoken = |run: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            move |this: &mut Self,
                  event: &ClickEvent,
                  window: &mut Window,
                  cx: &mut Context<Self>| {
                if event.is_keyboard() {
                    run(this, window, cx);
                }
            }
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
                .on_click(cx.listener(spoken(|_, window, _| window.minimize_window()))),
            )
            .child(
                button("maximize", name, label, WindowControlArea::Max)
                    .on_click(cx.listener(spoken(|_, window, _| window.zoom_window()))),
            )
            .child(
                button(
                    "close-window",
                    icons::LEAVE,
                    "Close",
                    WindowControlArea::Close,
                )
                .on_click(cx.listener(spoken(|this, window, cx| this.quit(window, cx)))),
            )
    }

    // Toolbar

    fn toolbar(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let live = self.active_live();
        let loading = live.is_some_and(|live| live.loading);
        let button = |id, name, label, enabled: bool, command, cx: &mut Context<Self>| {
            let button = icon_button(id, name, label, theme).occlude();
            if enabled {
                button.on_click(Self::on_click(cx, move |this, window, cx| {
                    this.run(command, window, cx);
                }))
            } else {
                button.tab_stop(false).opacity(0.35).cursor_default()
            }
        };
        let back = self.tabs.can_step(false);
        let forward = self.tabs.can_step(true);
        let reload = if loading {
            icon_button("stop", icons::STOP, "Stop loading", theme)
                .occlude()
                .on_click(Self::on_click(cx, |this, _, _| {
                    this.command_active(engine::ViewCommand::Stop)
                }))
        } else {
            let has_page = !self.tabs.active().url.is_empty();
            button(
                "reload",
                icons::RELOAD,
                "Reload",
                has_page,
                Command::Reload,
                cx,
            )
        };
        div()
            .relative()
            .h(theme::TOOLBAR_HEIGHT)
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(2.))
            .pl(theme::SPACE_2)
            .when(self.layout == Layout::Vertical, |bar| {
                bar.window_control_area(WindowControlArea::Drag)
            })
            .when(self.layout == Layout::Horizontal, |bar| {
                bar.border_b_1().border_color(theme.border)
            })
            .child(button("back", icons::BACK, "Back", back, Command::Back, cx))
            .child(button(
                "forward",
                icons::FORWARD,
                "Forward",
                forward,
                Command::Forward,
                cx,
            ))
            .child(reload)
            .child(self.address_field(theme, window, cx))
            .child(div().flex_1())
            .children(self.guide_button(theme, window, cx))
            .child(self.downloads_button(theme, cx))
            .child(
                icon_button("menu", icons::MENU, "Menu", theme)
                    .occlude()
                    .on_click(Self::on_click(cx, |this, window, cx| {
                        if this.popup.just_closed != Some(Anchor::MainMenu) {
                            this.show_main_menu(window, cx);
                        }
                    })),
            )
            .child(div().w(theme::SPACE_2 - px(2.)).flex_none())
            .when(self.layout == Layout::Vertical, |bar| {
                bar.child(Self::window_buttons(theme, window, cx))
            })
    }

    fn downloads_button(&self, theme: &'static Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.popup.is_at(Anchor::Downloads);
        let running = self.downloads.unfinished();
        let part = self.downloads.part();
        let label: SharedString = match (running, part) {
            (0, _) => "Downloads".into(),
            (count, None) => format!("Downloads, {count} not finished").into(),
            (count, Some(part)) => {
                let part = (part * 100.).floor();
                format!("Downloads, {count} not finished, {part} percent").into()
            }
        };
        let color = if open || running > 0 {
            theme.accent
        } else {
            theme.text
        };
        // The file that the companion has just let go of falls in from above.
        let file = (self.company.handed_over() > 0 && !self.reduced_motion).then(|| {
            let id = ("file", self.company.handed_over() as usize);
            div()
                .absolute()
                .left(px(10.))
                .w(px(10.))
                .h(px(12.))
                .border_2()
                .border_color(theme.accent)
                .bg(gpui::white())
                .with_animation(id, Animation::new(theme::DROP), |file, amount| {
                    let fades = ((1. - amount) * 3.).min(1.);
                    file.top(px(-14. + 20. * amount * amount)).opacity(fades)
                })
        });
        div()
            .id("downloads")
            .occlude()
            .role(Role::Button)
            .aria_label(label)
            .relative()
            .size(theme::CONTROL)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.shape.radius)
            .tab_index(0)
            .border_2()
            .border_color(gpui::transparent_black())
            .focus_visible(|button| button.border_color(theme.accent))
            .child(
                surface(theme.hover, theme.selected, theme.shape.radius)
                    .chosen(open.then_some(theme.selected))
                    .grow(px(2.)),
            )
            .child(icon(icons::DOWNLOAD, color))
            .children(part.map(|part| {
                div()
                    .absolute()
                    .left(px(4.))
                    .right(px(4.))
                    .bottom(px(0.))
                    .h(px(3.))
                    .rounded(theme.shape.small.min(px(1.5)))
                    .bg(theme.border)
                    .overflow_hidden()
                    .child(div().h_full().w(gpui::relative(part)).bg(theme.accent))
            }))
            .children(file)
            .on_click(Self::on_click(cx, |this, window, cx| {
                if this.popup.just_closed != Some(Anchor::Downloads) {
                    this.toggle_downloads(window, cx);
                }
            }))
    }

    /// Adds a bookmark, or changes the one there is.
    fn star_button(&self, theme: &'static Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let url = &self.tabs.active().url;
        if self.private || !crate::bookmark_file::is_web(url) {
            return None;
        }
        let (name, label) = match self.library.bookmark(url) {
            Some(_) => (icons::STARRED, "Change bookmark"),
            None => (icons::STAR, "Bookmark this page"),
        };
        let button = small_button("star", name, label, theme);
        let button = button.on_click(Self::on_click(cx, |this, window, cx| {
            if this.popup.just_closed != Some(Anchor::Star) {
                this.run(Command::BookmarkPage, window, cx);
            }
        }));
        Some(button.into_any_element())
    }

    fn address_field(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let shield = self.shield_button(theme, cx);
        let star = self.star_button(theme, cx);
        let film = self.film_button(theme, cx);
        let key = self.key_button(theme, cx);
        let (name, color, label) = match self.address_mark(cx) {
            Mark::Search => (Some(icons::FIND), theme.muted, ""),
            Mark::Page(security) => {
                let (name, color) = match security {
                    // This computer is safe, but the connection to it is not encrypted.
                    Security::Neutral | Security::Local => (None, theme.muted),
                    Security::Encrypted => (Some(icons::LOCK), theme.muted),
                    Security::NotSecure | Security::BadCertificate => {
                        (Some(icons::WARNING), theme.warning)
                    }
                };
                (name, color, security.label())
            }
        };
        div()
            .absolute()
            .left(ADDRESS_LEFT)
            .right(ADDRESS_RIGHT + self.guide_button_width(window) + self.beside_toolbar())
            .occlude()
            .h(theme::CONTROL)
            .pl(theme::SPACE_2)
            .pr(px(3.))
            .flex()
            .items_center()
            .gap(theme::SPACE_2)
            .rounded(theme.shape.radius)
            // It must differ from the toolbar around it.
            .bg(match self.layout {
                Layout::Vertical => theme.raised,
                Layout::Horizontal => theme.page,
            })
            .border(theme.field_edge())
            .border_color({
                let on = self.address_focused(window, cx);
                let part = motion::to(window, "address", f32::from(on), motion::TOUCH);
                let rest = theme.field_line();
                theme::mix(rest, theme.accent, part)
            })
            .map(|field| match name {
                Some(icons::FIND) => field.child(
                    self.engine_button("engine-address", theme, cx, |this, _| {
                        let (left, top) = this.tabs_size();
                        let top = top + theme::TOOLBAR_HEIGHT - px(3.);
                        point(left + ADDRESS_LEFT, top)
                    })
                    .tab_stop(false)
                    .mx(px(-4.)),
                ),
                Some(name) => field.child(icon(name, color)),
                None => field,
            })
            .when(!label.is_empty(), |field| {
                field.child(
                    div()
                        .id("security")
                        .role(Role::Group)
                        .aria_label(label)
                        .flex_none()
                        .text_size(theme::TEXT_SMALL)
                        .text_color(color)
                        .child(label),
                )
            })
            .child(div().flex_1().min_w_0().child(self.address.clone()))
            .children(key)
            .children(film)
            .children(shield)
            .children(star)
    }

    pub(super) fn bar() -> gpui::Div {
        div()
            .h(theme::BAR_HEIGHT)
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(theme::SPACE_2)
            .px(theme::SPACE_3)
    }

    /// The frame of a field in a bar.
    pub(super) fn bar_field(focused: bool, theme: &'static Theme) -> gpui::Div {
        div()
            .h(px(28.))
            .px(theme::SPACE_2)
            .flex()
            .items_center()
            .rounded(theme.shape.radius)
            .bg(theme.raised)
            .border(theme.shape.edge)
            .border_color(if focused { theme.accent } else { theme.border })
    }

    /// In a narrow window it takes two lines, because its end matters too.
    fn bar_text(text: String) -> impl IntoElement {
        div()
            .flex_1()
            .min_w_0()
            .line_height(px(17.))
            .line_clamp(2)
            .text_ellipsis()
            .child(text)
    }

    fn find_bar(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let result = self.find.as_ref()?;
        let searched = !self.find_input.read(cx).text().is_empty();
        let summary = match (searched, result.count) {
            (false, _) => String::new(),
            (true, 0) => "No matches".into(),
            (true, count) => format!("{} of {count}", result.active),
        };
        let step = |id, name, label, command, cx: &mut Context<Self>| {
            icon_button(id, name, label, theme)
                .on_click(Self::on_click(cx, move |this, window, cx| {
                    this.run(command, window, cx)
                }))
        };
        Some(
            Self::bar()
                .key_context("FindBar")
                .child(
                    Self::bar_field(self.find_focused(window, cx), theme)
                        .w(px(260.))
                        .child(self.find_input.clone()),
                )
                .child(div().min_w(px(76.)).text_color(theme.muted).child(summary))
                .child(step(
                    "find-previous",
                    icons::UP,
                    "Previous match",
                    Command::FindPrevious,
                    cx,
                ))
                .child(step(
                    "find-next",
                    icons::DOWN,
                    "Next match",
                    Command::FindNext,
                    cx,
                ))
                .child(div().flex_1())
                .child(
                    icon_button("find-close", icons::CLOSE, "Close find bar", theme).on_click(
                        Self::on_click(cx, |this, window, cx| this.close_find(window, cx)),
                    ),
                ),
        )
    }

    /// For tests: what the bar says about closing or damage.
    pub fn notice_text(&self) -> Option<String> {
        self.leaving_text().or(match &self.notice {
            Some(Notice::Mishap(mishap)) => Some(mishap_text(mishap)),
            Some(Notice::Graphics) => Some(super::graphics::SUGGESTION.into()),
            Some(Notice::Sleep(id, ask)) => Some(self.sleep_text(*id, *ask)),
            Some(Notice::Update(about)) => Some(self.update_words(*about).0),
            _ => None,
        })
    }

    fn sleep_text(&self, id: TabId, ask: Ask) -> String {
        let name = self.tabs.get(id).map_or("", tab_label);
        super::sleep::sleep_question(ask, name)
    }

    fn notice_bar(&self, theme: &'static Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(text) = self.leaving_text() {
            return Some(self.leaving_bar(text, theme, cx).into_any_element());
        }
        if let Some(question) = self.device_question() {
            return Some(self.device_bar(question, theme, cx).into_any_element());
        }
        if let Some(Notice::Update(about)) = self.notice {
            return Some(self.update_bar(about, theme, cx).into_any_element());
        }
        if self.notice.is_none() {
            return self.trying_bar(theme, cx);
        }
        // Where the button only says "I know", a second one to dismiss it would do the same.
        let has_choice = !matches!(
            self.notice,
            Some(Notice::Mishap(_) | Notice::Sleep(_, Ask::Both))
        );
        let (text, accept) = match self.notice.as_ref()? {
            Notice::PopupBlocked(url) => {
                let host = address::authority(url);
                let target = if host.is_empty() {
                    "a blank page"
                } else {
                    host
                };
                (
                    format!("This page tried to open a window: {target}"),
                    "Open it",
                )
            }
            Notice::RestoreAfterCrashes(session) => (
                format!(
                    "dash stopped unexpectedly several times. Tabs from last time: {}",
                    session.tabs.len()
                ),
                "Restore tabs",
            ),
            Notice::Mishap(mishap) => (mishap_text(mishap), "OK"),
            Notice::Program { question, .. } => (question.clone(), "Open it"),
            Notice::Graphics => (super::graphics::SUGGESTION.into(), "Show the setting"),
            Notice::Update(_) => return None,
            Notice::Sleep(id, ask) => (
                self.sleep_text(*id, *ask),
                match ask {
                    Ask::Both => "OK",
                    _ => "Put to sleep",
                },
            ),
        };
        Some(
            Self::bar()
                .id("notice")
                .role(Role::Alert)
                .aria_label(text.clone())
                .child(icon(icons::WARNING, theme.warning))
                .child(Self::bar_text(text))
                .child(
                    main_button("notice-accept", accept, theme)
                        .on_click(Self::on_click(cx, |this, window, cx| {
                            this.answer_notice(true, window, cx)
                        })),
                )
                .children(has_choice.then(|| {
                    icon_button("notice-dismiss", icons::CLOSE, "Dismiss", theme).on_click(
                        Self::on_click(cx, |this, window, cx| {
                            this.answer_notice(false, window, cx);
                        }),
                    )
                }))
                .into_any_element(),
        )
    }

    /// How much of the window the bar takes from the page.
    pub(super) fn notice_height(&self) -> Pixels {
        let is_other = self.leaving_text().is_some() || self.device_question().is_some();
        match self.notice {
            Some(Notice::Update(about)) if !is_other => {
                let lines = self.update_words(about).1.len();
                theme::BAR_HEIGHT + UPDATE_LINE * lines as f32
            }
            _ => theme::BAR_HEIGHT,
        }
    }

    /// A new version: its name, up to three lines about it, and two buttons.
    fn update_bar(
        &self,
        about: super::updates::About,
        theme: &'static Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (title, lines, yes, no) = self.update_words(about);
        let whole = [std::slice::from_ref(&title), &lines].concat().join(". ");
        let lines = lines.into_iter().map(|line| {
            div()
                .h(UPDATE_LINE)
                .line_height(UPDATE_LINE)
                .truncate()
                .text_color(theme.muted)
                .child(line)
        });
        let get = Self::on_click(cx, |this, window, cx| this.answer_notice(true, window, cx));
        let later = Self::on_click(cx, |this, window, cx| this.answer_notice(false, window, cx));
        Self::bar()
            .h(self.notice_height())
            .items_start()
            .id("update")
            .role(Role::Status)
            .aria_label(whole)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .h(theme::BAR_HEIGHT - px(4.))
                            .line_height(theme::BAR_HEIGHT - px(4.))
                            .truncate()
                            .child(title),
                    )
                    .children(lines),
            )
            .child(
                div()
                    .flex_none()
                    .h(theme::BAR_HEIGHT)
                    .flex()
                    .items_center()
                    .gap(theme::SPACE_2)
                    .child(quiet_button("update-later", no, theme).on_click(later))
                    .child(main_button("update-now", yes, theme).on_click(get)),
            )
    }

    /// Asks whether to close the window although pages may lose something.
    fn leaving_bar(
        &self,
        text: String,
        theme: &'static Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let label = match self.graphics.restarts {
            true => "Restart anyway",
            false => "Close anyway",
        };
        let close = quiet_button("leaving-close", label, theme)
            .on_click(Self::on_click(cx, |this, window, cx| {
                this.answer_leaving(true, window, cx)
            }));
        let cancel = main_button("leaving-cancel", "Cancel", theme)
            .track_focus(&self.stay)
            .on_click(Self::on_click(cx, |this, window, cx| {
                this.answer_leaving(false, window, cx);
            }));
        Self::bar()
            .id("leaving")
            .role(Role::Alert)
            .child(icon(icons::WARNING, theme.warning))
            .child(Self::bar_text(text))
            .child(close)
            .child(cancel)
    }

    /// Asks about the camera, for example.
    fn device_bar(
        &self,
        question: String,
        theme: &'static Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let answer = |id, label, answer, cx: &mut Context<Self>| {
            text_button(id, label, theme).on_click(Self::on_click(cx, move |this, window, cx| {
                this.answer_devices(answer, window, cx);
            }))
        };
        Self::bar()
            .id("device")
            .role(Role::Alert)
            .child(div().flex_1().min_w_0().truncate().child(question))
            .child(answer("device-once", "Allow once", Answer::Once, cx))
            // A private window forgets every answer anyway.
            .when(!self.private, |bar| {
                bar.child(answer("device-always", "Always allow", Answer::Always, cx))
            })
            .child(answer("device-block", "Block", Answer::Block, cx))
            .child(
                icon_button("device-dismiss", icons::CLOSE, "Not now", theme).on_click(
                    Self::on_click(cx, |this, window, cx| {
                        this.answer_devices(Answer::Later, window, cx);
                    }),
                ),
            )
    }

    /// Shown where the page would be. A visible page covers it.
    fn frame_around_page(
        &self,
        theme: &'static Theme,
        window: &Window,
    ) -> impl IntoElement + use<> {
        let (left, top) = self.page_origin();
        let (width, height) = self.page_area(window);
        let page = gpui::Bounds::new(point(left, top), gpui::size(width, height));
        let round = match self.layout {
            Layout::Vertical => theme.shape.large,
            Layout::Horizontal => px(0.),
        };
        let paint = move |_, (), window: &mut Window, _: &mut App| {
            paint_frame(theme.chrome, page, round, window);
        };
        canvas(|_, _, _| {}, paint).absolute().inset_0()
    }

    fn behind_page(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let inset = self.layout == Layout::Vertical && !self.is_fullscreen();
        let area = div()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(if self.shows_desktop(theme) {
                // Only a breath of the page's own color.
                Rgba {
                    a: 0.28,
                    ..theme.page
                }
            } else {
                theme.page
            })
            .when(inset, |area| {
                area.ml(theme::PAGE_LEFT)
                    .mr(theme::PAGE_EDGE)
                    .mb(theme::PAGE_EDGE)
                    .rounded(theme.shape.large)
                    .when(theme.is_flat() || theme.shape.pixels, |area| {
                        area.border(theme.shape.edge).border_color(theme.border)
                    })
            });
        // dash's own pages come in gently. The area they stand on does not move.
        let here = motion::from(window, ("page-in", self.page_turn), 0., 1., motion::PAGE);
        let content = div()
            .relative()
            .size_full()
            .when(here < 1., |content| {
                content.opacity(here).top(px(6.) * (1. - here))
            })
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(theme::SPACE_4);
        // dash's own pages take the keyboard; a page of the web does so itself.
        let own = self.tabs.active().page != Page::Loaded || self.problem().is_some();
        let area = area.when(own, |area| area.track_focus(&self.library.page));
        let title = |text: &'static str| controls::title(text, theme);
        let hint = |text: &'static str| div().text_color(theme.muted).child(text);
        let content = match self.tabs.active().page {
            Page::Loaded => match self.problem() {
                Some(problem) => content.child(self.problem_page(problem, theme, window, cx)),
                None => return area.into_any_element(),
            },
            // The other unloaded tabs load as soon as they are selected.
            Page::Unloaded => match self.screen() {
                Some(screen) => content.child(self.screen_page(screen, theme, window, cx)),
                None => content.child(self.new_tab_page(theme, window, cx)),
            },
            Page::Crashed { has_view } => content
                .child(title(if has_view {
                    "This page stopped working"
                } else {
                    "The page engine stopped"
                }))
                .child(hint(
                    "Your other tabs are safe. Unsaved text here may be lost.",
                ))
                .child(
                    main_button("recover", "Reload page", theme).on_click(Self::on_click(
                        cx,
                        |this, window, cx| {
                            this.run(Command::Reload, window, cx);
                            this.focus_page(window, cx);
                        },
                    )),
                ),
        };
        area.child(content).into_any_element()
    }
}

fn mishap_text(mishap: &storage::Mishap) -> String {
    match mishap {
        storage::Mishap::Restored(time) => format!(
            "Your saved data was damaged. Bookmarks, tabs and settings are back as of {time}. \
             The history is lost."
        ),
        storage::Mishap::Lost => "Your saved data was damaged, and there was no safe copy of it. \
                                  dash started with nothing."
            .into(),
    }
}

impl Render for BrowserWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window);
        motion::begin(window);
        motion::set_still(self.reduced_motion);
        self.ghosts
            .retain(|ghost| ghost.since.elapsed() < motion::MARK);
        match self.layout {
            Layout::Vertical => self.tab_smooth.step(window),
            Layout::Horizontal => self.strip_smooth.step(window),
        }
        self.settle_rows(window, cx);
        self.pulse(window, cx);
        self.companion_frame(window, cx);
        self.keep_in_view(window);
        // However the focus went, what was typed goes with it. GPUI tells about that only while
        // the window is the active one. In a new tab there is no address that it could be taken
        // for, and it stays.
        if self.address_typed && !self.address_focused(window, cx) {
            if !self.is_new_tab() {
                self.show_page_address(window, cx);
            }
            // Its suggestions would lie on what has the focus now.
            if self.popup.is_at(Anchor::Address) {
                self.hide_popup(cx);
            }
        }
        if self.popup.is_at(Anchor::Search) && !self.search_focused(window, cx) {
            self.hide_popup(cx);
        }
        self.keep_focus(window, cx);
        self.give_back_focus(window, cx);
        let fullscreen = self.is_fullscreen();
        let vertical = self.layout == Layout::Vertical;
        let open = self.shows_desktop(theme);
        div()
            .id("browser")
            .role(Role::Application)
            .aria_label("dash")
            .key_context("Browser")
            .track_focus(&self.resting_focus)
            .size_full()
            .flex()
            .when(!vertical, |root| root.flex_col())
            .when(!open, |root| root.bg(theme.chrome))
            .when(open, |root| {
                root.child(self.frame_around_page(theme, window))
            })
            .text_color(theme.text)
            .text_size(theme::TEXT)
            .font_family(theme.shape.font)
            .child(Self::every_press(cx))
            .on_action(cx.listener(|this, run: &Run, window, cx| this.run(run.0, window, cx)))
            .on_action(cx.listener(|this, _: &commands::Submit, window, cx| {
                this.submit(window, cx);
            }))
            .on_action(cx.listener(|this, _: &commands::SubmitAside, window, cx| {
                this.submit_aside(window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &commands::SubmitCompleted, window, cx| {
                    this.submit_completed(window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &commands::Cancel, window, cx| {
                this.cancel(window, cx);
            }))
            .on_action(cx.listener(|this, _: &commands::SelectNext, window, cx| {
                this.step_selection(true, window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &commands::SelectPrevious, window, cx| {
                    this.step_selection(false, window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &commands::NextControl, window, cx| {
                this.step_control(true, window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &commands::PreviousControl, window, cx| {
                    this.step_control(false, window, cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &commands::RemoveSelected, window, cx| {
                    this.remove_selected(window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &commands::ContextMenu, window, cx| {
                this.context_menu(window, cx);
            }))
            .when(vertical && !fullscreen, |root| {
                root.children(self.light_around_page(theme, window))
            })
            .when(!fullscreen, |root| {
                if vertical {
                    root.child(self.sidebar(theme, window, cx))
                } else {
                    root.child(self.strip(theme, window, cx))
                }
            })
            .when(!fullscreen, |root| {
                root.children(self.ghosts(theme, window))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .when(!vertical && !open, |column| {
                        column.bg(self.lit_toolbar(theme))
                    })
                    .when(!fullscreen, |column| {
                        column
                            .child(self.toolbar(theme, window, cx))
                            .children(self.find_bar(theme, window, cx))
                            .children(self.tab_search_bar(theme, window, cx))
                            .children(self.notice_bar(theme, cx))
                    })
                    .child(self.behind_page(theme, window, cx))
                    // Stands for the page in the order of the Tab key.
                    .child(div().absolute().size_0().track_focus(&self.page_stop)),
            )
            .children((!fullscreen).then(|| self.companion(window, cx)).flatten())
    }
}
