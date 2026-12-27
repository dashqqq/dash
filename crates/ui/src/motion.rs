//! Everything that moves in dash's interface.
//!
//! A thing that moves is a spring: it can be sent somewhere else at any moment and goes
//! on from where it is, with the speed it has. While something moves, the view asks for
//! another frame. Otherwise nothing here runs.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, App, Bounds, Corners, Element, ElementId, GlobalElementId, Hitbox, HitboxBehavior,
    InspectorElementId, IntoElement, LayoutId, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, Position, Rgba, Style, Window, WindowId, fill, point, px, relative,
};

/// The pointer leaves, a button is let go. Coming and pressing show at once.
pub const TOUCH: Duration = Duration::from_millis(80);
/// Another page of dash, or another section of one.
pub const PAGE: Duration = Duration::from_millis(90);
/// Switches, and the markers of what is chosen.
pub const MARK: Duration = Duration::from_millis(110);
/// Menus and panels.
pub const PANEL: Duration = Duration::from_millis(130);
/// Tabs open, close and change places.
pub const TAB: Duration = Duration::from_millis(180);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Manner {
    #[default]
    Smooth,
    /// In four jumps, as in old games.
    Stepped,
    /// Everything is at its end at once.
    Still,
}

thread_local! {
    static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) };
    static STILL: Cell<bool> = const { Cell::new(false) };
    static STEPPED: Cell<bool> = const { Cell::new(false) };
    static VALUES: RefCell<HashMap<(WindowId, ElementId), Value>> = RefCell::default();
}

/// Windows' "Animation effects" is off.
pub fn set_still(still: bool) {
    STILL.set(still);
}

pub fn set_stepped(stepped: bool) {
    STEPPED.set(stepped);
}

fn manner() -> Manner {
    if STILL.get() {
        Manner::Still
    } else if STEPPED.get() {
        Manner::Stepped
    } else {
        Manner::Smooth
    }
}

struct Frame {
    began: Instant,
    /// Something moves, so another frame must follow.
    is_awaited: bool,
    /// It followed such a frame, and its beginning is known already.
    follows: bool,
}

/// For the test of smoothness: from one frame to the next while something moves.
#[derive(Default)]
struct Watch {
    frames: HashMap<WindowId, Frame>,
    times: Vec<Duration>,
}

/// Starts or stops the watch, and returns what it has seen.
pub fn watch(on: bool) -> Vec<Duration> {
    let seen = WATCH.replace(on.then(Watch::default));
    seen.map_or_else(Vec::new, |watch| watch.times)
}

/// A window draws itself. Only for the watch.
pub fn begin(window: &Window) {
    let id = Window::window_handle(window).window_id();
    WATCH.with_borrow_mut(|watch| {
        let Some(watch) = watch else { return };
        let now = Instant::now();
        let frame = watch.frames.entry(id).or_insert(Frame {
            began: now,
            is_awaited: false,
            follows: true,
        });
        // Nothing moved in the frame before, so nobody waited for this one.
        if !std::mem::replace(&mut frame.follows, false) && !frame.is_awaited {
            frame.began = now;
        }
    });
}

/// Something moves, so this window needs another frame.
pub fn next_frame(window: &Window) {
    window.request_animation_frame();
    let id = Window::window_handle(window).window_id();
    let waits = WATCH.with_borrow_mut(|watch| {
        let watch = watch.as_mut()?;
        let frame = watch.frames.get_mut(&id)?;
        (!std::mem::replace(&mut frame.is_awaited, true)).then_some(())
    });
    if waits.is_none() {
        return;
    }
    window.on_next_frame(move |_, _| {
        WATCH.with_borrow_mut(|watch| {
            let Some(watch) = watch else { return };
            let now = Instant::now();
            let frame = Frame {
                began: now,
                is_awaited: false,
                follows: true,
            };
            if let Some(last) = watch.frames.insert(id, frame) {
                watch.times.push(now.duration_since(last.began));
            }
        });
    });
}

/// A critically damped spring: it arrives without swinging past.
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    from: f32,
    target: f32,
    /// At `since`, by the second.
    speed: f32,
    since: Instant,
    time: Duration,
}

impl Spring {
    pub fn at(place: f32, now: Instant) -> Self {
        Self {
            from: place,
            target: place,
            speed: 0.,
            since: now,
            time: Duration::ZERO,
        }
    }

    /// Place and speed.
    fn state(&self, now: Instant) -> (f32, f32) {
        let passed = now.saturating_duration_since(self.since);
        if passed >= self.time {
            return (self.target, 0.);
        }
        // With this stiffness, less than half a percent of the way is left at the end.
        let stiff = 7.5 / self.time.as_secs_f32();
        let passed = passed.as_secs_f32();
        let start = self.from - self.target;
        let push = self.speed + stiff * start;
        let fade = (-stiff * passed).exp();
        let place = (start + push * passed) * fade;
        (self.target + place, push * fade - stiff * place)
    }

    pub fn aim(&mut self, target: f32, time: Duration, now: Instant) {
        if target == self.target {
            return;
        }
        let (from, speed) = self.state(now);
        *self = Self {
            from,
            target,
            speed,
            since: now,
            time,
        };
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    /// As `place`, but never in jumps: a page that jumps cannot be read.
    pub fn smoothly(&self, now: Instant) -> f32 {
        match manner() {
            Manner::Still => self.target,
            _ => self.state(now).0,
        }
    }

    pub fn moves(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.since) < self.time
    }

    pub fn place(&self, now: Instant) -> f32 {
        self.shown(now, manner())
    }

    fn shown(&self, now: Instant, manner: Manner) -> f32 {
        let (place, way) = (self.state(now).0, self.target - self.from);
        match manner {
            Manner::Smooth => place,
            Manner::Still => self.target,
            Manner::Stepped if way == 0. => self.target,
            Manner::Stepped => self.from + way * ((place - self.from) / way * 4.).floor() / 4.,
        }
    }
}

struct Value {
    spring: Spring,
    used: Instant,
}

/// Where the thing with this name is on its way to `target`. It starts there.
pub fn to(window: &Window, name: impl Into<ElementId>, target: f32, time: Duration) -> f32 {
    from(window, name, target, target, time)
}

/// As `to`, but it comes from `start` when it is first seen. A name must not be used
/// again for something new.
pub fn from(
    window: &Window,
    name: impl Into<ElementId>,
    start: f32,
    target: f32,
    time: Duration,
) -> f32 {
    /// Names that have not been drawn for a while belong to things that are gone.
    const MANY: usize = 512;
    const OLD: Duration = Duration::from_secs(60);
    let now = Instant::now();
    let key = (Window::window_handle(window).window_id(), name.into());
    let (place, moves) = VALUES.with_borrow_mut(|values| {
        if values.len() > MANY {
            values.retain(|_, value| now.duration_since(value.used) < OLD);
        }
        let value = values.entry(key).or_insert_with(|| Value {
            spring: Spring::at(start, now),
            used: now,
        });
        value.used = now;
        value.spring.aim(target, time, now);
        (value.spring.place(now), value.spring.moves(now))
    });
    if moves && manner() != Manner::Still {
        next_frame(window);
    }
    place
}

// The surface of anything that can be pointed at

/// The background of a button or row. It is there as soon as the pointer is, and only goes
/// softly. Put it first into a `relative` parent.
pub struct Surface {
    name: ElementId,
    hover: Rgba,
    press: Rgba,
    /// The background while this is the chosen one.
    chosen: Option<Rgba>,
    radius: Corners<Pixels>,
    /// How far it reaches beyond the inside of its parent, which has a border.
    grow: Pixels,
}

pub fn surface(hover: Rgba, press: Rgba, radius: Pixels) -> Surface {
    Surface {
        name: "surface".into(),
        hover,
        press,
        chosen: None,
        radius: Corners::all(radius),
        grow: px(0.),
    }
}

impl Surface {
    pub fn corners(mut self, corners: Corners<Pixels>) -> Self {
        self.radius = corners;
        self
    }

    pub fn chosen(mut self, color: Option<Rgba>) -> Self {
        self.chosen = color;
        self
    }

    pub fn grow(mut self, by: Pixels) -> Self {
        self.grow = by;
        self
    }
}

struct Touch {
    hover: Spring,
    press: Spring,
    chosen: Spring,
    color: Rgba,
    down: Rc<Cell<bool>>,
}

fn faded(color: Rgba, part: f32) -> Rgba {
    Rgba {
        a: color.a * part.clamp(0., 1.),
        ..color
    }
}

impl Element for Surface {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(self.name.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style {
            position: Position::Absolute,
            ..Default::default()
        };
        style.inset.left = px(0.).into();
        style.inset.top = px(0.).into();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        _: &mut App,
    ) -> Hitbox {
        window.insert_hitbox(bounds.dilate(self.grow), HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(id) = id else { return };
        let now = Instant::now();
        let hovered = hitbox.is_hovered(window) && !cx.has_active_drag();
        let is_chosen = self.chosen.is_some();
        let parts = window.with_element_state(id, |state: Option<Touch>, _| {
            let mut state = state.unwrap_or_else(|| Touch {
                hover: Spring::at(0., now),
                press: Spring::at(0., now),
                chosen: Spring::at(f32::from(is_chosen), now),
                color: gpui::transparent_black().into(),
                down: Rc::default(),
            });
            let pressed = hovered && state.down.get();
            for (spring, on) in [(&mut state.hover, hovered), (&mut state.press, pressed)] {
                if on {
                    *spring = Spring::at(1., now);
                } else {
                    spring.aim(0., TOUCH, now);
                }
            }
            state.chosen.aim(f32::from(is_chosen), MARK, now);
            if let Some(color) = self.chosen {
                state.color = color;
            }
            let moves = [state.hover, state.press, state.chosen]
                .iter()
                .any(|spring| spring.moves(now));
            let seen = (
                state.hover.place(now),
                state.press.place(now),
                state.chosen.place(now),
                state.color,
                state.down.clone(),
                moves,
            );
            (seen, state)
        });
        let (hover, press, chosen, color, down, moves) = parts;
        let layers = [
            (color, chosen),
            // What is chosen does not change under the pointer.
            (self.hover, hover * (1. - chosen)),
            (self.press, press),
        ];
        for (color, part) in layers {
            if part > 0.004 {
                let quad = fill(hitbox.bounds, faded(color, part)).corner_radii(self.radius);
                window.paint_quad(quad);
            }
        }
        if moves && manner() != Manner::Still {
            next_frame(window);
        }

        let view = window.current_view();
        let (place, let_go) = (hitbox.clone(), down.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            // It may have been let go over another window.
            let let_go = event.pressed_button.is_none() && let_go.replace(false);
            if phase.capture() && (let_go || place.is_hovered(window) != hovered) {
                cx.notify(view);
            }
        });
        let (place, pressed) = (hitbox.clone(), down.clone());
        window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
            if phase.capture() && place.is_hovered(window) {
                pressed.set(true);
                cx.notify(view);
            }
        });
        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
            if phase.capture() && down.replace(false) {
                cx.notify(view);
            }
        });
    }
}

// Things that change places

/// Shows its child on the way from its last place to its new one.
pub struct Glide {
    name: ElementId,
    child: AnyElement,
    places: Option<Places>,
    key: u64,
}

/// Where things were drawn last, in the window.
pub type Places = Rc<RefCell<HashMap<u64, Bounds<Pixels>>>>;

pub fn glide(name: impl Into<ElementId>, child: impl IntoElement) -> Glide {
    Glide {
        name: name.into(),
        child: child.into_any_element(),
        places: None,
        key: 0,
    }
}

impl Glide {
    /// Also notes where the child is.
    pub fn noting(mut self, places: &Places, key: u64) -> Self {
        self.places = Some(places.clone());
        self.key = key;
        self
    }
}

impl Element for Glide {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.name.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let now = Instant::now();
        // Scrolling moves everything at once, and is not a change of place.
        let place = bounds.origin - window.element_offset();
        let mut offset = Point::default();
        if let Some(id) = id {
            let (x, y) = (f32::from(place.x), f32::from(place.y));
            let (shown, moves) =
                window.with_element_state(id, |state: Option<(Spring, Spring)>, _| {
                    let start = || (Spring::at(x, now), Spring::at(y, now));
                    let mut state = state.unwrap_or_else(start);
                    state.0.aim(x, TAB, now);
                    state.1.aim(y, TAB, now);
                    let shown = point(px(state.0.place(now)), px(state.1.place(now)));
                    ((shown, state.0.moves(now) || state.1.moves(now)), state)
                });
            if moves && manner() != Manner::Still {
                next_frame(window);
            }
            offset = shown - place;
        }
        if let Some(places) = &self.places {
            let bounds = Bounds::new(bounds.origin + offset, bounds.size);
            places.borrow_mut().insert(self.key, bounds);
        }
        window.with_element_offset(offset, |window| self.child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIME: Duration = Duration::from_millis(200);

    fn after(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn it_arrives_in_time_and_never_passes_its_end() {
        let start = Instant::now();
        let mut spring = Spring::at(0., start);
        assert!(!spring.moves(start));
        spring.aim(100., TIME, start);
        let mut last = 0.;
        for ms in 0..200 {
            let place = spring.shown(after(start, ms), Manner::Smooth);
            assert!(place >= last && place <= 100., "{ms} ms: {place}");
            last = place;
        }
        assert!(last > 99., "{last}");
        assert!(spring.moves(after(start, 199)) && !spring.moves(after(start, 200)));
        assert_eq!(spring.shown(after(start, 200), Manner::Smooth), 100.);
    }

    #[test]
    fn turning_back_starts_where_it_is_and_with_its_speed() {
        let start = Instant::now();
        let mut spring = Spring::at(0., start);
        spring.aim(100., TIME, start);
        let turn = after(start, 40);
        let (place, speed) = spring.state(turn);
        assert!(speed > 0.);
        spring.aim(0., TIME, turn);
        let (now, still) = spring.state(turn);
        assert!((now - place).abs() < 0.01 && (still - speed).abs() < 1.);
        // It goes on a little before it turns.
        assert!(spring.state(after(turn, 5)).0 > place);
        assert_eq!(spring.state(after(turn, 200)).0, 0.);
    }

    #[test]
    fn the_same_aim_changes_nothing() {
        let start = Instant::now();
        let mut spring = Spring::at(0., start);
        spring.aim(1., TIME, start);
        spring.aim(1., TIME, after(start, 150));
        assert!(!spring.moves(after(start, 200)));
    }

    #[test]
    fn other_manners() {
        let start = Instant::now();
        let mut spring = Spring::at(0., start);
        spring.aim(4., TIME, start);
        assert_eq!(spring.shown(after(start, 1), Manner::Still), 4.);
        for ms in 0..=200 {
            let place = spring.shown(after(start, ms), Manner::Stepped);
            assert_eq!(place.fract(), 0., "{ms} ms: {place}");
        }
        assert_eq!(spring.shown(after(start, 200), Manner::Stepped), 4.);
    }
}
