//! The companion that shows what dash is doing and looks after the PC.

mod body;
mod home;
mod mind;
mod pixels;

pub use body::Kind;
pub use home::{Block, home, rise, wide};
pub use mind::{
    Companion, GREETS, HURRY, Job, MIDDLE, Mood, News, Next, Picture, Room, SIDE, greeting,
};
pub use pixels::{HEIGHT, Run, WIDTH};

use body::Pose;
use std::time::Duration;

use gpui::{Bounds, Pixels, Window, fill, point, px, size};

/// It sits there and looks at the user, or greets them if they have pointed at it for
/// this long. Also returns how high it is in the air.
pub fn portrait(kind: Kind, coat: usize, greets: Option<Duration>) -> (Vec<Run>, f32) {
    let (pose, up) = greets.map_or((Pose::default(), 0.), |since| greeting(kind, since));
    (body::draw(kind, kind.coats()[coat.min(3)], &pose), up)
}

/// The screen pixels that one sprite pixel gets on each side: whole ones, so that it is
/// sharp at every display scaling. (GPUI blurs images that it enlarges.)
pub fn device_dot(dot: f32, scale: f32) -> f32 {
    (dot * scale).round().max(1.)
}

/// Draws it with its middle at `x` and its feet at `bottom`.
pub fn paint(
    runs: &[Run],
    x: Pixels,
    bottom: Pixels,
    dot: f32,
    mirrored: bool,
    window: &mut Window,
) {
    let scale = window.scale_factor();
    let device = device_dot(dot, scale);
    let left = (f32::from(x) * scale - MIDDLE * device).round();
    let top = (f32::from(bottom) * scale).round() - HEIGHT as f32 * device;
    for run in runs {
        let at = if mirrored {
            WIDTH as f32 - f32::from(run.x) - f32::from(run.length)
        } else {
            f32::from(run.x)
        };
        let origin = point(
            px((left + at * device) / scale),
            px((top + f32::from(run.y) * device) / scale),
        );
        let size = size(
            px(f32::from(run.length) * device / scale),
            px(device / scale),
        );
        window.paint_quad(fill(Bounds::new(origin, size), run.color));
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    use super::body::{Eyes, Mouth, Pose, Prop, draw};
    use super::{HEIGHT, Kind, WIDTH};

    /// The setup has no GPUI, so it brings pictures of Bo along. `DASH_WRITE_BO=1 cargo test -p ui
    /// setup_shows` writes them again after a change of the cat.
    #[test]
    fn the_setup_shows_the_same_bo() {
        let poses = [
            ("SITS", Pose::default()),
            (
                "BRINGS",
                Pose {
                    prop: Prop::File,
                    ..Pose::default()
                },
            ),
            (
                "GLAD",
                Pose {
                    eyes: Eyes::Happy,
                    mouth: Mouth::Smile,
                    tail: 0.25,
                    ..Pose::default()
                },
            ),
            (
                "WAVES",
                Pose {
                    paw: 1.,
                    mouth: Mouth::Smile,
                    ..Pose::default()
                },
            ),
            (
                "SORRY",
                Pose {
                    ears: (1., 1.),
                    eyes: Eyes::Half,
                    head: (0., 1.),
                    ..Pose::default()
                },
            ),
        ];
        let mut text = format!(
            "//! Bo, as `crates/ui/src/companion` draws it. A test there writes this file.\n\n\
             pub const WIDTH: i32 = {WIDTH};\npub const HEIGHT: i32 = {HEIGHT};\n\n\
             /// Place and length of a row of pixels, and its color as 0xRRGGBB.\n\
             pub type Bo = [(u8, u8, u8, u32)];\n"
        );
        for (name, pose) in poses {
            write!(text, "\n#[rustfmt::skip]\npub const {name}: &Bo = &[").unwrap();
            let runs = draw(Kind::Cat, Kind::Cat.coats()[0], &pose);
            for (index, run) in runs.iter().enumerate() {
                let start = if index % 5 == 0 { "\n    " } else { " " };
                let color = u32::from(run.color) >> 8;
                let (x, y, long) = (run.x, run.y, run.length);
                write!(text, "{start}({x}, {y}, {long}, 0x{color:06x}),").unwrap();
            }
            text += "\n];\n";
        }
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../setup/src/bo.rs");
        if std::env::var_os("DASH_WRITE_BO").is_some() {
            std::fs::write(file, &text).unwrap();
        }
        let there = std::fs::read_to_string(file).unwrap().replace("\r\n", "\n");
        assert!(there == text, "see the comment at this test");
    }
}
