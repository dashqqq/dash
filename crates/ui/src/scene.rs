//! One quiet picture for each theme, behind the page of a new tab. It is drawn only when
//! the window is, and nothing in it moves. All colors come from the theme, and all of
//! them leave text readable.

use std::f32::consts::TAU;

use gpui::{
    App, Bounds, PathBuilder, Pixels, Point, Rgba, Window, canvas, fill, point, prelude::*, px,
    size,
};

use crate::theme::{Look, Theme, mix};

/// How far apart the points of a line of hills are.
const STEP: f32 = 12.;

/// The colors of a scene, from the farthest to the nearest.
struct Colors {
    layers: Vec<Rgba>,
    /// A sun, lit windows, stars, rain.
    light: Rgba,
    /// Trees, and what they throw on the ground.
    shade: Rgba,
}

fn colors(look: Look, theme: &Theme) -> Colors {
    let dark = theme.is_dark();
    let hue = |rgb: u32| gpui::rgb(rgb);
    let page = theme.page;
    let layers = |to: Rgba, parts: [f32; 4]| parts.map(|part| mix(page, to, part)).to_vec();
    match (look, dark) {
        (Look::Dash, true) => Colors {
            layers: layers(hue(0x4f8f80), [0.05, 0.1, 0.16, 0.23]),
            light: page,
            shade: hue(0x15181b),
        },
        (Look::Dash, false) => Colors {
            layers: layers(hue(0x8fb9a9), [0.1, 0.2, 0.31, 0.43]),
            light: page,
            shade: hue(0xffffff),
        },
        (Look::Dusk, true) => Colors {
            layers: layers(hue(0xa35233), [0.08, 0.14, 0.2, 0.12]),
            light: mix(page, hue(0xe07a3e), 0.28),
            shade: hue(0x1e1614),
        },
        (Look::Dusk, false) => Colors {
            layers: layers(hue(0xe09a62), [0.12, 0.22, 0.32, 0.42]),
            light: mix(page, hue(0xf08a4a), 0.48),
            shade: mix(page, hue(0xb97a50), 0.5),
        },
        (Look::Monsoon, true) => Colors {
            layers: layers(hue(0x3f8a76), [0.08, 0.17, 0.27, 0.16]),
            light: mix(page, hue(0x8cc8ec), 0.26),
            shade: page,
        },
        (Look::Monsoon, false) => Colors {
            layers: layers(hue(0x6fae96), [0.13, 0.25, 0.38, 0.52]),
            light: mix(page, hue(0x5e9cc4), 0.42),
            shade: page,
        },
        (Look::Ink, _) => Colors {
            layers: Vec::new(),
            light: hue(0x96938c),
            shade: page,
        },
        (Look::Arcade, true) => Colors {
            layers: layers(hue(0x6b57c4), [0.12, 0.24, 0.36, 0.36]),
            light: mix(page, hue(0xffd23f), 0.2),
            shade: page,
        },
        (Look::Arcade, false) => Colors {
            layers: layers(hue(0x8d86a8), [0.16, 0.28, 0.42, 0.42]),
            light: mix(page, hue(0xffffff), 0.75),
            shade: page,
        },
        // The desktop itself is the picture.
        (Look::Glass, _) => Colors {
            layers: Vec::new(),
            light: page,
            shade: page,
        },
    }
}

/// Always the same numbers for the same place, from 0 to 1.
fn chance(seed: u32) -> f32 {
    let mut mixed = seed.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
    mixed = (mixed ^ (mixed >> 15)).wrapping_mul(0x85eb_ca6b);
    mixed = (mixed ^ (mixed >> 13)).wrapping_mul(0xc2b2_ae35);
    ((mixed ^ (mixed >> 16)) & 0xffff) as f32 / 65535.
}

/// The page area. It has round corners, which a scene must not leave.
struct Area {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    round: f32,
    /// The title, the search box and the sites. Nothing that stands out may be there.
    group: Rect,
}

/// Inside the page area.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Rect {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Rect {
    fn new(left: f32, top: f32, width: f32, height: f32) -> Self {
        Self {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }

    fn around(x: f32, y: f32, radius: f32) -> Self {
        Self::new(x - radius, y - radius, radius * 2., radius * 2.)
    }

    fn meets(&self, other: &Self) -> bool {
        self.left < other.right
            && other.left < self.right
            && self.top < other.bottom
            && other.top < self.bottom
    }
}

impl Area {
    /// To the group of a new tab, at least.
    const BESIDE: f32 = 10.;

    fn new(bounds: Bounds<Pixels>, round: Pixels, group: Bounds<Pixels>) -> Self {
        let group = Rect {
            left: f32::from(group.left()) - Self::BESIDE,
            top: f32::from(group.top()) - Self::BESIDE,
            right: f32::from(group.right()) + Self::BESIDE,
            bottom: f32::from(group.bottom()) + Self::BESIDE,
        };
        Self {
            left: bounds.left().into(),
            top: bounds.top().into(),
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
            round: round.into(),
            group,
        }
    }

    fn is_free(&self, place: Rect) -> bool {
        !place.meets(&self.group)
    }

    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        point(px(self.left + x), px(self.top + y))
    }

    /// How far the corner pushes in here, from the top and from the bottom.
    fn corner(&self, x: f32) -> f32 {
        let inside = x.min(self.width - x);
        if inside >= self.round {
            return 0.;
        }
        let way = self.round - inside.max(0.);
        self.round - (self.round * self.round - way * way).max(0.).sqrt()
    }

    /// Everything below a line, down to the lower edge.
    fn below(&self, line: impl Fn(f32) -> f32, color: Rgba, window: &mut Window) {
        let mut xs: Vec<f32> = (0..=(self.width / STEP).ceil() as usize)
            .map(|step| (step as f32 * STEP).min(self.width))
            .collect();
        for step in 1..6 {
            let x = self.round * step as f32 / 6.;
            xs.extend([x, self.width - x]);
        }
        xs.sort_by(f32::total_cmp);
        let places = xs.iter().map(|&x| {
            let low = self.height - self.corner(x);
            (self.at(x, line(x).min(low)), self.at(x, low))
        });
        strip(places, color, window);
    }

    fn block(&self, x: f32, y: f32, width: f32, height: f32, color: Rgba, window: &mut Window) {
        let place = Bounds::new(self.at(x, y), size(px(width), px(height)));
        window.paint_quad(fill(place, color));
    }
}

/// A band between pairs of points.
fn strip(
    places: impl Iterator<Item = (Point<Pixels>, Point<Pixels>)>,
    color: Rgba,
    window: &mut Window,
) {
    let (mut around, back): (Vec<_>, Vec<_>) = places.unzip();
    around.extend(back.into_iter().rev());
    let mut path = PathBuilder::fill();
    path.add_polygon(&around, true);
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn four(corners: [Point<Pixels>; 4], color: Rgba, window: &mut Window) {
    let [a, b, c, d] = corners;
    strip([(a, b), (d, c)].into_iter(), color, window);
}

/// A line of hills. `high` is its middle, `bow` how far it goes up and down.
fn hills(high: f32, bow: f32, wide: f32, shift: f32) -> impl Fn(f32) -> f32 {
    move |x| {
        let turn = x / wide * TAU + shift;
        high - bow * (turn.sin() * 0.62 + (turn * 0.47 + shift * 1.7).sin() * 0.38)
    }
}

/// Where the farthest hills begin, and how much lower than usual everything is. No edge
/// of a hill runs through the names of the sites, unless there is no room below them.
fn horizon(area: &Area, usual: f32, bow: f32) -> (f32, f32) {
    let h = area.height;
    let first = usual.max(area.group.bottom + bow).min(h * 0.92);
    (first, (h - first) / (h - usual))
}

/// The chrome around the page area, which itself shows what is behind the window.
pub fn paint_frame(chrome: Rgba, page: Bounds<Pixels>, round: Pixels, window: &mut Window) {
    let view = window.viewport_size();
    let edges = [
        (point(px(0.), px(0.)), point(view.width, page.top())),
        (point(px(0.), page.bottom()), point(view.width, view.height)),
        (point(px(0.), page.top()), point(page.left(), page.bottom())),
        (
            point(page.right(), page.top()),
            point(view.width, page.bottom()),
        ),
    ];
    for (from, to) in edges {
        if to.x > from.x && to.y > from.y {
            window.paint_quad(fill(Bounds::from_corners(from, to), chrome));
        }
    }
    if round <= px(0.) {
        return;
    }
    let area = Area::new(page, round, Bounds::default());
    let steps = || (0..=8).map(|step| area.round * step as f32 / 8.);
    for right in [false, true] {
        for low in [false, true] {
            let places = steps().map(|x| {
                let (deep, x) = (area.corner(x), if right { area.width - x } else { x });
                if low {
                    (area.at(x, area.height - deep), area.at(x, area.height))
                } else {
                    (area.at(x, 0.), area.at(x, deep))
                }
            });
            strip(places, chrome, window);
        }
    }
}

/// `group` is what the page shows in front of it, inside the page area.
pub fn scene(
    look: Look,
    theme: &'static Theme,
    round: Pixels,
    group: Bounds<Pixels>,
) -> impl IntoElement {
    let paint = move |bounds: Bounds<Pixels>, (): (), window: &mut Window, _: &mut App| {
        let area = Area::new(bounds, round, group);
        let colors = colors(look, theme);
        match look {
            Look::Dash => paper(&area, &colors, theme.is_dark(), window),
            Look::Dusk => dusk(&area, &colors, window),
            Look::Monsoon => monsoon(&area, &colors, window),
            Look::Ink => stars(&area, &colors, window),
            Look::Arcade => skyline(&area, &colors, window),
            Look::Glass => {}
        }
    };
    canvas(|_, _, _| {}, paint).absolute().inset_0()
}

/// The edges of the sheets of paper, from the farthest.
fn sheets(area: &Area, index: usize) -> impl Fn(f32) -> f32 + use<> {
    let (h, far) = (area.height, index as f32);
    let (first, lower) = horizon(area, h * 0.66, h * 0.055 + 5.);
    hills(
        first + h * far * 0.095 * lower,
        h * (0.055 + far * 0.004) * lower,
        area.width * (0.9 - far * 0.1) + 160.,
        far * 2.1 + 0.6,
    )
}

/// Four sheets of cut paper. Each throws a soft shadow on the one behind it.
fn paper(area: &Area, colors: &Colors, dark: bool, window: &mut Window) {
    for (index, &color) in colors.layers.iter().enumerate() {
        let line = sheets(area, index);
        let shadow = if dark {
            colors.shade
        } else {
            gpui::black().into()
        };
        for (up, part) in [(5., 0.025), (3., 0.03), (1.5, 0.04)] {
            let part = if dark { part * 2.2 } else { part * 0.7 };
            area.below(|x| line(x) - up, Rgba { a: part, ..shadow }, window);
        }
        area.below(&line, color, window);
    }
}

/// The light around the sun, in parts of its radius.
const HALO: f32 = 0.9;

/// Its middle and radius. It stands beside the sites, and where there is no room for it
/// there it has already set.
fn sun(area: &Area) -> Option<(f32, f32, f32)> {
    const SMALLEST: f32 = 16.;
    let free = area.group.left;
    let most = (area.height * 0.12).clamp(34., 90.);
    let radius = most.min((free - 6.) / 2. / (1. + HALO));
    let (first, lower) = horizon(area, area.height * 0.73, area.height * 0.03);
    let up = area.height * 0.04 * lower;
    (radius >= SMALLEST).then_some((free / 2., first - up, radius))
}

/// The hills of dusk, from the farthest.
fn dunes(area: &Area, index: usize) -> impl Fn(f32) -> f32 + use<> {
    let (w, h, far) = (area.width, area.height, index as f32);
    let (first, lower) = horizon(area, h * 0.73, h * 0.03);
    hills(
        first + h * far * 0.075 * lower,
        h * 0.03 * lower,
        w * (1.1 - far * 0.12) + 200.,
        far * 1.9 + 2.4,
    )
}

struct Tree {
    x: f32,
    foot: f32,
    tall: f32,
    /// How far its shadow leans, and where that ends.
    lean: f32,
    end: f32,
}

impl Tree {
    fn place(&self) -> Rect {
        let half = self.tall * 0.26;
        let ends = [
            self.x - half,
            self.x + half,
            self.x + self.lean - self.tall * 0.1,
            self.x + self.lean + self.tall * 0.36,
        ];
        Rect {
            left: ends.iter().copied().fold(f32::MAX, f32::min),
            top: self.foot - self.tall,
            right: ends.iter().copied().fold(f32::MIN, f32::max),
            bottom: self.end,
        }
    }
}

/// Those on the third hill that stand clear of the sites. The light comes from the sun,
/// so shadows lean away.
fn trees(area: &Area) -> Vec<Tree> {
    let (w, h) = (area.width, area.height);
    let line = dunes(area, 2);
    let light = area.group.left.max(0.) / 2.;
    let trees = [
        (0.43, 34.),
        (0.475, 24.),
        (0.7, 40.),
        (0.86, 28.),
        (0.93, 36.),
    ];
    let trees = trees.map(|(at, tall)| {
        let x = w * at;
        let foot = line(x) + 3.;
        Tree {
            x,
            foot,
            tall,
            lean: (x - light) * 0.2,
            end: (foot + h * 0.13).min(h - 14.),
        }
    });
    let fits = |tree: &Tree| area.is_free(tree.place()) && tree.place().right < w;
    trees.into_iter().filter(fits).collect()
}

/// The sun stands on the last hill. Everything that stands up has a long shadow.
fn dusk(area: &Area, colors: &Colors, window: &mut Window) {
    if let Some((x, y, radius)) = sun(area) {
        let disc = Bounds::new(
            area.at(x - radius, y - radius),
            size(px(radius * 2.), px(radius * 2.)),
        );
        for (grow, part) in [(radius * HALO, 0.08), (radius * 0.4, 0.14)] {
            let color = Rgba {
                a: part,
                ..colors.light
            };
            let halo = disc.dilate(px(grow));
            window.paint_quad(fill(halo, color).corner_radii(px(radius + grow)));
        }
        window.paint_quad(fill(disc, colors.light).corner_radii(px(radius)));
    }
    for (index, &color) in colors.layers.iter().enumerate() {
        area.below(dunes(area, index), color, window);
        if index != 2 {
            continue;
        }
        for tree in trees(area) {
            let Tree {
                x,
                foot,
                tall,
                lean,
                end,
            } = tree;
            let shade = Rgba {
                a: 0.42,
                ..colors.shade
            };
            four(
                [
                    area.at(x - 2., foot),
                    area.at(x + 2., foot),
                    area.at(x + lean + tall * 0.36, end),
                    area.at(x + lean - tall * 0.1, end),
                ],
                shade,
                window,
            );
            area.block(
                x - 1.2,
                foot - tall * 0.5,
                2.4,
                tall * 0.5,
                colors.shade,
                window,
            );
            let crown = Bounds::new(
                area.at(x - tall * 0.26, foot - tall),
                size(px(tall * 0.52), px(tall * 0.72)),
            );
            window.paint_quad(fill(crown, colors.shade).corner_radii(px(tall * 0.26)));
        }
    }
}

/// The hills of the monsoon, from the farthest.
fn slopes(area: &Area, index: usize) -> impl Fn(f32) -> f32 + use<> {
    let (w, h, far) = (area.width, area.height, index as f32);
    let (first, lower) = horizon(area, h * 0.6, h * 0.075);
    hills(
        first + h * far * 0.1 * lower,
        h * (0.075 - far * 0.008) * lower,
        w * (0.62 - far * 0.03) + 180.,
        far * 2.6 + 1.1,
    )
}

/// Wet hills one behind the other, mist between them, and thin slanting rain.
fn monsoon(area: &Area, colors: &Colors, window: &mut Window) {
    let h = area.height;
    for (index, &color) in colors.layers.iter().enumerate() {
        let line = slopes(area, index);
        area.below(&line, color, window);
        if index + 1 < colors.layers.len() {
            // Mist lies in the valleys: more of it the lower it is.
            for step in 0..5 {
                let down = h * (0.05 + step as f32 * 0.018);
                let mist = Rgba {
                    a: 0.11,
                    ..colors.shade
                };
                area.below(|x| line(x) + down, mist, window);
            }
        }
    }
    for (drop, place) in drops(area) {
        let (x, y, long) = (place.right - 1.1, place.top, place.bottom - place.top);
        let lean = long * 0.22;
        let color = Rgba {
            a: 0.35 + chance(drop * 7) * 0.4,
            ..colors.light
        };
        four(
            [
                area.at(x, y),
                area.at(x + 1.1, y),
                area.at(x + 1.1 - lean, y + long),
                area.at(x - lean, y + long),
            ],
            color,
            window,
        );
    }
}

/// Their numbers, and where they fall. None falls on the sites or their names.
fn drops(area: &Area) -> Vec<(u32, Rect)> {
    let (w, h) = (area.width, area.height);
    let count = (w * h / 9000.) as u32;
    let drops = (0..count.min(260)).map(|drop| {
        let (x, y) = (chance(drop * 3 + 1) * w, chance(drop * 3 + 2) * h);
        let long = 12. + chance(drop * 3 + 3) * 20.;
        let lean = long * 0.22;
        (drop, Rect::new(x - lean, y, lean + 1.1, long))
    });
    let fits = |(_, place): &(u32, Rect)| {
        place.left > area.round
            && place.right < w - area.round
            && place.bottom < h - area.round
            && area.is_free(*place)
    };
    drops.filter(fits).collect()
}

/// Their numbers and places, clear of the sites.
fn sky(area: &Area) -> Vec<(u32, f32, f32)> {
    let (w, h) = (area.width, area.height);
    let stars = (0..46).map(|star| {
        let (x, y) = (chance(star * 5 + 11) * w, chance(star * 5 + 12) * h);
        let inside = |at: f32, whole: f32| {
            let last = (whole - area.round).max(area.round);
            at.clamp(area.round, last).round()
        };
        (star, inside(x, w), inside(y, h))
    });
    let fits = |&(_, x, y): &(u32, f32, f32)| area.is_free(Rect::around(x, y, 5.));
    stars.filter(fits).collect()
}

fn stars(area: &Area, colors: &Colors, window: &mut Window) {
    for (star, x, y) in sky(area) {
        let bright = chance(star * 5 + 13);
        let side = if bright > 0.86 { 2. } else { 1. };
        let color = Rgba {
            a: 0.35 + bright * 0.65,
            ..colors.light
        };
        area.block(x, y, side, side, color, window);
        if bright > 0.94 {
            let faint = Rgba { a: 0.45, ..color };
            area.block(x - 3., y, 8., 1., faint, window);
            area.block(x, y - 3., 1., 8., faint, window);
        }
    }
}

/// One pixel of the skyline.
const DOT: f32 = 6.;

/// How high a tower may be that wants to be `tall`. Below the sites it stays low.
fn tower(area: &Area, x: f32, wide: f32, tall: f32) -> f32 {
    /// What stands on a roof.
    const ROOF: f32 = DOT * 4.;
    let ground = (area.height / DOT).floor() * DOT;
    let place = Rect::new(x, ground - tall - ROOF, wide, tall + ROOF);
    if area.is_free(place) {
        return tall;
    }
    let room = ground - area.group.bottom - ROOF;
    (room / DOT).floor().max(0.) * DOT
}

/// Towers of large pixels, with a light here and there.
fn skyline(area: &Area, colors: &Colors, window: &mut Window) {
    let (w, h) = (area.width, area.height);
    let ground = (h / DOT).floor() * DOT;
    for (row, &color) in colors.layers.iter().take(3).enumerate() {
        let far = row as u32;
        let mut x = -(chance(far + 90) * 8.).floor() * DOT;
        let mut number = far * 1000;
        while x < w {
            number += 1;
            let wide = (5. + chance(number * 2) * 9.).floor() * DOT;
            let most = h * (0.36 - far as f32 * 0.09);
            let tall = (most * (0.45 + chance(number * 2 + 1) * 0.55) / DOT).floor() * DOT;
            let tall = tower(area, x, wide, tall).min(tall);
            if tall <= 0. {
                x += wide;
                continue;
            }
            let (left, right) = (x.max(0.), (x + wide).min(w));
            let top = ground - tall;
            if right > left {
                area.block(left, top, right - left, h - top, color, window);
            }
            // Some have a step or an antenna on the roof.
            let roof = chance(number * 9);
            if roof > 0.72 && x + wide < w && x > 0. {
                area.block(x + DOT * 2., top - DOT * 4., DOT, DOT * 4., color, window);
            } else if roof < 0.35 && x + wide < w && x > 0. {
                area.block(
                    x + DOT,
                    top - DOT * 2.,
                    wide - DOT * 2.,
                    DOT * 2.,
                    color,
                    window,
                );
            }
            let columns = (wide / DOT / 2.) as u32;
            let rows = (tall / DOT / 3.) as u32;
            for place in 0..columns * rows {
                if chance(number * 131 + place) < 0.86 {
                    continue;
                }
                let (column, row) = (place % columns, place / columns);
                let at = x + DOT + column as f32 * DOT * 2.;
                if at > 0. && at + DOT < (x + wide).min(w) {
                    let y = top + DOT * (1. + row as f32 * 3.);
                    area.block(at, y, DOT, DOT, colors.light, window);
                }
            }
            x += wide;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{build, contrast};

    #[test]
    fn text_is_readable_on_every_scene() {
        for look in Look::ALL {
            for dark in [true, false] {
                let theme = build(look, dark, None, true);
                let colors = colors(look, theme);
                // Stars and drops are too small to lie behind a letter.
                let mut places = colors.layers.clone();
                if matches!(look, Look::Dusk | Look::Arcade) {
                    places.push(colors.light);
                }
                for place in places {
                    for text in [theme.text, theme.muted] {
                        let found = contrast(text, place);
                        assert!(found >= 4.5, "{look:?} dark {dark}: {found} on {place:?}");
                    }
                }
            }
        }
    }

    /// Windows from the smallest to a wide 4K screen, with the group in the middle as on
    /// the page of a new tab.
    fn areas() -> impl Iterator<Item = Area> {
        let sizes = (0..60).flat_map(|w| (0..40).map(move |h| (w as f32, h as f32)));
        sizes.map(|(w, h)| {
            let (width, height) = (320. + w * 60., 240. + h * 45.);
            let wide = (width - 48.).clamp(160., 640.);
            let high = [116., 240., 352.]
                .into_iter()
                .rfind(|high| high + 24. <= height);
            let high = high.unwrap_or(116.);
            let bounds = Bounds::new(point(px(0.), px(0.)), size(px(width), px(height)));
            let group = Bounds::new(
                point(px((width - wide) / 2.), px((height - high) / 2.)),
                size(px(wide), px(high)),
            );
            Area::new(bounds, px(10.), group)
        })
    }

    #[test]
    fn nothing_that_stands_out_is_behind_the_sites() {
        for area in areas() {
            let name = format!("{} by {}", area.width, area.height);
            if let Some((x, y, radius)) = sun(&area) {
                let halo = Rect::around(x, y, radius * (1. + HALO));
                assert!(area.is_free(halo), "sun: {name}");
                assert!(halo.left >= 0., "sun: {name}");
            }
            // The sun is there in every window that is wide enough to be used so.
            assert!(sun(&area).is_some() || area.width < 780., "{name}");
            for tree in trees(&area) {
                assert!(area.is_free(tree.place()), "tree: {name}");
            }
            for (_, drop) in drops(&area) {
                assert!(area.is_free(drop), "rain: {name}");
            }
            for (_, x, y) in sky(&area) {
                assert!(area.is_free(Rect::around(x, y, 5.)), "star: {name}");
            }
            if area.group.bottom + area.height * 0.09 < area.height * 0.92 {
                for step in 0..=40 {
                    let x = area.width * step as f32 / 40.;
                    for index in 0..4 {
                        let lines = [
                            sheets(&area, index)(x) - 5.,
                            dunes(&area, index)(x),
                            slopes(&area, index)(x),
                        ];
                        for line in lines {
                            assert!(line >= area.group.bottom - 0.5, "hill: {name}");
                        }
                    }
                }
            }
            for step in 0..40 {
                let (x, wide) = (step as f32 * area.width / 40., 66.);
                for tall in [30., 120., area.height * 0.36] {
                    let tall = tower(&area, x, wide, tall).min(tall);
                    let ground = (area.height / DOT).floor() * DOT;
                    let place = Rect::new(x, ground - tall - DOT * 4., wide, tall + DOT * 4.);
                    assert!(tall <= 0. || area.is_free(place), "tower: {name}");
                }
            }
        }
    }

    #[test]
    fn a_scene_stays_inside_round_corners() {
        let area = Area {
            left: 0.,
            top: 0.,
            width: 400.,
            height: 300.,
            round: 10.,
            group: Rect::default(),
        };
        assert_eq!(area.corner(0.), 10.);
        assert_eq!((area.corner(10.), area.corner(200.)), (0., 0.));
        assert_eq!(area.corner(400.), 10.);
        assert!(area.corner(5.) > 1. && area.corner(5.) < 2.);
    }
}
