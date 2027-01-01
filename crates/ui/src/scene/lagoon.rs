//! "Lagoon": a tall reef of coral and water plants, and small bubbles above clear water.

use super::{
    chance,
    pieces::{Canvas, Drawn, Place, Shape, Sheet, blend, rolling},
};

const RIM: u8 = 1;
const SHINE: u8 = 2;
const SKY: u8 = 3;
const HAZE: u8 = 4;
const PLANT: u8 = 5;
const FRESH: u8 = 6;
const CREST: u8 = 7;
const SHALLOW: u8 = 8;
const WATER: u8 = 9;
const DEEP: u8 = 10;
const FISH: u8 = 11;
const FIN: u8 = 12;
const ROCK: u8 = 13;
const STONE: u8 = 14;
const CAVE: u8 = 15;
const CORAL: u8 = 16;
const BLUSH: u8 = 17;
const FAN: u8 = 18;
const LACE: u8 = 19;
const TUBE: u8 = 20;
const SUN: u8 = 21;

/// Two rows of hills. Both may lie behind words.
fn hills(page: u32, dark: bool) -> [u32; 2] {
    let parts = if dark { [0.12, 0.2] } else { [0.24, 0.42] };
    [
        blend(page, if dark { 0x67e2bd } else { 0x8fe0c0 }, parts[0]),
        blend(page, if dark { 0xa0e070 } else { 0xa6e07c }, parts[1]),
    ]
}

/// `part` is how much the picture stands out from what is behind it.
fn paint(page: u32, dark: bool, part: f32) -> impl Fn(u8) -> (u32, f32) {
    move |cell| {
        let color = match (cell, dark) {
            (RIM, true) => 0x8ff0dc,
            (SHINE, true) => 0xeafffa,
            (SKY, true) => 0x1f6d78,
            (HAZE, true) => 0x3a96a0,
            (PLANT, true) => 0x3f9a62,
            (FRESH, true) => 0x7fcf6a,
            (CREST, true) => 0x9af2e2,
            (SHALLOW, true) => 0x35b0ae,
            (WATER, true) => 0x1f8188,
            (DEEP, true) => 0x145c66,
            (FISH, true) => 0xf0a05a,
            (FIN, true) => 0xd9743f,
            (ROCK, true) => 0x46568a,
            (STONE, true) => 0x6c7fb4,
            (CAVE, true) => 0x2b3560,
            (CORAL, true) => 0xe0607e,
            (BLUSH, true) => 0xff9fae,
            (FAN, true) => 0x9d6bd0,
            (LACE, true) => 0xc9a0ee,
            (TUBE, true) => 0xd99a3c,
            (SUN, true) => 0xffd37a,
            (RIM, false) => 0x46bfae,
            (SHINE, false) => 0xffffff,
            (SKY, false) => 0x9fe6ee,
            (HAZE, false) => 0xcdf5f3,
            (PLANT, false) => 0x4fae6a,
            (FRESH, false) => 0x8fd36a,
            (CREST, false) => 0xffffff,
            (SHALLOW, false) => 0x86e3dc,
            (WATER, false) => 0x57cdce,
            (DEEP, false) => 0x35b0ba,
            (FISH, false) => 0xffa45c,
            (FIN, false) => 0xee7b42,
            (ROCK, false) => 0x8796c8,
            (STONE, false) => 0xb0bde2,
            (CAVE, false) => 0x5f6da3,
            (CORAL, false) => 0xef6f8b,
            (BLUSH, false) => 0xffb3be,
            (FAN, false) => 0xa877dc,
            (LACE, false) => 0xd3b2f3,
            (TUBE, false) => 0xe5a545,
            (SUN, false) => 0xffdd8c,
            _ => page,
        };
        (blend(page, color, part), 1.)
    }
}

/// A small clear one, with light on its upper left.
fn bubble(r: i32) -> Canvas {
    let mut on = Canvas::new(r * 2 + 1, r * 2 + 1);
    on.disc(r, r, r, RIM);
    let inner = r - 1;
    for down in -inner..=inner {
        for right in -inner..=inner {
            if right * right + down * down <= inner * inner + inner / 2 {
                let low = down as f32 / r as f32 > 0.55;
                on.set(r + right, r + down, if low { SKY } else { HAZE });
            }
        }
    }
    on.set(r - r / 2, r - r / 2, SHINE);
    on.set(r - r / 2 + 1, r - r / 2, SHINE);
    on.set(r - r / 2, r - r / 2 + 1, SHINE);
    on
}

/// A coral with arms that go out and then up. `foot` is its lower left pixel.
fn arms(on: &mut Canvas, foot: (i32, i32), high: i32, out: i32, thick: i32) {
    for up in 0..high {
        let x = foot.0 + out.signum() * up.min(out.abs());
        on.row(x, x + thick, foot.1 - up, CORAL);
        if thick > 2 {
            on.set(x, foot.1 - up, BLUSH);
        }
    }
    let x = foot.0 + out;
    on.row(x, x + thick, foot.1 - high, BLUSH);
    if high < 9 {
        return;
    }
    let less = (thick - 1).max(2);
    for (part, side, far) in [(12, -1, 9), (30, 1, 8), (56, -1, 5)] {
        let up = high * part / 100;
        let x = foot.0 + out.signum() * up.min(out.abs());
        let long = (high - up) * 3 / 4;
        arms(on, (x, foot.1 - up), long, side * far.min(high / 3), less);
    }
}

/// A plant that sways up to `top`, with leaves at both sides.
fn plant(on: &mut Canvas, x: i32, top: i32) {
    for y in top..on.high() {
        let x = x + ((y as f32 / 6.).sin() * 1.4).round() as i32;
        on.row(x, x + 2, y, PLANT);
        on.set(x, y, FRESH);
        match (y - top) % 8 {
            2 => on.row(x + 2, x + 5, y, FRESH),
            3 => on.row(x + 2, x + 4, y, PLANT),
            6 => on.row(x - 3, x, y, FRESH),
            7 => on.row(x - 2, x, y, PLANT),
            _ => {}
        }
    }
}

const REEF: i32 = 32;

/// A rock with corals on it, and plants beside it.
fn reef(high: i32) -> Canvas {
    let mut on = Canvas::new(REEF, high);
    let at = |part: i32| high * part / 100;
    plant(&mut on, 27, at(26));
    plant(&mut on, 4, at(48));
    // The largest coral grows out of the top of the rock.
    let peak = at(36);
    arms(&mut on, (14, peak + 3), peak + 2, 0, 4);
    for y in peak..high {
        let way = (y - peak) as f32 / (high - peak) as f32;
        let rough = |side: u32| chance((y / 4) as u32 * 2 + side) * 3.;
        let half = 5. + way.sqrt() * 6.;
        let left = (15. - half - rough(700)).round() as i32;
        let right = (17. + half + rough(701)).round() as i32;
        on.row(left, right, y, ROCK);
        on.row(left, left + (right - left) / 4, y, STONE);
        on.row(right - (right - left) / 5, right, y, CAVE);
    }
    for (x, part, r) in [(19, 50, 2), (12, 74, 2), (21, 86, 3)] {
        on.disc(x, at(part), r, CAVE);
    }
    // A fan at the left, with its ribs.
    let (x, y, r) = (8, at(58), 7.min(high / 7));
    for up in 0..=r {
        for side in -r..=r {
            if side * side + up * up <= r * r + r / 2 {
                let rib = (side * 2 + up) % 4 == 0 || (side * 2 - up) % 4 == 0;
                on.set(x + side, y - up, if rib { LACE } else { FAN });
            }
        }
    }
    on.fill(x, y, x + 2, y + 3, FAN);
    // Tubes at the right.
    let foot = at(74);
    let tubes = [(18, 13), (22, 17), (26, 10)];
    for (x, tall) in tubes.into_iter().take(if high < 40 { 2 } else { 3 }) {
        let top = foot - tall.min(high / 4);
        on.fill(x, top, x + 4, foot, TUBE);
        on.fill(x, top, x + 1, foot, SUN);
        on.row(x, x + 4, top, SUN);
        on.row(x + 1, x + 3, top + 1, CAVE);
    }
    // A round one with furrows, on the ground.
    let r = 6.min(high / 8);
    let (x, y) = (9, high - 2);
    on.disc(x, y, r, FISH);
    for down in (-r + 2..=r).step_by(3) {
        for side in -r + 1..r {
            let wave = y + down + i32::from(side.rem_euclid(4) > 1);
            if on.at(x + side, wave) == FISH {
                on.set(x + side, wave, FIN);
            }
        }
    }
    plant(&mut on, 17, at(80));
    on
}

fn fish() -> Canvas {
    Canvas::read(&[
        "....ccc.....",
        "c..bbbbbb...",
        "cc.bbbbbb2b.",
        "cccbbbbbbbbb",
        "cc.bbbbbbbb.",
        "c...cbbbb...",
    ])
}

/// How high the water is at this column.
fn wave(x: f32, high: f32) -> f32 {
    let turn = x / 88. * std::f32::consts::TAU;
    high * (0.72 + 0.2 * (turn + 2.2).sin() + 0.08 * (turn * 2.1).sin())
}

fn water(on: &mut Canvas) {
    let high = on.high() as f32;
    for x in 0..on.wide() {
        let top = on.high() - wave(x as f32, high).round() as i32;
        let below = on.high() - (wave(x as f32 + 34., high) * 0.66).round() as i32;
        let floor = on.high() - (wave(x as f32 + 70., high) * 0.36).round() as i32;
        for y in top..on.high() {
            let color = match y {
                _ if y == top => CREST,
                _ if y >= floor => DEEP,
                _ if y == below => SHALLOW,
                _ if y > below => WATER,
                _ => SHALLOW,
            };
            on.set(x, y, color);
        }
        // Short lines of light in it.
        if chance(x as u32 / 5 + 60) > 0.72 && x % 5 < 4 {
            on.set(x, below + 2, SHALLOW);
        }
    }
}

pub struct Layout {
    /// From the left, and how high it is.
    pub reef: Option<(f32, i32)>,
    /// How high the water is.
    pub water: Option<i32>,
    small: Vec<(f32, f32, i32)>,
}

pub fn layout(sheet: &Sheet) -> Layout {
    let (w, h, dot) = (sheet.width, sheet.height, sheet.dot);
    let room = ((h - sheet.group.bottom) / dot).floor() as i32 - 1;
    let water = (room >= 5).then(|| room.min(18));
    let floor = h - (water.unwrap_or(0) + 1) as f32 * dot;
    let hangs = |r: i32, middle: f32, y: f32| {
        let size = (r * 2 + 1) as f32 * dot;
        let left = sheet.on_grid(middle - size / 2.);
        let top = sheet.on_grid(y - size / 2.);
        let place = Place::new(left, top, size, size);
        let inside = left >= dot && place.right <= w - dot;
        let inside = inside && top >= dot * 2. && place.bottom <= floor;
        (inside && sheet.is_free(place)).then_some((left, top))
    };
    let (left, right) = (sheet.group.left / 2., (w + sheet.group.right) / 2.);
    let tall = ((h / dot) as i32 * 64 / 100).clamp(46, 104);
    let at = sheet.on_grid(w - (REEF + 1) as f32 * dot);
    let reef = sheet.stands((REEF, tall), at, 0).map(|_| (at, tall));
    let small = [
        (6, left - dot * 4., 0.62),
        (3, left + dot * 6., 0.47),
        (4, left - dot * 1., 0.3),
        (2, left + dot * 7., 0.2),
        (4, right - dot * 6., 0.33),
        (2, right + dot * 5., 0.26),
        (3, right + dot * 1., 0.14),
    ];
    let small = small.into_iter();
    let small = small.filter_map(|(r, x, part)| hangs(r, x, h * part).map(|at| (at.0, at.1, r)));
    Layout {
        reef,
        water,
        small: small.collect(),
    }
}

pub fn shapes(sheet: &Sheet, page: u32, dark: bool) -> Drawn {
    let mut back = Vec::new();
    let mut out = Vec::new();
    let (w, h, dot) = (sheet.width, sheet.height, sheet.dot);
    let places = layout(sheet);
    let color = paint(page, dark, 1.);
    let colors = hills(page, dark);
    let count = (w / dot).ceil() as i32;
    let room = ((h - sheet.group.bottom) / dot) as i32;
    let high = 29.min(room - 1).max(1);
    let mut rows = Canvas::new(count, high);
    rolling(&mut rows, high, high / 3, 120., 0.6, 1);
    rolling(&mut rows, high * 8 / 10, high / 3, 84., 3.2, 2);
    let hill = |cell: u8| (colors[usize::from(cell) - 1], 1.);
    rows.put(0., h - high as f32 * dot, dot, &hill, &mut back);

    if let Some(high) = places.water {
        let mut sea = Canvas::new(count, high);
        water(&mut sea);
        sea.put(0., h - high as f32 * dot, dot, &color, &mut out);
        if high >= 14 && w > 460. {
            for (part, up) in [(0.3, 8), (0.42, 7)] {
                let x = sheet.on_grid(w * part);
                fish().put(x, h - up as f32 * dot, dot, &color, &mut out);
            }
        }
    }
    for &(x, y, r) in &places.small {
        bubble(r).put(x, y, dot, &color, &mut out);
    }
    if let Some((x, high)) = places.reef {
        reef(high).put(x, h - high as f32 * dot, dot, &color, &mut out);
    }
    Drawn { back, front: out }
}

/// For the bottom of the sidebar: the reef in the water.
pub fn side(wide: i32, high: i32, chrome: u32, dark: bool, dot: f32) -> Vec<Shape> {
    let mut out = Vec::new();
    let colors = hills(chrome, dark);
    let mut rows = Canvas::new(wide, 19);
    rolling(&mut rows, 19, 6, 74., 1.8, 1);
    rolling(&mut rows, 14, 5, 50., 0.2, 2);
    let hill = |cell: u8| (colors[usize::from(cell) - 1], 1.);
    rows.put(0., (high - 19) as f32 * dot, dot, &hill, &mut out);
    let color = paint(chrome, dark, 0.85);
    let mut sea = Canvas::new(wide, 8);
    water(&mut sea);
    sea.put(0., (high - 8) as f32 * dot, dot, &color, &mut out);
    let left = (wide - REEF - 2) as f32 * dot;
    reef(high - 1).put(left, dot, dot, &color, &mut out);
    for (r, x, y) in [(3, wide - 46, 9), (2, wide - 40, 2)] {
        let (x, y) = (x as f32 * dot, y as f32 * dot);
        bubble(r).put(x, y, dot, &color, &mut out);
    }
    out
}
