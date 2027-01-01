//! The companion in the agent's window. It stands on the upper edge of the page, goes to
//! what the agent does, and looks at it first.

use std::{collections::HashMap, time::Duration};

use gpui::{AnyElement, Bounds, Context, Pixels, Task, Window, canvas, point, prelude::*, px};

use super::AgentWindow;
use crate::{
    browser_window::company::{chosen_companion, is_quiet},
    companion::{self, Companion, HURRY, Job, News, Next, Picture, Room},
    motion, theme, until_free,
};

const DOT: f32 = 2.;
/// It looks at the place for this long before something happens there.
const LOOKS: Duration = Duration::from_millis(280);

pub(super) struct Company {
    pub it: Option<Companion>,
    timer: Option<Task<()>>,
    frames: bool,
    /// The user wants it quiet.
    quiet: bool,
    shown: Option<Picture>,
}

impl Company {
    pub fn new(settings: &HashMap<String, String>) -> Self {
        let mut it = chosen_companion(settings);
        if let Some(it) = &mut it {
            it.put_on_headset();
        }
        Self {
            it,
            timer: None,
            frames: false,
            quiet: is_quiet(settings),
            shown: None,
        }
    }
}

impl AgentWindow {
    fn unit(window: &Window) -> f32 {
        let scale = window.scale_factor();
        companion::device_dot(DOT, scale) / scale
    }

    fn room(&self, window: &Window) -> Room {
        Room {
            side: companion::SIDE,
            width: f32::from(self.page_area(window).size.width) / Self::unit(window),
            height: 0.,
            still: self.reduced_motion || self.company.quiet,
            drop: None,
            perch: None,
            tiny: false,
        }
    }

    pub(super) fn set_job(
        &mut self,
        job: Option<Job>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let news = job.map_or(News::JobEnded(false), News::Job);
        self.tell(news, window, cx);
    }

    pub(super) fn job_ended(&mut self, well: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.tell(News::JobEnded(well), window, cx);
    }

    fn tell(&mut self, news: News, window: &mut Window, cx: &mut Context<Self>) {
        let (now, room) = (self.started.elapsed(), self.room(window));
        if let Some(it) = &mut self.company.it {
            it.tell(news, now);
            // Also in a window that is not in front: it must not stay in the old posture.
            it.step(now, room);
            self.move_companion(window, cx);
            cx.notify();
        }
    }

    /// It goes above this place of the page and looks down at it. Returns how long that takes.
    pub(super) fn companion_to(
        &mut self,
        [left, top, width, height]: [f64; 4],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Duration {
        let (now, unit) = (self.started.elapsed(), Self::unit(window));
        let Some(it) = &mut self.company.it else {
            // The frame around it is seen all the same.
            return LOOKS;
        };
        let x = (left + width / 2.) as f32 / unit;
        let y = -(top + height / 2.) as f32 / unit;
        // A little beside it, so that it is seen to look there.
        let stands = if x > 60. { x - 22. } else { x + 22. };
        let goes = (it.x() - stands).abs() > 14.;
        if goes {
            it.send(stands);
        }
        it.watch(Some((x, y)), now);
        self.move_companion(window, cx);
        cx.notify();
        if goes && !self.reduced_motion && !self.company.quiet {
            Duration::from_secs_f32(HURRY) + LOOKS
        } else {
            LOOKS
        }
    }

    /// It looks at the page as a whole.
    pub(super) fn companion_reads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.started.elapsed();
        if let Some(it) = &mut self.company.it {
            it.watch(Some((it.x(), -80.)), now);
            self.move_companion(window, cx);
            cx.notify();
        }
    }

    pub(super) fn move_companion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.company.timer = None;
        self.company.frames = false;
        // The user may watch it beside the program that they work with. But when nothing
        // happens, it rests like in every other window without the focus.
        let is_seen = window.is_window_active() || self.company.is_busy();
        let (now, room) = (self.started.elapsed(), self.room(window));
        let Some(it) = self.company.it.as_mut().filter(|_| is_seen) else {
            return;
        };
        match it.step(now, room) {
            Next::Never => {}
            Next::Frame => self.company.frames = true,
            Next::After(wait) => {
                let timer = cx
                    .background_executor()
                    .timer(wait.max(Duration::from_millis(16)));
                self.company.timer = Some(cx.spawn_in(window, async move |this, cx| {
                    timer.await;
                    until_free(cx.window_handle(), cx).await;
                    let _ = this.update_in(cx, |this, window, cx| this.move_companion(window, cx));
                }));
            }
        }
        let picture = it.picture(now, room.still);
        if self.company.frames || self.company.shown != Some(picture) {
            cx.notify();
        }
    }

    /// Once for every frame, before the window is drawn.
    pub(super) fn companion_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.company.frames {
            self.move_companion(window, cx);
        }
        if self.company.frames {
            motion::next_frame(window);
        }
    }

    pub(super) fn companion(&mut self, window: &Window) -> Option<AnyElement> {
        let area = self.page_area(window);
        let ground = area.origin - point(px(0.), theme::LEDGE_LINE);
        let now = self.started.elapsed();
        let it = self.company.it.as_mut()?;
        let picture = it.picture(now, self.reduced_motion || self.company.quiet);
        let runs = it.runs(&picture);
        self.company.shown = Some(picture);
        let paint = move |_: Bounds<Pixels>, (), window: &mut Window, _: &mut gpui::App| {
            let unit = Self::unit(window);
            let x = ground.x + px(picture.x * unit);
            let feet = ground.y - px(picture.up * unit);
            companion::paint(&runs, x, feet, DOT, picture.mirrored, window);
        };
        let overlay = canvas(|_, _, _| {}, paint).absolute().inset_0().size_full();
        Some(overlay.into_any_element())
    }
}

impl Company {
    fn is_busy(&self) -> bool {
        let it = self.it.as_ref();
        it.is_some_and(|it| it.is_working() || it.is_moving())
    }
}
