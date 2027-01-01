//! "After Hours": a desk late in the evening, with a lamp, books and quiet speakers. Rain falls
//! on the city behind it.

use super::{
    chance,
    pieces::{Canvas, Drawn, Place, Shape, Sheet, blend},
};

const DARK: u8 = 1;
const BODY: u8 = 2;
const EDGE: u8 = 3;
const LIGHT: u8 = 4;
const WARM: u8 = 5;
const WOOD: u8 = 6;
const TOP: u8 = 7;
const CONE: u8 = 8;
const LEAF: u8 = 9;
const PAPER: u8 = 10;
const ROSE: u8 = 11;

/// Two rows of houses, and a window with light in it. All may lie behind words.
fn city(page: u32, dark: bool) -> [u32; 3] {
    if dark {
        [
            blend(page, 0x7f8ad8, 0.09),
            blend(page, 0x7f8ad8, 0.16),
            blend(page, 0xffcf8a, 0.22),
        ]
    } else {
        [
            blend(page, 0x8088c4, 0.13),
            blend(page, 0x8088c4, 0.23),
            blend(page, 0xffd68f, 0.6),
        ]
    }
}

/// `part` is how much the picture stands out from what is behind it.
fn paint(page: u32, dark: bool, part: f32) -> impl Fn(u8) -> (u32, f32) {
    move |cell| {
        let color = match (cell, dark) {
            (DARK, true) => 0x0f1122,
            (BODY, true) => 0x3b3f6b,
            (EDGE, true) => 0x6a70ab,
            (LIGHT, true) => 0xffe2a6,
            (WARM, true) => 0xe9a35b,
            (WOOD, true) => 0x4a3547,
            (TOP, true) => 0x7a5662,
            (CONE, true) => 0x23264a,
            (LEAF, true) => 0x5d9a86,
            (PAPER, true) => 0xd8d3e6,
            (ROSE, true) => 0xb3627f,
            (DARK, false) => 0x5a5f8f,
            (BODY, false) => 0x9aa0d0,
            (EDGE, false) => 0x7077b3,
            (LIGHT, false) => 0xffd98c,
            (WARM, false) => 0xe59a4e,
            (WOOD, false) => 0xb58a86,
            (TOP, false) => 0xd3aca2,
            (CONE, false) => 0x676da3,
            (LEAF, false) => 0x6fb39c,
            (PAPER, false) => 0xe3def2,
            (ROSE, false) => 0xd57f9b,
            _ => page,
        };
        (blend(page, color, part), 1.)
    }
}

const LAMP: (i32, i32) = (22, 29);

fn lamp() -> Canvas {
    Canvas::read(&[
        ".....33333............",
        "....3222223...........",
        "...322222223..........",
        "..32222222223333......",
        ".322222222222..33.....",
        ".3222222222222..33....",
        "322222222222222..33...",
        "322222222222222...33..",
        "555555555555555....33.",
        ".4444444444444.....33.",
        "...444444444.......33.",
        "...................33.",
        "..................33..",
        ".................33...",
        "................33....",
        "...............33.....",
        "..............33......",
        ".............33.......",
        ".............33.......",
        ".............33.......",
        ".............33.......",
        ".............33.......",
        ".............33.......",
        ".............33.......",
        ".............33.......",
        "..........33333333....",
        ".........3222222223...",
        "........322222222223..",
        "........111111111111..",
    ])
}

const TALL: i32 = 26;

/// The same lamp, but it stands up beside the sites, with two arms and a joint.
fn tall_lamp(high: i32) -> Canvas {
    let (w, h) = (TALL, high);
    let mut on = Canvas::new(w, h);
    let joint = (22, h * 58 / 100);
    let arm = |on: &mut Canvas, from: (i32, i32), to: (i32, i32)| {
        for y in from.1..to.1 {
            let x = from.0 + (to.0 - from.0) * (y - from.1) / (to.1 - from.1);
            on.row(x, x + 2, y, EDGE);
            on.set(x + 2, y, BODY);
        }
    };
    arm(&mut on, (13, 3), joint);
    arm(&mut on, joint, (13, h - 4));
    on.disc(joint.0 + 1, joint.1, 2, EDGE);
    on.set(joint.0 + 1, joint.1, WARM);
    // The shade.
    on.fill(8, 0, 14, 3, EDGE);
    for y in 3..16 {
        let wide = 4 + (y - 3) * 7 / 12;
        on.row(11 - wide, 11 + wide, y, BODY);
        on.row(11 - wide, 13 - wide, y, EDGE);
        on.row(9 + wide, 11 + wide, y, CONE);
    }
    on.row(0, 22, 16, WARM);
    on.row(2, 20, 17, LIGHT);
    on.row(5, 17, 18, LIGHT);
    // The foot.
    on.row(9, 20, h - 4, EDGE);
    on.fill(6, h - 3, 23, h - 1, BODY);
    on.row(6, 23, h - 3, EDGE);
    on.row(5, 24, h - 1, DARK);
    on
}

/// So many steps from dark to the brightest light.
const STEPS: f32 = 8.;

/// The light of a lamp, from its shade down. It gets wider, and fades to the sides and with the
/// way. `middle` is where the lamp hangs, `from` and `to` how far it reaches to each side.
fn cone(wide: i32, high: i32, middle: f32, from: f32, to: f32) -> Canvas {
    let mut on = Canvas::new(wide, high);
    for y in 0..high {
        let way = y as f32 / high as f32;
        let half = from + (to - from) * way;
        for x in 0..wide {
            let aside = (x as f32 + 0.5 - middle).abs() / half;
            let part = ((1. - aside) / 0.7).clamp(0., 1.) * (1. - way * 0.55);
            on.set(x, y, (part * STEPS).round() as u8);
        }
    }
    on
}

/// How much of the light is seen in each step.
fn glow(page: u32, dark: bool) -> impl Fn(u8) -> (u32, f32) {
    let (color, most) = if dark { (WARM, 0.4) } else { (LIGHT, 0.62) };
    let color = paint(page, dark, 1.)(color).0;
    move |step| (color, most * f32::from(step) / STEPS)
}

/// The cone below a lamp, and where it falls on the desk. Nothing of it is behind the sites.
fn shine(sheet: &Sheet, page: u32, dark: bool, lamp: (f32, f32), from: f32) -> Vec<Shape> {
    let mut out = Vec::new();
    let (dot, desk) = (sheet.dot, sheet.height - DESK as f32 * sheet.dot);
    let high = ((desk - lamp.1) / dot).round() as i32;
    let to = from + high as f32 * 0.42;
    // To the left as far as it reaches, to the right at most to the edge of the page.
    let left = to.ceil() as i32;
    let right = left.min(((sheet.width - lamp.0) / dot).floor() as i32);
    let start = lamp.0 - left as f32 * dot;
    let free = |x: i32, y: f32| {
        let place = Place::new(start + x as f32 * dot, y, dot, dot);
        place.left >= 0. && sheet.is_free(place)
    };
    let mut light = cone(left + right, high, left as f32, from, to);
    for y in 0..high {
        for x in 0..left + right {
            if !free(x, lamp.1 + y as f32 * dot) {
                light.set(x, y, 0);
            }
        }
    }
    let glow = glow(page, dark);
    light.put(start, lamp.1, dot, &glow, &mut out);
    let mut pool = Canvas::new(left + right, 1);
    for x in 0..left + right {
        if free(x, desk) {
            let aside = (x as f32 + 0.5 - left as f32).abs() / to;
            pool.set(x, 0, ((1. - aside).clamp(0., 1.) * STEPS).round() as u8);
        }
    }
    let warm = paint(page, dark, 1.)(WARM).0;
    let color = |step: u8| (warm, 0.75 * f32::from(step) / STEPS);
    pool.put(start, desk, dot, &color, &mut out);
    out
}

const SPEAKER: (i32, i32) = (15, 23);

fn speaker() -> Canvas {
    let (w, h) = SPEAKER;
    let mut on = Canvas::new(w, h);
    on.fill(0, 0, w, h - 1, BODY);
    on.row(0, w, 0, EDGE);
    on.fill(w - 1, 0, w, h - 1, EDGE);
    for (y, r) in [(5, 2), (14, 5)] {
        on.disc(w / 2, y, r, CONE);
        on.disc(w / 2, y, r / 2, DARK);
        on.set(w / 2 - r / 2, y - r / 2, EDGE);
    }
    on.set(w - 3, h - 3, WARM);
    for x in [1, w - 3] {
        on.row(x, x + 2, h - 1, DARK);
    }
    on
}

/// A cup, books that lean on each other, and a plant.
const THINGS: (i32, i32) = (34, 20);

fn things() -> Canvas {
    let mut on = Canvas::new(THINGS.0, THINGS.1);
    let h = THINGS.1;
    for (x, wide, top, color) in [
        (0, 4, 3, ROSE),
        (4, 3, 6, BODY),
        (7, 5, 1, EDGE),
        (12, 3, 5, WARM),
    ] {
        on.fill(x, top, x + wide, h, color);
        on.row(x, x + wide, top + 2, PAPER);
        on.row(x, x + wide, h - 4, PAPER);
        on.fill(x + wide - 1, top, x + wide, h, DARK);
    }
    // The cup has a handle, so it needs no steam to be one.
    on.fill(17, 13, 24, h, WARM);
    on.row(17, 24, 13, WOOD);
    on.fill(17, 14, 18, h, PAPER);
    on.row(24, 26, 14, WARM);
    on.fill(25, 14, 26, 18, WARM);
    on.row(24, 26, 17, WARM);
    let plant = Canvas::read(&[
        "...9...", "9..99.9", "99.9.99", ".9999..", "..999.9", "99.9999", ".99999.", "..999..",
        ".bbbbb.", ".bbbbb.", ".bbbbb.", "..bbb..",
    ]);
    on.lay(&plant, 27, h - 12);
    on
}

/// Houses down to the lower end, as wide as the picture.
fn houses(on: &mut Canvas, high: i32, color: u8, lit: u8, seed: u32) {
    let (w, ground) = (on.wide(), on.high());
    let (mut x, mut number) = (-3, seed);
    while x < w {
        number += 1;
        let wide = 6 + (chance(number * 2) * 9.) as i32;
        let tall = high / 2 + (chance(number * 2 + 1) * (high - high / 2) as f32) as i32;
        let top = ground - tall;
        on.fill(x, top, x + wide, ground, color);
        if chance(number * 5) > 0.6 && tall + 3 <= high {
            on.fill(x + 2, top - 3, x + 3, top, color);
        }
        for (at, y) in (top + 2..ground - 1).step_by(3).enumerate() {
            for column in 0..(wide - 1) / 3 {
                if chance(number * 97 + at as u32 * 11 + column as u32) > 0.8 {
                    on.set(x + 1 + column * 3, y, lit);
                }
            }
        }
        x += wide + 1;
    }
}

pub struct Layout {
    pub tall: Option<(f32, i32)>,
    /// Where there is no room for the tall one.
    pub lamp: Option<(f32, f32)>,
    pub things: Option<(f32, f32)>,
    pub speakers: [Option<(f32, f32)>; 2],
}

/// How thick the top of the desk is.
const DESK: i32 = 4;

pub fn layout(sheet: &Sheet) -> Layout {
    let (w, h, dot) = (sheet.width, sheet.height, sheet.dot);
    let stands = |size: (i32, i32), left: f32| {
        let left = sheet.on_grid(left);
        let (wide, high) = (size.0 as f32 * dot, size.1 as f32 * dot);
        let place = Place::new(left, h - (DESK + size.1) as f32 * dot, wide, high);
        let inside = place.left >= dot && place.right <= w - dot && place.top > dot;
        (inside && sheet.is_free(place)).then_some((place.left, place.top))
    };
    let from_right = |cells: i32| w - cells as f32 * dot;
    let room = w > 460.;
    let cells = (h / dot).floor() as i32;
    let high = (cells * 62 / 100).clamp(48, 92);
    let left = sheet.on_grid(from_right(TALL + 2));
    let tall = stands((TALL, high), left).map(|_| (left, high));
    Layout {
        tall,
        lamp: stands(LAMP, from_right(LAMP.0 + 4)).filter(|_| tall.is_none()),
        things: stands(THINGS, from_right(TALL + THINGS.0 + 5)).filter(|_| w > 640.),
        speakers: [
            stands(SPEAKER, dot * 4.).filter(|_| room),
            stands(SPEAKER, dot * (SPEAKER.0 + 7) as f32).filter(|_| w > 900.),
        ],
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

    let high = 34.min(room - 1).max(1);
    let mut rows = Canvas::new(count, high);
    houses(&mut rows, high, 1, 3, 500);
    houses(&mut rows, high * 6 / 10, 2, 3, 700);
    let house = |cell: u8| (colors[usize::from(cell) - 1], 1.);
    rows.put(0., h - high as f32 * dot, dot, &house, &mut back);

    // Rain on the window, only beside the sites and above the desk.
    let drops = ((w * h / 22000.) as u32).min(110);
    for drop in 0..drops {
        let (x, y) = (chance(drop * 3 + 801) * w, chance(drop * 3 + 802) * h);
        let long = (2. + chance(drop * 3 + 803) * 4.).floor();
        let place = Place::new(sheet.on_grid(x), sheet.on_grid(y), dot, long * dot);
        let inside = place.left > sheet.round
            && place.right < w - sheet.round
            && place.top > sheet.round
            && place.bottom < h - DESK as f32 * dot;
        if inside && sheet.is_free(place) {
            let part = 0.07 + chance(drop * 3 + 804) * 0.1;
            out.push(Shape::block(place, color(EDGE).0, part));
        }
    }

    let desk = Place::new(0., h - DESK as f32 * dot, w, DESK as f32 * dot);
    if sheet.is_free(desk) {
        out.push(Shape::block(desk, color(WOOD).0, 1.));
        let edge = Place {
            bottom: desk.top + dot,
            ..desk
        };
        out.push(Shape::block(edge, color(TOP).0, 1.));
    }
    if let Some((x, high)) = places.tall {
        let y = desk.top - high as f32 * dot;
        let below = (x + dot * 11., y + dot * 19.);
        out.extend(shine(sheet, page, dark, below, 9.));
        tall_lamp(high).put(x, y, dot, &color, &mut out);
    }
    if let Some((x, y)) = places.lamp {
        let below = (x + dot * 8., y + dot * 11.);
        out.extend(shine(sheet, page, dark, below, 6.));
        lamp().put(x, y, dot, &color, &mut out);
    }
    if let Some((x, y)) = places.things {
        things().put(x, y, dot, &color, &mut out);
    }
    for (x, y) in places.speakers.into_iter().flatten() {
        speaker().put(x, y, dot, &color, &mut out);
    }
    Drawn { back, front: out }
}

/// For the bottom of the sidebar: the lamp and a few books before the city.
pub fn side(wide: i32, high: i32, chrome: u32, dark: bool, dot: f32) -> Vec<Shape> {
    let mut out = Vec::new();
    let colors = city(chrome, dark);
    let mut rows = Canvas::new(wide, 22);
    houses(&mut rows, 22, 1, 3, 520);
    houses(&mut rows, 12, 2, 3, 760);
    let house = |cell: u8| (colors[usize::from(cell) - 1], 1.);
    rows.put(0., (high - 22) as f32 * dot, dot, &house, &mut out);
    let color = paint(chrome, dark, 0.8);
    let left = wide - LAMP.0 - 4;
    let at = |x: i32, y: i32| (x as f32 * dot, y as f32 * dot);
    let (x, y) = at(left - 8, high - LAMP.1 + 11);
    let light = cone(LAMP.0 + 12, LAMP.1 - 11, 16., 6., 14.);
    light.put(x, y, dot, &glow(chrome, dark), &mut out);
    let (x, y) = at(left, high - LAMP.1);
    lamp().put(x, y, dot, &color, &mut out);
    out
}
