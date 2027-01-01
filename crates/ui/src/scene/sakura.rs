//! "Sakura Station": a cherry tree in flower above a small railway between hills.

use super::{
    chance,
    pieces::{Canvas, Drawn, Place, Shape, Sheet, blend, rolling},
};

const BARK: u8 = 1;
const BARK_LIT: u8 = 2;
const DEEP: u8 = 3;
const PINK: u8 = 4;
const PALE: u8 = 5;
const GRASS: u8 = 6;
const GRASS_LIT: u8 = 7;
const RAIL: u8 = 8;
const CREAM: u8 = 9;
const RED: u8 = 10;
const PANE: u8 = 11;
const DARK: u8 = 12;

/// Two rows of hills. Both may lie behind words.
fn hills(page: u32, dark: bool) -> [u32; 2] {
    let far = if dark { 0xf9a6bb } else { 0xe8879f };
    let near = if dark { 0x8fb8a0 } else { 0x8fc0a4 };
    let parts = if dark { [0.09, 0.15] } else { [0.13, 0.3] };
    [blend(page, far, parts[0]), blend(page, near, parts[1])]
}

/// `part` is how much the picture stands out from what is behind it.
fn paint(page: u32, dark: bool, part: f32) -> impl Fn(u8) -> (u32, f32) {
    move |cell| {
        let color = match (cell, dark) {
            (BARK, true) => 0x4a3140,
            (BARK_LIT, true) => 0x6f4a59,
            (DEEP, true) => 0xb0617f,
            (PINK, true) => 0xdd8aa4,
            (PALE, true) => 0xf8bccb,
            (GRASS, true) => 0x3a4a4a,
            (GRASS_LIT, true) => 0x52665c,
            (RAIL, true) => 0x8d8399,
            (CREAM, true) => 0xeadbc9,
            (RED, true) => 0xb8505c,
            (PANE, true) => 0xffdf9e,
            (DARK, true) => 0x1c1629,
            (BARK, false) => 0x7d5560,
            (BARK_LIT, false) => 0xa47a7e,
            (DEEP, false) => 0xe38ba6,
            (PINK, false) => 0xf7afc3,
            (PALE, false) => 0xffd6e0,
            (GRASS, false) => 0x9cc7a0,
            (GRASS_LIT, false) => 0xb9dcb4,
            (RAIL, false) => 0x9d8b96,
            (CREAM, false) => 0xfffaf0,
            (RED, false) => 0xd8606c,
            (PANE, false) => 0x8cbccb,
            (DARK, false) => 0x6b5663,
            _ => page,
        };
        (blend(page, color, part), 1.)
    }
}

const TREE: i32 = 27;

/// Clouds of blossom on a trunk that leans a little.
fn tree(high: i32) -> Canvas {
    let mut on = Canvas::new(TREE, high);
    let crown = high * 70 / 100;
    for y in crown / 2..high {
        let low = (y - (high - 7)).max(0);
        let lean = (high - y) * 5 / high;
        on.row(13 - lean - low / 2, 18 - lean + low, y, BARK);
        on.set(13 - lean - low / 2, y, BARK_LIT);
        on.set(14 - lean - low / 2, y, BARK_LIT);
    }
    let clouds = [
        (13, 24, 9),
        (7, 46, 7),
        (20, 44, 7),
        (13, 60, 10),
        (6, 76, 6),
        (21, 74, 6),
        (13, 84, 6),
    ]
    .map(|(x, part, r)| (x, (part * crown / 100).max(r + 1), r));
    for (x, y, r) in clouds {
        on.disc(x, y + 1, r, DEEP);
    }
    for (x, y, r) in clouds {
        on.disc(x - 1, y - 1, r - 1, PINK);
    }
    for (x, y, r) in clouds {
        on.disc(x - 2, y - r / 2 - 1, r / 2, PALE);
    }
    // A flower here and there.
    for y in 1..crown {
        for x in 0..TREE {
            let there = on.at(x, y);
            let luck = chance((y * 31 + x * 7) as u32);
            if there == PINK && luck > 0.93 {
                on.set(x, y, PALE);
            } else if there == PINK && luck < 0.06 {
                on.set(x, y, DEEP);
            }
        }
    }
    on
}

const TRAIN: (i32, i32) = (40, 15);

/// One carriage of a small local line.
fn train() -> Canvas {
    let (w, h) = TRAIN;
    let mut on = Canvas::new(w, h);
    on.row(22, 29, 0, RAIL);
    on.set(24, 1, RAIL);
    on.set(27, 1, RAIL);
    on.row(1, w - 1, 2, RAIL);
    on.fill(0, 3, w, 9, CREAM);
    on.fill(0, 9, w, 13, RED);
    on.row(0, w, 10, CREAM);
    for x in [3, 9, 20, 26] {
        on.fill(x, 4, x + 4, 8, PANE);
    }
    on.fill(33, 4, 38, 8, PANE);
    on.fill(15, 4, 18, 12, DARK);
    on.fill(16, 4, 17, 11, PANE);
    on.set(38, 11, PANE);
    on.row(0, w, 13, DARK);
    for x in [4, 10, 28, 34] {
        on.fill(x, 13, x + 3, h, DARK);
    }
    on
}

fn track(on: &mut Canvas, y: i32) {
    let wide = on.wide();
    on.row(0, wide, y, RAIL);
    for x in (1..wide).step_by(4) {
        on.row(x, x + 2, y + 1, BARK);
    }
}

fn hump(r: i32, high: i32) -> Canvas {
    let mut on = Canvas::new(r * 2 + 1, high);
    on.disc(r, r, r, GRASS_LIT);
    on.disc(r + 1, r + 2, r - 1, GRASS);
    on
}

/// How much of the meadow is seen below the rails.
const LOW: i32 = 5;
const HUMP: (i32, i32) = (22, 19);

pub struct Layout {
    pub tree: Option<(f32, i32)>,
    pub train: Option<(f32, f32)>,
}

pub fn layout(sheet: &Sheet) -> Layout {
    let (w, h, dot) = (sheet.width, sheet.height, sheet.dot);
    let left = sheet.on_grid(w - (TREE + 2) as f32 * dot);
    let high = ((h / dot) as i32 * 42 / 100).clamp(46, 60);
    let tree = sheet.stands((TREE, high), left, LOW - 2);
    let train = sheet
        .stands(TRAIN, (HUMP.0 + 4) as f32 * dot, LOW)
        .filter(|_| w > 640. && sheet.stands((HUMP.0 * 2, HUMP.1), dot * 2., LOW).is_some());
    Layout {
        tree: tree.map(|_| (left, high)),
        train,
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
    let high = 32.min(room - 1).max(1);
    let mut rows = Canvas::new(count, high);
    rolling(&mut rows, high, high / 3, 74., 1.2, 1);
    rolling(&mut rows, high * 6 / 10, high / 5, 46., 4., 2);
    let hill = |cell: u8| (colors[usize::from(cell) - 1], 1.);
    rows.put(0., h - high as f32 * dot, dot, &hill, &mut back);

    let meadow = Place::new(0., h - LOW as f32 * dot, w, LOW as f32 * dot);
    if sheet.is_free(meadow) {
        let mut ground = Canvas::new(count, LOW);
        ground.fill(0, 0, count, LOW, GRASS);
        track(&mut ground, 0);
        for x in 0..count {
            if chance(x as u32 + 4000) > 0.8 {
                ground.set(x, 2 + x % 3, GRASS_LIT);
            }
        }
        ground.put(0., meadow.top, dot, &color, &mut out);
    }
    if let Some((x, y)) = places.train {
        train().put(x, y, dot, &color, &mut out);
        // It comes out from behind this one.
        let top = h - (LOW + HUMP.1) as f32 * dot;
        hump(HUMP.0, HUMP.1).put(dot * 2., top, dot, &color, &mut out);
    }
    if let Some((x, high)) = places.tree {
        let top = h - (high + LOW - 2) as f32 * dot;
        tree(high).put(x, top, dot, &color, &mut out);
    }
    for petal in 0..34u32 {
        let x = sheet.on_grid(w * (0.35 + chance(petal * 3 + 71) * 0.63));
        let y = sheet.on_grid(h * (0.06 + chance(petal * 3 + 72) * 0.9));
        let long = if petal % 3 == 0 { 2. } else { 1. };
        let place = Place::new(x, y, dot * long, dot);
        if sheet.is_free(place) && place.right < w - sheet.round && y > sheet.round {
            let part = 0.35 + chance(petal * 3 + 73) * 0.4;
            out.push(Shape::block(place, color(PINK).0, part));
        }
    }
    Drawn { back, front: out }
}

/// For the bottom of the sidebar: the tree, and the rails between hills.
pub fn side(wide: i32, high: i32, chrome: u32, dark: bool, dot: f32) -> Vec<Shape> {
    let mut out = Vec::new();
    let colors = hills(chrome, dark);
    let mut rows = Canvas::new(wide, 20);
    rolling(&mut rows, 20, 6, 52., 1., 1);
    rolling(&mut rows, 11, 3, 34., 3., 2);
    let hill = |cell: u8| (colors[usize::from(cell) - 1], 1.);
    rows.put(0., (high - 20) as f32 * dot, dot, &hill, &mut out);
    let color = paint(chrome, dark, 0.85);
    let mut rails = Canvas::new(wide, 2);
    track(&mut rails, 0);
    rails.put(0., (high - 2) as f32 * dot, dot, &color, &mut out);
    // Wide and low, so not the one of the page.
    let mut tree = Canvas::new(33, high - 1);
    for y in 14..high - 2 {
        let low = (y - (high - 6)).max(0);
        tree.row(15 - low / 2, 19 + low, y, BARK);
        tree.set(15 - low / 2, y, BARK_LIT);
    }
    let clouds = [(16, 9, 8), (7, 15, 6), (25, 14, 6), (16, 17, 6)];
    for (x, y, r) in clouds {
        tree.disc(x, y + 1, r, DEEP);
    }
    for (x, y, r) in clouds {
        tree.disc(x - 1, y - 1, r - 1, PINK);
    }
    for (x, y, r) in clouds {
        tree.disc(x - 2, y - r / 2 - 1, r / 2, PALE);
    }
    let left = (wide - 37) as f32 * dot;
    tree.put(left, 0., dot, &color, &mut out);
    for (x, y) in [(43, 18), (52, 9), (58, 22), (49, 27)] {
        let place = Place::new(x as f32 * dot, y as f32 * dot, dot, dot);
        out.push(Shape::block(place, color(PINK).0, 0.7));
    }
    out
}
