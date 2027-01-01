//! What the pictures of the newer themes are made of. No window is needed to work them out, so
//! tests can look at every single piece.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Place {
    pub fn new(left: f32, top: f32, width: f32, height: f32) -> Self {
        Self {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }
    pub fn meets(&self, other: &Self) -> bool {
        self.left < other.right
            && other.left < self.right
            && self.top < other.bottom
            && other.top < self.bottom
    }
}

/// A block of one color.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub place: Place,
    pub color: u32,
    /// How much of it is seen.
    pub part: f32,
}

impl Shape {
    pub fn block(place: Place, color: u32, part: f32) -> Self {
        Self { place, color, part }
    }
}

/// The page of a new tab.
pub struct Sheet {
    pub width: f32,
    pub height: f32,
    pub round: f32,
    /// One pixel of the picture. It is as large as one of the companion's.
    pub dot: f32,
    /// The title, the search box and the sites.
    pub group: Place,
}

impl Sheet {
    /// The nearest place where one pixel of the picture ends.
    pub fn on_grid(&self, at: f32) -> f32 {
        (at / self.dot).round() * self.dot
    }

    /// Where something this large stands, `low` pixels above the lower end, if all of it can.
    pub fn stands(&self, size: (i32, i32), left: f32, low: i32) -> Option<(f32, f32)> {
        let (left, dot) = (self.on_grid(left), self.dot);
        let top = self.height - (low + size.1) as f32 * dot;
        let place = Place::new(left, top, size.0 as f32 * dot, size.1 as f32 * dot);
        let inside = place.left >= 0. && place.right <= self.width && place.top > dot;
        (inside && self.is_free(place)).then_some((left, top))
    }

    pub fn is_free(&self, place: Place) -> bool {
        // Many small steps may add up to a little more than one large one.
        const NEARLY: f32 = 0.05;
        let place = Place {
            left: place.left - NEARLY,
            top: place.top - NEARLY,
            right: place.right + NEARLY,
            bottom: place.bottom + NEARLY,
        };
        !place.meets(&self.group)
    }
}

/// This much of the second color in the first one, both as 0xRRGGBB.
pub fn blend(from: u32, to: u32, part: f32) -> u32 {
    let [from, to] = [from, to].map(u32::to_be_bytes);
    let one = |at: usize| {
        let (a, b) = (f32::from(from[at]), f32::from(to[at]));
        (a + (b - a) * part).round() as u8
    };
    u32::from_be_bytes([0, one(1), one(2), one(3)])
}

/// Soft hills that are up to this high and go up and down by `bow`, down to the lower end.
pub fn rolling(on: &mut Canvas, high: i32, bow: i32, wide: f32, shift: f32, color: u8) {
    let ground = on.high();
    for x in 0..on.wide() {
        let turn = x as f32 / wide * std::f32::consts::TAU + shift;
        let part = (turn.sin() * 0.6 + (turn * 0.43 + shift).sin() * 0.4 + 1.) / 2.;
        let top = ground - high + (part * bow as f32).round() as i32;
        on.fill(x, top, x + 1, ground, color);
    }
}

/// What a theme shows behind the page of a new tab.
#[derive(Default)]
pub struct Drawn {
    /// May lie behind words, because they can be read on it.
    pub back: Vec<Shape>,
    /// Never behind the sites.
    pub front: Vec<Shape>,
}

/// A picture in whole pixels. 0 is nothing.
pub struct Canvas {
    wide: i32,
    cells: Vec<u8>,
}

impl Canvas {
    pub fn new(wide: i32, high: i32) -> Self {
        Self {
            wide,
            cells: vec![0; (wide * high) as usize],
        }
    }
    pub fn read(rows: &[&str]) -> Self {
        let cells = rows.iter().flat_map(|row| row.bytes());
        let cells = cells
            .map(|it| match it {
                b'.' => 0,
                b'0'..=b'9' => it - b'0',
                _ => it - b'a' + 10,
            })
            .collect();
        Self {
            wide: rows[0].len() as i32,
            cells,
        }
    }
    pub fn wide(&self) -> i32 {
        self.wide
    }
    pub fn high(&self) -> i32 {
        self.cells.len() as i32 / self.wide
    }
    pub fn at(&self, x: i32, y: i32) -> u8 {
        let inside = (0..self.wide).contains(&x) && (0..self.high()).contains(&y);
        if inside {
            self.cells[(y * self.wide + x) as usize]
        } else {
            0
        }
    }
    pub fn disc(&mut self, x: i32, y: i32, r: i32, color: u8) {
        for down in -r..=r {
            for right in -r..=r {
                if right * right + down * down <= r * r + r / 2 {
                    self.set(x + right, y + down, color);
                }
            }
        }
    }
    /// Another picture on this one.
    pub fn lay(&mut self, other: &Self, left: i32, top: i32) {
        for (at, &cell) in other.cells.iter().enumerate() {
            let at = at as i32;
            if cell != 0 {
                self.set(left + at % other.wide, top + at / other.wide, cell);
            }
        }
    }
    pub fn set(&mut self, x: i32, y: i32, color: u8) {
        let at = y * self.wide + x;
        if (0..self.wide).contains(&x) && y >= 0 && (at as usize) < self.cells.len() {
            self.cells[at as usize] = color;
        }
    }
    pub fn row(&mut self, from: i32, to: i32, y: i32, color: u8) {
        (from..to).for_each(|x| self.set(x, y, color));
    }
    pub fn fill(&mut self, left: i32, top: i32, right: i32, bottom: i32, color: u8) {
        (top..bottom).for_each(|y| self.row(left, right, y, color));
    }
    /// As few blocks as possible: equal rows below each other are one.
    pub fn put(
        &self,
        left: f32,
        top: f32,
        dot: f32,
        color: &dyn Fn(u8) -> (u32, f32),
        out: &mut Vec<Shape>,
    ) {
        let mut open: Vec<(i32, i32, u8, i32)> = Vec::new();
        let high = self.high();
        for y in 0..=high {
            let mut runs = Vec::new();
            if y < high {
                let row = &self.cells[(y * self.wide) as usize..((y + 1) * self.wide) as usize];
                let mut x = 0;
                for run in row.chunk_by(|a, b| a == b) {
                    if run[0] != 0 {
                        runs.push((x, run.len() as i32, run[0]));
                    }
                    x += run.len() as i32;
                }
            }
            let (stay, done): (Vec<_>, Vec<_>) = open
                .into_iter()
                .partition(|&(x, wide, cell, _)| runs.contains(&(x, wide, cell)));
            for (x, wide, cell, since) in done {
                let (paint, part) = color(cell);
                let place = Place::new(
                    left + x as f32 * dot,
                    top + since as f32 * dot,
                    wide as f32 * dot,
                    (y - since) as f32 * dot,
                );
                out.push(Shape::block(place, paint, part));
            }
            open = stay;
            for (x, wide, cell) in runs {
                if !open.iter().any(|it| (it.0, it.1, it.2) == (x, wide, cell)) {
                    open.push((x, wide, cell, y));
                }
            }
        }
    }
}
