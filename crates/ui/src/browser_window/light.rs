//! Lights the window around a playing video.
//!
//! Nothing here runs unless a video plays in the selected tab while dash has the
//! focus. Otherwise the light stays as it is, or goes out.

use std::time::Duration;

use engine::{Colors, ViewCommand};
use gpui::{AnyElement, Bounds, Context, Window, canvas, point, prelude::*};
use tabs::{Page, TabId};

use super::{BrowserEvent, BrowserWindow};
use crate::{
    glow::{self, Glow},
    theme::Theme,
    until_free,
};

pub(super) const GLOW_SETTING: &str = "video-glow";

impl BrowserWindow {
    /// Asks the selected page to report its videos. It must already be awake.
    pub(super) fn watch_video(&self) {
        if self.tabs.active().page == Page::Loaded {
            self.command_active(ViewCommand::WatchVideo);
        }
    }

    pub(super) fn video_changed(
        &mut self,
        id: TabId,
        plays: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tabs.active().id != id {
            return;
        }
        if plays {
            self.find_film(id);
        }
        match &mut self.glow {
            Some(glow) if plays => glow.playing = true,
            Some(_) => self.stop_glow(),
            None => return,
        }
        self.update_glow(window, cx);
    }

    pub(super) fn colors_read(
        &mut self,
        tab: TabId,
        colors: Option<Colors>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.emit(BrowserEvent::VideoRead { tab, colors });
        let still = self.reduced_motion;
        let current = self.tabs.active().id == tab;
        let Some(glow) = self.glow.as_mut().filter(|glow| current && glow.playing) else {
            return;
        };
        if colors.is_none() {
            // Not tried again until the page reports another video.
            glow.stop(still);
        } else {
            glow.aim(colors, still);
        }
        if glow.is_blending() {
            self.glow_timer = None;
        }
        self.update_glow(window, cx);
        cx.notify();
    }

    pub(super) fn stop_glow(&mut self) {
        if let Some(glow) = &mut self.glow {
            glow.stop(self.reduced_motion);
            self.glow_timer = None;
        }
    }

    pub(super) fn update_glow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let awake = self.is_focused(window) && !self.is_fullscreen() && !self.pc.is_playing();
        let Some(glow) = self.glow.as_ref().filter(|_| awake) else {
            self.glow_timer = None;
            return;
        };
        // Without animations one look is enough: colors do not change over time.
        let looks = glow.playing && !(self.reduced_motion && glow.is_lit());
        let wait = if glow.is_blending() {
            glow::FADE_STEP
        } else if !looks {
            self.glow_timer = None;
            return;
        } else if glow.is_lit() {
            glow::PAUSE
        } else {
            // The first frames of a video are often black.
            Duration::from_millis(300)
        };
        if self.glow_timer.is_some() {
            return;
        }
        let timer = cx.background_executor().timer(wait);
        self.glow_timer = Some(cx.spawn_in(window, async move |this, cx| {
            timer.await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |this, window, cx| this.move_glow(window, cx));
        }));
    }

    fn move_glow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.glow_timer = None;
        let Some(glow) = &mut self.glow else { return };
        if glow.is_blending() {
            glow.advance();
            cx.notify();
            self.update_glow(window, cx);
        } else if glow.playing {
            // `ColorsRead` goes on from here.
            self.command_active(ViewCommand::ReadColors);
        }
    }

    pub(super) fn switch_glow(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.glow.is_some() == on {
            return;
        }
        self.glow_timer = None;
        self.glow = on.then(Glow::new);
        self.save_setting(GLOW_SETTING, if on { "on" } else { "off" });
        self.watch_video();
        self.update_glow(window, cx);
        cx.notify();
    }

    fn lit(&self) -> Option<&Glow> {
        self.glow.as_ref().filter(|glow| glow.is_lit())
    }

    /// The color of the toolbar and the selected tab in the horizontal layout.
    pub(super) fn lit_toolbar(&self, theme: &Theme) -> gpui::Rgba {
        let lit = self.lit().map(|glow| glow.on(theme.raised, theme)[1]);
        lit.unwrap_or(theme.raised)
    }

    pub(super) fn lit_strip(&self, theme: &Theme) -> Option<gpui::Background> {
        Some(glow::along_strip(self.lit()?.on(theme.chrome, theme)))
    }

    /// What is behind the tabs along the top, at a part of the width.
    pub(super) fn strip_color(&self, at: f32, theme: &Theme) -> gpui::Rgba {
        match self.lit() {
            Some(glow) => glow::on_strip(glow.on(theme.chrome, theme), at),
            None => theme.chrome,
        }
    }

    /// The light around the page in the sidebar layout. It lies behind everything.
    pub(super) fn light_around_page(
        &self,
        theme: &'static Theme,
        window: &Window,
    ) -> Option<AnyElement> {
        let colors = self.lit()?.on(theme.chrome, theme);
        let (left, top) = self.page_origin();
        let (right, bottom) = self.page_margins();
        let size = window.viewport_size();
        let page = Bounds::from_corners(
            point(left, top),
            point(size.width - right, size.height - bottom),
        );
        let light = canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                glow::paint_around_page(theme.chrome, colors, size, page, window);
            },
        );
        Some(light.absolute().inset_0().into_any_element())
    }
}
