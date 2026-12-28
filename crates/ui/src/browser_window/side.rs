//! How wide the sidebar is: as the user pulled it, or a narrow one with icons only.

use gpui::{
    App, Bounds, Context, CursorStyle, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Window, canvas, div, prelude::*, px,
};

use super::{BrowserWindow, geometry::Layout};
use crate::theme::{self, Theme};

pub(super) const WIDTH_SETTING: &str = "sidebar-width";
pub(super) const SLIM_SETTING: &str = "sidebar-icons-only";

/// Room for one icon, and what is around it.
const SLIM: Pixels = px(56.);
const NARROWEST: Pixels = px(168.);
const WIDEST: Pixels = px(420.);
/// Pulled further in than this, only the icons stay.
const SNAP: Pixels = px(112.);
/// What the page and its toolbar need beside it.
const BESIDE: Pixels = px(452.);
/// The part of the edge that can be taken hold of, and how much of it is left of the edge.
const EDGE: Pixels = px(10.);
const EDGE_INSIDE: Pixels = px(6.);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Side {
    /// As the user pulled it. Kept while only icons are shown.
    width: Pixels,
    slim: bool,
    /// While the edge is held: how far from it the pointer is.
    held: Option<Pixels>,
}

impl Side {
    pub fn new(width: Option<&str>, slim: Option<&str>) -> Self {
        let width = width.and_then(|it| it.parse::<f32>().ok());
        let width = width.filter(|it| it.is_finite());
        Self {
            width: width.map_or(theme::SIDEBAR_WIDTH, |it| px(it).clamp(NARROWEST, WIDEST)),
            slim: slim == Some("on"),
            held: None,
        }
    }

    pub fn is_slim(&self) -> bool {
        self.slim
    }

    /// The least that a window needs to have a sidebar at all.
    pub fn least_window(&self) -> Pixels {
        BESIDE
            + if self.slim {
                SLIM
            } else {
                theme::SIDEBAR_WIDTH
            }
    }

    /// Its width in a window of this width. The page keeps its room.
    pub fn width_in(&self, window: Pixels) -> Pixels {
        match self.slim {
            true => SLIM,
            false => self.width.min(window - BESIDE).max(NARROWEST),
        }
    }

    /// The pointer has pulled the edge to here.
    fn pull(&mut self, to: Pixels) {
        self.slim = to < SNAP;
        if !self.slim {
            self.width = to.clamp(NARROWEST, WIDEST).round();
        }
    }
}

impl BrowserWindow {
    /// The sidebar shows icons only.
    pub(super) fn is_slim(&self) -> bool {
        self.layout == Layout::Vertical && self.side.is_slim()
    }

    /// The space that tabs take from the left and the top.
    pub(super) fn tabs_size(&self) -> (Pixels, Pixels) {
        match self.layout {
            Layout::Vertical => (self.side_width, px(0.)),
            Layout::Horizontal => (px(0.), theme::STRIP_HEIGHT),
        }
    }

    pub(super) fn switch_slim(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // With tabs along the top there is nothing to make narrow.
        if self.chosen_layout != Layout::Vertical {
            return;
        }
        self.side.slim = !self.side.slim;
        self.side_changed(window, cx);
    }

    fn side_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let width = f32::from(self.side.width).to_string();
        self.save_setting(WIDTH_SETTING, width);
        self.save_setting(SLIM_SETTING, if self.side.slim { "on" } else { "off" });
        self.hide_name(cx);
        self.place_page(window, cx);
    }

    /// For tests: where the page begins, and how the sidebar is.
    pub(super) fn describe_side(&self) -> String {
        let kind = match (self.layout, self.side.slim) {
            (Layout::Horizontal, _) => "top",
            (_, true) => "icons",
            (_, false) => "names",
        };
        format!("side {kind} {}", f32::from(self.tabs_size().0))
    }

    fn edge_pressed(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.click_count == 2 {
            // Back to how it came.
            self.side = Side::new(None, None);
            self.side_changed(window, cx);
        } else {
            self.side.held = Some(event.position.x - self.side_width);
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn edge_moved(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(from) = self.side.held else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            // The button came up outside the window.
            self.edge_released(window, cx);
            return;
        }
        let before = self.side;
        self.side.pull(event.position.x - from);
        if before != self.side {
            self.place_page(window, cx);
        }
    }

    fn edge_released(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.side.held.take().is_some() {
            self.side_changed(window, cx);
        }
    }

    /// What the user pulls to make it wider or narrower. The toolbar's row stays free: the
    /// window is moved by it.
    pub(super) fn side_edge(
        &self,
        theme: &'static Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let held = self.side.held.is_some();
        let view = cx.entity();
        let follow = move |_: Bounds<Pixels>, (): (), window: &mut Window, _: &mut App| {
            if !held {
                return;
            }
            window.set_window_cursor_style(CursorStyle::ResizeLeftRight);
            let this = view.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase.capture() {
                    this.update(cx, |this, cx| this.edge_moved(event, window, cx));
                    cx.stop_propagation();
                }
            });
            let this = view.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase.capture() && event.button == MouseButton::Left {
                    this.update(cx, |this, cx| this.edge_released(window, cx));
                }
            });
        };
        div()
            .id("side-edge")
            .group("side-edge")
            .absolute()
            .top(theme::TOOLBAR_HEIGHT)
            .bottom_0()
            .right(EDGE_INSIDE - EDGE)
            .w(EDGE)
            .cursor(CursorStyle::ResizeLeftRight)
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::edge_pressed))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom(theme::PAGE_EDGE)
                    .left(EDGE_INSIDE - px(1.))
                    .w(px(2.))
                    .rounded(px(1.))
                    .bg(theme.accent)
                    .when(!held, |line| {
                        line.opacity(0.)
                            .group_hover("side-edge", |line| line.opacity(1.))
                    }),
            )
            .child(canvas(|_, _, _| {}, follow).absolute().size_0())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulling_it_far_in_leaves_the_icons_and_out_again_the_names() {
        let mut side = Side::new(None, None);
        assert_eq!(side.width_in(px(1200.)), theme::SIDEBAR_WIDTH);
        side.pull(px(300.4));
        assert_eq!(side.width_in(px(1200.)), px(300.));
        side.pull(px(130.));
        assert_eq!((side.slim, side.width), (false, NARROWEST));
        side.pull(px(60.));
        assert_eq!(side.width_in(px(1200.)), SLIM);
        // The names come back as wide as they were.
        side.slim = false;
        assert_eq!(side.width_in(px(1200.)), NARROWEST);
        side.pull(px(900.));
        assert_eq!(side.width_in(px(2000.)), WIDEST);
    }

    #[test]
    fn the_page_keeps_its_room() {
        let mut side = Side::new(Some("420"), None);
        assert_eq!(side.width_in(px(700.)), px(248.));
        assert_eq!(side.width_in(px(1000.)), px(420.));
        assert_eq!(side.least_window(), px(680.));
        side.slim = true;
        assert_eq!(side.least_window(), px(508.));
    }

    #[test]
    fn a_damaged_setting_is_the_usual_width() {
        for text in ["", "x", "NaN", "inf", "-inf"] {
            let side = Side::new(Some(text), Some("?"));
            assert_eq!(side, Side::new(None, None), "{text}");
        }
        assert_eq!(Side::new(Some("-5"), None).width, NARROWEST);
        assert_eq!(Side::new(Some("300"), Some("on")).width, px(300.));
    }
}
