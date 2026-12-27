// Added by the dash project. The original paints the whole window for every picture, also when
// only a small part has changed. A graphics card that saves power needs longer for that than a
// fast screen shows a picture.

use std::{
    ops::Range,
    sync::atomic::{AtomicU64, Ordering},
};

use gpui::{
    Bounds, ContentMask, MonochromeSprite, PathCurve, PathPaint, PathTile, PolychromeSprite,
    PrimitiveBatch, Quad, ScaledPixels, Scene, Shadow, SubpixelSprite, TransformationMatrix,
    Underline, WindowBackgroundAppearance,
};
use windows::Win32::Foundation::RECT;

static ALL: AtomicU64 = AtomicU64::new(0);

/// The next picture of each window is painted completely. For tests, which compare.
pub fn paint_everything() {
    ALL.fetch_add(1, Ordering::Relaxed);
}

/// What was in the last picture, and which parts of the last pictures were new.
#[derive(Default)]
pub(crate) struct Damage {
    last: Option<Picture>,
    /// The next one is filled into this, so that its memory is used again.
    spare: Picture,
    /// Of the pictures that the surface to paint on does not have yet, oldest first.
    missed: Vec<RECT>,
}

/// What to paint and what to tell Windows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Repaint {
    /// Differs from the last picture. `None` if all of it may.
    pub changed: Option<RECT>,
    /// Differs from what is on the surface, which is some pictures old.
    pub paint: Option<RECT>,
}

#[derive(Default)]
struct Picture {
    size: (u32, u32),
    clear: Option<WindowBackgroundAppearance>,
    /// Counts what was taken out of the atlas. Another image can then have the same place.
    atlas: u64,
    shadows: Vec<Shadow>,
    quads: Vec<Quad>,
    underlines: Vec<Underline>,
    mono: Vec<MonochromeSprite>,
    subpixel: Vec<SubpixelSprite>,
    poly: Vec<PolychromeSprite>,
    paints: Vec<PathPaint>,
    curves: Vec<PathCurve>,
    tiles: Vec<PathTile>,
    /// In which order everything is painted. Only kept for paths, which do not say theirs.
    turns: Vec<(Kind, Range<usize>)>,
    has_surfaces: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Shadows,
    Quads,
    Paths,
    Underlines,
    Mono,
    Subpixel,
    Poly,
    Other,
}

fn turn(batch: PrimitiveBatch) -> (Kind, Range<usize>) {
    match batch {
        PrimitiveBatch::Shadows(range) => (Kind::Shadows, range),
        PrimitiveBatch::Quads(range) => (Kind::Quads, range),
        PrimitiveBatch::Paths(range) => (Kind::Paths, range),
        PrimitiveBatch::Underlines(range) => (Kind::Underlines, range),
        PrimitiveBatch::MonochromeSprites { range, .. } => (Kind::Mono, range),
        PrimitiveBatch::SubpixelSprites { range, .. } => (Kind::Subpixel, range),
        PrimitiveBatch::PolychromeSprites { range, .. } => (Kind::Poly, range),
        PrimitiveBatch::Surfaces(range) | PrimitiveBatch::NativeViews(range) => {
            (Kind::Other, range)
        }
    }
}

impl Damage {
    /// Everything has to be painted again, on each surface.
    pub fn forget(&mut self) {
        self.last = None;
    }

    /// Compares a scene with the one before it. `surfaces` take turns.
    pub fn next(
        &mut self,
        scene: &Scene,
        clear: WindowBackgroundAppearance,
        size: (u32, u32),
        atlas: u64,
        surfaces: usize,
    ) -> Repaint {
        let mut now = std::mem::take(&mut self.spare);
        let atlas = atlas + ALL.load(Ordering::Relaxed);
        now.fill(scene, clear, size, atlas);
        let whole = RECT {
            left: 0,
            top: 0,
            right: size.0 as i32,
            bottom: size.1 as i32,
        };
        let changed = self.last.as_ref().and_then(|last| now.changed(last));
        let Some(changed) = changed else {
            // The other surfaces have nothing of this either.
            self.missed = vec![whole; surfaces - 1];
            self.spare = self.last.replace(now).unwrap_or_default();
            return Repaint {
                changed: None,
                paint: None,
            };
        };
        let changed = clip(changed, whole);
        let paint = self.missed.iter().fold(changed, |all, one| both(all, *one));
        self.missed.push(changed);
        self.missed.remove(0);
        self.spare = self.last.replace(now).unwrap_or_default();
        Repaint {
            changed: Some(or_a_pixel(changed)),
            paint: (paint != whole).then_some(or_a_pixel(paint)),
        }
    }
}

const NOTHING: RECT = RECT {
    left: i32::MAX,
    top: i32::MAX,
    right: i32::MIN,
    bottom: i32::MIN,
};

fn both(one: RECT, other: RECT) -> RECT {
    RECT {
        left: one.left.min(other.left),
        top: one.top.min(other.top),
        right: one.right.max(other.right),
        bottom: one.bottom.max(other.bottom),
    }
}

fn is_empty(area: RECT) -> bool {
    area.left >= area.right || area.top >= area.bottom
}

fn clip(area: RECT, whole: RECT) -> RECT {
    let area = RECT {
        left: area.left.max(whole.left),
        top: area.top.max(whole.top),
        right: area.right.min(whole.right),
        bottom: area.bottom.min(whole.bottom),
    };
    if is_empty(area) { NOTHING } else { area }
}

/// Windows takes an empty rectangle for all of the window.
fn or_a_pixel(area: RECT) -> RECT {
    if !is_empty(area) {
        return area;
    }
    RECT {
        left: 0,
        top: 0,
        right: 1,
        bottom: 1,
    }
}

/// Where something can be seen, with a pixel more for soft edges.
fn place(bounds: &Bounds<ScaledPixels>, mask: &ContentMask<ScaledPixels>) -> RECT {
    let seen = bounds.intersect(&mask.bounds);
    if seen.size.width.0 <= 0. || seen.size.height.0 <= 0. {
        return NOTHING;
    }
    around(&seen)
}

fn around(bounds: &Bounds<ScaledPixels>) -> RECT {
    RECT {
        left: bounds.origin.x.0.floor() as i32 - 1,
        top: bounds.origin.y.0.floor() as i32 - 1,
        right: (bounds.origin.x.0 + bounds.size.width.0).ceil() as i32 + 1,
        bottom: (bounds.origin.y.0 + bounds.size.height.0).ceil() as i32 + 1,
    }
}

/// One that is turned can be anywhere that its mask allows.
fn place_turned(
    bounds: &Bounds<ScaledPixels>,
    mask: &ContentMask<ScaledPixels>,
    turned: &TransformationMatrix,
) -> RECT {
    if *turned == TransformationMatrix::unit() {
        place(bounds, mask)
    } else {
        around(&mask.bounds)
    }
}

fn same<T: Copy>(one: &T, other: &T) -> bool {
    let bytes = |it: &T| {
        // SAFETY: These are the plain numbers that go to the graphics card byte by byte. Their
        // types are `repr(C)` and name their padding.
        unsafe { std::slice::from_raw_parts(std::ptr::from_ref(it).cast::<u8>(), size_of::<T>()) }
    };
    bytes(one) == bytes(other)
}

fn all_same<T: Copy>(one: &[T], other: &[T]) -> bool {
    one.len() == other.len() && one.iter().zip(other).all(|(one, other)| same(one, other))
}

/// Adds where something is not as it was, there and where it was before.
fn compare<T: Copy>(area: &mut RECT, last: &[T], now: &[T], place: impl Fn(&T) -> RECT) {
    let mut add = |things: &[T]| {
        for thing in things {
            *area = both(*area, place(thing));
        }
    };
    if last.len() == now.len() {
        for (last, now) in last.iter().zip(now) {
            if !same(last, now) {
                add(&[*last, *now]);
            }
        }
        return;
    }
    let pairs = last.iter().zip(now);
    let start = pairs.take_while(|(last, now)| same(*last, *now)).count();
    let (last, now) = (&last[start..], &now[start..]);
    let pairs = last.iter().rev().zip(now.iter().rev());
    let end = pairs.take_while(|(last, now)| same(*last, *now)).count();
    add(&last[..last.len() - end]);
    add(&now[..now.len() - end]);
}

fn copy<T: Copy>(to: &mut Vec<T>, from: &[T]) {
    to.clear();
    to.extend_from_slice(from);
}

impl Picture {
    fn fill(
        &mut self,
        scene: &Scene,
        clear: WindowBackgroundAppearance,
        size: (u32, u32),
        atlas: u64,
    ) {
        self.size = size;
        self.clear = Some(clear);
        self.atlas = atlas;
        copy(&mut self.shadows, &scene.shadows);
        copy(&mut self.quads, &scene.quads);
        copy(&mut self.underlines, &scene.underlines);
        copy(&mut self.mono, &scene.monochrome_sprites);
        copy(&mut self.subpixel, &scene.subpixel_sprites);
        copy(&mut self.poly, &scene.polychrome_sprites);
        self.paints.clear();
        self.curves.clear();
        self.tiles.clear();
        self.turns.clear();
        for path in &scene.paths {
            path.append_to(&mut self.paints, &mut self.curves, &mut self.tiles);
        }
        if !scene.paths.is_empty() {
            self.turns.extend(scene.batches().map(turn));
        }
        self.has_surfaces = !scene.surfaces.is_empty() || !scene.native_views.is_empty();
    }

    /// `None` if everything may be new.
    fn changed(&self, last: &Self) -> Option<RECT> {
        let comparable = self.size == last.size
            && self.clear == last.clear
            && self.atlas == last.atlas
            && !self.has_surfaces
            && !last.has_surfaces;
        if !comparable {
            return None;
        }
        let mut area = NOTHING;
        let to = &mut area;
        compare(to, &last.shadows, &self.shadows, |it| {
            place(&it.bounds, &it.content_mask)
        });
        compare(to, &last.quads, &self.quads, |it| {
            place(&it.bounds, &it.content_mask)
        });
        compare(to, &last.underlines, &self.underlines, |it| {
            place(&it.bounds, &it.content_mask)
        });
        compare(to, &last.mono, &self.mono, |it| {
            place_turned(&it.bounds, &it.content_mask, &it.transformation)
        });
        compare(to, &last.subpixel, &self.subpixel, |it| {
            place_turned(&it.bounds, &it.content_mask, &it.transformation)
        });
        compare(to, &last.poly, &self.poly, |it| {
            place(&it.bounds, &it.content_mask)
        });
        let paths_are_same = self.turns == last.turns
            && all_same(&self.paints, &last.paints)
            && all_same(&self.curves, &last.curves)
            && all_same(&self.tiles, &last.tiles);
        if !paths_are_same {
            for path in self.paints.iter().chain(&last.paints) {
                *to = both(*to, place(&path.bounds, &path.content_mask));
            }
        }
        Some(area)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{point, size};

    use super::*;

    const OPAQUE: WindowBackgroundAppearance = WindowBackgroundAppearance::Opaque;
    const SIZE: (u32, u32) = (1000, 800);

    fn quad(x: f32, y: f32, color: f32) -> Quad {
        let at = |x, y, w, h| Bounds {
            origin: point(ScaledPixels(x), ScaledPixels(y)),
            size: size(ScaledPixels(w), ScaledPixels(h)),
        };
        Quad {
            bounds: at(x, y, 10., 10.),
            content_mask: ContentMask {
                bounds: at(0., 0., 1000., 800.),
            },
            border_color: gpui::hsla(color, 1., 0.5, 1.),
            ..Quad::default()
        }
    }

    fn scene(quads: &[Quad]) -> Scene {
        let mut scene = Scene::default();
        scene.quads.extend_from_slice(quads);
        scene
    }

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn each_surface_gets_what_it_has_missed() {
        let mut damage = Damage::default();
        let mut next = |quads: &[Quad]| damage.next(&scene(quads), OPAQUE, SIZE, 0, 3);
        let still = quad(500., 500., 0.);
        let whole = Repaint {
            changed: None,
            paint: None,
        };
        let first = [quad(100., 100., 0.), still];
        assert_eq!(next(&first), whole);
        // The other two surfaces are still empty.
        let one = next(&[quad(100., 100., 0.5), still]);
        assert_eq!(one.changed, Some(rect(99, 99, 111, 111)));
        assert_eq!(one.paint, None);
        assert_eq!(next(&[quad(100., 100., 0.6), still]).paint, None);
        // From now on, each has only missed the last two.
        let moved = next(&[quad(200., 100., 0.6), still]);
        assert_eq!(moved.changed, Some(rect(99, 99, 211, 111)));
        assert_eq!(moved.paint, Some(rect(99, 99, 211, 111)));
        let nothing = next(&[quad(200., 100., 0.6), still]);
        assert_eq!(nothing.paint, Some(rect(99, 99, 211, 111)));
    }

    #[test]
    fn what_goes_and_what_comes_is_painted() {
        let mut damage = Damage::default();
        let (a, b, c) = (quad(100., 0., 0.), quad(300., 0., 0.), quad(500., 0., 0.));
        for _ in 0..4 {
            damage.next(&scene(&[a, b, c]), OPAQUE, SIZE, 0, 1);
        }
        let gone = damage.next(&scene(&[a, c]), OPAQUE, SIZE, 0, 1);
        assert_eq!(gone.changed, Some(rect(299, 0, 311, 11)));
        let back = damage.next(&scene(&[a, b, c]), OPAQUE, SIZE, 0, 1);
        assert_eq!(back.changed, Some(rect(299, 0, 311, 11)));
    }

    #[test]
    fn everything_is_painted_when_a_comparison_says_nothing() {
        let quads = [quad(100., 100., 0.)];
        let start = || {
            let mut damage = Damage::default();
            for _ in 0..4 {
                damage.next(&scene(&quads), OPAQUE, SIZE, 0, 3);
            }
            damage
        };
        let glass = WindowBackgroundAppearance::Transparent;
        let other = (1001, 800);
        for (clear, size, atlas) in [(glass, SIZE, 0), (OPAQUE, other, 0), (OPAQUE, SIZE, 1)] {
            let next = start().next(&scene(&quads), clear, size, atlas, 3);
            assert_eq!((next.changed, next.paint), (None, None));
        }
        let mut forgot = start();
        forgot.forget();
        assert_eq!(forgot.next(&scene(&quads), OPAQUE, SIZE, 0, 3).paint, None);
    }
}
