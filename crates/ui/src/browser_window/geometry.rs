//! Where the page goes, and when the window is fullscreen.

use engine::{ViewCommand, ViewRect};
use gpui::{Context, Pixels, Window, px};

use super::{BrowserWindow, side::Side};
use crate::theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Tabs in a sidebar. The default.
    Vertical,
    /// Tabs in a strip along the top.
    Horizontal,
}

impl Layout {
    pub fn from_setting(value: Option<&str>) -> Self {
        match value {
            Some("horizontal") => Self::Horizontal,
            _ => Self::Vertical,
        }
    }

    pub fn setting(self) -> &'static str {
        match self {
            Self::Vertical => "vertical",
            Self::Horizontal => "horizontal",
        }
    }

    pub fn other(self) -> Self {
        match self {
            Self::Vertical => Self::Horizontal,
            Self::Horizontal => Self::Vertical,
        }
    }

    /// Beside a sidebar, a narrow window has no room left for the address. Half of an
    /// upright monitor is that narrow.
    pub(super) fn fitting(self, width: Pixels, side: &Side) -> Self {
        match width < side.least_window() {
            true => Self::Horizontal,
            false => self,
        }
    }
}

impl BrowserWindow {
    /// True while only the page is visible.
    pub(super) fn is_fullscreen(&self) -> bool {
        self.fullscreen_chosen || self.active_live().is_some_and(|live| live.fullscreen)
    }

    /// The left and top edges of the page.
    pub(super) fn page_origin(&self) -> (Pixels, Pixels) {
        if self.is_fullscreen() {
            return (px(0.), px(0.));
        }
        let (mut left, mut top) = self.tabs_size();
        top += theme::TOOLBAR_HEIGHT;
        if self.find.is_some() || self.tab_search.open {
            top += theme::BAR_HEIGHT;
        }
        if self.has_notice() {
            top += self.notice_height();
        }
        if self.layout == Layout::Vertical {
            left += theme::PAGE_LEFT;
        }
        (left, top)
    }

    /// Free space at the right and the bottom of the page.
    pub(super) fn page_margins(&self) -> (Pixels, Pixels) {
        match self.layout {
            Layout::Vertical if !self.is_fullscreen() => (theme::PAGE_EDGE, theme::PAGE_EDGE),
            _ => (px(0.), px(0.)),
        }
    }

    pub(super) fn page_rect(&self, window: &Window) -> ViewRect {
        let (left, top) = self.page_origin();
        let left = physical(window, left);
        let top = physical(window, top);
        let (margin_right, margin_bottom) = self.page_margins();
        let size = window.viewport_size();
        ViewRect {
            left,
            top,
            right: physical(window, size.width - margin_right).max(left),
            bottom: physical(window, size.height - margin_bottom).max(top),
        }
    }

    /// Call after anything that changes the space around the page.
    pub(super) fn place_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let fullscreen = self.is_fullscreen();
        if fullscreen != self.fullscreen_applied {
            self.fullscreen_applied = fullscreen;
            // The new size arrives later as a bounds change.
            window.toggle_fullscreen();
        }
        if !fullscreen {
            let width = window.viewport_size().width;
            self.layout = self.chosen_layout.fitting(width, &self.side);
            self.side_width = self.side.width_in(width);
        }
        self.command_active(ViewCommand::SetRect(self.page_rect(window)));
        self.command_active(ViewCommand::HostMoved);
        self.place_popup(window, cx);
        self.update_companion(window, cx);
        self.update_glow(window, cx);
        cx.notify();
    }
}

pub(super) fn physical(window: &Window, value: Pixels) -> i32 {
    (f32::from(value) * window.scale_factor()).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_window_has_no_sidebar() {
        let names = Side::new(None, None);
        let icons = Side::new(None, Some("on"));
        for (chosen, width, side, expected) in [
            (Layout::Vertical, 540., names, Layout::Horizontal),
            (Layout::Vertical, 540., icons, Layout::Vertical),
            (Layout::Vertical, 480., icons, Layout::Horizontal),
            (Layout::Vertical, 800., names, Layout::Vertical),
            (Layout::Horizontal, 800., names, Layout::Horizontal),
        ] {
            assert_eq!(chosen.fitting(px(width), &side), expected, "{width}");
        }
    }

    #[test]
    fn the_layout_setting_survives_saving() {
        for layout in [Layout::Vertical, Layout::Horizontal] {
            assert_eq!(Layout::from_setting(Some(layout.setting())), layout);
            assert_eq!(layout.other().other(), layout);
        }
        assert_eq!(Layout::from_setting(None), Layout::Vertical);
        assert_eq!(Layout::from_setting(Some("?")), Layout::Vertical);
    }
}
