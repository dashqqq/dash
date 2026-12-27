//! What each companion looks like, in any posture.

use std::f32::consts::{PI, TAU};

use super::pixels::{Board, GROUND, Ink, Run, flat, ink};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    #[default]
    Cat,
    RedPanda,
    Rhino,
    Owl,
}

impl Kind {
    pub const ALL: [Self; 4] = [Self::Cat, Self::RedPanda, Self::Rhino, Self::Owl];

    pub fn setting(self) -> &'static str {
        match self {
            Self::Cat => "cat",
            Self::RedPanda => "red-panda",
            Self::Rhino => "rhino",
            Self::Owl => "owl",
        }
    }

    pub fn from_setting(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.setting() == text)
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Cat => "Cat",
            Self::RedPanda => "Red panda",
            Self::Rhino => "Baby rhino",
            Self::Owl => "Owl",
        }
    }

    /// What it is like, for Settings.
    pub fn about(self) -> &'static str {
        match self {
            Self::Cat => "Elegant. Pretends not to care",
            Self::RedPanda => "Cuddly, clumsy, easily amazed",
            Self::Rhino => "Small, heavy and very brave",
            Self::Owl => "Wise at night, sleepy by day",
        }
    }

    /// Unless the user finds a better one.
    pub fn usual_name(self) -> &'static str {
        match self {
            Self::Cat => "Bo",
            Self::RedPanda => "Wa",
            Self::Rhino => "Bhola",
            Self::Owl => "Tuli",
        }
    }

    pub fn coats(self) -> [Coat; 4] {
        let coat = |name, fur, light, dark, mark| Coat {
            name,
            fur,
            light,
            dark,
            mark,
        };
        match self {
            Self::Cat => [
                coat("Grey", 0x7d8a9f, 0xf6f2ea, 0x566175, 0x23a37d),
                coat("Ginger", 0xd98a4b, 0xfbeedd, 0xa85f2c, 0x3b7fc4),
                coat("Midnight", 0x4b4f5e, 0xc9cbd6, 0x343743, 0xd9a13b),
                coat("Cream", 0xe6d3b8, 0xfffaf1, 0xb08f6a, 0xc2506a),
            ],
            Self::RedPanda => [
                coat("Rust", 0xb8532a, 0xf8e9d8, 0x4a2a26, 0x7c3320),
                coat("Honey", 0xcf8440, 0xfdf1dc, 0x5e3d2a, 0x95552a),
                coat("Berry", 0x9c4150, 0xf5e2e0, 0x43232f, 0x6c2838),
                coat("Mist", 0x8f8390, 0xf3eeee, 0x4b4351, 0x675c6b),
            ],
            Self::Rhino => [
                coat("Slate", 0x8a8f98, 0xb9bdc4, 0x646973, 0xe9e0cd),
                coat("River clay", 0xa28a78, 0xcdb8a6, 0x776254, 0xf0e6d3),
                coat("Moss", 0x82917a, 0xb1bfa6, 0x5d6b57, 0xede5cf),
                coat("Dusk pink", 0xad8790, 0xd8b9bf, 0x7f5f68, 0xf4ead9),
            ],
            Self::Owl => [
                coat("Bark", 0x8b6a4c, 0xecdcc2, 0x5b4432, 0xe5a13a),
                coat("Snow", 0xd9dce2, 0xffffff, 0x8d93a1, 0xf0b93c),
                coat("Night", 0x5a6184, 0xc9cfe6, 0x3a3f5c, 0xf4c95d),
                coat("Rose", 0xb0737a, 0xf4dedb, 0x774a53, 0xeeb04f),
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coat {
    pub name: &'static str,
    pub fur: u32,
    /// Belly and face.
    pub light: u32,
    /// Stripes, legs or folds.
    pub dark: u32,
    /// The collar, rings, horn or beak.
    pub mark: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Stance {
    /// Toward the user.
    #[default]
    Sit,
    /// To the right. How far it is through a stride, from 0 to 1.
    Walk(f32),
    Sleep,
    /// Up on two legs, arms in the air.
    Rear,
    /// By the scruff, legs hanging.
    Held,
    /// In the air, on its own.
    Leap,
    /// Front down, back up.
    Stretch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Prop {
    #[default]
    None,
    File,
    Headphones,
    /// With a microphone, for working with an agent.
    Headset,
    /// Nobody may know who it is, in a private window.
    Shades,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Eyes {
    #[default]
    Open,
    Half,
    Closed,
    /// Closed, and glad about it.
    Happy,
    Wide,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mouth {
    #[default]
    Shut,
    Smile,
    /// How far, from 0 to 1.
    Yawn(f32),
}

/// A posture. Lengths are in sprite pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub stance: Stance,
    /// 1 is full of air.
    pub breath: f32,
    /// How the head has moved.
    pub head: (f32, f32),
    /// Where it looks, from -1 to 1 each.
    pub gaze: (f32, f32),
    pub eyes: Eyes,
    pub mouth: Mouth,
    /// 1 lays an ear flat.
    pub ears: (f32, f32),
    /// Through a swing of the tail, in turns.
    pub tail: f32,
    /// 1 lifts a front paw to the face.
    pub paw: f32,
    pub prop: Prop,
}

const EYE: u32 = 0x14181d;
const PINK: u32 = 0xe8939b;
const X: f32 = 24.;

/// Draws it on the board, standing on the ground in the middle.
pub fn draw(kind: Kind, coat: Coat, pose: &Pose) -> Vec<Run> {
    let mut board = Board::new();
    match (kind, pose.stance) {
        (Kind::Owl, _) => owl(&mut board, coat, pose),
        (Kind::Rhino, _) => rhino(&mut board, coat, pose),
        (_, Stance::Walk(_) | Stance::Leap | Stance::Stretch) => side(&mut board, kind, coat, pose),
        (_, Stance::Sleep) => curled(&mut board, kind, coat, pose),
        _ => front(&mut board, kind, coat, pose),
    }
    board.runs()
}

// The parts that they share

fn eye(b: &mut Board, x: f32, y: f32, size: (f32, f32), pose: &Pose, lid: u32) {
    let (w, h) = size;
    let (gx, gy) = (pose.gaze.0.round(), pose.gaze.1.round());
    match pose.eyes {
        Eyes::Closed => {
            for step in 0..w as i32 {
                b.dot(x + step as f32, y + h - 1., lid);
            }
        }
        Eyes::Happy => {
            for step in 0..w as i32 + 1 {
                let side = step == 0 || step == w as i32;
                b.dot(x + step as f32, y + h - 2. + f32::from(side), lid);
            }
        }
        Eyes::Open | Eyes::Half | Eyes::Wide => {
            let (x, y) = (x + gx, y + gy.max(-1.) * 0.5);
            let top = match pose.eyes {
                Eyes::Half => h / 2.,
                Eyes::Wide => -1.,
                _ => 0.,
            };
            b.block(x, y + top, w, h - top).fill(flat(EYE));
            if pose.eyes != Eyes::Half {
                b.dot(x + if gx > 0. { w - 1. } else { 0. }, y + top, 0xffffff);
            }
        }
    }
}

fn mouth(b: &mut Board, x: f32, y: f32, pose: &Pose, line: u32) {
    match pose.mouth {
        Mouth::Shut => {}
        Mouth::Smile => {
            b.dot(x - 2., y, line);
            b.dot(x - 1., y + 1., line);
            b.dot(x, y + 1., line);
            b.dot(x + 1., y, line);
        }
        Mouth::Yawn(open) => {
            b.oval(x, y + open * 1.5, 1. + open, 0.6 + open * 2.)
                .fill(flat(0x7a2f3a));
            if open > 0.6 {
                b.dot(x - 0.5, y + open * 2.6, PINK);
                b.dot(x + 0.5, y + open * 2.6, PINK);
            }
        }
    }
}

fn headphones(b: &mut Board, x: f32, y: f32, rx: f32, ry: f32) {
    let band = 0x23a37d;
    for step in 0..=20 {
        let turn = PI + PI * step as f32 / 20.;
        b.dot(x + turn.cos() * rx, y + turn.sin() * ry, band);
        b.dot(x + turn.cos() * rx, y + turn.sin() * ry - 1., band);
    }
    for side in [-1., 1.] {
        b.oval(x + side * rx, y + 1.5, 2., 3.).fill(ink(band));
    }
}

/// Smaller than headphones: one cup, and a microphone on a wire in front of the mouth.
fn headset(b: &mut Board, x: f32, y: f32, rx: f32, ry: f32) {
    for step in 0..=60 {
        let turn = PI + PI * step as f32 / 60.;
        b.dot(x + turn.cos() * rx, y + turn.sin() * ry, HEADSET);
        b.dot(x + turn.cos() * rx, y + turn.sin() * ry + 1., HEADSET);
    }
    b.oval(x - rx + 0.4, y + 0.6, 2.2, 2.8).fill(ink(HEADSET));
    b.block((x - rx).floor(), y.floor(), 1., 2.).fill(flat(CUP));
    microphone(b, (x - rx + 0.6, y + 3.4), (x - 3.4, y + ry * 0.62));
}

fn microphone(b: &mut Board, from: (f32, f32), to: (f32, f32)) {
    for step in 0..=8 {
        let part = step as f32 / 8.;
        let sag = (part * PI).sin() * 0.9;
        let at = |from: f32, to: f32| from + (to - from) * part;
        b.dot(at(from.0, to.0), at(from.1, to.1) + sag, HEADSET);
    }
    b.block(to.0.floor(), to.1.floor(), 2., 2.).fill(flat(CUP));
}

const HEADSET: u32 = 0x1f2730;
const CUP: u32 = 0x23a37d;

fn shades(b: &mut Board, x: f32, y: f32, half: f32) {
    b.block(x - half - 2., y, half * 2. + 4., 1.)
        .fill(flat(0x101216));
    for side in [-1., 1.] {
        b.block(x + side * half - 2., y, 4., 3.)
            .fill(flat(0x101216));
        b.dot(x + side * half - 1., y + 1., 0x6d7a8c);
    }
}

fn file(b: &mut Board, x: f32, y: f32) {
    b.block(x, y, 8., 9.).fill(flat(0x23a37d));
    b.block(x + 1., y + 1., 6., 7.).fill(flat(0xffffff));
    for row in [2., 4., 6.] {
        b.block(x + 2., y + row, 4., 1.).fill(flat(0x9fb5ad));
    }
}

/// A row of discs that bends as the tail swings.
fn tail(b: &mut Board, kind: Kind, coat: Coat, at: (f32, f32), up: bool, pose: &Pose) {
    let swing = (pose.tail * TAU).sin();
    let count = match kind {
        Kind::Cat => 9,
        Kind::RedPanda => 7,
        _ => 3,
    };
    let mut place = at;
    let mut turn: f32 = if up { -2.3 } else { 0.35 };
    for step in 0..count {
        let part = step as f32 / count as f32;
        let (radius, long, bend, color) = match kind {
            Kind::Cat => (
                1.7 - part * 0.5,
                1.6,
                if up { 0.17 } else { -0.32 },
                coat.fur,
            ),
            Kind::RedPanda => {
                let ring = if step % 2 == 0 { coat.fur } else { coat.light };
                let color = if step == count - 1 { coat.dark } else { ring };
                (
                    2.6 + (part * PI).sin() * 1.3,
                    2.2,
                    if up { 0.1 } else { -0.25 },
                    color,
                )
            }
            _ => (0.9, 1.5, 0.5, if step == 2 { coat.dark } else { coat.fur }),
        };
        b.oval(place.0, place.1, radius, radius).fill(ink(color));
        turn += bend + swing * 0.13 * part;
        place.0 += turn.cos() * long;
        place.1 += turn.sin() * long;
    }
}

fn ear(b: &mut Board, kind: Kind, coat: Coat, at: (f32, f32), side: f32, flat_by: f32) {
    let (x, y) = at;
    match kind {
        Kind::Cat => {
            // Short and wide, with a blunt end.
            let end = (x + side * (0.9 + flat_by * 2.4), y - 4.4 + flat_by * 2.8);
            let (inner, outer) = ((end.0 - side * 1.2, end.1), (end.0 + side * 1.2, end.1));
            let (left, right) = ((x - side * 3.6, y + 1.), (x + side * 3.4, y + 2.6));
            b.corner([left, inner, right])
                .corner([inner, outer, right])
                .fill(ink(coat.fur));
            b.corner([
                (x - side * 1.4, y + 0.6),
                (end.0, end.1 + 1.8),
                (x + side * 1.6, y + 1.6),
            ])
            .fill(flat(PINK));
        }
        Kind::RedPanda => {
            let y = y - 1.5 + flat_by * 2.;
            let x = x + side * (1. + flat_by);
            b.oval(x, y, 3.1, 3.1 - flat_by).fill(ink(coat.light));
            b.oval(x, y + 0.6, 1.4, 1.5 - flat_by).fill(flat(coat.dark));
        }
        _ => {
            // Small tubes that turn.
            let tip = (x + side * (2. + flat_by * 1.5), y - 3.5 + flat_by * 3.);
            b.limb((x, y + 1.), tip, 1.5, 1.7).fill(ink(coat.fur));
            b.dot(tip.0 - 0.5, tip.1, coat.dark);
        }
    }
}

struct Build {
    /// Half the width and height of head and body, seen from the front.
    head: (f32, f32),
    body: (f32, f32),
    /// From the ground to the middle of the head.
    neck: f32,
    /// Half as thick as a leg.
    leg: f32,
    eyes: f32,
    eye: (f32, f32),
}

fn build(kind: Kind) -> Build {
    match kind {
        Kind::RedPanda => Build {
            head: (8.8, 6.6),
            body: (7.6, 7.),
            neck: 18.,
            leg: 2.3,
            eyes: 3.6,
            eye: (2., 2.),
        },
        Kind::Rhino => Build {
            head: (7., 7.6),
            body: (10., 7.4),
            neck: 16.,
            leg: 3.,
            eyes: 4.6,
            eye: (2., 3.),
        },
        _ => Build {
            head: (7.6, 6.),
            body: (6.2, 7.6),
            neck: 19.,
            leg: 1.8,
            eyes: 2.9,
            eye: (2., 3.),
        },
    }
}

/// The head seen from the front, around this place.
fn face(b: &mut Board, kind: Kind, coat: Coat, x: f32, y: f32, pose: &Pose) {
    let it = build(kind);
    let (rx, ry) = it.head;
    let ears = [(-1., pose.ears.0), (1., pose.ears.1)];
    if pose.prop != Prop::Headphones || kind != Kind::Rhino {
        for (side, flat_by) in ears {
            ear(
                b,
                kind,
                coat,
                (x + side * rx * 0.66, y - ry * 0.62),
                side,
                flat_by,
            );
        }
    }
    b.oval(x, y, rx, ry);
    if kind == Kind::RedPanda {
        // Cheeks.
        b.oval(x - 5., y + 2., 4.4, 4.)
            .oval(x + 5., y + 2., 4.4, 4.);
    }
    if kind == Kind::Rhino {
        b.oval(x, y + 4., 5.4, 4.6);
    }
    b.fill(ink(coat.fur));
    let (gx, gy) = (pose.gaze.0 * 0.6, pose.gaze.1 * 0.5);
    match kind {
        Kind::RedPanda => {
            b.oval(x - 6., y + 2.6, 2.6, 2.4)
                .oval(x + 6., y + 2.6, 2.6, 2.4);
            b.oval(x - 3.6, y - 3.2, 1.7, 1.2)
                .oval(x + 3.6, y - 3.2, 1.7, 1.2);
            b.stain(flat(coat.light));
            b.limb((x - 3.4, y + 1.), (x - 4.6, y + 5.), 0.9, 0.9);
            b.limb((x + 3.4, y + 1.), (x + 4.6, y + 5.), 0.9, 0.9);
            b.stain(flat(coat.mark));
            b.oval(x + gx, y + 3.2 + gy, 3., 2.3).fill(flat(coat.light));
            b.block(x + gx - 1., y + 1.6 + gy, 2., 1.).fill(flat(EYE));
        }
        Kind::Rhino => {
            for side in [-1., 1.] {
                b.oval(x + side * 4.6, y - 0.2, 2.4, 2.4);
            }
            b.stain(flat(coat.light));
            // Folds, the broad snout, and the first bit of a horn.
            b.block(x - 2., y - 4.4, 4., 1.).stain(flat(coat.dark));
            b.oval(x + gx, y + 5.4 + gy, 4.6, 3.).fill(ink(coat.light));
            b.dot(x + gx - 2.5, y + 5. + gy, coat.dark);
            b.dot(x + gx + 1.5, y + 5. + gy, coat.dark);
            b.corner([
                (x + gx - 2., y + 2.6 + gy),
                (x + gx, y - 3. + gy),
                (x + gx + 2., y + 2.6 + gy),
            ])
            .fill(ink(coat.mark));
        }
        _ => {
            for step in [-2., 0., 2.] {
                b.block(x + step - 0.5, y - 5.5, 1., 2.);
            }
            b.stain(flat(coat.dark));
            b.block(x - 7.5, y + 0.5, 2., 1.)
                .block(x + 5.5, y + 0.5, 2., 1.);
            b.stain(flat(coat.dark));
            b.oval(x + gx, y + 3. + gy, 3.4, 2.2).fill(flat(coat.light));
            b.block(x + gx - 1., y + 1.4 + gy, 2., 1.).fill(flat(PINK));
        }
    }
    if pose.prop == Prop::Shades {
        shades(b, x, y - 1., it.eyes);
    } else {
        for side in [-1., 1.] {
            let left = x + side * it.eyes - it.eye.0 / 2.;
            eye(b, left, y - it.eye.1 / 2., it.eye, pose, EYE);
        }
    }
    let low = if kind == Kind::Rhino { 6.6 } else { 3.6 };
    mouth(b, x + gx, y + low + gy, pose, EYE);
    if pose.prop == Prop::Headphones {
        headphones(b, x, y - 1., rx + 0.8, ry + 1.6);
    }
    if pose.prop == Prop::Headset {
        headset(b, x, y, rx + 0.4, ry + 0.6);
    }
}

fn front(b: &mut Board, kind: Kind, coat: Coat, pose: &Pose) {
    let it = build(kind);
    let held = pose.stance == Stance::Held;
    let rear = pose.stance == Stance::Rear;
    let lift = match (held, rear) {
        (true, _) => 5.,
        (_, true) => 3.5,
        _ => 0.,
    };
    let (rx, ry) = it.body;
    let air = pose.breath * 0.7;
    let middle = GROUND - ry - lift * 0.8 + 0.4;
    let swing = (pose.tail * TAU).sin();
    if kind == Kind::Rhino {
        tail(b, kind, coat, (X + rx - 0.5, middle + 1.), false, pose);
    } else {
        tail(
            b,
            kind,
            coat,
            (X + rx - 1., GROUND - 3. - lift * 0.4),
            false,
            pose,
        );
    }
    // Back legs.
    let toes = if kind == Kind::Cat {
        coat.light
    } else {
        coat.dark
    };
    let skin = if kind == Kind::RedPanda {
        coat.dark
    } else {
        coat.fur
    };
    for side in [-1., 1.] {
        let hang = if held { swing * side } else { 0. };
        let foot = (X + side * (rx - 1.8) + hang, GROUND - 1.6);
        if held || rear {
            b.limb(
                (X + side * (rx - 3.), middle + ry - 2.5),
                foot,
                it.leg + 0.4,
                it.leg,
            )
            .fill(ink(skin));
        } else {
            b.oval(X + side * (rx - 0.6), GROUND - 2.3, it.leg + 1.2, 2.3)
                .fill(ink(skin));
        }
    }
    b.oval(X, middle, rx + air * 0.6, ry + air * 0.5)
        .fill(ink(coat.fur));
    match kind {
        Kind::RedPanda => {
            b.oval(X, middle + 1.5, rx - 2.4, ry - 1.6)
                .stain(flat(coat.dark));
        }
        Kind::Rhino => {
            b.oval(X, middle + 2.4, rx - 3.6, ry - 2.6)
                .stain(flat(coat.light));
            for side in [-1., 1.] {
                b.limb(
                    (X + side * 6.6, middle - 5.),
                    (X + side * 8., middle + 5.),
                    0.6,
                    0.6,
                );
            }
            b.stain(flat(coat.dark));
        }
        _ => {
            b.oval(X, middle + 0.6, rx - 2.8, ry - 1.8)
                .stain(flat(coat.light));
            for row in [-1., 2.] {
                b.block(X - rx, middle + row, 2., 1.)
                    .block(X + rx - 2., middle + row, 2., 1.);
            }
            b.stain(flat(coat.dark));
        }
    }
    let head = (
        X + pose.head.0,
        GROUND - it.neck - lift + pose.head.1 - air * 0.6,
    );
    if kind == Kind::Cat {
        b.block(X - 4.5, head.1 + 5.2, 9., 1.6)
            .fill(flat(coat.mark));
    }
    // Front legs: on the ground, in the air, or one at the face.
    let paws = |b: &mut Board, side: f32| {
        let shoulder = (X + side * (rx - 3.4), middle - 1.5);
        let up = rear || (side > 0. && pose.paw > 0.);
        let to = if rear {
            (X + side * (rx + 2.6), head.1 - 1. + swing * side * 1.4)
        } else if up {
            let part = pose.paw;
            (
                X + side * (rx - 2.8) - part * 1.2,
                GROUND - 1.6 + (head.1 + 4. - GROUND + 1.6) * part,
            )
        } else if held {
            (X + side * (rx - 2.4) - swing * side, middle + 4.5)
        } else {
            (X + side * (rx - 3.4), GROUND - 1.3)
        };
        b.limb(shoulder, to, it.leg, it.leg).fill(ink(skin));
        b.oval(to.0, to.1 + 0.3, it.leg + 0.3, 1.4).fill(ink(toes));
    };
    if pose.prop == Prop::File && !rear && !held {
        // It guards it.
        file(b, X - rx - 6., GROUND - 9.);
    }
    let raised = rear || pose.paw > 0.;
    if raised {
        paws(b, -1.);
        face(b, kind, coat, head.0, head.1, pose);
        paws(b, 1.);
    } else {
        paws(b, -1.);
        paws(b, 1.);
        face(b, kind, coat, head.0, head.1, pose);
    }
    if kind == Kind::Cat && !raised {
        b.oval(X, head.1 + 7.4, 1.1, 1.1).fill(flat(0xf0c95a));
    }
}

/// Seen from its right side, on the move.
fn side(b: &mut Board, kind: Kind, coat: Coat, pose: &Pose) {
    let (long, thick, legs, head) = match kind {
        Kind::RedPanda => (8., 5.4, 5.5, (6.2, 5.2)),
        Kind::Rhino => (8.5, 6.8, 5.5, (6., 4.8)),
        _ => (8.5, 4.3, 8., (5.4, 4.6)),
    };
    let leap = pose.stance == Stance::Leap;
    let stretch = pose.stance == Stance::Stretch;
    let phase = match pose.stance {
        Stance::Walk(phase) => phase * TAU,
        _ => 0.,
    };
    let bob = if leap {
        -3.
    } else {
        -(phase * 2.).sin().abs() * if kind == Kind::Rhino { 1.4 } else { 0.8 }
    };
    let back = X - 5.;
    let hip = (back - long / 2., GROUND - legs - thick * 0.55 + bob);
    let chest_y = if stretch { hip.1 + legs * 0.6 } else { hip.1 };
    let chest = (back + long / 2. + 1., chest_y);
    tail(b, kind, coat, (hip.0 - thick * 0.8, hip.1 - 1.), true, pose);
    let skin = if kind == Kind::RedPanda {
        coat.dark
    } else {
        coat.fur
    };
    let toes = if kind == Kind::Cat {
        coat.light
    } else {
        coat.dark
    };
    let leg_width = build(kind).leg;
    let leg = |b: &mut Board, from: (f32, f32), turn: f32, far: bool| {
        let (dx, up) = if leap {
            (if from.0 > X - 5. { 5. } else { -5. }, 1.5)
        } else if stretch {
            (if from.0 > X - 5. { 6. } else { 0. }, 0.)
        } else {
            (
                (phase + turn).sin() * 3.6,
                (phase + turn).cos().max(0.) * 1.8,
            )
        };
        let foot = (from.0 + dx, GROUND - 1.3 - up + if leap { bob } else { 0. });
        let shade = if far {
            Ink {
                is_flat: true,
                ..ink(coat.dark)
            }
        } else {
            ink(skin)
        };
        b.limb(
            (from.0, from.1 + 1.),
            foot,
            leg_width + 0.3,
            leg_width - 0.2,
        )
        .fill(shade);
        if !far {
            b.oval(foot.0 + 0.6, foot.1 + 0.3, leg_width + 0.4, 1.2)
                .fill(ink(toes));
        }
    };
    leg(b, (hip.0 + 2., hip.1), PI, true);
    leg(b, (chest.0 + 0.5, chest.1), PI * 0.5, true);
    b.limb(
        hip,
        chest,
        thick,
        thick * if kind == Kind::Rhino { 1.05 } else { 0.95 },
    )
    .fill(ink(coat.fur));
    match kind {
        Kind::RedPanda => {
            b.limb((hip.0, hip.1 + 4.), (chest.0, chest.1 + 4.), 1.8, 1.8)
                .stain(flat(coat.dark));
        }
        Kind::Rhino => {
            // The plates of its armour.
            for x in [hip.0 + 1., chest.0 - 2.] {
                b.limb((x, hip.1 - 7.), (x - 1.4, hip.1 + 5.), 0.6, 0.6);
            }
            b.stain(flat(coat.dark));
            b.limb((hip.0, hip.1 + 5.6), (chest.0, chest.1 + 5.6), 1., 1.);
            b.stain(flat(coat.light));
        }
        _ => {
            for step in 0..4 {
                let x = hip.0 - 1. + step as f32 * 3.;
                b.block(x, hip.1 - 4.5, 1., 4.);
            }
            b.stain(flat(coat.dark));
            b.limb((hip.0, hip.1 + 3.8), (chest.0, chest.1 + 3.8), 1.2, 1.2)
                .stain(flat(coat.light));
        }
    }
    leg(b, (hip.0 - 0.5, hip.1), 0., false);
    leg(b, (chest.0 - 1., chest.1), PI * 1.5, false);

    let (hx, hy) = (
        chest.0 + thick * 0.6 + head.0 * 0.62 + pose.head.0,
        chest.1 - thick * 0.62 - if kind == Kind::Rhino { -1. } else { 2.2 } + pose.head.1,
    );
    ear(
        b,
        kind,
        coat,
        (hx + 1.6, hy - head.1 * 0.62),
        1.,
        pose.ears.1,
    );
    b.oval(hx, hy, head.0, head.1);
    match kind {
        Kind::Rhino => {
            b.limb((hx, hy + 0.6), (hx + 5.4, hy + 1.8), 4., 3.2)
                .fill(ink(coat.fur));
            b.oval(hx + 6.4, hy + 2.6, 2.2, 2.4).stain(flat(coat.light));
            b.corner([(hx + 4.4, hy - 1.), (hx + 8.2, hy - 5.6), (hx + 8., hy)])
                .fill(ink(coat.mark));
            b.dot(hx + 7., hy + 2., coat.dark);
        }
        Kind::RedPanda => {
            b.fill(ink(coat.fur));
            b.oval(hx + 1., hy + 2.4, 2.4, 2.);
            b.oval(hx + 3., hy - 2.8, 1.4, 1.);
            b.stain(flat(coat.light));
            b.oval(hx + 5., hy + 1.8, 2.6, 2.).fill(flat(coat.light));
            b.block(hx + 6.4, hy + 0.4, 1.6, 1.4).fill(flat(EYE));
        }
        _ => {
            b.fill(ink(coat.fur));
            b.block(hx - 1., hy - 4.2, 1., 2.)
                .block(hx + 1.5, hy - 4.2, 1., 2.);
            b.block(hx - 4., hy, 2., 1.).stain(flat(coat.dark));
            b.oval(hx + 3.8, hy + 2., 2.6, 1.8).fill(flat(coat.light));
            b.dot(hx + 5.6, hy + 0.8, PINK);
            b.dot(hx + 4.6, hy + 0.8, PINK);
        }
    }
    ear(
        b,
        kind,
        coat,
        (hx - head.0 * 0.45, hy - head.1 * 0.55),
        -1.,
        pose.ears.0,
    );
    if pose.prop == Prop::Shades {
        b.block(hx, hy - 1.6, 5., 3.).fill(flat(0x101216));
        b.block(hx - 4., hy - 1.6, 4., 1.).fill(flat(0x101216));
        b.dot(hx + 1., hy - 0.6, 0x6d7a8c);
    } else {
        eye(b, hx + 1.8, hy - 1.4, (2., 2.), pose, EYE);
    }
    mouth(b, hx + 3.6, hy + 3., pose, EYE);
    if kind == Kind::Cat {
        b.limb((hx - 4.2, hy + 3.), (hx + 0.4, hy + 5.2), 0.9, 0.9)
            .fill(flat(coat.mark));
    }
    if pose.prop == Prop::Headset {
        // Seen from the side: over the head to the cup on the ear, and on to the mouth.
        let (cup, top) = ((hx - 1.6, hy + 0.6), hy - head.1 - 0.4);
        b.limb((hx - 1.6, top), cup, 0.6, 0.6).fill(flat(HEADSET));
        b.oval(cup.0, cup.1, 1.8, 2.2).fill(ink(HEADSET));
        b.dot(cup.0, cup.1, CUP);
        microphone(
            b,
            (cup.0, cup.1 + 2.),
            (hx + head.0 * 0.6, hy + head.1 * 0.8),
        );
    }
    if pose.prop == Prop::File {
        file(
            b,
            hx + head.0 + if kind == Kind::Rhino { 1.4 } else { 0. },
            hy + 0.6,
        );
    }
}

fn curled(b: &mut Board, kind: Kind, coat: Coat, pose: &Pose) {
    let (rx, ry) = match kind {
        Kind::Rhino => (12.5, 7.2),
        Kind::RedPanda => (11., 6.4),
        _ => (10.5, 5.6),
    };
    let air = pose.breath * 0.9;
    let y = GROUND - ry + 0.4;
    b.oval(X, y - air * 0.4, rx, ry + air * 0.6)
        .fill(ink(coat.fur));
    match kind {
        Kind::Cat => {
            for step in 0..3 {
                b.block(X + 1. + step as f32 * 3., y - ry, 1., 4.);
            }
            b.stain(flat(coat.dark));
        }
        Kind::Rhino => {
            for x in [X + 1., X + 7.] {
                b.limb((x, y - 8.), (x + 1.4, y + 5.), 0.6, 0.6);
            }
            b.stain(flat(coat.dark));
        }
        _ => {}
    }
    let head = (
        X - rx * 0.62,
        GROUND - build(kind).head.1 * 0.78 + pose.head.1,
    );
    let asleep = Pose {
        eyes: if pose.eyes == Eyes::Open {
            Eyes::Closed
        } else {
            pose.eyes
        },
        ..*pose
    };
    face(b, kind, coat, head.0, head.1, &asleep);
    // The tail lies around it.
    match kind {
        Kind::Cat => {
            b.limb((X + rx - 1., GROUND - 3.), (X - 1., GROUND - 1.6), 1.6, 1.5)
                .fill(ink(coat.fur));
            b.oval(X - 1., GROUND - 1.6, 1.6, 1.5).fill(ink(coat.light));
        }
        Kind::RedPanda => {
            for step in 0..6 {
                let ring = if step % 2 == 0 { coat.fur } else { coat.light };
                let color = if step == 5 { coat.dark } else { ring };
                let x = X + rx - 1. - step as f32 * 2.3;
                b.oval(x, GROUND - 3., 2.4, 2.9).fill(ink(color));
            }
        }
        _ => {}
    }
}

/// The rhino is always seen in three-quarter view, from its right side: that way its
/// horn breaks the outline in every posture.
fn rhino(b: &mut Board, coat: Coat, pose: &Pose) {
    // Middle of the hip and of the chest, and where the head is from there.
    let bend = pose.breath * 0.5;
    let phase = match pose.stance {
        Stance::Walk(phase) => phase * TAU,
        _ => 0.,
    };
    let bob = (phase * 2.).sin().abs() * 1.2;
    let (hip, chest, head) = match pose.stance {
        Stance::Sleep => ((14.5, 27.), (22., 27.2), (10., -0.6)),
        Stance::Rear => ((16., 24.), (21.5, 17.5), (7.6, -4.4)),
        Stance::Held => ((15., 17.5), (22., 16.5), (9.4, -1.)),
        Stance::Leap => ((13.5, 20.), (22.5, 18.), (9.6, -2.)),
        Stance::Stretch => ((14., 20.), (22., 25.), (10., -1.4)),
        _ => ((14.5, 23.2 - bob), (22., 22.9 - bob), (9.4, -3.2)),
    };
    let (rh, rc) = (8.2 + bend, 8.6 + bend);
    let swing = (pose.tail * TAU).sin();
    // Tail.
    let root = (hip.0 - rh + 1., hip.1 - 2.);
    let tip = (root.0 - 2.2, root.1 + 4. + swing * 2.6);
    b.limb(root, tip, 0.9, 0.8).fill(flat(coat.dark));

    let far = Ink {
        is_flat: true,
        ..ink(coat.dark)
    };
    let leg = |b: &mut Board, from: (f32, f32), foot: (f32, f32), shade: Ink| {
        b.limb(from, foot, 3.6, 2.7).fill(shade);
        if !shade.is_flat {
            for toe in [-1.5, 0.5] {
                b.block(foot.0 + toe, foot.1 + 1.5, 1., 1.)
                    .stain(flat(coat.light));
            }
        }
    };
    let floor = GROUND - 2.5;
    // From the hip or the chest: the foot of a leg.
    let step = |x: f32, turn: f32| {
        let lift = (phase + turn).cos().max(0.) * 2.;
        let is_walking = matches!(pose.stance, Stance::Walk(_));
        let part = if is_walking { 1. } else { 0. };
        (x + (phase + turn).sin() * 3. * part, floor - lift * part)
    };
    let feet = match pose.stance {
        Stance::Sleep => None,
        Stance::Rear => {
            let wave = swing * 1.2;
            Some([
                (13., floor),
                (20.5, floor),
                (30., 21. + wave),
                (31.5, 25. - wave),
            ])
        }
        Stance::Held => {
            let hang = swing * 1.2;
            Some([
                (12. + hang, 28.5),
                (17. - hang, 29.),
                (23. + hang, 28.5),
                (28. - hang, 28.),
            ])
        }
        Stance::Leap => Some([(7.5, 27.5), (10.5, 28.5), (29., 26.5), (32., 25.5)]),
        Stance::Stretch => Some([(12., floor), (17., floor), (28., floor), (32.5, floor)]),
        _ => {
            let up = pose.paw * 5.;
            let raised = step(26., PI * 1.5);
            Some([
                step(13.5, PI),
                step(9.8, 0.),
                step(22., PI * 0.5),
                (raised.0 + up * 0.5, raised.1 - up),
            ])
        }
    };
    if let Some([back, _, front, _]) = feet {
        leg(b, (hip.0 + 2.5, hip.1 + 2.), back, far);
        leg(b, (chest.0 + 1., chest.1 + 2.), front, far);
    }
    b.limb(hip, chest, rh, rc);
    if pose.stance == Stance::Sleep {
        b.oval(19., GROUND - 3.6, 12.5, 4.);
    }
    b.fill(ink(coat.fur));
    // Where the plates of its armour meet, each with light on its edge.
    let (dx, dy) = (chest.0 - hip.0, chest.1 - hip.1);
    let long = (dx * dx + dy * dy).sqrt().max(1.);
    let (ux, uy) = (dx / long, dy / long);
    for (at, bow) in [(0.12, 2.2), (0.92, 2.4)] {
        let (x, y) = (hip.0 + dx * at, hip.1 + dy * at);
        for shine in [true, false] {
            let color = if shine { coat.light } else { coat.dark };
            for part in -7..=6 {
                let along = part as f32 / 7.;
                let out = bow * (1. - along * along) - if shine { 1. } else { 0. };
                let down = along * 7.2;
                let place = (x + ux * out - uy * down, y + uy * out + ux * down);
                b.block(place.0.floor(), place.1.floor(), 1., 1.);
            }
            b.stain(flat(color));
        }
    }
    if let Some([_, back, _, front]) = feet {
        leg(b, (hip.0 - 1.5, hip.1 + 2.4), back, ink(coat.fur));
        leg(b, (chest.0 + 0.5, chest.1 + 2.6), front, ink(coat.fur));
    } else {
        for x in [11., 25.] {
            b.limb((x, floor), (x + 4.5, floor + 0.4), 2.2, 2.)
                .fill(ink(coat.fur));
        }
    }
    rhino_head(
        b,
        coat,
        chest.0 + head.0 + pose.head.0,
        chest.1 + head.1 + pose.head.1 - bend,
        pose,
    );
    if pose.prop == Prop::File {
        if matches!(pose.stance, Stance::Walk(_)) {
            file(b, chest.0 + 17., chest.1 + 3.);
        } else {
            file(b, 0., GROUND - 9.);
        }
    }
}

fn rhino_head(b: &mut Board, coat: Coat, x: f32, y: f32, pose: &Pose) {
    let ear = |b: &mut Board, at: (f32, f32), flat_by: f32, side: f32| {
        let (x, y) = (at.0 + side * flat_by * 1.4, at.1 + flat_by * 2.2);
        b.oval(x, y, 2.3, 2.4 - flat_by * 0.9).fill(ink(coat.fur));
        b.oval(x + 0.3, y + 0.3, 1., 1.1 - flat_by * 0.4)
            .fill(flat(coat.dark));
    };
    ear(b, (x + 2.4, y - 7.), pose.ears.1, 1.);
    // Skull, and the long snout with its square end.
    b.oval(x, y, 6.6, 6.2)
        .limb((x + 1., y + 1.6), (x + 7.2, y + 3.4), 5., 3.7);
    b.fill(ink(coat.fur));
    b.oval(x + 9., y + 4.8, 2.6, 2.6).stain(flat(coat.light));
    // One fold behind the jaw.
    for (dx, dy) in [(-3.4, 1.4), (-3.4, 2.4), (-2.4, 3.4), (-1.4, 4.4)] {
        b.block((x + dx).floor(), (y + dy).floor(), 1., 1.);
    }
    b.stain(flat(coat.dark));
    // The horn stands at the end of the snout, with air between it and the forehead.
    b.limb((x + 9., y + 0.6), (x + 9.3, y - 7.4), 2.7, 0.7)
        .fill(ink(coat.mark));
    b.dot(x + 9.4, y + 4., coat.dark);
    ear(b, (x - 3.6, y - 6.2), pose.ears.0, -1.);
    if pose.prop == Prop::Shades {
        shades(b, x + 2., y - 1.6, 2.4);
    } else {
        for at in [-1., 3.] {
            eye(b, x + at, y - 2.2, (2., 3.), pose, EYE);
        }
    }
    mouth(b, x + 6., y + 6., pose, EYE);
    if pose.prop == Prop::Headphones {
        headphones(b, x - 0.6, y - 1., 6.8, 6.6);
    }
    if pose.prop == Prop::Headset {
        headset(b, x - 0.6, y - 1., 6.8, 6.6);
    }
}

fn owl(b: &mut Board, coat: Coat, pose: &Pose) {
    let is_asleep = pose.stance == Stance::Sleep && pose.eyes == Eyes::Open;
    let pose = &Pose {
        eyes: if is_asleep { Eyes::Closed } else { pose.eyes },
        ..*pose
    };
    let flap = (pose.tail * TAU).sin();
    let flies = matches!(pose.stance, Stance::Walk(_) | Stance::Leap | Stance::Held);
    let sleeps = pose.stance == Stance::Sleep;
    let air = pose.breath * 0.7;
    let ground = if flies { GROUND - 4. } else { GROUND };
    let squat = if sleeps { 2.5 } else { 0. };
    let y = ground - 9.4 + squat * 0.6;
    if flies {
        for side in [-1., 1.] {
            b.limb((X + side * 2.5, y + 7.), (X + side * 3., y + 11.), 0.8, 0.7)
                .fill(flat(coat.mark));
        }
    } else if !sleeps {
        for side in [-1., 1.] {
            b.block(X + side * 3. - 1.5, GROUND - 2., 3., 2.)
                .fill(ink(coat.mark));
        }
    }
    // Tail feathers.
    b.limb((X, y + 6.), (X - 1., ground - 0.8), 2.6, 2.)
        .fill(ink(coat.dark));
    b.oval(X, y, 8.2 + air * 0.6, 8.4 - squat * 0.5 + air * 0.3)
        .fill(ink(coat.fur));
    b.oval(X, y + 1.6, 5.4, 5.8).stain(flat(coat.light));
    for (row, xs) in [
        (0., [-2., 2., 9.]),
        (2.4, [-3.5, 0., 3.5]),
        (4.8, [-2., 2., 9.]),
    ] {
        for x in xs {
            b.block(X + x - 0.5, y + row, 1.6, 1.);
        }
    }
    b.stain(flat(coat.fur));
    let up = pose.stance == Stance::Rear;
    for side in [-1., 1.] {
        let tip = match (flies, up) {
            (true, _) => (X + side * 16., y - 1. - flap * 7.),
            (_, true) => (X + side * 13., y - 9. + flap),
            _ => (X + side * (7.4 + pose.paw * 3.), y + 5. - pose.paw * 4.),
        };
        let root = (X + side * 6.4, y - 2.6);
        b.limb(root, tip, 3.2, if flies || up { 1.4 } else { 1.8 })
            .fill(ink(coat.dark));
    }
    let (hx, hy) = (
        X + pose.head.0,
        y - 9.6 + squat * 0.8 + pose.head.1 - air * 0.5,
    );
    for (side, flat_by) in [(-1., pose.ears.0), (1., pose.ears.1)] {
        b.corner([
            (hx + side * 2., hy - 4.6),
            (hx + side * (8. + flat_by), hy - 8.8 + flat_by * 4.),
            (hx + side * 7., hy - 1.),
        ])
        .fill(ink(coat.dark));
    }
    b.oval(hx, hy, 8.4, 6.6).fill(ink(coat.fur));
    let turned = pose.gaze.0 * 1.2;
    for side in [-1., 1.] {
        b.oval(hx + turned + side * 3.4, hy + 0.4, 3.8, 3.8)
            .fill(ink(coat.light));
    }
    b.corner([
        (hx + turned - 1.4, hy + 1.),
        (hx + turned, hy + 4.4),
        (hx + turned + 1.4, hy + 1.),
    ])
    .fill(flat(coat.mark));
    match pose.prop {
        Prop::Shades => shades(b, hx + turned, hy - 1., 3.4),
        _ => {
            for side in [-1., 1.] {
                let at = hx + turned + side * 3.4 - 1.5;
                if !matches!(pose.eyes, Eyes::Closed | Eyes::Happy) {
                    b.oval(at + 1.5, hy + 0.4, 2.5, 2.5).fill(flat(coat.mark));
                }
                eye(b, at, hy - 1.1, (3., 3.), pose, coat.dark);
            }
        }
    }
    if let Mouth::Yawn(open) = pose.mouth {
        b.oval(hx + turned, hy + 4. + open, 1.4, 0.6 + open * 1.4)
            .fill(flat(0x7a2f3a));
    }
    match pose.prop {
        Prop::Headphones => headphones(b, hx, hy - 1., 9., 7.4),
        Prop::Headset => headset(b, hx, hy - 0.4, 8.6, 6.8),
        Prop::File => file(b, X - 4., GROUND - 9.),
        _ => {}
    }
}
