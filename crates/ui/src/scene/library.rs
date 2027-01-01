//! "Velvet Library": a tall shelf of old books below an arch, a red chair and a small lamp.

use super::{
    chance,
    pieces::{Canvas, Drawn, Place, Shape, Sheet, blend},
};

const WOOD: u8 = 1;
const EDGE: u8 = 2;
const DEPTH: u8 = 3;
const WINE: u8 = 4;
const VELVET: u8 = 5;
const FOLD: u8 = 6;
const BRASS: u8 = 7;
const GLOW: u8 = 8;
const GREEN: u8 = 9;
const PAPER: u8 = 10;
const BLUE: u8 = 11;
const TAN: u8 = 12;
// What the lamp lights when it is dark: its shade in two steps, and the table.
const WARM: u8 = 13;
const BRIGHT: u8 = 14;
const LIT: u8 = 15;

/// The wall and the arches in it. Both may lie behind words.
fn wall(page: u32, dark: bool) -> [u32; 2] {
    let parts = if dark { [0.09, 0.17] } else { [0.14, 0.27] };
    parts.map(|part| blend(page, if dark { 0xe9bb77 } else { 0xb98a55 }, part))
}

/// `part` is how much the picture stands out from what is behind it.
fn paint(page: u32, dark: bool, part: f32) -> impl Fn(u8) -> (u32, f32) {
    move |cell| {
        let color = match (cell, dark) {
            (WOOD, true) => 0x5b3a2a,
            (EDGE, true) => 0x8f6140,
            (DEPTH, true) => 0x1a100f,
            (WINE, true) => 0x6d2636,
            (VELVET, true) => 0x97384a,
            (FOLD, true) => 0xc05a66,
            (BRASS, true) => 0xd9a55a,
            (GLOW, true) => 0xffe0a0,
            (GREEN, true) => 0x4f7a5e,
            (PAPER, true) => 0xe6d5b4,
            (BLUE, true) => 0x4a5d80,
            (TAN, true) => 0xa8744a,
            (WARM, true) => 0x9c9a52,
            (BRIGHT, true) => 0xe9bd62,
            (LIT, true) => 0xd9925a,
            (WOOD, false) => 0x946444,
            (EDGE | LIT, false) => 0xb98a5f,
            (DEPTH, false) => 0x5d3d2f,
            (WINE, false) => 0x8f3447,
            (VELVET, false) => 0xb84c5d,
            (FOLD, false) => 0xda7a81,
            (BRASS, false) => 0xd19c4a,
            (GLOW, false) => 0xffdf90,
            (GREEN | WARM | BRIGHT, false) => 0x5f9470,
            (PAPER, false) => 0xfdf3da,
            (BLUE, false) => 0x5f77a3,
            (TAN, false) => 0xc68d5c,
            _ => page,
        };
        (blend(page, color, part), 1.)
    }
}

/// Books beside each other, from their shelf up. Some lean, and some are missing.
fn books(on: &mut Canvas, left: i32, right: i32, shelf: i32, tall: i32, seed: u32) {
    let (mut x, mut number) = (left, seed);
    while x < right {
        number += 1;
        let luck = |at: u32| chance(number * 7 + at);
        let wide = (2 + (luck(1) * 2.4) as i32).min(right - x);
        if luck(2) < 0.08 {
            x += wide + 1;
            continue;
        }
        let high = tall - (luck(3) * 3.4) as i32;
        let color = [WINE, VELVET, GREEN, TAN, BLUE, PAPER, WINE, TAN][(luck(4) * 7.99) as usize];
        on.fill(x, shelf - high, x + wide, shelf, color);
        let band = if color == PAPER || color == TAN {
            WINE
        } else {
            BRASS
        };
        on.row(x, x + wide, shelf - high + 2, band);
        if luck(5) > 0.5 {
            on.row(x, x + wide, shelf - 2, band);
        }
        if wide > 2 {
            on.fill(x + wide - 1, shelf - high, x + wide, shelf, DEPTH);
        }
        x += wide;
    }
}

/// An arch full of shelves.
fn stack(wide: i32, high: i32, step: i32) -> Canvas {
    let mut on = Canvas::new(wide, high);
    let r = wide / 2;
    let rounded = |on: &mut Canvas, inset: i32, color: u8| {
        on.disc(r, r, r - inset, color);
        on.fill(inset, r, wide - inset, high, color);
    };
    rounded(&mut on, 0, EDGE);
    rounded(&mut on, 1, WOOD);
    rounded(&mut on, 3, DEPTH);
    let (left, right) = (3, wide - 3);
    let mut shelf = high - 4;
    let mut inside = Canvas::new(wide, high);
    let mut number = 1000;
    while shelf > 4 {
        books(&mut inside, left, right, shelf, step - 3, number);
        inside.fill(left, shelf, right, shelf + 1, EDGE);
        inside.fill(left, shelf + 1, right, shelf + 2, WOOD);
        shelf -= step;
        number += 100;
    }
    // Nothing goes over the arch.
    for y in 0..high {
        for x in 0..wide {
            if on.at(x, y) == DEPTH && inside.at(x, y) != 0 {
                on.set(x, y, inside.at(x, y));
            }
        }
    }
    on.fill(0, high - 3, wide, high, WOOD);
    on.row(0, wide, high - 3, EDGE);
    // A key stone of brass.
    on.fill(r - 1, 0, r + 2, 3, BRASS);
    on
}

const CHAIR: (i32, i32) = (27, 29);

fn chair() -> Canvas {
    let (w, h) = CHAIR;
    let mut on = Canvas::new(w, h);
    // The high back with its ears.
    on.disc(9, 5, 5, WINE);
    on.disc(17, 5, 5, WINE);
    on.fill(4, 4, 23, 20, WINE);
    on.disc(9, 5, 4, VELVET);
    on.disc(17, 5, 4, VELVET);
    on.fill(5, 5, 22, 19, VELVET);
    on.fill(9, 0, 18, 4, WINE);
    on.fill(9, 1, 18, 5, VELVET);
    on.row(9, 18, 1, FOLD);
    on.fill(5, 4, 6, 14, FOLD);
    for (x, y) in [
        (9, 6),
        (13, 6),
        (17, 6),
        (11, 10),
        (15, 10),
        (9, 14),
        (13, 14),
        (17, 14),
    ] {
        on.set(x, y, WINE);
        on.set(x, y + 1, FOLD);
    }
    // The seat.
    on.fill(5, 17, 22, 21, FOLD);
    on.fill(5, 19, 22, 21, VELVET);
    on.fill(5, 21, 22, 25, WINE);
    // Its arms are rolled.
    for x in [3, w - 4] {
        on.fill(x - 3, 15, x + 4, 25, WINE);
        on.disc(x, 15, 3, VELVET);
        on.disc(x, 15, 1, FOLD);
        on.fill(x - 2, 18, x - 1, 25, VELVET);
    }
    on.row(0, w, 25, BRASS);
    for x in [2, w - 5] {
        on.fill(x, 26, x + 3, 28, WOOD);
        on.fill(x + 1, 28, x + 2, h, WOOD);
    }
    on
}

const TABLE: (i32, i32) = (15, 27);

/// A small round table with a lamp that has a green shade.
fn table() -> Canvas {
    let (w, h) = TABLE;
    let mut on = Canvas::new(w, h);
    on.set(7, 0, BRASS);
    on.row(4, 11, 1, GREEN);
    on.row(3, 12, 2, GREEN);
    on.row(2, 13, 3, GREEN);
    on.row(2, 13, 4, WARM);
    on.row(5, 10, 3, WARM);
    on.row(4, 11, 4, BRIGHT);
    on.row(4, 7, 2, PAPER);
    on.row(1, 14, 5, BRASS);
    on.row(3, 12, 6, GLOW);
    on.fill(7, 7, 8, 13, BRASS);
    on.row(5, 10, 13, BRASS);
    on.row(4, 11, 14, BRASS);
    on.row(0, w, 15, EDGE);
    on.row(2, w - 2, 15, LIT);
    on.row(1, w - 1, 16, WOOD);
    on.fill(6, 17, 9, h - 3, WOOD);
    on.fill(6, 17, 7, h - 3, EDGE);
    on.row(4, 11, h - 3, WOOD);
    on.row(3, 5, h - 2, WOOD);
    on.row(10, 12, h - 2, WOOD);
    on.row(2, 4, h - 1, WOOD);
    on.row(11, 13, h - 1, WOOD);
    on
}

/// How far the lamp's light reaches, and in how many steps.
const REACH: i32 = 17;
const STEPS: f32 = 7.;

/// The light around the lamp in a dark room. The lamp is in the middle.
fn halo() -> Canvas {
    let mut on = Canvas::new(REACH * 2 + 1, REACH * 2 + 1);
    for y in 0..on.high() {
        for x in 0..on.wide() {
            let (aside, down) = ((x - REACH) as f32, (y - REACH) as f32);
            // More of it falls down than goes up.
            let down = if down > 0. { down * 0.85 } else { down * 1.2 };
            let far = (aside * aside + down * down).sqrt() / REACH as f32;
            let part = (1. - far).max(0.).powf(1.2);
            on.set(x, y, (part * STEPS).round() as u8);
        }
    }
    on
}

fn warmth(step: u8) -> (u32, f32) {
    (0xffb45e, 0.62 * f32::from(step) / STEPS)
}

/// How much of the carpet is seen.
const LOW: i32 = 6;
const STACK: i32 = 27;

pub struct Layout {
    pub stack: Option<(f32, i32)>,
    pub chair: Option<(f32, f32)>,
    pub table: Option<(f32, f32)>,
}

pub fn layout(sheet: &Sheet) -> Layout {
    let (w, h, dot) = (sheet.width, sheet.height, sheet.dot);
    let left = sheet.on_grid(w - (STACK + 2) as f32 * dot);
    let high = ((h / dot) as i32 * 72 / 100).clamp(42, 128);
    let stack = sheet.stands((STACK, high), left, LOW - 1);
    let chair = sheet.stands(CHAIR, dot * 3., LOW - 3);
    let table = sheet.stands(TABLE, (CHAIR.0 + 6) as f32 * dot, LOW - 3);
    Layout {
        stack: stack.map(|_| (left, high)),
        chair: chair.filter(|_| w > 460.),
        table: table.filter(|_| w > 640.),
    }
}

pub fn shapes(sheet: &Sheet, page: u32, dark: bool) -> Drawn {
    let mut back = Vec::new();
    let mut out = Vec::new();
    let (w, h, dot) = (sheet.width, sheet.height, sheet.dot);
    let places = layout(sheet);
    let color = paint(page, dark, 1.);
    let colors = wall(page, dark);
    let count = (w / dot).ceil() as i32;
    let room = ((h - sheet.group.bottom) / dot) as i32;

    // Arches in the wall, all as high as there is room.
    let high = 29.min(room - 1).max(1);
    let mut rows = Canvas::new(count, high);
    rows.fill(0, 0, count, high, 1);
    for x in (0..count).step_by(24) {
        rows.disc(x + 12, 12, 8, 2);
        rows.fill(x + 4, 12, x + 21, high, 2);
        rows.disc(x + 12, 12, 6, 1);
        rows.fill(x + 6, 12, x + 19, high, 1);
    }
    rows.row(0, count, 0, 2);
    let stone = |cell: u8| (colors[usize::from(cell) - 1], 1.);
    rows.put(0., h - high as f32 * dot, dot, &stone, &mut back);

    let floor = Place::new(0., h - LOW as f32 * dot, w, LOW as f32 * dot);
    if sheet.is_free(floor) {
        let mut carpet = Canvas::new(count, LOW);
        carpet.fill(0, 0, count, LOW, WINE);
        carpet.row(0, count, 0, WOOD);
        carpet.row(0, count, 1, BRASS);
        for x in (2..count).step_by(8) {
            for (down, wide) in [(3, 0), (4, 1), (5, 0)] {
                carpet.row(x - wide, x + wide + 1, down, FOLD);
            }
            carpet.set(x + 4, 4, BRASS);
        }
        carpet.put(0., floor.top, dot, &color, &mut out);
    }
    if let Some((x, high)) = places.stack {
        let top = h - (high + LOW - 1) as f32 * dot;
        stack(STACK, high, 13).put(x, top, dot, &color, &mut out);
    }
    if let Some((x, y)) = places.table {
        if dark {
            let mut light = halo();
            let start = (x - (REACH - 7) as f32 * dot, y - (REACH - 6) as f32 * dot);
            for down in 0..light.high() {
                for right in 0..light.wide() {
                    let (left, top) = (right as f32 * dot, down as f32 * dot);
                    let place = Place::new(start.0 + left, start.1 + top, dot, dot);
                    let inside = place.left >= 0. && place.bottom <= h - LOW as f32 * dot;
                    if !inside || !sheet.is_free(place) {
                        light.set(right, down, 0);
                    }
                }
            }
            light.put(start.0, start.1, dot, &warmth, &mut out);
        }
        // What the lamp lights.
        let mut light = Canvas::new(21, 9);
        for y in 0..9 {
            light.row(5 - y / 2, 16 + y / 2, y, 1);
        }
        let glow = |_: u8| (color(GLOW).0, 0.4);
        let place = Place::new(x - dot * 3., y + dot * 6., 21. * dot, 9. * dot);
        if !dark && sheet.is_free(place) {
            light.put(place.left, place.top, dot, &glow, &mut out);
        }
        table().put(x, y, dot, &color, &mut out);
    }
    if let Some((x, y)) = places.chair {
        chair().put(x, y, dot, &color, &mut out);
    }
    Drawn { back, front: out }
}

/// For the bottom of the sidebar: an arch of books and the lamp on its table.
pub fn side(wide: i32, high: i32, chrome: u32, dark: bool, dot: f32) -> Vec<Shape> {
    let mut out = Vec::new();
    let colors = wall(chrome, dark);
    let mut rows = Canvas::new(wide, 19);
    for x in (-4..wide).step_by(18) {
        rows.disc(x + 9, 7, 7, 1);
        rows.fill(x + 2, 7, x + 17, 19, 1);
        rows.disc(x + 9, 7, 5, 2);
        rows.fill(x + 4, 7, x + 15, 19, 2);
    }
    let stone = |cell: u8| (colors[usize::from(cell) - 1], 1.);
    rows.put(0., (high - 19) as f32 * dot, dot, &stone, &mut out);
    let color = paint(chrome, dark, 0.85);
    let top = high - TABLE.1;
    if dark {
        let (x, y) = (wide - 45 + 7 - REACH, top + 6 - REACH);
        let mut light = Canvas::new(wide, high);
        light.lay(&halo(), x, y);
        light.put(0., 0., dot, &warmth, &mut out);
    }
    let left = (wide - 27) as f32 * dot;
    stack(25, high - 1, 10).put(left, dot, dot, &color, &mut out);
    let left = (wide - 45) as f32 * dot;
    table().put(left, top as f32 * dot, dot, &color, &mut out);
    out
}
