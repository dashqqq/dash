//! "Orbit": an observatory on the curve of a large planet, and another one with a ring above it.

use super::{
    chance,
    pieces::{Canvas, Drawn, Place, Shape, Sheet, blend},
};

const RIM: u8 = 1;
const NEAR: u8 = 2;
const MID: u8 = 3;
const BODY: u8 = 4;
const LOW: u8 = 5;
const WALL: u8 = 6;
const EDGE: u8 = 7;
const LIT: u8 = 8;
const RING: u8 = 9;
const SUN: u8 = 10;
const CORAL: u8 = 11;
const DARK: u8 = 12;

/// `part` is how much the picture stands out from what is behind it.
fn paint(page: u32, dark: bool, part: f32) -> impl Fn(u8) -> (u32, f32) {
    move |cell| {
        let color = match (cell, dark) {
            (RIM, true) => 0xd8d0ff,
            (NEAR, true) => 0x8f80e0,
            (MID, true) => 0x5b4fa6,
            (BODY, true) => 0x342d68,
            (LOW, true) => 0x282252,
            (WALL, true) => 0x6d6796,
            (EDGE, true) => 0xb5afd8,
            (LIT, true) => 0xffd68a,
            (RING, true) => 0xf0c3a0,
            (SUN, true) => 0xe59a86,
            (CORAL, true) => 0xb96a78,
            (DARK, true) => 0x1b1738,
            (RIM, false) => 0xffffff,
            (NEAR, false) => 0xcfc6fb,
            (MID, false) => 0xb3a7f0,
            (BODY, false) => 0x9a8de0,
            (LOW, false) => 0x8b7dd3,
            (WALL, false) => 0xe4e0f6,
            (EDGE, false) => 0x7d72b8,
            (LIT, false) => 0xffcf78,
            (RING, false) => 0xe8a77f,
            (SUN, false) => 0xf4b9a2,
            (CORAL, false) => 0xe08f8a,
            (DARK, false) => 0x5d5296,
            _ => page,
        };
        (blend(page, color, part), 1.)
    }
}

/// The upper edge of the large planet at this column: how far below its highest place.
fn curve(x: f32, middle: f32, drop: f32) -> f32 {
    let radius = (middle * middle + drop * drop) / (2. * drop);
    let away = (x - middle).abs().min(radius);
    radius - (radius * radius - away * away).sqrt()
}

/// It fills the canvas from its upper edge down.
fn ground(on: &mut Canvas, middle: f32, drop: f32) {
    for x in 0..on.wide() {
        let top = curve(x as f32 + 0.5, middle, drop).round() as i32;
        for y in top..on.high() {
            let deep = y - top;
            let color = match deep {
                0 => RIM,
                1..=2 => NEAR,
                3..=6 => MID,
                _ => BODY,
            };
            on.set(x, y, color);
        }
    }
    // Craters follow the curve.
    let count = on.wide() / 13 + 1;
    for crater in 0..count {
        let x = crater * 13 + (chance(crater as u32 + 40) * 9.) as i32;
        let top = curve(x as f32, middle, drop).round() as i32;
        let y = top + 9 + (chance(crater as u32 + 80) * 10.) as i32;
        let long = 3 + (chance(crater as u32 + 20) * 5.) as i32;
        if on.at(x, y) == BODY && on.at(x + long, y) == BODY {
            on.row(x + 1, x + long - 1, y - 1, LOW);
            on.row(x, x + long, y, LOW);
            on.row(x + 1, x + long - 1, y + 1, MID);
        }
    }
}

const RINGED: (i32, i32) = (27, 19);

/// The ring goes behind it above, and before it below.
fn ringed() -> Canvas {
    let mut on = Canvas::new(RINGED.0, RINGED.1);
    let (x, y) = (13, 9);
    let ring = |on: &mut Canvas, front: bool| {
        for right in -13i32..=13 {
            for down in -6i32..=6 {
                // Tilted, so its left end is lower.
                let level = down as f32 + right as f32 * 0.28;
                let far = (right as f32 / 13.).powi(2) + (level / 3.4).powi(2);
                let is_front = level > 0.;
                if (0.62..=1.02).contains(&far) && is_front == front {
                    on.set(x + right, y + down, RING);
                }
            }
        }
    };
    ring(&mut on, false);
    on.disc(x, y, 7, CORAL);
    on.disc(x - 1, y - 1, 6, SUN);
    for (row, from, to) in [(6, 8, 15), (11, 9, 18), (4, 10, 14)] {
        for x in from..to {
            if on.at(x, row) == SUN {
                on.set(x, row, RING);
            }
        }
    }
    ring(&mut on, true);
    on
}

const HOUSE: (i32, i32) = (25, 23);

/// A dome with its slit open, and the end of a telescope in it.
fn observatory() -> Canvas {
    let (w, h) = HOUSE;
    let mut on = Canvas::new(w, h);
    let (middle, r) = (12, 9);
    on.disc(middle, 11, r, WALL);
    on.fill(0, 12, w, h, 0);
    for y in 1..12 {
        for x in 0..w {
            if on.at(x, y) == WALL && on.at(x - 1, y) != WALL && on.at(x - 1, y) != EDGE {
                on.set(x, y, EDGE);
                on.set(x + 1, y, EDGE);
            }
        }
    }
    // The slit looks up to the right.
    for step in 0..8 {
        on.row(13 + step / 2, 17 + step / 2, 9 - step, DARK);
    }
    for step in 0..8 {
        on.row(14 + step, 17 + step, 8 - step, EDGE);
        on.set(17 + step, 8 - step, RIM);
    }
    on.row(2, w - 2, 12, EDGE);
    on.fill(3, 13, w - 3, h, WALL);
    on.fill(w - 5, 13, w - 3, h, EDGE);
    for x in [6, 10] {
        on.fill(x, 15, x + 2, 18, LIT);
    }
    on.fill(14, 16, 18, h, DARK);
    on.fill(15, 17, 17, h, LIT);
    on
}

const SATELLITE: (i32, i32) = (17, 9);

fn satellite() -> Canvas {
    Canvas::read(&[
        "........7........",
        "........7........",
        "33233...7...33233",
        "33233..777..33233",
        "22222777677722222",
        "33233..766..33233",
        "33233...7...33233",
        ".......777.......",
        "......7...7......",
    ])
}

pub struct Layout {
    /// How high the large planet is above the lower end, in pixels of the picture.
    pub planet: Option<i32>,
    pub ringed: Option<(f32, f32)>,
    pub house: Option<(f32, f32)>,
    satellite: Option<(f32, f32)>,
}

/// Its highest place, in parts of the width, and how much lower the far end is.
const MIDDLE: f32 = 0.6;

fn drop(high: i32) -> f32 {
    (high * 6 / 10) as f32
}

pub fn layout(sheet: &Sheet) -> Layout {
    let (w, h, dot) = (sheet.width, sheet.height, sheet.dot);
    let room = ((h - sheet.group.bottom) / dot).floor() as i32 - 1;
    let planet = (room >= 5).then(|| room.min(26));
    let house = planet.filter(|&high| high >= 16).and_then(|high| {
        let left = sheet.on_grid(dot * 4.);
        let column = left / dot + HOUSE.0 as f32 / 2.;
        let down = curve(column, w / dot * MIDDLE, drop(high)).round() as i32;
        sheet.stands(HOUSE, left, high - down - 2)
    });
    let hangs = |size: (i32, i32), middle: f32, top: f32| {
        let left = sheet.on_grid(middle - size.0 as f32 * dot / 2.);
        let top = sheet.on_grid(top);
        let place = Place::new(left, top, size.0 as f32 * dot, size.1 as f32 * dot);
        let below = h - (planet.unwrap_or(0) + 4) as f32 * dot;
        let inside =
            left >= dot && place.right <= w - dot && top > dot * 2. && place.bottom < below;
        (inside && sheet.is_free(place)).then_some((left, top))
    };
    let right = (w + sheet.group.right) / 2.;
    Layout {
        planet,
        house: house.filter(|_| w > 460.),
        ringed: hangs(RINGED, right, h * 0.42),
        satellite: hangs(SATELLITE, sheet.group.left * 0.5, h * 0.22),
    }
}

pub fn shapes(sheet: &Sheet, page: u32, dark: bool) -> Drawn {
    let mut out = Vec::new();
    let (w, h, dot) = (sheet.width, sheet.height, sheet.dot);
    let places = layout(sheet);
    let color = paint(page, dark, 1.);
    let sky = h - (places.planet.unwrap_or(0) + 2) as f32 * dot;
    let star = color(if dark { RIM } else { MID }).0;
    let things = [
        (places.ringed, RINGED),
        (places.satellite, SATELLITE),
        (places.house, HOUSE),
    ];
    for number in 0..46u32 {
        let x = sheet.on_grid(chance(number * 3 + 301) * w);
        let y = sheet.on_grid(chance(number * 3 + 302) * h);
        let place = Place::new(x, y, dot, dot);
        let inside = x > sheet.round && x < w - sheet.round - dot && y > sheet.round;
        let covered = things.iter().any(|&(at, size)| {
            at.is_some_and(|(left, top)| {
                let (wide, high) = (size.0 as f32 * dot, size.1 as f32 * dot);
                place.meets(&Place::new(left, top, wide, high))
            })
        });
        if inside && y < sky && !covered && sheet.is_free(place) {
            let part = 0.15 + chance(number * 3 + 303) * 0.55;
            out.push(Shape::block(place, star, part));
        }
    }
    if let Some((x, y)) = places.ringed {
        ringed().put(x, y, dot, &color, &mut out);
    }
    if let Some((x, y)) = places.satellite {
        satellite().put(x, y, dot, &color, &mut out);
    }
    if let Some((x, y)) = places.house {
        observatory().put(x, y, dot, &color, &mut out);
    }
    if let Some(high) = places.planet {
        let count = (w / dot).ceil() as i32;
        let mut planet = Canvas::new(count, high);
        ground(&mut planet, w / dot * MIDDLE, drop(high));
        planet.put(0., h - high as f32 * dot, dot, &color, &mut out);
    }
    Drawn {
        back: Vec::new(),
        front: out,
    }
}

/// For the bottom of the sidebar: the planet with its ring above the curve of the other.
pub fn side(wide: i32, high: i32, chrome: u32, dark: bool, dot: f32) -> Vec<Shape> {
    let mut out = Vec::new();
    let color = paint(chrome, dark, 0.85);
    let star = color(if dark { RIM } else { MID }).0;
    for number in 0..16u32 {
        let x = (chance(number * 2 + 611) * (wide - 34) as f32).floor() * dot;
        let y = (chance(number * 2 + 612) * (high - 14) as f32).floor() * dot;
        out.push(Shape::block(Place::new(x, y, dot, dot), star, 0.5));
    }
    let left = (wide - RINGED.0 - 3) as f32 * dot;
    ringed().put(left, dot * 2., dot, &color, &mut out);
    let mut planet = Canvas::new(wide, 11);
    ground(&mut planet, wide as f32 * 0.55, 7.);
    planet.put(0., (high - 11) as f32 * dot, dot, &color, &mut out);
    out
}
