//! What a companion does, and when.
//!
//! This file has no timers and no windows. [`Companion::step`] says when it wants to be
//! called again, and that is seldom while nothing happens: life comes in short bursts
//! with long pauses. Lengths are in sprite pixels, times count from the start of dash.

use std::{
    hash::{BuildHasher, RandomState},
    ops::Range,
    rc::Rc,
    time::Duration,
};

use tabs::TabId;

use super::{
    body::{self, Coat, Eyes, Kind, Mouth, Pose, Prop, Stance},
    pixels::{Run, WIDTH},
};

const NAP: Duration = Duration::from_secs(30);
/// Pictures change this often while it does something in one place.
const BEAT: Duration = Duration::from_millis(80);
/// The same for what it does by itself, which should cost next to nothing.
const CALM_BEAT: Duration = Duration::from_millis(125);
/// From one song beat to the next, and how many before it only listens.
const NOD: Duration = Duration::from_millis(650);
const NODS: u32 = 8;
const NOD_REST: Range<f32> = 6. ..16.;
/// Within a burst of life, between two bursts, and between strolls. In seconds.
const SOON: Range<f32> = 0.8..3.6;
const LATER: Range<f32> = 9. ..38.;
const STROLL: Range<f32> = 140. ..330.;
/// Without company it falls asleep this fast when it is its time to sleep.
const SLEEPY: Duration = Duration::from_secs(120);
/// How long it waits at a heavy tab for an answer.
const PATIENCE: Duration = Duration::from_secs(45);
/// Eyes stay on a pointer that has stopped for this long.
const GAZE: Duration = Duration::from_millis(2600);
/// In sprite pixels: how far it sees, and how fast is a fright and not a stroke.
const SIGHT: f32 = 90.;
const FRIGHT: f32 = 850.;
const STROKE: f32 = 260.;
/// Between two times that it perks up.
const PERK_AGAIN: Duration = Duration::from_millis(2500);
/// Nobody waits longer than this for it to come, in seconds.
pub const HURRY: f32 = 0.8;
/// How much faster it runs than it walks.
const RUN: f32 = 1.9;
const HALF: f32 = WIDTH as f32 / 2.;
/// Its middle stays this far from the ends of its place, at least.
pub const SIDE: f32 = 17.;

/// The big picture: what dash is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    /// Brings a file, or guards it while it still arrives.
    Fetching(u32),
    /// Sits at the tab that uses the most memory.
    Caring(TabId),
    Listening,
    Offline,
    /// On this tab, or on the ledge if there is no room.
    Napping(TabId),
    /// It helps an agent, in the agent's window.
    Helping(Job),
    Idle,
}

/// What an agent is doing right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    Working,
    /// It waits for a page, or for the agent's next step.
    Thinking,
    /// Something failed, or only the user can go on.
    Worried,
}

/// Something that dash tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    DownloadStarted,
    /// Whether the file arrived.
    DownloadEnded(bool),
    DownloadsLost,
    Playing(bool),
    Offline(bool),
    /// The files come quickly.
    Quick(bool),
    TabSlept(TabId),
    TabWoke(TabId),
    HeavyTab(TabId),
    /// The heavy tab was dealt with, or is gone.
    HeavyTabSettled,
    /// Some work of the user or of dash is done.
    TaskDone,
    AllTabsClosed,
    /// The user looks at another theme.
    Curious,
    Job(Job),
    /// The agent has finished, well or not.
    JobEnded(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Small {
    Ponder,
    Blink,
    TwoBlinks,
    SlowBlink,
    Ear(bool),
    Tail,
    Breathe,
    Look(i8, i8),
    Tilt(bool),
    Yawn,
    Stretch,
    Groom,
    Rise,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Feeling {
    Perk,
    Enjoy,
    Fright,
    Poke,
    Cheer,
    Land,
    Wake,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Still,
    Small(Small),
    Feel(Feeling, u8),
    Go { from: (f32, f32), to: (f32, f32) },
    Held,
    Fall { from: f32 },
}

/// Where it lives right now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    /// Its middle stays this far from both ends.
    pub side: f32,
    pub width: f32,
    /// How high it can be lifted.
    pub height: f32,
    /// Windows shows few animations, so there are only still pictures.
    pub still: bool,
    /// Where it stands when its file is above the downloads button. `None` if the
    /// button is elsewhere: then it goes as far as it can.
    pub drop: Option<f32>,
    /// The place in the row of the tab that it wants to sit at: middle and height.
    pub perch: Option<(f32, f32)>,
    /// One pixel of the picture is one of the screen here.
    pub tiny: bool,
}

/// When to call `step` again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Next {
    Never,
    /// It moves, so with the next frame of the window.
    Frame,
    After(Duration),
}

/// One drawing of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picture {
    pub kind: Kind,
    pub coat: Coat,
    pub pose: Pose,
    /// Its middle, and how far its feet are above the ground.
    pub x: f32,
    pub up: f32,
    pub mirrored: bool,
    /// Half the size, for the row of a tab.
    pub small: bool,
}

impl Picture {
    /// The same one in the air, on its way to another place.
    pub fn leaping(mut self, left: bool) -> Self {
        self.pose.stance = Stance::Leap;
        self.pose.eyes = Eyes::Open;
        self.pose.head = (0., 0.);
        self.pose.gaze = (0., 0.);
        self.mirrored = left && self.kind != Kind::Owl;
        self
    }
}

pub struct Companion {
    pub kind: Kind,
    pub coat: usize,
    pub name: String,
    private: bool,

    downloads: u32,
    /// The files come quickly, so it runs. And it has not shown that yet.
    quick: bool,
    lap: bool,
    /// It runs on this way.
    runs: bool,
    /// Files that have arrived and are still to be handed over.
    arrived: u32,
    handed_over: u32,
    playing: bool,
    offline: bool,
    nap: Option<(TabId, Duration)>,
    heavy: Option<(TabId, Duration)>,
    heavy_ignored: bool,
    job: Option<Job>,
    headset: bool,
    /// It is night, and nobody has touched the PC for a while.
    night: bool,
    away: bool,
    /// The last time that anybody was there for it.
    company: Duration,

    /// What is on screen. It lags behind the facts while dash is not focused.
    mood: Mood,
    act: Act,
    since: Duration,
    x: f32,
    up: f32,
    left: bool,
    small: bool,
    /// It is drawn at the smallest size.
    tiny: bool,
    asleep: bool,
    with_file: bool,
    beat: u32,
    beat_at: Duration,

    /// The pointer, from its middle: x to the right, y up.
    pointer: Option<(f32, f32)>,
    pointer_at: Duration,
    /// Something in its place that it looks at, and until when.
    watched: Option<((f32, f32), Duration)>,
    /// Where it was asked to go.
    sent: Option<f32>,
    over: bool,
    stroked: f32,
    calm_until: Duration,
    /// Until the next of these, it does not perk up again.
    perk_at: Duration,

    burst: u32,
    life_at: Duration,
    stroll_at: Duration,
    /// The last variation of each feeling, so that none comes twice in a row.
    last: [u8; 7],
    random: u64,
    drawn: Option<(Kind, Coat, Pose, Rc<Vec<Run>>)>,
}

fn secs(seconds: f32) -> Duration {
    Duration::from_secs_f32(seconds.max(0.))
}

fn ease(part: f32) -> f32 {
    let part = part.clamp(0., 1.);
    part * part * (3. - 2. * part)
}

/// Up and down again.
fn hill(part: f32) -> f32 {
    (part.clamp(0., 1.) * std::f32::consts::PI).sin()
}

impl Kind {
    /// What it does by itself, and how much it likes it.
    fn habits(self) -> &'static [(Small, u32)] {
        use Small::*;
        match self {
            Self::Cat => &[
                (Blink, 4),
                (SlowBlink, 4),
                (Tail, 5),
                (Ear(false), 2),
                (Ear(true), 2),
                (Look(-1, 0), 2),
                (Look(1, 0), 2),
                (Look(1, -1), 1),
                (Breathe, 3),
                (Groom, 4),
                (Yawn, 1),
                (Stretch, 2),
            ],
            Self::RedPanda => &[
                (Blink, 5),
                (TwoBlinks, 3),
                (Tail, 4),
                (Ear(false), 2),
                (Ear(true), 2),
                (Look(-1, -1), 2),
                (Look(1, -1), 2),
                (Look(0, 1), 1),
                (Tilt(false), 3),
                (Tilt(true), 3),
                (Breathe, 2),
                (Groom, 2),
                (Yawn, 2),
                (Rise, 3),
            ],
            Self::Rhino => &[
                (Blink, 5),
                (SlowBlink, 2),
                (Ear(false), 5),
                (Ear(true), 5),
                (Tail, 3),
                (Look(-1, 0), 2),
                (Look(1, 0), 2),
                (Look(0, 1), 2),
                (Breathe, 5),
                (Yawn, 1),
                (Stretch, 1),
                (Rise, 1),
            ],
            Self::Owl => &[
                (Blink, 3),
                (TwoBlinks, 3),
                (SlowBlink, 5),
                (Look(-1, 0), 4),
                (Look(1, 0), 4),
                (Look(-1, -1), 2),
                (Tilt(false), 5),
                (Tilt(true), 5),
                (Breathe, 3),
                (Groom, 2),
                (Yawn, 1),
                (Stretch, 1),
            ],
        }
    }

    /// How long it needs for this way.
    fn way_time(self, way: f32, climbs: bool) -> f32 {
        let time = match self {
            // Slinks, and is in no hurry.
            Self::Cat => 0.35 + way / 46.,
            // Trots, and stops once to see where it is.
            Self::RedPanda => 0.55 + way / 42.,
            // Needs a moment to get going.
            Self::Rhino => 0.5 + way / 62.,
            Self::Owl => 0.45 + way / 80.,
        };
        if climbs { time.min(0.9) } else { time }
    }

    /// How much of the way it has done after this part of the time.
    fn progress(self, part: f32, climbs: bool) -> f32 {
        match self {
            Self::RedPanda if !climbs => {
                // A stumble a little after the middle.
                let (before, after) = (0.52, 0.66);
                if part < before {
                    ease(part / before) * 0.6
                } else if part < after {
                    0.6
                } else {
                    0.6 + ease((part - after) / (1. - after)) * 0.4
                }
            }
            Self::Rhino if !climbs => {
                // Slow at first, then nothing stops it, and it slides to a halt.
                let run = part.clamp(0., 1.);
                1. - (1. - run.powf(1.7)).powf(1.5)
            }
            _ => ease(part),
        }
    }
}

impl Small {
    fn time(self) -> f32 {
        match self {
            Self::Blink => 0.16,
            Self::TwoBlinks => 0.48,
            Self::SlowBlink => 0.9,
            Self::Ear(_) => 0.34,
            Self::Tail => 1.9,
            Self::Breathe => 2.8,
            Self::Look(..) => 1.7,
            Self::Tilt(_) => 1.5,
            Self::Yawn => 1.7,
            Self::Stretch => 1.9,
            Self::Groom => 2.6,
            Self::Rise => 1.6,
            Self::Ponder => 2.4,
        }
    }

    fn pose(self, part: f32, pose: &mut Pose) {
        match self {
            Self::Blink => pose.eyes = Eyes::Closed,
            Self::TwoBlinks => {
                if !(0.34..0.66).contains(&part) {
                    pose.eyes = Eyes::Closed;
                }
            }
            Self::SlowBlink => {
                pose.eyes = if (0.25..0.75).contains(&part) {
                    Eyes::Closed
                } else {
                    Eyes::Half
                };
            }
            Self::Ear(right) => {
                let flat = if (0.3..0.6).contains(&part) { 0.3 } else { 1. };
                if right {
                    pose.ears.1 = flat;
                } else {
                    pose.ears.0 = flat;
                }
            }
            Self::Tail => pose.tail = part * 2.,
            Self::Breathe => pose.breath = hill(part * 2. % 1.),
            Self::Look(x, y) => {
                if (0.08..0.92).contains(&part) {
                    pose.gaze = (x.into(), y.into());
                    pose.head.0 = f32::from(x);
                }
            }
            Self::Tilt(right) => {
                let side = if right { 1. } else { -1. };
                let far = (hill(part) * 2.6).min(2.).round();
                pose.head = (side * far, (far / 2.).round());
                pose.ears = if right { (0., 0.6) } else { (0.6, 0.) };
            }
            Self::Yawn => {
                pose.mouth = Mouth::Yawn(hill(part));
                pose.head.1 = -(hill(part) * 1.6).round();
                if (0.2..0.85).contains(&part) {
                    pose.eyes = Eyes::Closed;
                }
            }
            Self::Stretch => {
                pose.stance = Stance::Stretch;
                pose.tail = part;
                pose.eyes = Eyes::Closed;
                if part > 0.6 {
                    pose.mouth = Mouth::Yawn(hill((part - 0.6) / 0.4) * 0.6);
                }
            }
            Self::Groom => {
                // Paw up, some strokes over the face, paw down.
                let up = (hill(part) * 3.).min(1.);
                let stroke = (part * std::f32::consts::TAU * 4.).sin();
                pose.paw = up * (0.86 + stroke * 0.14);
                pose.eyes = Eyes::Happy;
                pose.head = (up.round(), (up + stroke * 0.5).round());
            }
            // A paw at the chin, and the eyes at the ceiling.
            Self::Ponder => {
                let up = (hill(part) * 4.).min(1.);
                pose.paw = up * 0.72;
                pose.gaze = (if part < 0.55 { 1. } else { -1. }, -1.);
                pose.head = ((up * 2.).round(), -up.round());
                pose.tail = part;
            }
            Self::Rise => {
                pose.stance = Stance::Rear;
                pose.eyes = Eyes::Wide;
                pose.tail = part;
                pose.gaze.0 = if part < 0.5 { -1. } else { 1. };
            }
        }
    }
}

impl Feeling {
    /// How many ways there are to show it.
    const WAYS: u8 = 4;

    fn time(self, way: u8) -> f32 {
        match (self, way) {
            (Self::Perk, _) => 1.1,
            (Self::Enjoy, _) => 1.3,
            (Self::Fright, _) => 0.9,
            (Self::Poke, 2) => 1.3,
            (Self::Poke, _) => 0.95,
            (Self::Cheer, _) => 1.8,
            (Self::Land, _) => 0.8,
            (Self::Wake, _) => 1.5,
        }
    }

    /// Changes the pose, and says how high it is in the air.
    fn pose(self, way: u8, part: f32, pose: &mut Pose) -> f32 {
        let wave = |times: f32| (part * std::f32::consts::TAU * times).sin();
        match (self, way) {
            // Each kind has its own way: see `perk`.
            (Self::Perk, _) => {}
            (Self::Enjoy, way) => {
                pose.eyes = Eyes::Happy;
                match way {
                    // Leans into the hand, purrs, shows its neck, treads.
                    0 => pose.head = ((wave(1.) * 2.).round(), 0.),
                    1 => pose.head = (0., wave(6.).round().max(0.)),
                    2 => {
                        pose.head = (1., -1.);
                        pose.tail = part;
                    }
                    _ => pose.paw = 0.25 + wave(3.) * 0.2,
                }
                pose.mouth = Mouth::Smile;
                pose.breath = hill(part);
            }
            (Self::Fright, 0) => {
                pose.stance = Stance::Leap;
                pose.eyes = Eyes::Wide;
                return hill(part) * 9.;
            }
            (Self::Fright, 1) => {
                pose.eyes = Eyes::Wide;
                pose.ears = (1., 1.);
                pose.head = (wave(5.).round(), 2.);
            }
            (Self::Fright, 2) => {
                pose.stance = Stance::Rear;
                pose.eyes = Eyes::Wide;
                pose.ears = (1., 1.);
                return hill((part * 1.6).min(1.)) * 5.;
            }
            (Self::Fright, _) => {
                pose.eyes = if part < 0.55 {
                    Eyes::Closed
                } else {
                    Eyes::Wide
                };
                pose.ears = (1., 1.);
                pose.head.1 = 3.;
            }
            (Self::Poke, 0) => {
                pose.mouth = Mouth::Smile;
                pose.eyes = Eyes::Happy;
                return hill(part * 2. % 1.) * 4.;
            }
            // Waves.
            (Self::Poke, 1) => {
                pose.paw = 0.75 + wave(3.) * 0.2;
                pose.mouth = Mouth::Smile;
            }
            (Self::Poke, 2) => {
                pose.stance = Stance::Rear;
                pose.mouth = Mouth::Smile;
                pose.tail = part * 2.;
            }
            // One eye.
            (Self::Poke, _) => {
                pose.head = (wave(2.).round(), 0.);
                pose.ears = (0., 1.);
                pose.eyes = if part < 0.6 { Eyes::Half } else { Eyes::Happy };
            }
            (Self::Cheer, way) => {
                pose.eyes = Eyes::Happy;
                pose.mouth = Mouth::Smile;
                pose.tail = part * 3.;
                if way != 1 {
                    pose.stance = Stance::Rear;
                }
                return match way {
                    0 => hill(part * 3. % 1.) * 5.,
                    1 => hill(part * 2. % 1.) * 7.,
                    2 => 0.,
                    _ => hill((part * 1.8).min(1.)) * 9.,
                };
            }
            (Self::Land, 0) => {
                pose.head.1 = (3. * (1. - part)).round();
                pose.eyes = if part < 0.5 { Eyes::Closed } else { Eyes::Open };
            }
            (Self::Land, 1) => {
                pose.head.0 = (wave(4.) * 2. * (1. - part)).round();
                pose.ears = (1. - part, 1. - part);
            }
            (Self::Land, 2) => {
                pose.gaze.1 = -1.;
                pose.eyes = Eyes::Half;
            }
            (Self::Land, _) => {
                pose.mouth = Mouth::Smile;
                pose.head.1 = -1.;
            }
            (Self::Wake, 1) => Small::Stretch.pose(part, pose),
            (Self::Wake, 2) => Small::TwoBlinks.pose(part, pose),
            (Self::Wake, _) => Small::Yawn.pose(part, pose),
        }
        0.
    }
}

/// The pointer comes onto it. It must be seen at once and at the smallest size, so
/// everything here is large, and there from the first picture. `toward` is the side of
/// the pointer: -1 or 1.
fn perk(kind: Kind, way: u8, part: f32, toward: f32, pose: &mut Pose) -> f32 {
    let turn = |times: f32| (part * std::f32::consts::TAU * times).sin();
    // Up quickly, a while there, and slowly back.
    let up = ((part + 0.2) * 4.).min((1. - part) * 5.).clamp(0., 1.);
    let hop = |high: f32, long: f32| hill(((part + 0.05) / long).min(1.)) * high;
    pose.gaze.0 = toward;
    pose.eyes = Eyes::Wide;
    match (kind, way) {
        // The cat turns its head, flicks its tail and pretends that it was nothing.
        (Kind::Cat, 0) => {
            pose.head = ((toward * 3. * up).round(), -(up * 2.).round());
            pose.tail = part * 2.;
        }
        (Kind::Cat, 1) => {
            pose.head = ((toward * 2. * up).round(), -(up * 3.).round());
            pose.paw = up * 0.7;
        }
        (Kind::Cat, 2) => {
            pose.head = ((toward * 3. * up).round(), (up * 2.).round());
            pose.ears = if part < 0.5 { (1., 0.) } else { (0., 1.) };
            pose.tail = part * 3.;
        }
        (Kind::Cat, _) => {
            pose.head.0 = (toward * 2. * up).round();
            pose.tail = part * 2.;
            return hop(6., 0.35);
        }
        // The red panda throws its arms up, or hops for joy.
        (Kind::RedPanda, 0) => {
            pose.stance = Stance::Rear;
            pose.mouth = Mouth::Smile;
            pose.tail = part * 2.;
            return hop(5., 0.4);
        }
        (Kind::RedPanda, 1) => {
            pose.mouth = Mouth::Smile;
            pose.tail = part * 2.;
            return hill(part * 2. % 1.) * 6.;
        }
        (Kind::RedPanda, 2) => {
            pose.stance = Stance::Rear;
            pose.head.0 = (toward * 3. * up).round();
            pose.tail = part * 3.;
        }
        (Kind::RedPanda, _) => {
            pose.head = ((toward * 4. * up).round(), (up * 2.).round());
            pose.paw = up * (0.8 + turn(3.) * 0.2);
            pose.mouth = Mouth::Smile;
        }
        // The rhino is very brave: horn up, a stamp, and nearly a charge.
        (Kind::Rhino, 0) => {
            pose.head.1 = -(up * 4.).round();
            pose.ears = if turn(3.) > 0. { (1., 0.) } else { (0., 1.) };
        }
        (Kind::Rhino, 1) => {
            pose.head = ((up * 2.).round(), (up * 5.).round());
            pose.paw = up * (0.5 + turn(3.).abs() * 0.5);
        }
        (Kind::Rhino, 2) => {
            pose.stance = Stance::Rear;
            pose.tail = part * 2.;
        }
        (Kind::Rhino, _) => {
            pose.head.1 = -(up * 2.).round();
            pose.tail = part * 3.;
            return hill(part * 2. % 1.) * 5.;
        }
        // The owl tilts its head very far, bobs, or opens its wings.
        (Kind::Owl, 0) => {
            pose.head = ((toward * 5. * up).round(), (up * 3.).round());
            pose.ears = if toward > 0. { (0., 0.8) } else { (0.8, 0.) };
        }
        (Kind::Owl, 1) => {
            pose.head.1 = if turn(2.) >= 0. { -4. } else { 2. };
        }
        (Kind::Owl, 2) => {
            pose.stance = Stance::Rear;
            pose.tail = part * 2.;
        }
        (Kind::Owl, _) => {
            pose.head = ((toward * 4. * up).round(), -(up * 2.).round());
            pose.paw = up;
        }
    }
    0.
}

impl Companion {
    pub fn new(kind: Kind, coat: usize, name: String, private: bool) -> Self {
        Self::with_seed(kind, coat, name, private, RandomState::new().hash_one(0_u8))
    }

    fn with_seed(kind: Kind, coat: usize, name: String, private: bool, random: u64) -> Self {
        let mut it = Self {
            kind,
            coat,
            name,
            private,
            downloads: 0,
            quick: false,
            lap: false,
            runs: false,
            arrived: 0,
            handed_over: 0,
            playing: false,
            offline: false,
            nap: None,
            heavy: None,
            heavy_ignored: false,
            job: None,
            headset: false,
            night: false,
            away: false,
            company: Duration::ZERO,
            mood: Mood::Idle,
            act: Act::Still,
            since: Duration::ZERO,
            x: SIDE + 8.,
            up: 0.,
            left: false,
            small: false,
            tiny: false,
            asleep: false,
            with_file: false,
            beat: 0,
            beat_at: Duration::ZERO,
            pointer: None,
            pointer_at: Duration::ZERO,
            watched: None,
            sent: None,
            over: false,
            stroked: 0.,
            calm_until: Duration::ZERO,
            perk_at: Duration::ZERO,
            burst: 0,
            life_at: Duration::ZERO,
            stroll_at: Duration::ZERO,
            last: [u8::MAX; 7],
            random,
            drawn: None,
        };
        it.life_at = it.soon(LATER);
        it.stroll_at = it.soon(STROLL);
        it
    }

    // What happens

    pub fn tell(&mut self, news: News, now: Duration) {
        match news {
            News::DownloadStarted => self.downloads += 1,
            News::DownloadEnded(ok) => {
                self.downloads = self.downloads.saturating_sub(1);
                self.arrived += u32::from(ok);
            }
            News::DownloadsLost => self.downloads = 0,
            News::Quick(on) => {
                self.lap = on && (!self.quick || self.lap);
                self.quick = on;
            }
            News::Playing(on) => self.playing = on,
            News::Offline(on) => self.offline = on,
            News::TabSlept(tab) => self.nap = Some((tab, now + NAP)),
            News::TabWoke(tab) => {
                self.nap.take_if(|(napping_on, _)| *napping_on == tab);
            }
            News::HeavyTab(tab) => {
                if self.heavy.is_none_or(|(there, _)| there != tab) {
                    self.heavy = Some((tab, now + PATIENCE));
                    self.asleep = false;
                }
            }
            News::HeavyTabSettled => self.heavy = None,
            News::Job(job) => {
                self.company = now;
                self.asleep = false;
                if self.job.replace(job).is_none() {
                    self.life_at = now;
                }
            }
            News::JobEnded(well) => {
                if self.job.take().is_some() && well && self.act != Act::Held {
                    self.feel(Feeling::Cheer, now);
                }
            }
            News::TaskDone | News::AllTabsClosed | News::Curious => {
                let calm = matches!(self.act, Act::Still | Act::Small(_)) && !self.asleep;
                if calm && self.mood == Mood::Idle {
                    match news {
                        News::TaskDone => self.feel(Feeling::Cheer, now),
                        // Down at what it stands on now.
                        News::Curious => self.start(Act::Small(Small::Look(0, 1)), now),
                        _ => self.start(Act::Small(Small::Stretch), now),
                    }
                }
            }
        }
    }

    /// Another one comes in its place, and goes on with its work.
    pub fn takes_over(&mut self, other: &Self) {
        self.downloads = other.downloads;
        self.handed_over = other.handed_over;
        self.nap = other.nap;
        self.heavy = other.heavy;
        (self.night, self.away) = (other.night, other.away);
        self.company = other.company;
        self.x = other.x;
    }

    /// Whether it is night, and whether the PC has been left alone. Returns whether to
    /// call `step` now.
    pub fn set_hours(&mut self, night: bool, away: bool, now: Duration) -> bool {
        let changed = (self.night, self.away) != (night, away);
        if self.away && !away {
            self.company = now;
        }
        (self.night, self.away) = (night, away);
        changed
    }

    /// Counts the files that it has handed over at the downloads button.
    pub fn handed_over(&self) -> u32 {
        self.handed_over
    }

    /// The heavy tab was not answered, so nobody wants to hear of it now.
    pub fn was_ignored(&mut self) -> bool {
        std::mem::take(&mut self.heavy_ignored)
    }

    pub fn mood(&self) -> Mood {
        self.mood
    }

    /// The tab in whose row it wants to be.
    pub fn wants_perch(&self) -> Option<TabId> {
        match self.mood {
            Mood::Caring(tab) | Mood::Napping(tab) => Some(tab),
            _ => None,
        }
    }

    fn wanted(&self, now: Duration) -> Mood {
        match (self.heavy, self.nap) {
            _ if let Some(job) = self.job => Mood::Helping(job),
            _ if self.downloads > 0 || self.arrived > 0 => Mood::Fetching(self.downloads),
            (Some((tab, until)), _) if now < until => Mood::Caring(tab),
            _ if self.offline => Mood::Offline,
            _ if self.playing => Mood::Listening,
            (_, Some((tab, until))) if now < until => Mood::Napping(tab),
            _ => Mood::Idle,
        }
    }

    /// Whether it should do something else than it shows now.
    pub fn is_outdated(&self, now: Duration) -> bool {
        self.wanted(now) != self.mood
    }

    // The user

    /// How much of it is under this place, from its middle: x to the right, y up.
    pub fn is_at(&self, x: f32, y: f32) -> bool {
        let size = if self.small { 0.5 } else { 1. };
        let half = if self.kind == Kind::Rhino { 19. } else { 13. };
        x.abs() <= half * size && (-1. ..=30. * size).contains(&y)
    }

    /// The pointer has moved, or left (`None`). Returns whether to call `step` now.
    pub fn pointer(&mut self, place: Option<(f32, f32)>, now: Duration) -> bool {
        let before = (self.gaze(now), self.act);
        let Some((x, y)) = place else {
            self.pointer = None;
            self.over = false;
            return before != (self.gaze(now), self.act);
        };
        let over = self.is_at(x, y);
        if let Some(last) = self.pointer {
            let way = ((x - last.0).powi(2) + (y - last.1).powi(2)).sqrt();
            let time = now.saturating_sub(self.pointer_at).as_secs_f32().max(0.004);
            let speed = way / time;
            // A swipe may be over it only between two messages.
            let crossed =
                over || self.over || (last.0 * x < 0. && self.is_at(0., (y + last.1) / 2.));
            if crossed && !matches!(self.act, Act::Held | Act::Fall { .. }) {
                self.touched(speed, way, now);
            }
        }
        if over && !self.over {
            self.company = now;
            let is_free = matches!(self.act, Act::Still | Act::Small(_));
            if self.asleep {
                self.stroked = 0.;
                self.wake(now);
            } else if is_free && now >= self.perk_at {
                self.perk_at = now + PERK_AGAIN;
                // It turns round for whoever comes from behind.
                self.left = x < 0.;
                self.feel(Feeling::Perk, now);
            }
        }
        if !over {
            self.stroked = 0.;
        }
        self.over = over;
        let is_near = x * x + y * y < SIGHT * SIGHT;
        self.pointer = Some((x, y));
        self.pointer_at = now;
        is_near && before != (self.gaze(now), self.act)
    }

    fn touched(&mut self, speed: f32, way: f32, now: Duration) {
        let busy = matches!(self.act, Act::Go { .. });
        if speed > FRIGHT && way > 8. {
            if now >= self.calm_until && !busy {
                self.calm_until = now + Duration::from_secs(4);
                self.wake(now);
                self.feel(Feeling::Fright, now);
            }
        } else if speed < STROKE && self.over {
            self.stroked += way;
            self.company = now;
            if self.stroked > 22. && !busy {
                self.stroked = 8.;
                match self.act {
                    // Goes on for as long as the hand does.
                    Act::Feel(Feeling::Enjoy, _) => {
                        if self.part(now) > 0.6 {
                            self.feel(Feeling::Enjoy, now);
                        }
                    }
                    Act::Feel(Feeling::Fright, _) => {}
                    _ => self.feel(Feeling::Enjoy, now),
                }
            }
        }
    }

    /// A click, or the Enter key.
    pub fn poke(&mut self, now: Duration) {
        self.company = now;
        if self.asleep {
            self.wake(now);
        } else if !matches!(self.act, Act::Go { .. }) {
            self.feel(Feeling::Poke, now);
        }
    }

    /// Lifted, with its neck at this place.
    pub fn hold(&mut self, x: f32, neck: f32, room: Room, now: Duration) {
        self.company = now;
        self.asleep = false;
        self.small = false;
        if self.act != Act::Held {
            self.start(Act::Held, now);
        }
        self.x = x.clamp(room.side, (room.width - room.side).max(room.side));
        self.up = (neck - 22.).clamp(0., room.height.max(0.));
    }

    pub fn let_go(&mut self, now: Duration) {
        if self.act == Act::Held {
            self.start(Act::Fall { from: self.up }, now);
        }
    }

    /// It works for an agent and is called with every step.
    pub fn put_on_headset(&mut self) {
        self.headset = true;
    }

    pub fn is_working(&self) -> bool {
        self.job.is_some()
    }

    /// In the middle of something that it will end by itself.
    pub fn is_moving(&self) -> bool {
        !matches!(self.act, Act::Still | Act::Held)
    }

    pub fn is_held(&self) -> bool {
        self.act == Act::Held
    }

    /// It is not on the ground by itself, but in a hand or on its way down.
    pub fn is_up(&self) -> bool {
        matches!(self.act, Act::Held | Act::Fall { .. })
    }

    /// It looks there for a while: at what is typed, for example.
    pub fn watch(&mut self, place: Option<(f32, f32)>, now: Duration) {
        self.watched = place.map(|place| (place, now + GAZE * 2));
        if place.is_some() {
            self.company = now;
            self.wake(now);
        }
    }

    /// It goes there as soon as it has nothing else to do.
    pub fn send(&mut self, x: f32) {
        self.sent = Some(x);
    }

    pub fn is_sent(&self) -> bool {
        self.sent.is_some()
    }

    /// It is in another room now, standing there.
    pub fn put(&mut self, x: f32, now: Duration) {
        (self.x, self.up, self.small) = (x, 0., false);
        self.sent = None;
        if matches!(self.act, Act::Go { .. } | Act::Fall { .. }) {
            self.start(Act::Still, now);
        }
    }

    pub fn x(&self) -> f32 {
        self.x
    }

    // What it does

    fn wake(&mut self, now: Duration) {
        if std::mem::take(&mut self.asleep) {
            self.company = now;
            self.feel(Feeling::Wake, now);
        }
    }

    fn start(&mut self, act: Act, now: Duration) {
        self.act = act;
        self.since = now;
    }

    fn feel(&mut self, feeling: Feeling, now: Duration) {
        let mut way = (self.next() % u64::from(Feeling::WAYS)) as u8;
        let last = &mut self.last[feeling as usize];
        if way == *last {
            way = (way + 1) % Feeling::WAYS;
        }
        *last = way;
        self.start(Act::Feel(feeling, way), now);
    }

    fn time(&self) -> Option<Duration> {
        let seconds = match self.act {
            Act::Still | Act::Held => return None,
            Act::Small(small) => small.time(),
            Act::Feel(feeling, way) => feeling.time(way),
            Act::Go { from, to } => {
                let climbs = from.1 != to.1;
                let time = self.kind.way_time((to.0 - from.0).abs(), climbs);
                if self.runs {
                    time / RUN
                } else if self.job.is_some() {
                    time.min(HURRY)
                } else {
                    time
                }
            }
            // The owl opens its wings.
            Act::Fall { from } if self.kind == Kind::Owl => from / 40.,
            Act::Fall { from } => (from / 260.).sqrt(),
        };
        Some(secs(seconds))
    }

    fn part(&self, now: Duration) -> f32 {
        let Some(time) = self.time() else { return 0. };
        let passed = now.saturating_sub(self.since).as_secs_f32();
        (passed / time.as_secs_f32().max(0.001)).min(1.)
    }

    fn go(&mut self, to: (f32, f32), now: Duration) {
        let from = (self.x, self.up);
        if (from.0 - to.0).abs() < 1.5 && (from.1 - to.1).abs() < 1. {
            (self.x, self.up) = to;
            return;
        }
        self.left = to.0 < from.0;
        self.runs = self.quick && matches!(self.mood, Mood::Fetching(1..));
        self.asleep = false;
        self.start(Act::Go { from, to }, now);
    }

    /// Moves it on. Returns when to call this again.
    pub fn step(&mut self, now: Duration, room: Room) -> Next {
        if self.heavy.is_some_and(|(_, until)| now >= until) {
            self.heavy = None;
            self.heavy_ignored = true;
        }
        self.tiny = room.tiny || self.small;
        if room.still {
            return self.stand_still(now, room);
        }
        if matches!(self.act, Act::Held) {
            // It moves with the pointer, and its legs swing a little.
            return Next::After(BEAT);
        }
        let mood = self.wanted(now);
        let mut finished = false;
        if self.time().is_some_and(|time| now >= self.since + time) {
            finished = true;
            self.finish(now);
        }
        let changed = mood != self.mood;
        self.mood = mood;
        let is_free = matches!(self.act, Act::Still | Act::Small(_));
        let is_free = is_free || (self.sent.is_some() && matches!(self.mood, Mood::Helping(_)));
        if is_free && !self.asleep && self.sent.is_some() {
            self.start(Act::Still, now);
        }
        if changed && is_free {
            self.start(Act::Still, now);
            self.beat = 0;
            self.beat_at = now;
        }
        self.stay_with_the_tab(now, room);
        if self.act == Act::Still || (changed && is_free) {
            self.decide(now, room, finished);
        }
        self.move_on(now);
        if !matches!(self.act, Act::Go { .. }) && self.up == 0. {
            self.x = self
                .x
                .clamp(room.side, (room.width - room.side).max(room.side));
        }
        self.next_step(now)
    }

    /// Only the right picture for what is going on.
    fn stand_still(&mut self, now: Duration, room: Room) -> Next {
        self.mood = self.wanted(now);
        let sent = self.sent.take();
        if let (Some(x), Mood::Helping(_)) = (sent, self.mood) {
            self.x = x;
        }
        self.handed_over += std::mem::take(&mut self.arrived);
        self.with_file = matches!(self.mood, Mood::Fetching(1..));
        self.asleep = matches!(self.mood, Mood::Napping(_)) || self.is_bedtime(now);
        self.small = false;
        self.up = 0.;
        if let (Some(_), Some(perch)) = (self.wants_perch(), room.perch) {
            (self.x, self.up) = perch;
            self.small = true;
        }
        if !self.small {
            self.x = self
                .x
                .clamp(room.side, (room.width - room.side).max(room.side));
        }
        if self.act != Act::Held {
            self.act = Act::Still;
        }
        let ends = [self.nap, self.heavy].into_iter().flatten();
        let ends = ends.map(|(_, until)| until).filter(|&until| until > now);
        ends.min()
            .map_or(Next::Never, |until| Next::After(until - now))
    }

    /// Its place in the row of a tab moves, for example when the number beside it appears, and
    /// goes when the tab does. It must not wait for the end of a breath then.
    fn stay_with_the_tab(&mut self, now: Duration, room: Room) {
        if !self.small {
            return;
        }
        let perch = room.perch.filter(|_| self.wants_perch().is_some());
        match (&mut self.act, perch) {
            (Act::Held | Act::Fall { .. }, _) => {}
            (Act::Go { to, .. }, Some(perch)) => *to = perch,
            (_, Some(perch)) => (self.x, self.up) = perch,
            (Act::Still, None) => {}
            (_, None) => self.start(Act::Still, now),
        }
    }

    /// The present act is over.
    fn finish(&mut self, now: Duration) {
        match self.act {
            Act::Go { to, .. } => (self.x, self.up) = to,
            Act::Fall { .. } => {
                self.up = 0.;
                self.feel(Feeling::Land, now);
                return;
            }
            _ => {}
        }
        self.start(Act::Still, now);
    }

    fn is_bedtime(&self, now: Duration) -> bool {
        // The owl does it the other way round.
        let sleepy = self.night != (self.kind == Kind::Owl);
        let patience = if self.kind == Kind::Owl {
            SLEEPY * 2
        } else {
            SLEEPY
        };
        self.away || (sleepy && now >= self.company + patience)
    }

    /// It does nothing now. What comes next?
    fn decide(&mut self, now: Duration, room: Room, finished: bool) {
        let perch = room.perch.filter(|_| self.wants_perch().is_some());
        if let Some(perch) = perch {
            if (self.x, self.up) != perch {
                if self.small {
                    // The tab has moved, and it with the tab.
                    (self.x, self.up) = perch;
                } else {
                    self.small = true;
                    self.go(perch, now);
                    return;
                }
            }
        } else if self.small {
            self.small = false;
            let home = self
                .x
                .clamp(room.side, (room.width - room.side).max(room.side));
            self.go((home, 0.), now);
            return;
        }
        if let Some(x) = self.sent.take_if(|_| !self.asleep) {
            self.go(
                (
                    x.clamp(room.side, (room.width - room.side).max(room.side)),
                    0.,
                ),
                now,
            );
            if self.act != Act::Still {
                return;
            }
        }
        match self.mood {
            Mood::Fetching(_) => self.fetch(now, room),
            Mood::Napping(_) => {
                if !self.asleep {
                    self.asleep = true;
                    self.life_at = now + self.soon(4. ..9.);
                }
                self.breathe_asleep(now);
            }
            Mood::Listening => {
                self.asleep = false;
                if self.beat_at <= now {
                    self.beat += 1;
                    self.beat_at = now + NOD;
                    if self.beat.is_multiple_of(NODS * 2) {
                        self.beat_at = now + self.soon(NOD_REST);
                    }
                }
            }
            Mood::Helping(job) => {
                self.asleep = false;
                if now >= self.life_at {
                    let act = match (job, self.next() % 4) {
                        (Job::Thinking, 0) => Small::Tilt(false),
                        (Job::Thinking, _) => Small::Ponder,
                        (Job::Working, _) => Small::Blink,
                        (Job::Worried, 0) => Small::Blink,
                        (Job::Worried, side) => Small::Look(if side == 1 { -1 } else { 1 }, 0),
                    };
                    let rest = match job {
                        Job::Thinking => 0.5..1.8,
                        _ => 1.2..4.,
                    };
                    self.life_at = now + secs(act.time()) + self.soon(rest);
                    self.start(Act::Small(act), now);
                }
            }
            Mood::Offline | Mood::Caring(_) => {
                self.asleep = false;
                if now >= self.life_at {
                    // Looks around for it, or at the user.
                    let looks = [
                        Small::Look(-1, 0),
                        Small::Look(1, 0),
                        Small::Look(0, -1),
                        Small::Blink,
                        Small::Tilt(true),
                    ];
                    let look = looks[(self.next() % looks.len() as u64) as usize];
                    self.life_at = now + secs(look.time()) + self.soon(2. ..9.);
                    self.start(Act::Small(look), now);
                }
            }
            Mood::Idle => self.idle(now, room, finished),
        }
    }

    fn breathe_asleep(&mut self, now: Duration) {
        if now >= self.life_at {
            let act = match self.next() % 6 {
                0 => Small::Ear(true),
                _ => Small::Breathe,
            };
            self.life_at = now + secs(act.time()) + self.soon(7. ..24.);
            self.start(Act::Small(act), now);
        }
    }

    /// Takes a file, carries it to the right and keeps an eye on it until it is whole.
    fn fetch(&mut self, now: Duration, room: Room) {
        let end = room.width - room.side - 10.;
        let right = room
            .drop
            .unwrap_or(end)
            .clamp(room.side, end.max(room.side));
        self.asleep = false;
        // Once back, to come running with the file.
        if std::mem::take(&mut self.lap) && self.arrived == 0 && self.with_file {
            self.with_file = false;
            self.go((room.side, 0.), now);
            if self.act != Act::Still {
                return;
            }
        }
        if !self.with_file {
            self.with_file = true;
            // It may already stand further right than that.
            if self.x + 12. > right {
                self.x = self.x.min(right);
            }
            self.left = false;
            self.go((right, 0.), now);
            if self.act != Act::Still {
                return;
            }
        }
        if self.arrived > 0 {
            self.arrived -= 1;
            self.handed_over += 1;
            self.with_file = false;
            self.life_at = now + self.soon(LATER);
            self.feel(Feeling::Cheer, now);
        } else if now >= self.life_at {
            self.small_life(now);
        }
    }

    fn idle(&mut self, now: Duration, room: Room, finished: bool) {
        self.with_file = false;
        let bedtime = self.is_bedtime(now);
        if bedtime && !self.asleep {
            // Yawns first, unless that is what it has just done.
            if !finished {
                self.start(Act::Small(Small::Yawn), now);
                return;
            }
            self.asleep = true;
            self.life_at = now + self.soon(4. ..9.);
        } else if !bedtime && self.asleep {
            self.wake(now);
            return;
        }
        if self.asleep {
            self.breathe_asleep(now);
        } else if now >= self.stroll_at {
            self.stroll_at = now + self.soon(STROLL);
            // To the side with more space, so that it is worth getting up.
            let farthest = room.width - room.side;
            let part = self.fraction() * 0.5;
            let to = if self.x > room.width / 2. {
                room.side + (self.x - room.side) * part
            } else {
                farthest - (farthest - self.x) * part
            };
            self.go((to.max(room.side), 0.), now);
        } else if now >= self.life_at {
            self.small_life(now);
        }
    }

    /// One of its habits, and when the next one comes.
    fn small_life(&mut self, now: Duration) {
        let habits = self.kind.habits();
        let total: u32 = habits.iter().map(|&(_, weight)| weight).sum();
        let mut left = (self.next() % u64::from(total)) as u32;
        let habit = habits.iter().find(|&&(_, weight)| {
            let found = left < weight;
            left = left.saturating_sub(weight);
            found
        });
        let mut small = habit.map_or(Small::Blink, |&(small, _)| small);
        if self.with_file && matches!(small, Small::Groom | Small::Stretch | Small::Rise) {
            small = Small::Blink;
        }
        if self.burst == 0 {
            self.burst = 1 + (self.next() % 4) as u32;
        }
        self.burst -= 1;
        let wait = if self.burst == 0 { LATER } else { SOON };
        self.life_at = now + secs(small.time()) + self.soon(wait);
        self.start(Act::Small(small), now);
    }

    fn move_on(&mut self, now: Duration) {
        let part = self.part(now);
        match self.act {
            Act::Go { from, to } => {
                let climbs = from.1 != to.1;
                let done = self.kind.progress(part, climbs || self.job.is_some());
                self.x = from.0 + (to.0 - from.0) * done;
                let line = from.1 + (to.1 - from.1) * done;
                let arc = match (climbs, self.kind) {
                    (true, _) => 14.,
                    // It rather flies than walks.
                    (_, Kind::Owl) => ((to.0 - from.0).abs() * 0.16).min(9.),
                    _ => 0.,
                };
                self.up = line + hill(part) * arc;
            }
            Act::Fall { from } if self.kind == Kind::Owl => self.up = from * (1. - ease(part)),
            Act::Fall { from } => self.up = from * (1. - part * part),
            _ => {}
        }
    }

    fn next_step(&self, now: Duration) -> Next {
        let after = |until: Duration| Next::After(until.saturating_sub(now));
        match self.act {
            Act::Go { .. } | Act::Fall { .. } => return Next::Frame,
            // These jump.
            Act::Feel(Feeling::Fright | Feeling::Poke | Feeling::Cheer, _) => return Next::Frame,
            Act::Small(Small::Blink) => {
                return after(self.since + secs(Small::Blink.time()));
            }
            Act::Small(_) => return Next::After(CALM_BEAT),
            Act::Feel(..) | Act::Held => return Next::After(BEAT),
            Act::Still => {}
        }
        let mood_ends = match self.mood {
            Mood::Napping(_) => self.nap.map(|(_, until)| until),
            Mood::Caring(_) => self.heavy.map(|(_, until)| until),
            _ => None,
        };
        let life = match self.mood {
            Mood::Listening => Some(self.beat_at),
            Mood::Idle if !self.asleep => Some(self.life_at.min(self.stroll_at)),
            _ => Some(self.life_at),
        };
        let bed =
            (self.mood == Mood::Idle && !self.asleep && self.night != (self.kind == Kind::Owl))
                .then(|| self.company + SLEEPY * 2 + BEAT);
        let bed = bed.filter(|&at| at > now);
        // The eyes let go of the pointer.
        let gaze = (self.gaze(now) != (0., 0.)).then(|| match self.watched {
            Some((_, until)) if now < until => until,
            _ => self.pointer_at + GAZE,
        });
        let first = [mood_ends, life, gaze, bed].into_iter().flatten().min();
        first.map_or(Next::Never, |at| {
            after(at.max(now + Duration::from_millis(16)))
        })
    }

    /// Toward the pointer, if it is near and has moved lately.
    fn gaze(&self, now: Duration) -> (f32, f32) {
        let side = |way: f32, dead: f32| if way.abs() < dead { 0. } else { way.signum() };
        if let Some(((x, y), until)) = self.watched
            && now < until
            && !self.asleep
        {
            return (side(x - self.x, 9.), -side(y - self.up - 20., 9.));
        }
        let Some((x, y)) = self.pointer else {
            return (0., 0.);
        };
        if now >= self.pointer_at + GAZE || self.asleep {
            return (0., 0.);
        }
        let y = y - 20.;
        if x * x + y * y > SIGHT * SIGHT {
            return (0., 0.);
        }
        (side(x, 9.), -side(y, 9.))
    }

    fn soon(&mut self, range: Range<f32>) -> Duration {
        secs(range.start + self.fraction() * (range.end - range.start))
    }

    fn fraction(&mut self) -> f32 {
        (self.next() % 10_000) as f32 / 10_000.
    }

    /// SplitMix64, a public-domain generator.
    fn next(&mut self) -> u64 {
        self.random = self.random.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.random;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    /// For tests and measurements: a stroll, or another sign of life, starts now.
    pub fn stroll_soon(&mut self) {
        self.stroll_at = Duration::ZERO;
    }

    // What to show

    /// What it is up to, in words. Empty while it only sits there.
    pub fn status(&self) -> String {
        let name = &self.name;
        match self.mood {
            _ if self.act == Act::Held => format!("{name} is up in the air"),
            Mood::Fetching(0) => format!("{name} has your file"),
            Mood::Fetching(1) => format!("{name} is fetching a file"),
            Mood::Fetching(count) => format!("{name} is fetching {count} files"),
            Mood::Caring(_) => format!("{name} found a heavy tab"),
            Mood::Listening => format!("{name} is listening along"),
            Mood::Offline => format!("{name} can't find the internet"),
            Mood::Napping(_) => format!("{name} is napping"),
            Mood::Helping(Job::Working) => format!("{name} is helping"),
            Mood::Helping(Job::Thinking) => format!("{name} is thinking"),
            Mood::Helping(Job::Worried) => format!("{name} is worried"),
            Mood::Idle if self.asleep => format!("{name} is asleep"),
            Mood::Idle => match self.act {
                Act::Go { .. } if self.kind == Kind::Owl => format!("{name} is out for a flight"),
                Act::Go { .. } => format!("{name} is out for a walk"),
                _ => String::new(),
            },
        }
    }

    /// For tests: one word.
    pub fn doing(&self) -> &'static str {
        match (self.act, self.mood) {
            (Act::Held, _) => "held",
            (Act::Fall { .. }, _) => "falls",
            (Act::Go { .. }, _) => "goes",
            (Act::Feel(feeling, _), _) => match feeling {
                Feeling::Perk => "perks-up",
                Feeling::Enjoy => "enjoys-it",
                Feeling::Fright => "is-startled",
                Feeling::Poke => "says-hello",
                Feeling::Cheer => "cheers",
                Feeling::Land => "lands",
                Feeling::Wake => "wakes",
            },
            (_, Mood::Fetching(_)) => "brings-a-file",
            (_, Mood::Caring(_)) => "at-the-heavy-tab",
            (_, Mood::Offline) => "offline",
            (_, Mood::Listening) => "listens",
            (_, Mood::Napping(_)) => "napping",
            (_, Mood::Helping(Job::Working)) => "helps",
            (_, Mood::Helping(Job::Thinking)) => "thinks",
            (_, Mood::Helping(Job::Worried)) => "worries",
            (_, Mood::Idle) if self.asleep => "asleep",
            (_, Mood::Idle) => "resting",
        }
    }

    pub fn picture(&self, now: Duration, still: bool) -> Picture {
        let part = self.part(now);
        let mut pose = Pose {
            prop: match self.mood {
                _ if self.private => Prop::Shades,
                Mood::Listening => Prop::Headphones,
                _ if self.with_file => Prop::File,
                _ if self.headset => Prop::Headset,
                _ => Prop::None,
            },
            ..Pose::default()
        };
        if self.asleep {
            pose.eyes = Eyes::Closed;
            if self.tiny && matches!(self.kind, Kind::Cat | Kind::RedPanda) {
                // Curled up, they are only a small heap at this size. So they doze off
                // where they sit.
                pose.head.1 = 3.;
                pose.ears = (0.5, 0.5);
            } else {
                pose.stance = Stance::Sleep;
            }
        }
        if self.kind == Kind::Owl && !self.night && !self.asleep {
            // By day it is only half there.
            pose.eyes = Eyes::Half;
        }
        if matches!(self.mood, Mood::Offline | Mood::Helping(Job::Worried)) {
            pose.ears = (1., 1.);
            pose.eyes = Eyes::Wide;
        }
        if self.mood == Mood::Listening && self.act == Act::Still && !still {
            pose.head.1 = f32::from(u8::from(self.beat % 2 == 1));
            pose.eyes = if self.beat.is_multiple_of(4) {
                Eyes::Happy
            } else {
                Eyes::Open
            };
        }
        let mut up = self.up;
        let walks = matches!(self.act, Act::Go { from, to } if from.1 == to.1);
        // Its legs move with it, so that one picture shows both. In the tab row its pixels are
        // half as large, so two of them make the same step.
        let step = if self.tiny { 2. } else { 1. };
        let x = if walks {
            (self.x / step).round() * step
        } else {
            self.x
        };
        match self.act {
            Act::Small(small) => {
                small.pose(steps(part, small.time(), CALM_BEAT), &mut pose);
            }
            Act::Feel(Feeling::Perk, way) => {
                let toward = self.pointer.map_or(1., |(x, _)| x.signum());
                let part = steps(part, Feeling::Perk.time(way), BEAT);
                up += perk(self.kind, way, part, toward, &mut pose);
            }
            Act::Feel(feeling, way) => {
                up += feeling.pose(way, steps(part, feeling.time(way), BEAT), &mut pose);
            }
            Act::Go { from, to } => {
                let climbs = from.1 != to.1;
                let way = (x - from.0).abs();
                // Longer steps when it hurries.
                let whole = (to.0 - from.0).abs();
                let step = if self.job.is_some() {
                    (whole / 4.).max(22.)
                } else {
                    22.
                };
                pose.stance = if climbs {
                    Stance::Leap
                } else {
                    Stance::Walk(way / step % 1.)
                };
                pose.eyes = Eyes::Open;
                // Tails and wings go with the way, and wings with the time on the way up.
                pose.tail = match self.kind {
                    Kind::Owl if climbs => now.saturating_sub(self.since).as_secs_f32() * 3.2,
                    Kind::Owl => way / 25.,
                    _ => way / 40.,
                };
                let stumbles = self.kind == Kind::RedPanda && !climbs && self.job.is_none();
                if stumbles && (0.52..0.66).contains(&part) && way > 14. {
                    pose.stance = Stance::Stretch;
                    pose.eyes = Eyes::Wide;
                }
            }
            Act::Held | Act::Fall { .. } => {
                let passed = now.saturating_sub(self.since).as_secs_f32();
                pose.stance = if self.act == Act::Held {
                    Stance::Held
                } else {
                    Stance::Rear
                };
                pose.eyes = Eyes::Wide;
                pose.tail = passed * 0.8;
            }
            Act::Still => {}
        }
        // At work it keeps its eyes on the thing, also when it blinks.
        let blinks = matches!(self.mood, Mood::Helping(_)) && self.act == Act::Small(Small::Blink);
        let is_calm = self.act == Act::Still || blinks;
        if is_calm && !self.asleep && pose.gaze == (0., 0.) {
            pose.gaze = self.gaze(now);
            pose.head.0 += pose.gaze.0;
            if self.watched.is_some_and(|(_, until)| now < until) {
                // With its whole head, so that it is seen.
                pose.head.0 += pose.gaze.0;
                pose.head.1 += pose.gaze.1.max(0.) * 2.;
            }
        }
        pose.tail = (pose.tail.rem_euclid(1.) * 12.).round() / 12.;
        pose.breath = (pose.breath * 2.).round() / 2.;
        if let Stance::Walk(phase) = &mut pose.stance {
            *phase = (*phase * 12.).round() / 12.;
        }
        let sideways = matches!(
            pose.stance,
            Stance::Walk(_) | Stance::Leap | Stance::Stretch
        );
        let mirrored = self.left && (sideways || self.kind == Kind::Rhino);
        let mirrored = mirrored && self.kind != Kind::Owl;
        if mirrored && self.kind == Kind::Rhino {
            // Left and right change places with the picture.
            pose.gaze.0 = -pose.gaze.0;
            if !matches!(self.act, Act::Feel(Feeling::Perk, _)) {
                pose.head.0 = -pose.head.0;
            }
        }
        Picture {
            kind: self.kind,
            coat: self.kind.coats()[self.coat.min(3)],
            pose,
            x,
            up,
            mirrored,
            small: self.small,
        }
    }

    /// The pixels of this picture. The last ones are kept.
    pub fn runs(&mut self, picture: &Picture) -> Rc<Vec<Run>> {
        let Picture {
            kind, coat, pose, ..
        } = *picture;
        if let Some((k, c, p, runs)) = &self.drawn
            && (*k, *c, *p) == (kind, coat, pose)
        {
            return runs.clone();
        }
        let runs = Rc::new(body::draw(kind, coat, &pose));
        self.drawn = Some((kind, coat, pose, runs.clone()));
        runs
    }
}

/// Poses change in beats, so that a slow movement costs few pictures.
fn steps(part: f32, seconds: f32, beat: Duration) -> f32 {
    let beats = (seconds / beat.as_secs_f32()).max(1.);
    (part * beats).floor() / beats
}

/// How long a greeting takes.
pub const GREETS: Duration = Duration::from_millis(1100);

/// What it does when the user points at its picture, and how high it is in the air. In
/// the end it goes on looking glad.
pub fn greeting(kind: Kind, since: Duration) -> (Pose, f32) {
    let mut pose = Pose::default();
    if since >= GREETS {
        pose.eyes = Eyes::Happy;
        pose.mouth = Mouth::Smile;
        return (pose, 0.);
    }
    let part = steps(
        since.as_secs_f32() / GREETS.as_secs_f32(),
        GREETS.as_secs_f32(),
        BEAT,
    );
    // The way in which each of them moves most.
    let way = match kind {
        Kind::Cat => 1,
        Kind::RedPanda => 0,
        Kind::Rhino => 2,
        Kind::Owl => 0,
    };
    let up = perk(kind, way, part, 0., &mut pose);
    (pose, up)
}

/// The middle of the drawing board, from its left side.
pub const MIDDLE: f32 = HALF;

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Room = Room {
        side: SIDE,
        width: 112.,
        height: 200.,
        still: false,
        drop: None,
        perch: None,
        tiny: false,
    };
    const TAB: TabId = TabId(4);

    fn new(kind: Kind, seed: u64) -> Companion {
        Companion::with_seed(kind, 0, "Miso".into(), false, seed)
    }

    fn at(seconds: f32) -> Duration {
        secs(seconds)
    }

    /// Lets it live for a while. Returns how many pictures were drawn, and the time.
    fn run(it: &mut Companion, from: f32, seconds: f32, room: Room) -> (usize, Duration) {
        let (mut now, end) = (at(from), at(from + seconds));
        let (mut drawn, mut last) = (0, None);
        for _ in 0..1_000_000 {
            let next = it.step(now, room);
            let picture = it.picture(now, room.still);
            assert!(picture.up >= -0.01 && picture.up < 260., "{picture:?}");
            if picture.up == 0. {
                assert!(
                    (SIDE..=room.width - SIDE).contains(&picture.x),
                    "{}",
                    picture.x
                );
            }
            if last != Some(picture) {
                drawn += 1;
                last = Some(picture);
            }
            let wait = match next {
                Next::Never => return (drawn, end),
                Next::Frame => Duration::from_micros(16_667),
                Next::After(wait) => wait.max(Duration::from_millis(16)),
            };
            if now + wait >= end {
                return (drawn, end);
            }
            now += wait;
        }
        panic!("it never rests");
    }

    #[test]
    fn every_picture_can_be_drawn() {
        for kind in Kind::ALL {
            for seed in 0..4 {
                let mut it = new(kind, seed);
                it.coat = seed as usize;
                for news in [News::DownloadStarted, News::DownloadEnded(true)] {
                    it.tell(news, at(1.));
                    run(&mut it, 1., 12., ROOM);
                    let picture = it.picture(at(13.), false);
                    assert!(it.runs(&picture).len() > 60);
                }
            }
        }
    }

    #[test]
    fn alone_it_draws_little_and_never_in_a_loop() {
        for kind in Kind::ALL {
            let mut it = new(kind, 7);
            it.night = kind == Kind::Owl;
            let mut acts = Vec::new();
            let (mut now, mut drawn) = (at(0.), 0);
            let mut last = None;
            while now < at(3600.) {
                let next = it.step(now, ROOM);
                let picture = it.picture(now, false);
                drawn += usize::from(last != Some(picture));
                last = Some(picture);
                if let Act::Small(small) = it.act
                    && acts.last().is_none_or(|&(since, _)| since != it.since)
                {
                    acts.push((it.since, small));
                }
                now += match next {
                    Next::Never => break,
                    Next::Frame => Duration::from_micros(16_667),
                    Next::After(wait) => wait.max(Duration::from_millis(16)),
                };
            }
            // Fewer than two pictures a second, and strolls are among them.
            assert!((600..7200).contains(&drawn), "{kind:?}: {drawn}");
            assert!(acts.len() > 100, "{kind:?}: {}", acts.len());
            let gaps: Vec<_> = acts.windows(2).map(|two| two[1].0 - two[0].0).collect();
            let long = gaps.iter().filter(|&&gap| gap > at(9.)).count();
            assert!(long > gaps.len() / 5, "{kind:?}: no long pauses");
            let kinds = |it: &(Duration, Small)| format!("{:?}", it.1);
            let mut seen: Vec<_> = acts.iter().map(kinds).collect();
            seen.sort();
            seen.dedup();
            assert!(seen.len() >= 8, "{kind:?}: {seen:?}");
        }
    }

    /// A fast screen asks 240 times a second. Only a picture that differs costs something.
    #[test]
    fn a_walk_needs_few_pictures_on_a_fast_screen() {
        for kind in Kind::ALL {
            for tiny in [false, true] {
                let mut it = new(kind, 3);
                let room = Room { tiny, ..ROOM };
                it.step(at(0.), room);
                it.go((if it.x > 56. { SIDE } else { 112. - SIDE }, 0.), at(1.));
                let (mut drawn, mut last, mut refreshes) = (0, None, 0);
                while matches!(it.act, Act::Go { .. }) && refreshes < 2400 {
                    let now = at(1.) + Duration::from_secs(1) / 240 * refreshes;
                    it.step(now, room);
                    let picture = it.picture(now, false);
                    let seen = (
                        picture.pose,
                        picture.x.round() as i32,
                        picture.up.round() as i32,
                    );
                    drawn += u32::from(last != Some(seen));
                    last = Some(seen);
                    refreshes += 1;
                }
                let a_second = drawn * 240 / refreshes;
                let most = if tiny { 55 } else { 100 };
                assert!(
                    (10..=most).contains(&a_second),
                    "{kind:?} {tiny}: {a_second}"
                );
            }
        }
    }

    /// The sidebar with icons only is hardly wider than the companion.
    #[test]
    fn it_lives_in_a_very_narrow_place() {
        let room = Room {
            width: 40.,
            tiny: true,
            ..ROOM
        };
        for kind in Kind::ALL {
            for seed in 0..4 {
                let mut it = new(kind, seed);
                it.tell(News::DownloadStarted, at(1.));
                let (_, then) = run(&mut it, 1., 60., room);
                it.tell(News::DownloadEnded(true), then);
                run(&mut it, then.as_secs_f32(), 900., room);
                assert!((SIDE..=40. - SIDE).contains(&it.x), "{kind:?} {}", it.x);
            }
        }
    }

    #[test]
    fn important_things_come_first() {
        let mut it = new(Kind::Cat, 1);
        let mood = |it: &mut Companion, seconds: f32| {
            it.step(at(seconds), ROOM);
            it.mood()
        };
        it.tell(News::TabSlept(TAB), at(5.));
        assert_eq!(mood(&mut it, 5.), Mood::Napping(TAB));
        it.tell(News::Playing(true), at(5.));
        assert_eq!(mood(&mut it, 5.), Mood::Listening);
        it.tell(News::Offline(true), at(5.));
        assert_eq!(mood(&mut it, 5.), Mood::Offline);
        it.tell(News::HeavyTab(TabId(9)), at(5.));
        assert_eq!(mood(&mut it, 5.), Mood::Caring(TabId(9)));
        it.tell(News::DownloadStarted, at(5.));
        it.tell(News::DownloadStarted, at(5.));
        assert_eq!(mood(&mut it, 5.), Mood::Fetching(2));
        assert_eq!(it.status(), "Miso is fetching 2 files");
        it.tell(News::DownloadsLost, at(6.));
        it.tell(News::HeavyTabSettled, at(6.));
        it.tell(News::Offline(false), at(6.));
        it.tell(News::Playing(false), at(6.));
        assert_eq!(mood(&mut it, 6.), Mood::Napping(TAB));
        assert_eq!(mood(&mut it, 36.), Mood::Idle);
    }

    #[test]
    fn a_file_is_brought_and_handed_over() {
        let room = Room {
            drop: Some(60.),
            ..ROOM
        };
        for kind in Kind::ALL {
            let mut it = new(kind, 3);
            it.tell(News::DownloadStarted, at(0.));
            run(&mut it, 0., 6., room);
            assert!(it.with_file && it.handed_over() == 0);
            assert!((it.x - 60.).abs() < 0.1, "{kind:?}: {}", it.x);
            it.tell(News::DownloadEnded(true), at(6.));
            assert_eq!(it.wanted(at(6.)), Mood::Fetching(0));
            run(&mut it, 6., 6., room);
            assert_eq!((it.handed_over(), it.with_file), (1, false));
            // A cancelled one is not brought.
            it.tell(News::DownloadStarted, at(20.));
            run(&mut it, 20., 1., room);
            it.tell(News::DownloadEnded(false), at(21.));
            run(&mut it, 21., 9., room);
            assert_eq!((it.handed_over(), it.with_file), (1, false));
        }
    }

    #[test]
    fn it_goes_to_the_heavy_tab_and_gives_up_after_a_while() {
        let room = Room {
            perch: Some((95., 120.)),
            ..ROOM
        };
        let mut it = new(Kind::RedPanda, 3);
        it.tell(News::HeavyTab(TAB), at(1.));
        run(&mut it, 1., 5., room);
        assert_eq!((it.x, it.up, it.small), (95., 120., true));
        assert_eq!(it.wants_perch(), Some(TAB));
        assert!(!it.was_ignored());
        run(&mut it, 6., 50., ROOM);
        assert_eq!((it.up, it.small), (0., false));
        assert!(it.was_ignored() && !it.was_ignored());
    }

    #[test]
    fn it_stays_beside_the_number_and_never_hangs_in_the_air() {
        let room = |perch| Room {
            perch: Some(perch),
            ..ROOM
        };
        let mut it = new(Kind::RedPanda, 3);
        it.tell(News::TabSlept(TAB), at(1.));
        it.step(at(1.), room((95., 120.)));
        assert!(matches!(it.act, Act::Go { .. }));
        // The number appears while it is on its way, and again while it breathes.
        it.step(at(1.2), room((60., 120.)));
        run(&mut it, 1.2, 6., room((60., 120.)));
        assert_eq!((it.x, it.up, it.small), (60., 120., true));
        it.start(Act::Small(Small::Breathe), at(7.3));
        it.step(at(7.4), room((50., 90.)));
        assert_eq!((it.x, it.up), (50., 90.));
        // The tab is closed. Nothing is under it any more.
        it.step(at(7.5), ROOM);
        assert!(matches!(it.act, Act::Go { to: (_, 0.), .. }));
    }

    #[test]
    fn it_reacts_to_the_pointer() {
        let mut it = new(Kind::Cat, 5);
        it.step(at(1.), ROOM);
        // Near: the eyes follow. Far away: they do not.
        assert!(it.pointer(Some((40., 20.)), at(1.)));
        assert_eq!(it.picture(at(1.), false).pose.gaze, (1., 0.));
        it.pointer(Some((-40., 60.)), at(1.3));
        assert_eq!(it.picture(at(1.3), false).pose.gaze, (-1., -1.));
        assert_eq!(it.picture(at(9.), false).pose.gaze, (0., 0.));
        it.pointer(Some((300., 20.)), at(1.9));
        assert_eq!(it.picture(at(1.9), false).pose.gaze, (0., 0.));
        // Slowly onto it, and there slowly to and fro.
        it.pointer(Some((12., 15.)), at(4.));
        assert!(matches!(it.act, Act::Feel(Feeling::Perk, _)));
        for step in 0..20 {
            let x = if step % 2 == 0 { -6. } else { 6. };
            it.pointer(Some((x, 15.)), at(4.2 + step as f32 * 0.1));
        }
        assert!(matches!(it.act, Act::Feel(Feeling::Enjoy, _)));
        // Right across, fast.
        it.pointer(Some((-60., 15.)), at(9.));
        it.pointer(Some((60., 15.)), at(9.02));
        assert!(matches!(it.act, Act::Feel(Feeling::Fright, _)));
    }

    #[test]
    fn a_pointer_that_left_and_comes_back_is_no_fright() {
        let mut it = new(Kind::Cat, 5);
        it.step(at(1.), ROOM);
        it.pointer(Some((60., 15.)), at(1.));
        it.pointer(None, at(1.1));
        it.pointer(Some((5., 15.)), at(1.2));
        assert!(matches!(it.act, Act::Feel(Feeling::Perk, _)));
        it.pointer(None, at(1.3));
        assert!(matches!(it.act, Act::Feel(Feeling::Perk, _)));
    }

    #[test]
    fn it_watches_and_goes_where_it_is_sent() {
        let mut it = new(Kind::Cat, 5);
        it.step(at(1.), ROOM);
        it.watch(Some((0., -10.)), at(1.));
        assert_eq!(it.picture(at(1.), false).pose.gaze, (-1., 1.));
        it.watch(None, at(2.));
        assert_eq!(it.picture(at(2.), false).pose.gaze, (0., 0.));
        it.send(500.);
        run(&mut it, 2., 6., ROOM);
        assert_eq!((it.x(), it.is_sent()), (ROOM.width - SIDE, false));
        it.put(40., at(9.));
        assert_eq!((it.x(), it.act), (40., Act::Still));
    }

    #[test]
    fn it_is_glad_when_something_is_done_but_is_not_disturbed() {
        let mut it = new(Kind::Owl, 5);
        it.tell(News::TaskDone, at(1.));
        assert!(matches!(it.act, Act::Feel(Feeling::Cheer, _)));
        run(&mut it, 1., 5., ROOM);
        it.tell(News::AllTabsClosed, at(6.));
        assert_eq!(it.act, Act::Small(Small::Stretch));
        it.hold(50., 60., ROOM, at(6.1));
        it.tell(News::TaskDone, at(6.2));
        assert!(it.is_held());
    }

    #[test]
    fn no_reaction_comes_twice_in_a_row() {
        let mut it = new(Kind::Rhino, 5);
        let (mut seen, mut last) = ([false; 4], None);
        for step in 0..60 {
            it.poke(at(step as f32));
            let Act::Feel(Feeling::Poke, way) = it.act else {
                panic!("{:?}", it.act);
            };
            assert_ne!(last, Some(way));
            (last, seen[way as usize]) = (Some(way), true);
        }
        assert_eq!(seen, [true; 4]);
    }

    #[test]
    fn it_can_be_lifted_and_dropped() {
        for kind in Kind::ALL {
            let mut it = new(kind, 5);
            it.hold(50., 100., ROOM, at(1.));
            it.step(at(1.), ROOM);
            assert!(it.is_held() && it.up == 78.);
            // Not out of its place.
            it.hold(-500., 5000., ROOM, at(1.1));
            assert_eq!((it.x, it.up), (SIDE, ROOM.height));
            it.let_go(at(2.));
            run(&mut it, 2., 9., ROOM);
            assert_eq!(it.up, 0.);
        }
    }

    #[test]
    fn it_helps_an_agent_quickly_and_is_glad_at_the_end() {
        let wide = Room {
            width: 450.,
            ..ROOM
        };
        for kind in Kind::ALL {
            let mut it = new(kind, 5);
            it.put_on_headset();
            it.set_hours(kind != Kind::Owl, false, at(0.));
            run(&mut it, 0., 600., wide);
            assert!(it.asleep);
            it.tell(News::Job(Job::Working), at(600.));
            it.send(400.);
            it.watch(Some((420., -60.)), at(600.));
            run(&mut it, 600., HURRY + 0.1, wide);
            assert_eq!(it.x, 400., "{kind:?}");
            let picture = it.picture(at(600.9), false);
            assert_eq!(picture.pose.prop, Prop::Headset);
            assert_eq!(picture.pose.gaze.1, 1.);
            it.tell(News::Job(Job::Thinking), at(601.));
            run(&mut it, 601., 10., wide);
            assert_eq!(it.status(), "Miso is thinking");
            it.tell(News::Job(Job::Worried), at(620.));
            run(&mut it, 620., 1., wide);
            assert_eq!(it.picture(at(621.), false).pose.ears, (1., 1.));
            it.tell(News::JobEnded(true), at(630.));
            assert!(matches!(it.act, Act::Feel(Feeling::Cheer, _)));
            it.tell(News::JobEnded(true), at(640.));
            run(&mut it, 640., 5., wide);
            assert_eq!(it.mood, Mood::Idle);
        }
    }

    #[test]
    fn it_sleeps_at_its_own_hours() {
        for kind in Kind::ALL {
            for night in [true, false] {
                let mut it = new(kind, 5);
                it.set_hours(night, false, at(0.));
                run(&mut it, 0., 600., ROOM);
                assert_eq!(it.asleep, night != (kind == Kind::Owl), "{kind:?} {night}");
                // Nobody there: everyone sleeps.
                it.set_hours(night, true, at(600.));
                run(&mut it, 600., 60., ROOM);
                assert!(it.asleep);
                it.set_hours(night, false, at(700.));
                run(&mut it, 700., 5., ROOM);
                assert!(!it.asleep);
            }
        }
    }

    #[test]
    fn without_animations_nothing_moves() {
        let room = Room {
            still: true,
            ..ROOM
        };
        let mut it = new(Kind::Cat, 1);
        assert_eq!(it.step(at(9999.), room), Next::Never);
        it.tell(News::Playing(true), at(9999.));
        assert_eq!(it.step(at(9999.), room), Next::Never);
        assert_eq!(it.picture(at(9999.), true).pose.prop, Prop::Headphones);
        it.tell(News::DownloadStarted, at(9999.));
        assert_eq!(it.step(at(9999.), room), Next::Never);
        assert_eq!(it.picture(at(9999.), true).pose.prop, Prop::File);
    }
}
