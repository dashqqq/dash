//! Where the page goes, and when the window is fullscreen.

use engine::{ViewCommand, ViewRect};
use gpui::{Context, Pixels, Window, px};

use super::BrowserWindow;
use crate::theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Tabs in a sidebar. The default.
    Vertical,
    /// Tabs in a strip along the top.
    Horizontal,
}

const NARROW: Pixels = px(680.);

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
    pub fn fitting(self, width: Pixels) -> Self {
        match width < NARROW {
            true => Self::Horizontal,
            false => self,
        }
    }

    /// The space that tabs take from the left and the top.
    pub fn tabs_size(self) -> (Pixels, Pixels) {
        match self {
            Self::Vertical => (theme::SIDEBAR_WIDTH, px(0.)),
            Self::Horizontal => (px(0.), theme::STRIP_HEIGHT),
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
        let (mut left, mut top) = self.layout.tabs_size();
        top += theme::TOOLBAR_HEIGHT;
        for shown in [self.find.is_some(), self.has_notice()] {
            if shown {
                top += theme::BAR_HEIGHT;
            }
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
            self.layout = self.chosen_layout.fitting(window.viewport_size().width);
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
        assert_eq!(Layout::Vertical.fitting(px(540.)), Layout::Horizontal);
        assert_eq!(Layout::Vertical.fitting(px(800.)), Layout::Vertical);
        assert_eq!(Layout::Horizontal.fitting(px(800.)), Layout::Horizontal);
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
