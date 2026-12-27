//! A tiny drawing board. Shapes become whole pixels, each part gets a darker edge and
//! some shade, and the result is a list of runs to paint.

use gpui::Rgba;

pub const WIDTH: usize = 48;
pub const HEIGHT: usize = 34;
/// Feet stand on this line, the lower end of the board.
pub const GROUND: f32 = HEIGHT as f32;

/// One color with its edge, as 0xRRGGBB. Without shade it stays flat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink {
    pub color: u32,
    pub is_flat: bool,
}

pub const fn ink(color: u32) -> Ink {
    Ink {
        color,
        is_flat: false,
    }
}

pub const fn flat(color: u32) -> Ink {
    Ink {
        color,
        is_flat: true,
    }
}

/// Neighbouring pixels of the same color.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub x: u8,
    pub y: u8,
    pub length: u8,
    pub color: Rgba,
}

pub struct Board {
    /// 0xRRGGBB with a high byte that says "drawn".
    dots: [u32; WIDTH * HEIGHT],
    part: [bool; WIDTH * HEIGHT],
}

const DRAWN: u32 = 0xff00_0000;

fn darker(color: u32, part: f32) -> u32 {
    let [_, r, g, b] = color.to_be_bytes();
    let less = |value: u8| (f32::from(value) * (1. - part)) as u8;
    // Shade is a little blue, as outdoors.
    u32::from_be_bytes([
        0,
        less(r),
        less(g),
        less(b).saturating_add((part * 14.) as u8),
    ])
}

fn lighter(color: u32, part: f32) -> u32 {
    let [_, r, g, b] = color.to_be_bytes();
    let more = |value: u8| (f32::from(value) + (255. - f32::from(value)) * part) as u8;
    u32::from_be_bytes([0, more(r), more(g), more(b)])
}

impl Board {
    pub fn new() -> Self {
        Self {
            dots: [0; WIDTH * HEIGHT],
            part: [false; WIDTH * HEIGHT],
        }
    }

    fn mark(&mut self, inside: impl Fn(f32, f32) -> bool) {
        for (index, dot) in self.part.iter_mut().enumerate() {
            let (x, y) = ((index % WIDTH) as f32 + 0.5, (index / WIDTH) as f32 + 0.5);
            *dot |= inside(x, y);
        }
    }

    /// Adds to the present part.
    pub fn oval(&mut self, x: f32, y: f32, rx: f32, ry: f32) -> &mut Self {
        self.mark(|px, py| {
            let (dx, dy) = ((px - x) / rx, (py - y) / ry);
            dx * dx + dy * dy <= 1.
        });
        self
    }

    /// A line that is `r1` thick at its start and `r2` at its end.
    pub fn limb(&mut self, from: (f32, f32), to: (f32, f32), r1: f32, r2: f32) -> &mut Self {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let long = (dx * dx + dy * dy).max(0.01);
        self.mark(|px, py| {
            let at = (((px - from.0) * dx + (py - from.1) * dy) / long).clamp(0., 1.);
            let (x, y) = (from.0 + dx * at - px, from.1 + dy * at - py);
            let radius = r1 + (r2 - r1) * at;
            x * x + y * y <= radius * radius
        });
        self
    }

    pub fn corner(&mut self, points: [(f32, f32); 3]) -> &mut Self {
        let side = |a: (f32, f32), b: (f32, f32), x: f32, y: f32| {
            (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0)
        };
        let [a, b, c] = points;
        self.mark(|x, y| {
            let sides = [side(a, b, x, y), side(b, c, x, y), side(c, a, x, y)];
            sides.iter().all(|&it| it >= 0.) || sides.iter().all(|&it| it <= 0.)
        });
        self
    }

    pub fn block(&mut self, x: f32, y: f32, width: f32, height: f32) -> &mut Self {
        self.mark(|px, py| px >= x && px < x + width && py >= y && py < y + height);
        self
    }

    /// Colors the part, and begins the next one.
    pub fn fill(&mut self, ink: Ink) {
        let rows = |part: &[bool]| part.iter().any(|&dot| dot);
        let mut drawn = self.part.chunks(WIDTH).enumerate().filter(|(_, r)| rows(r));
        let Some((top, _)) = drawn.next() else {
            return;
        };
        let bottom = drawn.next_back().map_or(top, |(row, _)| row);
        let tall = (bottom - top).max(1) as f32;
        for index in 0..self.part.len() {
            if !self.part[index] {
                continue;
            }
            let (x, y) = (index % WIDTH, index / WIDTH);
            let is_edge = x == 0
                || x == WIDTH - 1
                || y == 0
                || !self.part[index - 1]
                || !self.part[index + 1]
                || !self.part[index - WIDTH]
                || (y < HEIGHT - 1 && !self.part[index + WIDTH]);
            let deep = (y - top) as f32 / tall;
            let color = match () {
                _ if ink.is_flat => ink.color,
                _ if is_edge && deep < 0.35 => darker(ink.color, 0.16),
                _ if is_edge => darker(ink.color, 0.34),
                _ if deep < 0.3 => lighter(ink.color, 0.12),
                _ if deep > 0.72 => darker(ink.color, 0.12),
                _ => ink.color,
            };
            self.dots[index] = color | DRAWN;
        }
        self.part = [false; WIDTH * HEIGHT];
    }

    /// Colors only where something is drawn already, for marks on fur.
    pub fn stain(&mut self, ink: Ink) {
        for (dot, part) in self.dots.iter_mut().zip(&mut self.part) {
            if std::mem::take(part) && *dot != 0 {
                *dot = ink.color | DRAWN;
            }
        }
    }

    pub fn dot(&mut self, x: f32, y: f32, color: u32) {
        let (x, y) = (x.floor(), y.floor());
        if x >= 0. && y >= 0. && x < WIDTH as f32 && y < HEIGHT as f32 {
            self.dots[y as usize * WIDTH + x as usize] = color | DRAWN;
        }
    }

    pub fn runs(&self) -> Vec<Run> {
        let mut runs = Vec::with_capacity(320);
        for (y, row) in self.dots.chunks(WIDTH).enumerate() {
            let mut x = 0;
            for same in row.chunk_by(|a, b| a == b) {
                if same[0] != 0 {
                    runs.push(Run {
                        x: x as u8,
                        y: y as u8,
                        length: same.len() as u8,
                        color: gpui::rgb(same[0] & 0x00ff_ffff),
                    });
                }
                x += same.len();
            }
        }
        runs
    }
}
