//! "Frostline": a peak of clear ice behind a frozen lake, below northern lights. Everything has
//! straight edges and solid colors.

use super::{
    chance,
    pieces::{Canvas, Drawn, Place, Shape, Sheet, blend},
};

const SNOW: u8 = 1;
const LIT: u8 = 2;
const CLEAR: u8 = 3;
const SHADE: u8 = 4;
const DEEP: u8 = 5;
const WATER: u8 = 6;
const CRACK: u8 = 7;
const FLOE: u8 = 8;

/// The far ice. It may lie behind words.
fn far(page: u32, dark: bool) -> [u32; 2] {
    let (ice, parts) = if dark {
        (0x91d9ff, [0.09, 0.16])
    } else {
        (0x7dbfe4, [0.2, 0.36])
    };
    parts.map(|part| blend(page, ice, part))
}

/// So many steps of brightness have the lights, in each of three colors.
const STEPS: u8 = 7;

/// The lights are green at their lower end and violet at the upper one.
fn light(page: u32, dark: bool) -> impl Fn(u8) -> (u32, f32) {
    let (colors, most) = if dark {
        ([0x5ff0c0, 0x6fb8e6, 0x9a8cff], 0.42)
    } else {
        ([0x63d3b2, 0x86bfe8, 0xa595f0], 0.6)
    };
    move |cell| {
        let (hue, step) = ((cell - 1) / STEPS, (cell - 1) % STEPS + 1);
        let part = most * f32::from(step) / f32::from(STEPS);
        (blend(page, colors[usize::from(hue)], part), 1.)
    }
}

/// `part` is how much the picture stands out from what is behind it.
fn paint(page: u32, dark: bool, part: f32) -> impl Fn(u8) -> (u32, f32) {
    move |cell| {
        let color = match (cell, dark) {
            (SNOW, true) => 0xe8f7ff,
            (LIT, true) => 0xa5dcf6,
            (CLEAR, true) => 0x67b0d8,
            (SHADE, true) => 0x3d7ea9,
            (DEEP, true) => 0x255577,
            (WATER, true) => 0x123c56,
            (CRACK, true) => 0x4b90b8,
            (FLOE, true) => 0x8cc3df,
            (SNOW, false) => 0xffffff,
            (LIT, false) => 0xc4e8fb,
            (CLEAR, false) => 0x93cdec,
            (SHADE, false) => 0x5fa9d2,
            (DEEP, false) => 0x3f87b3,
            (WATER, false) => 0xb4dcf0,
            (CRACK, false) => 0x7fbcdc,
            (FLOE, false) => 0xffffff,
            _ => page,
        };
        (blend(page, color, part), 1.)
    }
}

/// Where a line of straight parts is at this height. Heights are in hundredths.
fn along(line: &[(i32, i32)], y: i32, high: i32, wide: i32) -> i32 {
    let at = y as f32 * 100. / (high - 1).max(1) as f32;
    let next = line.iter().position(|it| it.0 as f32 >= at);
    let next = next.unwrap_or(line.len() - 1).max(1);
    let (from, to) = (line[next - 1], line[next]);
    let part = (at - from.0 as f32) / (to.0 - from.0) as f32;
    let x = from.1 as f32 + (to.1 - from.1) as f32 * part.clamp(0., 1.);
    (x * (wide - 1) as f32 / 100.).round() as i32
}

/// Four planes that meet in ridges, with snow on the highest edges.
fn peak(wide: i32, high: i32) -> Canvas {
    let left = [(0, 52), (18, 34), (30, 36), (52, 16), (66, 18), (100, 0)];
    let ridge = [(0, 54), (20, 46), (38, 58), (62, 40), (100, 52)];
    let fold = [(0, 55), (16, 60), (44, 74), (70, 66), (100, 82)];
    let right = [(0, 56), (14, 68), (28, 70), (50, 88), (64, 87), (100, 100)];
    let mut on = Canvas::new(wide, high);
    for y in 0..high {
        let [a, b, c, d] = [&left[..], &ridge, &fold, &right].map(|it| along(it, y, high, wide));
        on.row(a, b, y, LIT);
        on.row(b, c.max(b), y, CLEAR);
        on.row(c.max(b), d + 1, y, SHADE);
        // Low down, a second plane on the lit side.
        let inner = a + (b - a) * (y * 100 / high - 45).max(0) / 80;
        on.row(a, inner, y, CLEAR);
        on.set(b, y, SNOW);
        on.set(a, y, SNOW);
        on.set(d, y, DEEP);
        if y > high * 7 / 10 {
            let deep = d - (y - high * 7 / 10) / 3;
            on.row(deep.max(c), d + 1, y, DEEP);
        }
        // The snow ends in points.
        let snow = high * 22 / 100;
        for x in a..=d {
            let tooth = (x * 5 % 7 - 3) * high / 60;
            if y < snow + tooth {
                on.set(x, y, if x < b { SNOW } else { LIT });
            }
        }
    }
    on
}

/// A line of ice with straight slopes, down to the lower end.
fn ridges(on: &mut Canvas, high: i32, color: u8, seed: u32) {
    let ground = on.high();
    let (mut x, mut number) = (-6, seed);
    let mut from = high / 2;
    while x < on.wide() {
        number += 1;
        let long = 5 + (chance(number * 2) * 16.) as i32;
        let up = number.is_multiple_of(2);
        let to = (chance(number * 3 + 1) * (high / 2) as f32) as i32;
        let to = if up { high - to / 2 } else { to / 2 + 2 };
        for step in 0..long {
            let tall = from + (to - from) * step / long;
            on.fill(x + step, ground - tall, x + step + 1, ground, color);
        }
        (x, from) = (x + long, to);
    }
}

/// Where the companion sits on its ledge, above the right end of the search box. The lights
/// stay away from it.
pub fn seat(sheet: &Sheet) -> Place {
    let (group, dot) = (&sheet.group, sheet.dot);
    Place {
        left: group.right - 46. * dot,
        top: 0.,
        right: group.right + 3. * dot,
        bottom: group.top,
    }
}

/// Two curtains of light that hang down in folds: one from the left edge to the title, one
/// between the companion and the right edge.
fn lights(sheet: &Sheet, page: u32, dark: bool, out: &mut Vec<Shape>) {
    let (h, dot, group) = (sheet.height, sheet.dot, &sheet.group);
    let cells = |at: f32| (at / dot).floor() as i32;
    let first = (sheet.round / dot).ceil() as i32 + 1;
    let seat = seat(sheet);
    let ends = [
        (first, cells(seat.left) - 1),
        (cells(seat.right) + 2, cells(sheet.width) - first),
    ];
    let mut sky = Canvas::new(cells(sheet.width).max(1), cells(h).max(1));
    for (number, (from, to)) in ends.into_iter().enumerate() {
        let wide = to - from;
        if wide < 26 {
            continue;
        }
        for x in from..to {
            // Beside the title and the sites they hang lower than above them.
            let beside = if number == 0 {
                cells(group.left) - 3 - x
            } else {
                x - cells(group.right) - 3
            };
            let lowest = cells(group.top) as f32 - 4. + beside.max(0) as f32 * 0.9;
            let lowest = lowest.min(h / dot * 0.36);
            // Three pixels beside each other are one fold.
            let turn = (x / 3) as f32 * 0.52 + number as f32 * 1.9;
            let wave = 0.5 + (turn * 0.42).sin() * 0.32 + (turn * 0.97 + 1.).sin() * 0.18;
            let fold = 0.62 + (turn * 1.9).sin() * 0.2 + chance((x / 3) as u32 + 90) * 0.18;
            let low = lowest - wave * (h / dot * 0.07);
            let long = (h / dot * 0.27).min(low - first as f32);
            // A short piece would look like a stain.
            if long < 18. {
                continue;
            }
            // Both ends of a curtain are thin.
            let middle = x / 3 * 3 + 1;
            let end = (middle - from + 2).min(to - middle).max(1) as f32 / (wide as f32 * 0.22);
            let (top, low) = ((low - long).round() as i32, low.round() as i32);
            for y in top..low {
                let up = (low - y) as f32 / long;
                let hem = if low - y < 3 { 0.55 } else { 1. };
                let part = (1. - up).powf(0.8) * fold * end.min(1.) * hem;
                let step = (part * f32::from(STEPS)).round() as u8;
                let hue = ((up - 0.3) / 0.25).clamp(0., 2.) as u8;
                if step > 0 {
                    sky.set(x, y, hue * STEPS + step.min(STEPS));
                }
            }
        }
    }
    sky.put(0., 0., dot, &light(page, dark), out);
}

const LAKE: i32 = 8;
const PEAK: i32 = 27;

pub struct Layout {
    pub peak: Option<(f32, i32)>,
    pub low: Option<(f32, f32)>,
}

const SMALL: (i32, i32) = (25, 21);

pub fn layout(sheet: &Sheet) -> Layout {
    let (w, h, dot) = (sheet.width, sheet.height, sheet.dot);
    let left = sheet.on_grid(w - (PEAK + 2) as f32 * dot);
    let high = ((h / dot) as i32 * 56 / 100).clamp(40, 84);
    let peak = sheet.stands((PEAK, high), left, LAKE);
    let low = sheet.stands(SMALL, dot * 3., LAKE);
    Layout {
        peak: peak.map(|_| (left, high)),
        low: low.filter(|_| w > 460.),
    }
}

pub fn shapes(sheet: &Sheet, page: u32, dark: bool) -> Drawn {
    let mut back = Vec::new();
    let mut out = Vec::new();
    let (w, h, dot) = (sheet.width, sheet.height, sheet.dot);
    let places = layout(sheet);
    let color = paint(page, dark, 1.);
    let colors = far(page, dark);
    let count = (w / dot).ceil() as i32;
    let room = ((h - sheet.group.bottom) / dot) as i32;
    lights(sheet, page, dark, &mut out);
    let high = 24.min(room - 1).max(1);
    let mut rows = Canvas::new(count, high);
    ridges(&mut rows, high, 1, 330);
    ridges(&mut rows, high * 7 / 10, 2, 470);
    let ice = |cell: u8| (colors[usize::from(cell) - 1], 1.);
    rows.put(0., h - high as f32 * dot, dot, &ice, &mut back);

    let lake = Place::new(0., h - LAKE as f32 * dot, w, LAKE as f32 * dot);
    let is_free = sheet.is_free(lake);
    if is_free {
        let mut water = Canvas::new(count, LAKE);
        water.fill(0, 0, count, LAKE, WATER);
        water.row(0, count, 0, CRACK);
        // The lake is folded: cracks that run in straight lines.
        for part in 0..count / 12 + 1 {
            let (mut x, long) = (part * 12 + 3, 3 + part % 3);
            for y in 1..LAKE {
                let step = if y < long { 2 } else { -1 };
                water.row(x, x + step.max(1), y, CRACK);
                x += step;
            }
        }
        for (part, wide) in [(24, 13), (41, 9), (58, 16), (70, 7)] {
            let x = count * part / 100;
            water.row(x, x + wide, 3, FLOE);
            water.row(x + 1, x + wide + 2, 4, FLOE);
            water.row(x + 2, x + wide + 2, 5, SHADE);
        }
        // What stands there is seen again in the ice.
        if let Some((x, _)) = places.peak {
            let from = (x / dot).round() as i32;
            for y in 1..LAKE {
                let cell = if y % 2 == 0 { CLEAR } else { SHADE };
                water.row(from + 1 + y, from + PEAK - 1 - y, y, cell);
            }
        }
        water.put(0., lake.top, dot, &color, &mut out);
    }
    if let Some((x, high)) = places.peak {
        let top = lake.top - high as f32 * dot;
        peak(PEAK, high).put(x, top, dot, &color, &mut out);
    }
    if let Some((x, y)) = places.low {
        peak(SMALL.0, SMALL.1).put(x, y, dot, &color, &mut out);
    }
    Drawn { back, front: out }
}

/// For the bottom of the sidebar: the peak on the lake.
pub fn side(wide: i32, high: i32, chrome: u32, dark: bool, dot: f32) -> Vec<Shape> {
    let mut out = Vec::new();
    let colors = far(chrome, dark);
    let mut rows = Canvas::new(wide, 18);
    ridges(&mut rows, 18, 1, 350);
    ridges(&mut rows, 11, 2, 490);
    let ice = |cell: u8| (colors[usize::from(cell) - 1], 1.);
    rows.put(0., (high - 18) as f32 * dot, dot, &ice, &mut out);
    let color = paint(chrome, dark, 0.85);
    let tall = high - 5;
    let left = (wide - 28) as f32 * dot;
    peak(23, tall).put(left, dot, dot, &color, &mut out);
    let mut lake = Canvas::new(wide, 4);
    lake.fill(0, 0, wide, 4, WATER);
    lake.row(0, wide, 0, CRACK);
    for (x, long) in [(38, 9), (56, 14), (6, 8)] {
        lake.row(x, x + long, 2, FLOE);
    }
    lake.row(wide - 25, wide - 9, 1, CLEAR);
    lake.row(wide - 22, wide - 12, 3, SHADE);
    lake.put(0., (high - 4) as f32 * dot, dot, &color, &mut out);
    out
}
