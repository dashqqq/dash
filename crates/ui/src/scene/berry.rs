//! "Berry Post": a small post office with a strawberry for a roof, a letterbox, clouds and
//! stamps. Every pixel is as large as one of the companion's.

use super::{
    chance,
    pieces::{Canvas, Drawn, Place, Shape, Sheet, blend},
};
use crate::companion::{MIDDLE, Run};

const PAPER: u8 = 1;
const LINE: u8 = 2;
const BERRY: u8 = 3;
const CHERRY: u8 = 4;
const LEAF: u8 = 5;
const STEM: u8 = 6;
const GLOW: u8 = 7;
const SHINE: u8 = 8;
const FIELD: u8 = 9;
/// For a hole in the edge of a stamp.
const NOTHING: u8 = 0;

/// Clouds, from the farthest. All of them may lie behind words.
fn clouds(page: u32, dark: bool) -> [u32; 3] {
    if dark {
        [0.12, 0.22, 0.33].map(|part| blend(page, 0xb0688c, part))
    } else {
        [0.24, 0.42, 0.62].map(|part| blend(page, 0xf2a7bf, part))
    }
}

/// `part` is how much the picture stands out from what is behind it.
fn paint(page: u32, dark: bool, part: f32) -> impl Fn(u8) -> (u32, f32) {
    let field = clouds(page, dark)[1];
    move |cell| {
        let color = match (cell, dark) {
            (PAPER, true) => 0xead8d6,
            (LINE, true) => 0x8a6076,
            (BERRY, true) => 0xb8496a,
            (CHERRY, true) => 0x842b4b,
            (LEAF, true) => 0x5f9484,
            (STEM, true) => 0x47766a,
            (GLOW, true) => 0xf6cf92,
            (SHINE, true) => 0xd0708c,
            (PAPER, false) => 0xfffdfb,
            (LINE, false) => 0xcf93a8,
            (BERRY, false) => 0xf0708f,
            (CHERRY, false) => 0xc93a62,
            (LEAF, false) => 0x7cc4ac,
            (STEM, false) => 0x56a28a,
            (GLOW, false) => 0xffe3a8,
            (SHINE, false) => 0xfa9db2,
            _ => field,
        };
        (blend(page, color, part), 1.)
    }
}

const OFFICE: (i32, i32) = (29, 32);

fn office() -> Canvas {
    let (w, h) = OFFICE;
    let mut on = Canvas::new(w, h);
    let middle = w / 2;
    // The walls stand under the awning.
    on.fill(2, 16, w - 2, h - 1, LINE);
    on.fill(3, 16, w - 3, h - 1, PAPER);
    on.fill(1, h - 1, w - 1, h, LINE);
    // The roof is the upper half of a berry, with light on its left.
    const ROOF: i32 = 12;
    for y in 0..ROOF {
        let up = (ROOF - y) as f32 / (ROOF as f32 + 0.6);
        let half = (13.4 * (1. - up * up).sqrt()).round() as i32;
        on.row(middle - half, middle + half + 1, y + 4, BERRY);
        on.set(middle - half, y + 4, CHERRY);
        on.row(middle + half - 1, middle + half + 1, y + 4, CHERRY);
        if (3..8).contains(&y) {
            on.row(middle - half + 2, middle - half + 4, y + 4, SHINE);
        }
    }
    for (x, y) in [
        (7, 13),
        (12, 13),
        (17, 13),
        (22, 13),
        (9, 10),
        (19, 10),
        (6, 10),
        (22, 10),
    ] {
        on.fill(x, y, x + 1, y + 2, GLOW);
    }
    let crown = Canvas::read(&[
        "......6......",
        "......6......",
        ".....666.....",
        "...5555555...",
        ".55555555555.",
        "555.55555.555",
        "55...555...55",
        "5....555....5",
        "......5......",
    ]);
    on.lay(&crown, middle - 6, 0);
    // The awning, with a round edge.
    for part in 0..7 {
        let color = if part % 2 == 0 { CHERRY } else { PAPER };
        let x = part * 4;
        let right = if part == 6 { w } else { x + 4 };
        on.fill(x, 16, right, 19, color);
        on.row(x + 1, right - 1, 19, color);
        on.set(x, 19, NOTHING);
    }
    on.row(3, w - 3, 20, LINE);
    // The door.
    on.row(6, 11, 22, CHERRY);
    on.fill(5, 23, 12, h - 1, CHERRY);
    on.fill(7, 24, 10, 27, GLOW);
    on.set(10, 29, GLOW);
    // The counter, with a letter in its window.
    on.fill(14, 20, 25, 29, STEM);
    on.fill(15, 21, 24, 28, GLOW);
    on.lay(&letter(), 15, 21);
    on.row(13, 26, 29, CHERRY);
    for x in (14..25).step_by(2) {
        on.set(x, 30, LEAF);
        on.set(x + 1, 30, if x % 4 == 0 { BERRY } else { LEAF });
    }
    on
}

/// An envelope from its back, with the lines of its flap. It needs an edge of its own.
fn letter() -> Canvas {
    Canvas::read(&[
        "444444444",
        "441111144",
        "414111414",
        "411414114",
        "411141114",
        "411111114",
        "444444444",
    ])
}

const BOX: (i32, i32) = (15, 26);

fn letterbox() -> Canvas {
    let mut on = Canvas::new(BOX.0, BOX.1);
    let body = Canvas::read(&[
        "...33333...",
        ".333333333.",
        ".388333334.",
        "38833333334",
        "38333333334",
        "33444444434",
        "33333333334",
        "33333333334",
        "33333333334",
        "33333333334",
        "33333333334",
        "33333333334",
        "33333333334",
        "44444444444",
        ".444444444.",
    ]);
    on.lay(&body, 0, 1);
    on.lay(&letter(), 1, 7);
    on.fill(4, 16, 7, BOX.1, LINE);
    on.fill(4, 16, 5, BOX.1, PAPER);
    // The flag is up: there is a letter in it.
    on.fill(12, 2, 13, 10, LINE);
    on.fill(11, 8, 12, 9, LINE);
    on.fill(12, 1, 15, 4, LEAF);
    on.row(12, 15, 3, STEM);
    on
}

fn strawberry() -> Canvas {
    Canvas::read(&[
        ".....6.....",
        "...55555...",
        ".555555555.",
        "33535553533",
        "38333533334",
        "38333333334",
        "33371337334",
        ".333333334.",
        ".337333734.",
        "..3333334..",
        "...37334...",
        "....334....",
    ])
}

/// Of the companion's picture: from its middle to each side, and from its top down.
const FACE: (i32, i32) = (10, 20);
const STAMP: (i32, i32) = (FACE.0 * 2 + 6, FACE.1 + 7);

/// Paper with a toothed edge around a picture.
fn stamp() -> Canvas {
    let (w, h) = STAMP;
    let mut on = Canvas::new(w, h);
    on.fill(0, 0, w, h, PAPER);
    for x in (1..w - 1).step_by(3) {
        on.set(x, 0, NOTHING);
        on.set(x, h - 1, NOTHING);
    }
    for y in (1..h - 1).step_by(3) {
        on.set(0, y, NOTHING);
        on.set(w - 1, y, NOTHING);
    }
    on.fill(3, 3, w - 3, h - 3, FIELD);
    on
}

/// The waves of a postmark, over a corner of the stamp.
fn postmark() -> Canvas {
    let mut on = Canvas::new(12, 8);
    for y in [0, 3, 6] {
        for x in 0..12 {
            on.set(x, y + i32::from(x / 2 % 2 == 1), LINE);
        }
    }
    on
}

/// The head of the companion, down to its chest.
fn face(runs: &[Run], left: f32, top: f32, dot: f32, out: &mut Vec<Shape>) {
    let Some(first) = runs.iter().map(|run| run.y).min() else {
        return;
    };
    let from_middle = |x: f32| (x - MIDDLE).clamp(-FACE.0 as f32, FACE.0 as f32);
    for run in runs {
        let down = i32::from(run.y - first);
        let from = from_middle(f32::from(run.x));
        let to = from_middle(f32::from(run.x) + f32::from(run.length));
        if down < FACE.1 && to > from {
            let place = Place::new(
                left + (from + FACE.0 as f32) * dot,
                top + down as f32 * dot,
                (to - from) * dot,
                dot,
            );
            out.push(Shape::block(place, u32::from(run.color) >> 8, 1.));
        }
    }
}

/// One row of round clouds that goes down to the ground.
fn cloud_row(on: &mut Canvas, high: i32, r: i32, seed: u32, color: u8) {
    let (w, ground) = (on.wide(), on.high());
    let (mut x, mut number) = (-r / 3, seed);
    while x < w + r {
        number += 1;
        let size = (r as f32 * (0.6 + chance(number) * 0.4)).round() as i32;
        // The small ones are lower as well.
        let y = ground - high + r * 2 - size;
        on.disc(x, y, size, color);
        on.fill(x - size, y, x + size + 1, ground, color);
        x += size * 17 / 10;
    }
}

pub struct Layout {
    /// Left and top.
    pub office: Option<(f32, f32)>,
    pub letterbox: Option<(f32, f32)>,
    /// One has a berry on it, the other one the face of the companion.
    pub stamps: [Option<(f32, f32)>; 2],
}

/// How high the path is.
const PATH: i32 = 3;

pub fn layout(sheet: &Sheet) -> Layout {
    let (w, h, dot) = (sheet.width, sheet.height, sheet.dot);
    let stands = |size: (i32, i32), left: f32| {
        let left = sheet.on_grid(left);
        let (wide, high) = (size.0 as f32 * dot, size.1 as f32 * dot);
        let place = Place::new(left, h - PATH as f32 * dot - high, wide, high);
        (place.top > dot && sheet.is_free(place)).then_some((place.left, place.top))
    };
    let beside = (w * 0.03).min(40.);
    let office = stands(OFFICE, w - OFFICE.0 as f32 * dot - beside.max(dot));
    let letterbox = stands(BOX, (w * 0.05).min(70.)).filter(|_| w > 460.);
    let (wide, high) = (STAMP.0 as f32 * dot, STAMP.1 as f32 * dot);
    let hangs = |left: f32, top: f32, below: f32| {
        let (left, top) = (sheet.on_grid(left), sheet.on_grid(top));
        // With its postmark, which goes on beside it.
        let place = Place::new(left - dot, top - dot, wide + dot * 7., high + dot * 2.);
        let fits = place.left > 14.
            && place.right < w - 14.
            && place.bottom + dot * 4. < below
            && sheet.is_free(place);
        fits.then_some((left, top))
    };
    let right = w - sheet.group.right - wide;
    let above = |it: Option<(f32, f32)>| it.map_or(h * 0.8, |it| it.1);
    Layout {
        stamps: [
            hangs((sheet.group.left - wide) * 0.45, h * 0.13, above(letterbox)),
            hangs(sheet.group.right + right * 0.6, h * 0.2, above(office)),
        ],
        office,
        letterbox,
    }
}

/// `who` is the companion as it sits there, for its stamp.
pub fn shapes(sheet: &Sheet, page: u32, dark: bool, who: Option<&[Run]>) -> Drawn {
    let mut back = Vec::new();
    let mut out = Vec::new();
    let (w, h, dot) = (sheet.width, sheet.height, sheet.dot);
    let places = layout(sheet);
    let color = paint(page, dark, 1.);
    let colors = clouds(page, dark);

    // Three rows of clouds. None is as high as the names of the sites.
    let count = (w / dot).ceil() as i32;
    let room = ((h - sheet.group.bottom.min(h * 0.92)) / dot) as i32;
    let high = (room * 6 / 10).min((h * 0.17 / dot) as i32).max(4);
    let mut rows = Canvas::new(count, high);
    for (row, part) in [(0, 10), (1, 7), (2, 4)] {
        let high = (high * part / 10).max(3);
        let r = (high * 6 / 10).clamp(2, 11);
        cloud_row(&mut rows, high, r, 40 + row * 100, row as u8 + 1);
    }
    let cloud = |cell: u8| (colors[usize::from(cell) - 1], 1.);
    rows.put(0., h - high as f32 * dot, dot, &cloud, &mut back);

    for (number, at) in places.stamps.iter().enumerate() {
        let Some((left, top)) = *at else {
            continue;
        };
        let field = [colors[1], color(LEAF).0][number];
        let paint = |cell: u8| match cell {
            FIELD => (field, 1.),
            _ => color(cell),
        };
        stamp().put(left, top, dot, &paint, &mut out);
        match who {
            Some(who) if number == 1 => {
                let inside = (left + dot * 3., top + dot * 4.);
                face(who, inside.0, inside.1, dot, &mut out);
            }
            _ => strawberry().put(left + dot * 7., top + dot * 8., dot, &color, &mut out),
        }
        let mark = (left + dot * 19., top + dot * 3.);
        postmark().put(mark.0, mark.1, dot, &color, &mut out);
    }
    // A path in front.
    let path = Place::new(0., h - PATH as f32 * dot, w, PATH as f32 * dot);
    if sheet.is_free(path) {
        out.push(Shape::block(path, colors[2], 1.));
    }
    if let Some((x, y)) = places.office {
        office().put(x, y, dot, &color, &mut out);
    }
    if let Some((x, y)) = places.letterbox {
        letterbox().put(x, y, dot, &color, &mut out);
    }
    Drawn { back, front: out }
}

/// For the bottom of the sidebar: the letterbox between clouds.
pub fn side(wide: i32, high: i32, chrome: u32, dark: bool, dot: f32) -> Vec<Shape> {
    let mut out = Vec::new();
    let colors = clouds(chrome, dark);
    let mut rows = Canvas::new(wide, high);
    // Two banks that end before the sidebar does.
    for (color, sizes) in [
        (1, &[5, 7, 9, 7, 10, 8, 9, 6, 5][..]),
        (2, &[3, 5, 4, 6, 4, 7, 5, 6, 4, 5, 6, 4, 5, 3]),
    ] {
        let long: i32 = sizes.iter().map(|size| size * 3 / 2).sum();
        let part = (wide - 8) as f32 / long as f32;
        let mut x = 4.;
        for &size in sizes {
            let half = size as f32 * 0.75 * part;
            x += half;
            let y = high - size;
            rows.disc(x as i32, y, size, color);
            rows.fill(x as i32 - size, y, x as i32 + size + 1, high, color);
            x += half;
        }
    }
    let cloud = |cell: u8| (colors[usize::from(cell) - 1], 1.);
    rows.put(0., 0., dot, &cloud, &mut out);
    let (x, y) = (wide - BOX.0 - 7, high - BOX.1);
    let color = paint(chrome, dark, 0.86);
    letterbox().put(x as f32 * dot, y as f32 * dot, dot, &color, &mut out);
    out
}
