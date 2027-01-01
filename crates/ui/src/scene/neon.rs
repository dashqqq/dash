//! "Neon Circuit": a train on its high track between towers, and its light on the wet street.

use super::{
    chance,
    pieces::{Canvas, Drawn, Place, Shape, Sheet, blend},
};

const WALL: u8 = 1;
const EDGE: u8 = 2;
const CYAN: u8 = 3;
const PINK: u8 = 4;
const DIM: u8 = 5;
const BEAM: u8 = 6;
const TRAIN: u8 = 7;
const PANE: u8 = 8;
const VIOLET: u8 = 9;

/// Two rows of towers, and a window with light in it. All may lie behind words.
fn city(page: u32, dark: bool) -> [u32; 3] {
    if dark {
        [
            blend(page, 0x3f7fb8, 0.12),
            blend(page, 0x3f7fb8, 0.22),
            blend(page, 0x5ce9e1, 0.26),
        ]
    } else {
        [
            blend(page, 0x5a9fb4, 0.14),
            blend(page, 0x5a9fb4, 0.25),
            blend(page, 0xffffff, 0.7),
        ]
    }
}

/// `part` is how much the picture stands out from what is behind it.
fn paint(page: u32, dark: bool, part: f32) -> impl Fn(u8) -> (u32, f32) {
    move |cell| {
        let color = match (cell, dark) {
            (WALL, true) => 0x142238,
            (EDGE, true) => 0x2f4d70,
            (CYAN, true) => 0x5ce9e1,
            (PINK, true) => 0xf25ca8,
            (DIM, true) => 0x0c1626,
            (BEAM, true) => 0x3a5878,
            (TRAIN, true) => 0x8fa9c4,
            (PANE, true) => 0xc9fbf6,
            (VIOLET, true) => 0x8f7bf0,
            (WALL, false) => 0x9cc4cf,
            (EDGE, false) => 0x5f95a5,
            (CYAN, false) => 0x17a7ad,
            (PINK, false) => 0xdb4a92,
            (DIM, false) => 0x7fafbc,
            (BEAM, false) => 0x6a98a6,
            (TRAIN, false) => 0xffffff,
            (PANE, false) => 0x2f8f9c,
            (VIOLET, false) => 0x7b68d8,
            _ => page,
        };
        (blend(page, color, part), 1.)
    }
}

const TOWER: i32 = 24;

/// A house with a long sign on its corner. The sign says nothing: it is only light.
fn tower(high: i32) -> Canvas {
    let (w, h) = (TOWER, high);
    let mut on = Canvas::new(w, h);
    // On the roof: a tank on legs and an aerial.
    on.fill(4, 6, 11, 11, WALL);
    on.row(4, 11, 6, EDGE);
    on.fill(5, 11, 6, 14, EDGE);
    on.fill(9, 11, 10, 14, EDGE);
    on.fill(17, 1, 18, 14, EDGE);
    on.row(15, 20, 4, EDGE);
    on.row(16, 19, 7, EDGE);
    on.set(17, 0, PINK);
    on.fill(1, 14, w - 1, h, WALL);
    on.row(0, w, 14, EDGE);
    on.row(0, w, 15, DIM);
    on.fill(1, 16, 2, h, EDGE);
    for y in (19..h - 3).step_by(4) {
        for column in 0..3 {
            let color = match (chance((y * 7 + column * 3) as u32) * 10.) as i32 {
                0..=2 => CYAN,
                3 => PINK,
                _ => DIM,
            };
            on.row(4 + column * 4, 7 + column * 4, y, color);
        }
    }
    // The sign hangs on the right, in a frame of its own.
    let long = (h * 5 / 10).min(44);
    on.fill(17, 20, 23, 20 + long, DIM);
    for y in [20, 20 + long] {
        on.row(17, 23, y, PINK);
    }
    for x in [17, 22] {
        on.fill(x, 20, x + 1, 21 + long, PINK);
    }
    for (number, y) in (23..18 + long).step_by(5).enumerate() {
        match number % 3 {
            0 => on.fill(19, y, 21, y + 3, CYAN),
            1 => {
                on.row(19, 21, y, CYAN);
                on.row(19, 21, y + 2, CYAN);
            }
            _ => on.fill(20, y, 21, y + 3, CYAN),
        }
    }
    on
}

const LOW: (i32, i32) = (25, 30);

/// A lower house with fans and a round sign on its roof.
fn low_house() -> Canvas {
    let (w, h) = LOW;
    let mut on = Canvas::new(w, h);
    on.disc(7, 6, 5, PINK);
    on.disc(7, 6, 3, 0);
    on.fill(7, 12, 8, 14, EDGE);
    on.fill(14, 9, 23, 14, WALL);
    on.row(14, 23, 9, EDGE);
    for x in [16, 18, 20] {
        on.fill(x, 11, x + 1, 13, EDGE);
    }
    on.fill(0, 14, w, h, WALL);
    on.row(0, w, 14, EDGE);
    on.row(0, w, 15, DIM);
    on.fill(w - 1, 15, w, h, EDGE);
    for y in (18..h - 3).step_by(4) {
        for column in 0..5 {
            let is_lit = chance((y * 5 + column * 13) as u32) > 0.66;
            on.row(
                3 + column * 4,
                6 + column * 4,
                y,
                if is_lit { VIOLET } else { DIM },
            );
        }
    }
    on
}

const TRAIN_SIZE: (i32, i32) = (46, 9);

fn train() -> Canvas {
    let (w, h) = TRAIN_SIZE;
    let mut on = Canvas::new(w, h);
    on.fill(3, 0, w, h - 1, TRAIN);
    on.row(1, w, 2, TRAIN);
    on.fill(0, 3, w, h - 1, TRAIN);
    on.row(0, w, h - 2, CYAN);
    on.fill(4, 2, w - 2, 5, PANE);
    on.fill(1, 3, 4, 5, PANE);
    for x in [15, 30] {
        on.fill(x, 0, x + 1, h - 1, DIM);
        on.fill(x - 1, 2, x + 2, 5, DIM);
    }
    for x in [8, 22, 37] {
        on.fill(x, 2, x + 1, 5, TRAIN);
    }
    for x in [5, 19, 34] {
        on.row(x, x + 6, h - 1, DIM);
    }
    on.set(0, 5, PINK);
    on
}

/// The track, `high` above the ground, with a leg here and there.
fn track(wide: i32, high: i32, step: i32) -> Canvas {
    let mut on = Canvas::new(wide, high);
    on.row(0, wide, 0, BEAM);
    on.row(0, wide, 1, EDGE);
    on.row(0, wide, 2, DIM);
    for x in (step / 2..wide).step_by(step as usize) {
        on.row(x - 2, x + 5, 3, EDGE);
        on.row(x - 1, x + 4, 4, EDGE);
        on.fill(x, 5, x + 3, high, EDGE);
        on.fill(x + 2, 5, x + 3, high, BEAM);
    }
    on
}

/// Towers down to the lower end, as wide as the picture.
fn skyline(on: &mut Canvas, high: i32, color: u8, seed: u32) {
    let (w, ground) = (on.wide(), on.high());
    let (mut x, mut number) = (-2, seed);
    while x < w {
        number += 1;
        let wide = 5 + (chance(number * 2) * 8.) as i32;
        let tall = high * 2 / 5 + (chance(number * 2 + 1) * (high * 3 / 5) as f32) as i32;
        let top = ground - tall;
        on.fill(x, top, x + wide, ground, color);
        // Every other one has a slanting roof.
        if number.is_multiple_of(2) {
            for step in 0..wide / 2 {
                on.fill(x + step, top, x + step + 1, top + wide / 2 - step, 0);
            }
        }
        let light = x + 2 + (chance(number * 5) * (wide - 4) as f32) as i32;
        for y in (top + wide / 2 + 2..ground - 2).step_by(4) {
            if chance(number * 31 + y as u32) > 0.55 {
                on.fill(light, y, light + 1, y + 2, 3);
            }
        }
        x += wide + 1;
    }
}

/// Short lines of light on the wet street. Longer below what is bright.
fn wet(on: &mut Canvas, bright: std::ops::Range<i32>, seed: u32) {
    for y in 0..on.high() {
        let mut x = (chance(seed + y as u32) * 9.) as i32;
        let mut number = seed + 50 * y as u32;
        while x < on.wide() {
            number += 1;
            let long = 2 + (chance(number) * 7.) as i32;
            let color = if bright.contains(&x) {
                CYAN
            } else if chance(number * 3) > 0.9 {
                PINK
            } else {
                EDGE
            };
            on.row(x, x + long, y, color);
            x += long + 5 + (chance(number * 7) * 18.) as i32;
        }
    }
}

pub struct Layout {
    /// Its left end and its height.
    pub tower: Option<(f32, i32)>,
    pub low: Option<(f32, f32)>,
    /// How high the track is above the street, and the left end of the train.
    pub track: Option<(i32, f32)>,
}

/// How much of the street is seen.
const STREET: i32 = 6;

pub fn layout(sheet: &Sheet) -> Layout {
    let (w, h, dot) = (sheet.width, sheet.height, sheet.dot);
    let room = ((h - sheet.group.bottom) / dot).floor() as i32 - STREET - 1;
    let track = (room >= 18 && w > 460.).then(|| {
        let high = (room - TRAIN_SIZE.1).min(14);
        (high, sheet.on_grid(w * 0.5))
    });
    let cells = (h / dot).floor() as i32;
    let high = (cells * 7 / 10).clamp(40, 104);
    let left = sheet.on_grid(w - (TOWER + 2) as f32 * dot);
    let ground = h - STREET as f32 * dot;
    let place = Place::new(
        left,
        ground - high as f32 * dot,
        TOWER as f32 * dot,
        high as f32 * dot,
    );
    let tower = (place.top > dot && sheet.is_free(place)).then_some((left, high));
    let low = Place::new(
        dot * 2.,
        ground - LOW.1 as f32 * dot,
        LOW.0 as f32 * dot,
        LOW.1 as f32 * dot,
    );
    let fits = low.right < w * 0.4 && low.top > dot && sheet.is_free(low);
    Layout {
        tower,
        low: fits.then_some((low.left, low.top)),
        track,
    }
}

pub fn shapes(sheet: &Sheet, page: u32, dark: bool) -> Drawn {
    let mut back = Vec::new();
    let mut out = Vec::new();
    let (w, h, dot) = (sheet.width, sheet.height, sheet.dot);
    let places = layout(sheet);
    let color = paint(page, dark, 1.);
    let colors = city(page, dark);
    let count = (w / dot).ceil() as i32;
    let room = ((h - sheet.group.bottom) / dot) as i32;
    let ground = h - STREET as f32 * dot;

    let high = 34.min(room - 1).max(1);
    let mut rows = Canvas::new(count, high);
    skyline(&mut rows, high, 1, 610);
    skyline(&mut rows, high * 6 / 10, 2, 830);
    let house = |cell: u8| (colors[usize::from(cell) - 1], 1.);
    rows.put(0., h - high as f32 * dot, dot, &house, &mut back);

    if let Some((x, high)) = places.tower {
        tower(high).put(x, ground - high as f32 * dot, dot, &color, &mut out);
    }
    if let Some((x, y)) = places.low {
        low_house().put(x, y, dot, &color, &mut out);
    }
    let street = Place::new(0., ground, w, h - ground);
    if sheet.is_free(street) {
        out.push(Shape::block(street, color(DIM).0, 1.));
        let from = places.track.map_or(count, |it| (it.1 / dot) as i32);
        let mut light = Canvas::new(count, STREET - 1);
        wet(&mut light, from..from + TRAIN_SIZE.0, 90);
        let shine = |cell: u8| (color(cell).0, 0.4);
        light.put(0., ground + dot, dot, &shine, &mut out);
    }
    if let Some((high, x)) = places.track {
        let top = ground - high as f32 * dot;
        track(count, high, 34).put(0., top, dot, &color, &mut out);
        let y = top - TRAIN_SIZE.1 as f32 * dot;
        train().put(x, y, dot, &color, &mut out);
    }
    Drawn { back, front: out }
}

/// For the bottom of the sidebar: the train between the towers.
pub fn side(wide: i32, high: i32, chrome: u32, dark: bool, dot: f32) -> Vec<Shape> {
    let mut out = Vec::new();
    let colors = city(chrome, dark);
    let mut rows = Canvas::new(wide, 32);
    skyline(&mut rows, 32, 1, 640);
    skyline(&mut rows, 18, 2, 870);
    let house = |cell: u8| (colors[usize::from(cell) - 1], 1.);
    rows.put(0., (high - 32) as f32 * dot, dot, &house, &mut out);
    let color = paint(chrome, dark, 0.78);
    let at = |y: i32| y as f32 * dot;
    track(wide, 15, 30).put(0., at(high - 15), dot, &color, &mut out);
    let left = (wide - TRAIN_SIZE.0 - 3) as f32 * dot;
    train().put(left, at(high - 15 - TRAIN_SIZE.1), dot, &color, &mut out);
    out
}
