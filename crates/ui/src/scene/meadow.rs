//! "Meadow Mail": a cottage with moss on its steep roof, sunflowers and a path through clover.

use super::{
    chance,
    pieces::{Canvas, Drawn, Place, Shape, Sheet, blend, rolling},
};

const SHADE: u8 = 1;
const MOSS: u8 = 2;
const FRESH: u8 = 3;
const WALL: u8 = 4;
const WOOD: u8 = 5;
const DOOR: u8 = 6;
const GLOW: u8 = 7;
const STONE: u8 = 8;
const YELLOW: u8 = 9;
const GOLD: u8 = 10;
const SEED: u8 = 11;
const PATH: u8 = 12;
const CAP: u8 = 13;

/// Two rows of hills. Both may lie behind words.
fn hills(page: u32, dark: bool) -> [u32; 2] {
    let parts = if dark { [0.08, 0.15] } else { [0.22, 0.4] };
    parts.map(|part| blend(page, if dark { 0xb9de88 } else { 0xa9cf86 }, part))
}

/// `part` is how much the picture stands out from what is behind it.
fn paint(page: u32, dark: bool, part: f32) -> impl Fn(u8) -> (u32, f32) {
    move |cell| {
        let color = match (cell, dark) {
            (SHADE, true) => 0x31502f,
            (MOSS, true) => 0x4d7541,
            (FRESH, true) => 0x7da35a,
            (WALL, true) => 0xcbbd9d,
            (WOOD, true) => 0x5b4433,
            (DOOR, true) => 0x8a5a3a,
            (GLOW, true) => 0xffd98a,
            (STONE, true) => 0x6d7568,
            (YELLOW, true) => 0xe8c35a,
            (GOLD, true) => 0xc9943a,
            (SEED, true) => 0x4a3326,
            (PATH, true) => 0x8f8566,
            (CAP, true) => 0xc67f55,
            (SHADE, false) => 0x5c8a4c,
            (MOSS, false) => 0x7fae60,
            (FRESH, false) => 0xa9cf7c,
            (WALL, false) => 0xfdf5df,
            (WOOD, false) => 0x94745a,
            (DOOR, false) => 0xb97c52,
            (GLOW, false) => 0xffdf94,
            (STONE, false) => 0xb3b5a4,
            (YELLOW, false) => 0xf8cc55,
            (GOLD, false) => 0xe5a53c,
            (SEED, false) => 0x7c5539,
            (PATH, false) => 0xe9dcb4,
            (CAP, false) => 0xdb8f62,
            _ => page,
        };
        (blend(page, color, part), 1.)
    }
}

/// Seen from its gable. The roof comes down nearly to the grass.
fn cottage(wide: i32, high: i32) -> Canvas {
    let mut on = Canvas::new(wide, high);
    let middle = wide / 2;
    let eaves = high - 5;
    let half = |y: i32| {
        let part = (y - 3) as f32 / (eaves - 3) as f32;
        1 + (part.powf(1.25) * (middle - 1) as f32).round() as i32
    };
    // The chimney is behind the roof.
    let stack = middle + wide / 5;
    let below = (3..eaves).find(|&y| half(y) >= stack + 4 - middle);
    let below = below.unwrap_or(eaves);
    on.fill(stack, high / 7, stack + 4, below, STONE);
    on.row(stack - 1, stack + 5, high / 7, STONE);
    on.fill(stack + 3, high / 7 + 1, stack + 4, below, WOOD);
    // The wall, down to the ground.
    let wall = middle - 3;
    on.fill(middle - wall, eaves, middle + wall + 1, high, WALL);
    for y in 3..=eaves {
        on.row(middle - half(y), middle + half(y) + 1, y, MOSS);
        on.row(middle + half(y) - 1, middle + half(y) + 1, y, SHADE);
        on.set(middle - half(y), y, FRESH);
        on.set(middle - half(y) + 1, y, FRESH);
        for x in middle - half(y)..=middle + half(y) {
            let luck = chance((y * 53 + x * 17) as u32);
            if on.at(x, y) == MOSS && luck > 0.86 {
                on.set(x, y, FRESH);
            } else if on.at(x, y) == MOSS && luck < 0.12 {
                on.set(x, y, SHADE);
            }
        }
    }
    // The gable.
    let from = high * 34 / 100;
    for y in from..=eaves {
        let inner = half(y) - half(from) + 1;
        let inner = inner.min(half(y) - if wide > 24 { 5 } else { 3 }).max(0);
        on.row(middle - inner - 1, middle + inner + 2, y, WOOD);
        on.row(middle - inner, middle + inner + 1, y, WALL);
    }
    // Moss hangs over the edge.
    for x in 0..wide {
        if x < 4 || x >= wide - 4 {
            let long = 1 + (chance(x as u32 * 9 + 3) * 2.) as i32;
            on.fill(x, eaves + 1, x + 1, eaves + 1 + long, SHADE);
        }
    }
    on.row(middle - wall, middle + wall + 1, high - 1, STONE);
    // A round window, and a door below it.
    let (door, r) = (high * 34 / 100, if wide > 24 { 3 } else { 2 });
    let y = high - door - r - 3;
    on.disc(middle, y, r, WOOD);
    on.disc(middle, y, r - 1, GLOW);
    on.fill(middle, y - r + 1, middle + 1, y + r, WOOD);
    on.row(middle - r + 1, middle + r, y, WOOD);
    let (left, right, top) = (middle - r, middle + r + 1, high - door);
    on.fill(left, top + 1, right, high, DOOR);
    on.row(left + 1, right - 1, top, DOOR);
    for x in (left + 1..right).step_by(2) {
        on.fill(x, top + 2, x + 1, high, WOOD);
    }
    on.set(right - 2, high - door / 2, GLOW);
    on
}

const FLOWERS: i32 = 26;

fn flowers(high: i32) -> Canvas {
    let mut on = Canvas::new(FLOWERS, high);
    for (x, top, r) in [
        (8, 0, 5),
        (19, high * 27 / 100, 5),
        (12, high * 58 / 100, 4),
    ] {
        let y = top + r + 3;
        for down in y..high {
            let sway = ((down - y) / 9) % 2;
            on.set(x + sway, down, MOSS);
            on.set(x + sway + 1, down, SHADE);
        }
        // Leaves on both sides.
        for (number, at) in (y + r + 4..high - 5).step_by(9).enumerate() {
            let left = number % 2 == 0;
            for (row, long) in [2, 5, 6, 4].into_iter().enumerate() {
                let (from, to) = if left {
                    (x - long, x)
                } else {
                    (x + 2, x + 2 + long)
                };
                let color = if row < 2 { FRESH } else { MOSS };
                on.row(from, to, at + row as i32, color);
            }
        }
        for (right, down) in [
            (0, -1),
            (1, -1),
            (1, 0),
            (1, 1),
            (0, 1),
            (-1, 1),
            (-1, 0),
            (-1, -1),
        ] {
            let far = if right == 0 || down == 0 {
                r
            } else {
                r * 7 / 10
            };
            on.disc(x + right * far, y + down * far, 2, GOLD);
        }
        on.disc(x, y, r, YELLOW);
        on.disc(x, y, r - 2, SEED);
        on.set(x - 1, y - 1, GOLD);
        on.set(x + 1, y, GOLD);
    }
    on
}

const MUSHROOM: (i32, i32) = (7, 6);

fn mushroom() -> Canvas {
    Canvas::read(&[
        "..ddd..", ".ddddd.", "ddddddd", "..444..", "..444..", "..444..",
    ])
}

/// Grass with an uneven edge and clover in it.
fn grass(on: &mut Canvas, seed: u32) {
    let (w, h) = (on.wide(), on.high());
    on.fill(0, 2, w, h, MOSS);
    for x in 0..w {
        let luck = chance(x as u32 * 3 + seed);
        on.fill(x, 2 - (luck * 2.6) as i32, x + 1, 2, MOSS);
        if luck > 0.88 {
            on.row(x - 1, x + 2, 4, FRESH);
            on.set(x, 3, FRESH);
        } else if luck < 0.1 {
            on.set(x, 5, WALL);
        }
    }
}

/// How high the grass is.
const LOW: i32 = 7;
const COTTAGE: i32 = 27;

pub struct Layout {
    pub cottage: Option<(f32, i32)>,
    pub flowers: Option<(f32, i32)>,
}

pub fn layout(sheet: &Sheet) -> Layout {
    let (w, h, dot) = (sheet.width, sheet.height, sheet.dot);
    let cells = (h / dot) as i32;
    let left = dot * 2.;
    let high = (cells * 44 / 100).clamp(34, 50);
    let cottage = sheet.stands((COTTAGE, high), left, LOW - 2);
    let right = sheet.on_grid(w - (FLOWERS + 2) as f32 * dot);
    let tall = (cells * 48 / 100).clamp(36, 64);
    let flowers = sheet.stands((FLOWERS, tall), right, LOW - 3);
    Layout {
        cottage: cottage.map(|_| (left, high)),
        flowers: flowers.filter(|_| w > 420.).map(|_| (right, tall)),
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
    let high = 26.min(room - 1).max(1);
    let mut rows = Canvas::new(count, high);
    rolling(&mut rows, high, high / 3, 96., 3.6, 1);
    rolling(&mut rows, high * 6 / 10, high / 4, 60., 0.4, 2);
    let hill = |cell: u8| (colors[usize::from(cell) - 1], 1.);
    rows.put(0., h - high as f32 * dot, dot, &hill, &mut back);

    let meadow = Place::new(0., h - LOW as f32 * dot, w, LOW as f32 * dot);
    let is_free = sheet.is_free(meadow);
    if let Some((x, high)) = places.flowers {
        let top = h - (high + LOW - 3) as f32 * dot;
        flowers(high).put(x, top, dot, &color, &mut out);
    }
    if let Some((x, high)) = places.cottage {
        let top = h - (high + LOW - 2) as f32 * dot;
        cottage(COTTAGE, high).put(x, top, dot, &color, &mut out);
    }
    if is_free {
        let mut ground = Canvas::new(count, LOW);
        grass(&mut ground, 610);
        if places.cottage.is_some() {
            // The path begins at the door and goes out of the picture.
            for y in 1..LOW {
                ground.row(12 + y * y / 2, 19 + y * y, y, PATH);
            }
        }
        ground.put(0., meadow.top, dot, &color, &mut out);
        for (part, down) in [(0.33, 0), (0.36, 1), (0.62, 0), (0.8, 1)] {
            let x = sheet.on_grid(w * part);
            let top = meadow.top + (3 + down - MUSHROOM.1) as f32 * dot;
            let place = Place::new(x, top, MUSHROOM.0 as f32 * dot, MUSHROOM.1 as f32 * dot);
            if sheet.is_free(place) && w > 460. {
                mushroom().put(x, top, dot, &color, &mut out);
            }
        }
    }
    Drawn { back, front: out }
}

/// For the bottom of the sidebar: the cottage between hills.
pub fn side(wide: i32, high: i32, chrome: u32, dark: bool, dot: f32) -> Vec<Shape> {
    let mut out = Vec::new();
    let colors = hills(chrome, dark);
    let mut rows = Canvas::new(wide, 19);
    rolling(&mut rows, 19, 6, 64., 2.4, 1);
    rolling(&mut rows, 11, 4, 40., 0.2, 2);
    let hill = |cell: u8| (colors[usize::from(cell) - 1], 1.);
    rows.put(0., (high - 19) as f32 * dot, dot, &hill, &mut out);
    let color = paint(chrome, dark, 0.85);
    let left = (wide - 27) as f32 * dot;
    cottage(21, high - 5).put(left, dot * 2., dot, &color, &mut out);
    let mut ground = Canvas::new(wide, 6);
    grass(&mut ground, 777);
    ground.put(0., (high - 6) as f32 * dot, dot, &color, &mut out);
    let y = (high - 9) as f32 * dot;
    mushroom().put((wide - 36) as f32 * dot, y, dot, &color, &mut out);
    out
}
