//! Smooth scrolling for dash's own pages, and their slim bar.
//!
//! A turn of the wheel sends the page to a place, and the next turn sends it on from where
//! it is. A touchpad moves it directly, because the finger must never be ahead of it.

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    App, Bounds, Hitbox, HitboxBehavior, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Rgba, ScrollDelta, ScrollEvent, ScrollHandle, Styled, Window, canvas,
    fill, point, px, size,
};

use crate::{
    motion::{self, Spring},
    theme::Theme,
};

/// How long one turn of the wheel takes to arrive. Half of the way is done in a sixth of it.
const WHEEL: Duration = Duration::from_millis(140);
/// Wheels that turn in small parts, and touchpads that pretend to be a wheel.
const FINE: Duration = Duration::from_millis(40);
/// Windows counts three lines for one notch, and web pages move a hundred points.
const LINE: Pixels = px(100. / 3.);
/// Where the bar can be taken, and how wide it is seen.
const REACH: Pixels = px(12.);
const THIN: f32 = 4.;
const WIDE: f32 = 7.;
const SHORTEST: f32 = 32.;

#[derive(Clone, Default)]
pub struct Smooth(Rc<State>);

#[derive(Default)]
struct State {
    handle: ScrollHandle,
    /// It goes from left to right, like the tabs along the top.
    sideways: bool,
    way: Cell<Option<Spring>>,
    /// Where this put it last. If it is elsewhere, something else has moved it.
    put: Cell<f32>,
    /// The bar is held, this far below its top.
    held: Cell<Option<Pixels>>,
}

/// The bar beside `view` for a page that is `most` longer than it: its top and its height.
fn thumb(view: f32, most: f32, at: f32) -> (f32, f32) {
    let high = (view * view / (view + most)).max(SHORTEST).min(view);
    ((view - high) * (at / most).clamp(0., 1.), high)
}

impl Smooth {
    pub fn over(handle: ScrollHandle) -> Self {
        Self(Rc::new(State {
            handle,
            ..Default::default()
        }))
    }

    /// From left to right. The wheel moves it as well.
    pub fn along(handle: ScrollHandle) -> Self {
        Self(Rc::new(State {
            handle,
            sideways: true,
            ..Default::default()
        }))
    }

    /// The part of a place that this moves along.
    fn part(&self, place: gpui::Point<Pixels>) -> f32 {
        f32::from(if self.0.sideways { place.x } else { place.y })
    }

    pub fn handle(&self) -> &ScrollHandle {
        &self.0.handle
    }

    fn most(&self) -> f32 {
        // The edges of a list can be a little more than its place. That is nothing to scroll.
        match self.part(self.0.handle.max_offset()) {
            most if most > 4. => most,
            _ => 0.,
        }
    }

    fn at(&self) -> f32 {
        -self.part(self.0.handle.offset())
    }

    fn put(&self, at: f32) {
        let now = self.0.handle.offset();
        self.0.handle.set_offset(match self.0.sideways {
            true => point(px(-at), now.y),
            false => point(now.x, px(-at)),
        });
        self.0.put.set(at);
    }

    /// Call before the page is laid out, each time.
    pub fn step(&self, window: &Window) {
        let Some(way) = self.0.way.get() else { return };
        if (self.at() - self.0.put.get()).abs() > 0.5 {
            self.0.way.set(None);
            return;
        }
        let now = Instant::now();
        // Between two pixels, letters would be blurred.
        let scale = window.scale_factor();
        self.put((way.smoothly(now) * scale).round() / scale);
        if way.moves(now) {
            motion::next_frame(window);
        } else {
            self.0.way.set(None);
        }
    }

    /// Sends the page on by so much. Returns whether it can move at all.
    fn send(&self, by: f32, time: Duration) -> bool {
        let most = self.most();
        if most <= 0. {
            return false;
        }
        let now = Instant::now();
        let at = self.at();
        let mut way = match self.0.way.get() {
            Some(way) if (at - self.0.put.get()).abs() <= 0.5 => way,
            _ => Spring::at(at, now),
        };
        self.0.put.set(at);
        // Turning back starts from what is seen, not from where it would have gone.
        let from = match (way.target() - at) * by < 0. {
            true => at,
            false => way.target(),
        };
        way.aim((from + by).clamp(0., most), time, now);
        self.0.way.set(Some(way));
        true
    }

    fn drag(&self, at: f32) {
        self.0.way.set(None);
        self.put(at.clamp(0., self.most()));
    }

    /// Lies over the page, takes the wheel and draws the bar at its right edge.
    pub fn bar(&self, theme: &'static Theme) -> impl IntoElement + use<> {
        let (before, state) = (self.clone(), self.clone());
        canvas(
            move |area, window, _| before.areas(area, window),
            move |area, hit, window, _| state.paint(area, hit, theme, window),
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// Only shows that there is more, and where one is. Beside rows with buttons of their own, a bar
    /// that takes the mouse would be in the way.
    pub fn mark(&self, theme: &'static Theme) -> impl IntoElement + use<> {
        let state = self.clone();
        canvas(
            |_, _, _| {},
            move |area, (), window, _| {
                if state.most() <= 0. {
                    return;
                }
                let list = state.0.handle.bounds();
                let (top, high) = thumb(list.size.height.into(), state.most(), state.at());
                let place = Bounds::new(
                    point(area.right() - px(THIN + 2.), list.top() + px(top + 2.)),
                    size(px(THIN), px((high - 4.).max(1.))),
                );
                let color = Rgba {
                    a: if theme.is_high_contrast() { 1. } else { 0.35 },
                    ..theme.muted
                };
                let round = px(THIN / 2.).min(theme.shape.radius);
                window.paint_quad(fill(place, color).corner_radii(round));
            },
        )
        .absolute()
        .inset_0()
    }

    /// Takes the wheel over the page, and nothing else.
    pub fn wheel(&self, tell: impl Fn(&(), &mut Window, &mut App) + 'static) -> impl IntoElement {
        let (before, state) = (self.clone(), self.clone());
        canvas(
            move |_, window, _| {
                let view = before.0.handle.bounds();
                (before.most() > 0.).then(|| window.insert_hitbox(view, HitboxBehavior::Normal))
            },
            move |_, hit, window, _| {
                if let Some(hit) = hit {
                    state.take_wheel(hit, window, tell);
                }
            },
        )
        .absolute()
        .size_0()
    }

    fn take_wheel(
        &self,
        area: Hitbox,
        window: &mut Window,
        tell: impl Fn(&(), &mut Window, &mut App) + 'static,
    ) {
        let seen = window.current_view();
        let view = self.0.handle.bounds().size;
        let view = self.part(point(view.width, view.height));
        let state = self.clone();
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if !phase.capture() || !area.should_handle_scroll(window) || event.modifiers.control {
                return;
            }
            // A row from left to right goes along with either way of the wheel.
            let pick = |x: f32, y: f32| match state.0.sideways {
                true if x != 0. => x,
                _ => y,
            };
            let moved = match event.delta {
                ScrollDelta::Pixels(by) if pick(by.x.into(), by.y.into()) != 0. => {
                    state.drag(state.at() - pick(by.x.into(), by.y.into()));
                    true
                }
                ScrollDelta::Lines(by) if pick(by.x, by.y) != 0. => {
                    // Windows can be set to a whole screen for each notch.
                    let most = view * 0.9;
                    let by = (-pick(by.x, by.y) * f32::from(LINE)).clamp(-most, most);
                    let time = if by.abs() < 20. { FINE } else { WHEEL };
                    state.send(by, time)
                }
                _ => false,
            };
            if moved {
                cx.stop_propagation();
                cx.notify(seen);
                tell(&(), window, cx);
            }
        });
    }

    /// Where the bar can be taken, and where the wheel counts.
    fn areas(&self, area: Bounds<Pixels>, window: &mut Window) -> Option<(Hitbox, Hitbox)> {
        if self.most() <= 0. {
            return None;
        }
        let view = self.0.handle.bounds();
        let bar = Bounds::new(
            point(area.right() - REACH, view.top()),
            size(REACH, view.size.height),
        );
        let bar = window.insert_hitbox(bar, HitboxBehavior::BlockMouse);
        // Above the bar, so that the wheel works there too.
        Some((bar, window.insert_hitbox(area, HitboxBehavior::Normal)))
    }

    fn paint(
        &self,
        area: Bounds<Pixels>,
        hit: Option<(Hitbox, Hitbox)>,
        theme: &'static Theme,
        window: &mut Window,
    ) {
        let Some((bar, all)) = hit else { return };
        let track = bar.bounds;
        let view = f32::from(track.size.height);
        let (top, high) = thumb(view, self.most(), self.at());
        let over = bar.is_hovered(window) || self.0.held.get().is_some();
        let wide = if over { WIDE } else { THIN };
        let place = Bounds::new(
            point(area.right() - px(wide + 3.), track.top() + px(top + 2.)),
            size(px(wide), px((high - 4.).max(1.))),
        );
        let color = Rgba {
            a: match (theme.is_high_contrast(), over) {
                (true, _) => 1.,
                (_, true) => 0.7,
                _ => 0.35,
            },
            ..theme.muted
        };
        let round = px(wide / 2.).min(theme.shape.radius);
        window.paint_quad(fill(place, color).corner_radii(round));

        self.take_wheel(all, window, |(), _, _| {});
        let seen = window.current_view();
        let state = self.clone();
        let taken = bar.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if !phase.capture() || event.button != MouseButton::Left || !taken.is_hovered(window) {
                return;
            }
            let at = event.position.y - track.top();
            if (px(top)..px(top + high)).contains(&at) {
                state.0.held.set(Some(at - px(top)));
            } else {
                // A page towards the pointer, as in every other program.
                let by = if at < px(top) { -view } else { view };
                state.send(by * 0.9, WHEEL);
            }
            cx.stop_propagation();
            cx.notify(seen);
        });
        let state = self.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if !phase.capture() {
                return;
            }
            if let Some(held) = state.0.held.get() {
                if event.pressed_button == Some(MouseButton::Left) {
                    let way = (view - high).max(1.);
                    let at = f32::from(event.position.y - track.top() - held) / way;
                    state.drag(at * state.most());
                } else {
                    state.0.held.set(None);
                }
                cx.notify(seen);
            } else if bar.is_hovered(window) != over {
                cx.notify(seen);
            }
        });
        let state = self.clone();
        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
            if phase.capture() && state.0.held.take().is_some() {
                cx.notify(seen);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_shows_how_much_there_is_and_where_it_is() {
        assert_eq!(thumb(500., 500., 0.), (0., 250.));
        assert_eq!(thumb(500., 500., 500.), (250., 250.));
        // It can always be taken.
        let (top, high) = thumb(500., 100_000., 100_000.);
        assert_eq!((top, high), (500. - SHORTEST, SHORTEST));
        assert_eq!(thumb(20., 100., 50.), (0., 20.));
    }
}
