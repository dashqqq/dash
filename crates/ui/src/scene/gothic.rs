//! "Gothic Midnight": a belfry before a large moon, a broken arch and an iron fence. The moon is
//! the light: every edge that it reaches is pale.

use super::{
    chance,
    pieces::{Canvas, Drawn, Place, Shape, Sheet, blend},
};

const STONE: u8 = 1;
/// Where the moon shines on it.
const EDGE: u8 = 2;
const GLASS: u8 = 3;
const LIT: u8 = 4;
const MOON: u8 = 5;
const SHADE: u8 = 6;
const SPOT: u8 = 7;
const IRON: u8 = 8;
const GLINT: u8 = 9;

/// The forest in the mist, and the light on its edges. Both may lie behind words.
fn forest(page: u32, dark: bool) -> [u32; 2] {
    if dark {
        [blend(page, 0x7a62ae, 0.1), blend(page, 0xa88fdc, 0.19)]
    } else {
        [blend(page, 0x8f7fb4, 0.14), blend(page, 0xffffff, 0.6)]
    }
}

/// `part` is how much the picture stands out from what is behind it.
fn paint(page: u32, dark: bool, part: f32) -> impl Fn(u8) -> (u32, f32) {
    let near = move |rgb: u32, much: f32| blend(page, rgb, much * part);
    move |cell| {
        let color = match (cell, dark) {
            (STONE, true) => near(0x7a62ae, 0.26),
            (EDGE, true) => near(0xcdbcff, 0.56),
            (GLASS, true) => near(0xb48cf0, 0.5),
            (LIT, true) => near(0xf6b95c, 1.),
            (MOON, true) => near(0xf3ebff, 0.86),
            (SPOT, true) => near(0xf3ebff, 0.72),
            (IRON | SHADE, true) => blend(page, 0x08060d, 0.62),
            (GLINT, true) => near(0xb9a3ec, 0.42),
            (STONE, false) => near(0x8f7fb4, 0.42),
            (EDGE, false) => near(0x6a5a92, 0.5),
            (GLASS, false) => near(0x8a63c8, 0.55),
            (LIT, false) => near(0xe0a040, 1.),
            (MOON, false) => near(0xffffff, 1.),
            (SPOT, false) => near(0xe4dbf1, 1.),
            (IRON | SHADE, false) => near(0x6a5a92, 0.62),
            (GLINT, false) => near(0xb8aad4, 0.9),
            _ => page,
        };
        (color, 1.)
    }
}

/// A pointed opening. `x` is its middle.
fn lancet(on: &mut Canvas, x: i32, top: i32, half: i32, low: i32, color: u8) {
    for y in top..low {
        let deep = y - top;
        let wide = ((deep + 1) / 2).min(half);
        on.row(x - wide, x + wide + 1, y, color);
    }
}

/// The full moon, with a few seas.
fn moon(r: i32) -> Canvas {
    let mut on = Canvas::new(r * 2 + 1, r * 2 + 1);
    on.disc(r, r, r, MOON);
    for (x, y, size) in [
        (-0.42, -0.36, 0.24),
        (-0.62, 0.12, 0.15),
        (0.44, -0.5, 0.13),
        (0.5, 0.28, 0.24),
        (-0.24, 0.56, 0.16),
    ] {
        let at = |part: f32| r + (part * r as f32).round() as i32;
        on.disc(at(x), at(y), (size * r as f32).round() as i32, SPOT);
    }
    on
}

const TOWER: i32 = 17;

/// A belfry of this height, as a dark shape with both edges lit from behind.
fn tower(high: i32) -> Canvas {
    let mut on = Canvas::new(TOWER, high);
    let x = TOWER / 2;
    let spire = high * 2 / 5;
    // A cross, and the spire below it with small hooks on its edges.
    on.fill(x, 0, x + 1, 5, EDGE);
    on.row(x - 1, x + 2, 2, EDGE);
    for y in 5..spire {
        let wide = (y - 5) * 5 / (spire - 5);
        on.row(x - wide, x + wide + 1, y, STONE);
        on.set(x - wide, y, EDGE);
        on.set(x + wide, y, EDGE);
        if y % 6 == 5 && y > 11 {
            on.set(x - wide - 1, y, EDGE);
            on.set(x + wide + 1, y, EDGE);
        }
    }
    let floor = (high - spire) / 3;
    for (level, half) in [(0, 6), (1, 7), (2, 8)] {
        let top = spire + floor * level;
        on.fill(x - half, top, x + half + 1, high, STONE);
        for side in [x - half, x + half] {
            on.fill(side, top, side + 1, high, EDGE);
        }
        on.row(x - half, x + half + 1, top, EDGE);
        on.row(x - half + 1, x + half, top + 1, SHADE);
    }
    // A small point on each corner of the belfry.
    for x in [x - 6, x + 6] {
        on.fill(x, spire - 5, x + 1, spire, EDGE);
    }
    // The bell hangs in the light.
    let bell = spire + 3;
    let low = spire + floor - 2;
    lancet(&mut on, x, bell, 3, low, LIT);
    on.set(x, bell + 3, SHADE);
    on.fill(x - 1, bell + 4, x + 2, bell + 7, SHADE);
    on.row(x - 2, x + 3, bell + 7, SHADE);
    on.set(x, bell + 8, SHADE);
    let second = spire + floor + 4;
    for x in [x - 3, x + 3] {
        lancet(&mut on, x, second, 1, second + 9, SHADE);
    }
    lancet(
        &mut on,
        x,
        spire + floor * 2 + 4,
        2,
        spire + floor * 2 + 14,
        LIT,
    );
    on.fill(
        x,
        spire + floor * 2 + 6,
        x + 1,
        spire + floor * 2 + 14,
        STONE,
    );
    on
}

const NAVE: (i32, i32) = (39, 34);

/// The front of the church, with a rose window that has lost some panes.
fn nave() -> Canvas {
    let (w, h) = NAVE;
    let mut on = Canvas::new(w, h);
    let (left, right) = (7, w);
    let middle = (left + right) / 2;
    let half = (right - left) / 2;
    let (top, eaves) = (4, 19);
    on.fill(middle, 0, middle + 1, top, EDGE);
    on.row(middle - 1, middle + 2, 1, EDGE);
    for y in top..eaves {
        let wide = (y - top) * half / (eaves - top);
        on.row(middle - wide, middle + wide + 1, y, STONE);
        // The moon stands on the right.
        on.set(middle - wide, y, SHADE);
        on.row(middle + wide - 1, middle + wide + 1, y, EDGE);
    }
    on.fill(left, eaves, right, h, STONE);
    on.fill(left, eaves, left + 1, h, SHADE);
    let (x0, y0) = (middle, eaves - 3);
    for y in -5i32..=5 {
        for x in -5i32..=5 {
            let far = x * x + y * y;
            let color = match far {
                0..=1 => EDGE,
                2..=20 if x == 0 || y == 0 || x.abs() == y.abs() => STONE,
                2..=20 if x > 1 && y < -1 => SHADE,
                2..=20 if x < -2 && y > 1 => SHADE,
                2..=20 => GLASS,
                21..=29 => EDGE,
                _ => continue,
            };
            on.set(x0 + x, y0 + y, color);
        }
    }
    // A door between two windows.
    lancet(&mut on, middle, h - 11, 2, h, SHADE);
    for x in [middle - 9, middle + 9] {
        lancet(&mut on, x, h - 12, 1, h - 3, LIT);
        on.row(x - 1, x + 2, h - 3, EDGE);
    }
    // What holds the wall, on the side away from the tower.
    for (x, top) in [(0, h - 9), (4, h - 13)] {
        on.fill(x, top, x + 2, h, STONE);
        on.row(x, x + 2, top, EDGE);
    }
    for step in 0..5 {
        on.row(2 + step, 4 + step, h - 10 - step, STONE);
    }
    on
}

const ARCH: (i32, i32) = (27, 44);

/// What is left of a large window.
fn arch() -> Canvas {
    let (w, h) = ARCH;
    let mut on = Canvas::new(w, h);
    let middle = w / 2;
    // The two sides of the point are parts of circles around the opposite feet.
    let bow = |y: i32, half: i32| -> i32 {
        const FOOT: i32 = 24;
        if y >= FOOT {
            return half;
        }
        let (r, up) = (half as f32 * 1.9, (FOOT - y) as f32);
        ((r * r - up * up).max(0.).sqrt() - (r - half as f32)).floor() as i32
    };
    for y in 0..h {
        let (outer, inner) = (bow(y, 13), bow(y, 8));
        for x in -outer.max(0)..=outer {
            // The right side has fallen down, and left a step here and there.
            let gone = x > 6 && y < [20, 20, 18, 19, 16, 17, 17][(x % 7) as usize];
            if outer >= 0 && x.abs() > inner && !gone {
                let lit = x == outer || x == -inner - 1;
                // The rows of blocks.
                let joint = y > 12 && y % 6 == 0;
                let color = match (lit, joint) {
                    (true, _) => EDGE,
                    (_, true) => SHADE,
                    _ => STONE,
                };
                on.set(middle + x, y, color);
            }
        }
    }
    // The broken end is bright.
    for x in 7..=13 {
        if let Some(y) = (0..h).find(|&y| on.at(middle + x, y) != 0) {
            on.set(middle + x, y, EDGE);
        }
    }
    on.fill(0, h - 4, w, h, STONE);
    for x in (0..w).filter(|x| ![8, 9, 19].contains(x)) {
        on.set(x, h - 4, EDGE);
    }
    for (x, y, wide) in [(16, h - 6, 5), (18, h - 8, 3)] {
        on.fill(x, y, x + wide, y + 2, STONE);
        on.row(x, x + wide, y, EDGE);
    }
    on
}

fn bat() -> Canvas {
    Canvas::read(&[
        "1...1...1",
        "111.1.111",
        ".1111111.",
        "...111...",
        "....1....",
    ])
}

/// Firs, as wide as wanted. Only the forest: a tree and the light on its right side.
fn firs(on: &mut Canvas, high: i32, least: i32, seed: u32) {
    let (w, ground) = (on.wide(), on.high());
    let (mut x, mut number) = (-3, seed);
    while x < w {
        number += 7;
        let tall = least + (chance(number) * (high - least) as f32) as i32;
        let half = (tall / 5).max(2);
        for y in 0..tall {
            // Branches in three layers.
            let layer = (tall / 3).max(3);
            let wide = (y % layer) * half / layer / 2 + y * half / tall / 2 + i32::from(y > 1);
            on.row(
                x + half - wide,
                x + half + wide + 1,
                ground - tall + y,
                STONE,
            );
            on.set(x + half + wide, ground - tall + y, EDGE);
        }
        x += half + 1 + (chance(number + 2) * half as f32) as i32;
    }
}

/// A fence of iron. The moon glints on its points.
fn fence(wide: i32, high: i32, step: usize) -> Canvas {
    let mut on = Canvas::new(wide, high);
    on.fill(0, 3, wide, 4, IRON);
    on.fill(0, high - 2, wide, high - 1, IRON);
    for x in (2..wide).step_by(step) {
        on.fill(x, 0, x + 1, high, IRON);
        on.row(x - 1, x + 2, 1, IRON);
        on.set(x, 0, GLINT);
    }
    on
}

pub struct Layout {
    /// Its middle and its radius in pixels of the picture.
    pub moon: Option<(f32, f32, i32)>,
    /// The left end and the height of the tower.
    pub tower: Option<(f32, i32)>,
    pub nave: Option<(f32, f32)>,
    pub arch: Option<(f32, f32)>,
}

pub fn layout(sheet: &Sheet) -> Layout {
    let (w, h, dot) = (sheet.width, sheet.height, sheet.dot);
    let cells = |length: f32| (length / dot).floor() as i32;
    let high = (cells(h) * 62 / 100).clamp(44, 96);
    let side = TOWER as f32 * dot;
    // As large as there is room for beside the sites, and the tower before its middle.
    let found = (10..=22).rev().find_map(|r| {
        let half = (r as f32 + 1.) * dot;
        // The middle of a whole pixel.
        let x = sheet.on_grid(w - half - dot) - dot / 2.;
        let y = h - (high - r - 4) as f32 * dot - dot / 2.;
        let place = Place::new(x - half, y - half, half * 2., half * 2.);
        (place.top > dot * 2. && place.bottom < h - dot * 4. && sheet.is_free(place))
            .then_some((x, y, r))
    });
    let left = found.map_or(w - side - dot * 2., |it| it.0 - side / 2.);
    let left = sheet.on_grid(left);
    let place = Place::new(left, h - high as f32 * dot, side, high as f32 * dot);
    let tower = (sheet.is_free(place) && place.top > 0.).then_some((left, high));
    let nave = Place::new(
        left - (NAVE.0 - 1) as f32 * dot,
        h - NAVE.1 as f32 * dot,
        NAVE.0 as f32 * dot,
        NAVE.1 as f32 * dot,
    );
    let nave = (tower.is_some() && nave.left > w * 0.45 && sheet.is_free(nave))
        .then_some((nave.left, nave.top));
    let arch = Place::new(
        dot,
        h - ARCH.1 as f32 * dot,
        ARCH.0 as f32 * dot,
        ARCH.1 as f32 * dot,
    );
    let arch = (arch.right < w * 0.4 && sheet.is_free(arch)).then_some((arch.left, arch.top));
    Layout {
        moon: found.filter(|_| tower.is_some()),
        tower,
        nave,
        arch,
    }
}

pub fn shapes(sheet: &Sheet, page: u32, dark: bool) -> Drawn {
    let mut back = Vec::new();
    let mut out = Vec::new();
    let (w, h, dot) = (sheet.width, sheet.height, sheet.dot);
    let places = layout(sheet);
    let count = (w / dot).ceil() as i32;
    let room = ((h - sheet.group.bottom) / dot) as i32;
    let color = paint(page, dark, 1.);

    // Stars: many faint ones, and a few that are clear.
    let sky = places.moon.map(|(x, y, r)| {
        let half = (r + 3) as f32 * dot;
        Place::new(x - half, y - half, half * 2., half * 2.)
    });
    let light = color(MOON).0;
    for star in 0..26u32 {
        let clear = star % 5 == 0;
        let (x, y) = (chance(star * 3 + 5) * w, chance(star * 3 + 6) * h * 0.55);
        let (x, y) = (sheet.on_grid(x), sheet.on_grid(y));
        let around = Place::new(x - dot, y - dot, dot * 3., dot * 3.);
        let inside = x > sheet.round + 8. && x < w - sheet.round - 8. && y > sheet.round + 8.;
        let covered = sky.is_some_and(|it| it.meets(&around));
        if !inside || covered || !sheet.is_free(around) || !dark {
            continue;
        }
        let mut star_at = |right: f32, down: f32, part: f32| {
            let place = Place::new(x + right * dot, y + down * dot, dot, dot);
            out.push(Shape::block(place, light, part));
        };
        if clear {
            star_at(0., 0., 0.85);
            for (right, down) in [(-1., 0.), (1., 0.), (0., -1.), (0., 1.)] {
                star_at(right, down, 0.22);
            }
        } else {
            star_at(0., 0., 0.1 + chance(star * 3 + 7) * 0.2);
        }
    }

    // A forest far away, never as high as the names of the sites.
    let far = forest(page, dark);
    let high = 26.min(room - 3).max(1);
    let mut trees = Canvas::new(count, high);
    firs(&mut trees, high, high * 2 / 5, 300);
    let far_color = |cell: u8| (far[usize::from(cell == EDGE)], 1.);
    trees.put(0., h - (high + 2) as f32 * dot, dot, &far_color, &mut back);
    back.push(Shape::block(
        Place::new(0., h - dot * 2., w, dot * 2.),
        far[0],
        1.,
    ));

    if let Some((x, y, r)) = places.moon {
        // Its light in the mist, in two steps.
        let light = color(MOON).0;
        for (wider, part) in [(3, 0.06), (1, 0.12)] {
            let r = r + wider;
            let mut halo = Canvas::new(r * 2 + 1, r * 2 + 1);
            halo.disc(r, r, r, 1);
            let corner = (r as f32 + 0.5) * dot;
            let place = Place::new(x - corner, y - corner, corner * 2., corner * 2.);
            if dark && sheet.is_free(place) {
                halo.put(x - corner, y - corner, dot, &|_| (light, part), &mut out);
            }
        }
        let corner = (r as f32 + 0.5) * dot;
        moon(r).put(x - corner, y - corner, dot, &color, &mut out);
    }
    if let Some((x, y)) = places.arch {
        arch().put(x, y, dot, &color, &mut out);
        let place = Place::new(x + dot * 14., y - dot * 9., dot * 9., dot * 5.);
        if place.top > dot && sheet.is_free(place) {
            bat().put(place.left, place.top, dot, &color, &mut out);
        }
    }
    if let Some((x, y)) = places.nave {
        nave().put(x, y, dot, &color, &mut out);
    }
    if let Some((x, high)) = places.tower {
        tower(high).put(x, h - high as f32 * dot, dot, &color, &mut out);
    }
    if room > 11 {
        fence(count, 10, 6).put(0., h - dot * 10., dot, &color, &mut out);
    }
    Drawn { back, front: out }
}

/// For the bottom of the sidebar: the same place, seen from farther away.
pub fn side(wide: i32, high: i32, chrome: u32, dark: bool, dot: f32) -> Vec<Shape> {
    let mut out = Vec::new();
    let color = paint(chrome, dark, 0.8);
    let at = |x: i32, y: i32| (x as f32 * dot, y as f32 * dot);
    let far = forest(chrome, dark);
    let mut trees = Canvas::new(wide, 18);
    firs(&mut trees, 18, 8, 900);
    trees.put(0., at(0, high - 18).1, dot, &|_| (far[0], 1.), &mut out);

    let r = 11;
    let middle = wide - r - 6;
    let (x, y) = at(middle - r, 1);
    moon(r).put(x, y, dot, &color, &mut out);
    let tall = high - 2;
    let (x, y) = at(middle - 5, high - tall);
    small_tower(tall).put(x, y, dot, &color, &mut out);
    // Not as dark as on the page: it is behind the companion's feet.
    let rail = blend(chrome, color(EDGE).0, if dark { 0.75 } else { 0.6 });
    let bars = |cell: u8| {
        if cell == IRON {
            (rail, 1.)
        } else {
            color(EDGE)
        }
    };
    fence(wide, 9, 7).put(0., at(0, high - 9).1, dot, &bars, &mut out);
    out
}

fn small_tower(high: i32) -> Canvas {
    let mut on = Canvas::new(11, high);
    on.fill(5, 0, 6, 4, EDGE);
    on.row(4, 7, 1, EDGE);
    for y in 4..17 {
        let wide = (y - 4) * 4 / 13;
        on.row(5 - wide, 6 + wide, y, STONE);
        on.set(5 - wide, y, EDGE);
        on.set(5 + wide, y, EDGE);
    }
    on.fill(0, 17, 11, high, STONE);
    for x in [0, 10] {
        on.fill(x, 15, x + 1, high, EDGE);
    }
    on.row(0, 11, 17, EDGE);
    lancet(&mut on, 5, 19, 1, 25, LIT);
    on
}
