//! What it sits on at the page of a new tab. Each theme has its own, and it never moves.
//! Lengths are in the companion's own pixels.

use super::Kind;
use crate::theme::Look;

/// As wide as this they are drawn, and the companion's middle is above the middle.
const WIDE: f32 = 36.;

/// How wide its home is. The horn of the rhino and the tail of the red panda need more room.
pub fn wide(kind: Kind) -> f32 {
    match kind {
        Kind::Rhino | Kind::RedPanda => WIDE + 2. * MORE,
        Kind::Cat | Kind::Owl => WIDE,
    }
}

/// A wider one is drawn out by this much at each of two places.
const MORE: f32 = 3.;
const DRAWN_OUT: [f32; 2] = [25., 13.];

fn draw_out(blocks: &mut [Block]) {
    for place in DRAWN_OUT {
        for (x, _, w, ..) in blocks.iter_mut() {
            if *x >= place {
                *x += MORE;
            } else if *x + *w >= place {
                *w += MORE;
            }
        }
    }
}

/// From the left end, from the ground up, width, height, color, and how much of it is seen.
pub type Block = (f32, f32, f32, f32, u32, f32);

/// How high its top is, and what it is made of.
pub fn home(look: Look, dark: bool, kind: Kind) -> (f32, Vec<Block>) {
    let (high, mut blocks) = drawn(look, dark);
    if wide(kind) > WIDE {
        draw_out(&mut blocks);
    }
    (high, blocks)
}

fn drawn(look: Look, dark: bool) -> (f32, Vec<Block>) {
    let side = |light: u32, night: u32| if dark { night } else { light };
    let solid = |blocks: &[(f32, f32, f32, f32, u32)]| {
        let blocks = blocks.iter();
        blocks
            .map(|&(x, y, w, h, color)| (x, y, w, h, color, 1.))
            .collect()
    };
    match look {
        // A flat cushion.
        Look::Dash => {
            let (main, low, seam) = (
                side(0x2fa884, 0x1f7f64),
                side(0x23876a, 0x175f4b),
                side(0x5cc7a7, 0x35a384),
            );
            let blocks = [
                (2., 0., 32., 1., low),
                (0., 1., 36., 1., main),
                (1., 2., 34., 1., seam),
            ];
            (3., solid(&blocks))
        }
        // A thick tile that lets the picture behind it through.
        Look::Glass => {
            let blocks = vec![
                (0., 0., 36., 3., 0xffffff, 0.34),
                (0., 2., 36., 1., 0xffffff, 0.5),
                (0., 0., 36., 1., 0x3d6f9c, 0.3),
            ];
            (3., blocks)
        }
        // A closed book.
        Look::Ink => {
            let (cover, paper) = (0x3a3a3a, 0xd8d8d8);
            let blocks = [
                (0., 0., 36., 1., cover),
                (0., 1., 2., 2., cover),
                (2., 1., 32., 2., paper),
                (4., 1., 28., 1., 0xa8a8a8),
                (0., 3., 36., 1., cover),
            ];
            (4., solid(&blocks))
        }
        // A stone that is still warm.
        Look::Dusk => {
            let (low, main, warm) = (
                side(0x8f6a6a, 0x3f3048),
                side(0xb08480, 0x5a4460),
                side(0xe0b09a, 0x8d6272),
            );
            let blocks = [
                (0., 0., 36., 1., low),
                (1., 1., 34., 1., main),
                (3., 2., 30., 1., warm),
            ];
            (3., solid(&blocks))
        }
        // A bench on a veranda.
        Look::Monsoon => {
            let (legs, seat, light) = (
                side(0x6d5138, 0x3d3128),
                side(0x94704e, 0x59483a),
                side(0xb58c64, 0x776150),
            );
            let blocks = [
                (4., 0., 3., 2., legs),
                (29., 0., 3., 2., legs),
                (0., 2., 36., 1., seat),
                (0., 3., 36., 1., light),
            ];
            (4., solid(&blocks))
        }
        // The edge of a roof, with a neon tube.
        Look::Arcade => {
            let (wall, line) = (side(0x4b4470, 0x241d42), side(0x6a6296, 0x3a3163));
            let mut blocks = vec![
                (0., 0., 36., 3., wall, 1.),
                (0., 3., 36., 1., side(0xe0559f, 0xff5fae), 1.),
            ];
            for x in [3., 11., 19., 27.] {
                blocks.push((x, 1., 6., 1., line, 1.));
            }
            (4., blocks)
        }
        // A sill of stone. A corner of it is gone, and a crack goes on from there.
        Look::Gothic => {
            let colors = [
                side(0xf4effb, 0xb7a5dc),
                side(0xb3a7c8, 0x5d5079),
                side(0x9184aa, 0x423759),
                side(0x6d6085, 0x231c33),
            ];
            let rows = [
                "1111111111111111111111111111111.....",
                "222222222222222222222222222224111...",
                "2222242222222222222222222222242221..",
                ".33333333333333333333333333333433333",
                "..44444444444444444444444444444444..",
                "...2222222241222222222412222222223..",
                "...2333333341333333333413333333333..",
                "..11111111111111111111111111111111..",
            ];
            picture(&rows, &colors)
        }
        // An envelope with its flap closed by a seal. The companion brings one like it.
        Look::Berry => {
            let colors = [
                side(0xa95570, 0x6d3a52),
                side(0xfffaf4, 0xf3e0da),
                side(0xf9c9d6, 0xd9a9b8),
                side(0xc93a62, 0xc23f63),
                side(0xee8099, 0xe87f98),
                side(0x8f2343, 0x7d2140),
            ];
            let rows = [
                "111111111111111111111111111111111111",
                "121133333333333333333333333333331121",
                "122211333333333333333333333333112221",
                "122222113333333344443333333311222221",
                "122222221133333455444333331122222221",
                "122222222211113454446311112222222221",
                "122222222222222444446222222222222221",
                "122222222222222246662222222222222221",
                "111111111111111111111111111111111111",
            ];
            picture(&rows, &colors)
        }
        // Two books on each other.
        Look::AfterHours => {
            let colors = [
                side(0xc7768f, 0xb3627f),
                side(0x9d5470, 0x7f4260),
                side(0xfffaf0, 0xe8e0dc),
                side(0xd9cfd0, 0xb0a5b0),
                side(0x7f87cc, 0x6a72b8),
                side(0x5b62a3, 0x464c86),
                side(0xf0c070, 0xe9b566),
            ];
            let rows = [
                "...1111111111111111111111111111111..",
                "...227223333333333333333333333333...",
                "...227224444433333333444444433333...",
                "...2222222222222222222222222222222..",
                "555555555555555555555555555555555555",
                "66766733333333333333333333333333333.",
                "66766733344444444444333333444444333.",
                "666666666666666666666666666666666666",
            ];
            picture(&rows, &colors)
        }
        // A wooden bench.
        Look::Sakura => {
            let colors = [
                side(0xc99a72, 0x8a6350),
                side(0xa87650, 0x65463d),
                side(0x7d5439, 0x432e2c),
                side(0xe3bb92, 0xb08468),
            ];
            let rows = [
                "444444444444444444444444444444444444",
                "111111111111111111111111111111111111",
                "333333333333333333333333333333333333",
                "222222222222222222222222222222222222",
                "...333........................333...",
                "...33..........................33...",
                "...33..........................33...",
            ];
            picture(&rows, &colors)
        }
        // A log with moss on it, cut at both ends.
        Look::Meadow => {
            let colors = [
                side(0x7fae60, 0x4d7541),
                side(0xa9cf7c, 0x7da35a),
                side(0x9a7355, 0x65493a),
                side(0x77553c, 0x46312a),
                side(0xe6cda0, 0xc4a578),
                side(0xb98f63, 0x8d6a4a),
            ];
            let rows = [
                "..11122111111111111111122111221.....",
                ".55511111331111111113331111111155...",
                "5666533333333433333333333343335665..",
                "5655633443333333334443333333356556..",
                "5666533333333333333333344333335665..",
                ".55544444444444444444444444444455...",
            ];
            picture(&rows, &colors)
        }
        // A shelf of ice with snow on it.
        Look::Frost => {
            let colors = [
                side(0xe3f3fc, 0xe8f7ff),
                side(0xb9def3, 0xb5dbf0),
                side(0x93cdec, 0x67b0d8),
                side(0x5fa9d2, 0x3d7ea9),
                side(0x3f87b3, 0x255577),
            ];
            let rows = [
                "...111111111111111111111111111111...",
                ".1111111111111111111111111111111111.",
                "122111122221111122211111221111122211",
                "333224433332224433322444332224433322",
                ".3334443333344443333344433333444333.",
                "..44.55444...5544.4455...5544..445..",
                "..4...55..............5...5.....4...",
            ];
            picture(&rows, &colors)
        }
        // The lower lip of a porthole, with its bolts.
        Look::Orbit => {
            let colors = [
                side(0xd3cdf0, 0xb5afd8),
                side(0xc4bfdd, 0x7f79a8),
                side(0xa29cc4, 0x5a547f),
                side(0x6f68a0, 0x2e2950),
                side(0xffcf78, 0xffd68a),
            ];
            let rows = [
                "111111111111111111111111111111111111",
                "122222222222222222222222222222222221",
                ".2332333332333332333332333332333323.",
                ".3443333344333334433333443333344333.",
                "..33333333333333333333333333333333..",
                "....4444444444444444444444444444....",
            ];
            picture(&rows, &colors)
        }
        // A tile of glass with light on it.
        Look::Lagoon => {
            let colors = [
                side(0xffffff, 0xc9fff1),
                side(0xa5f0dc, 0x67e2bd),
                side(0x5ed1bc, 0x35ad97),
                side(0x37ab9c, 0x1f7f78),
                side(0x23877e, 0x145a5a),
            ];
            let rows = [
                "..22222222222222222222222222222222..",
                ".2111111111111111111111111111222222.",
                "221111111111111111111122222222222223",
                "222222222222222222222222222222222223",
                "233333333333333333333333333333333334",
                ".4444444444444433333333344444444444.",
                "..55555555555555555555555555555555..",
            ];
            picture(&rows, &colors)
        }
        // One old book in red leather, with brass at its corners and a clasp.
        Look::Library => {
            let colors = [
                side(0xa8434f, 0x8a3342),
                side(0x7d2c3b, 0x5c202d),
                side(0xd6a452, 0xd9a55a),
                side(0xfbf0d8, 0xe6d5b4),
                side(0xd8c49c, 0xb59f7a),
            ];
            let rows = [
                "333111111111111111111111111111111333",
                "311111111111111111111111111111111113",
                "222222222222222222222222222222222222",
                "124444444444444444433344444444444444",
                "125555555555555555433355555555555555",
                "124444444444444444433344444444444444",
                "222222222222222222222222222222222222",
                "311111111111111111111111111111111113",
                "333111111111111111111111111111111333",
            ];
            picture(&rows, &colors)
        }
        // A grille on a roof, with light below it.
        Look::Neon => {
            let colors = [
                side(0x86b3c0, 0x6d93b4),
                side(0x5f95a5, 0x34506f),
                side(0x2d4f5b, 0x0a1322),
                side(0x17a7ad, 0x5ce9e1),
            ];
            let rows = [
                "111111111111111111111111111111111111",
                "122222222222222222222222222222222221",
                "123322332233223322332233223322332221",
                "123422342234223422342234223422342221",
                "123422342234223422342234223422342221",
                "122222222222222222222222222222222221",
                ".2222..........................2222.",
            ];
            picture(&rows, &colors)
        }
    }
}

/// From rows of signs, the highest one first. "1" is the first color.
fn picture(rows: &[&str], colors: &[u32]) -> (f32, Vec<Block>) {
    let mut blocks = Vec::new();
    for (down, row) in rows.iter().enumerate() {
        let up = (rows.len() - 1 - down) as f32;
        let mut x = 0;
        for run in row.as_bytes().chunk_by(|a, b| a == b) {
            if run[0] != b'.' {
                let color = colors[usize::from(run[0] - b'1')];
                blocks.push((x as f32, up, run.len() as f32, 1., color, 1.));
            }
            x += run.len();
        }
    }
    (rows.len() as f32, blocks)
}

/// How high the ground is this far from the middle of the home: a step up at each end.
pub fn rise(high: f32, away: f32, wide: f32) -> f32 {
    let inside = wide / 2. + 1. - away.abs();
    inside.clamp(0., high).floor()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::companion::{MIDDLE, portrait};

    #[test]
    fn all_of_it_is_above_its_home() {
        for kind in Kind::ALL {
            let (runs, _) = portrait(kind, 0, None);
            let left = runs.iter().map(|run| f32::from(run.x)).fold(99., f32::min);
            let right = runs
                .iter()
                .map(|run| f32::from(run.x) + f32::from(run.length));
            let right = right.fold(0., f32::max);
            // It may look to either side.
            let reach = (MIDDLE - left).max(right - MIDDLE);
            assert!(reach <= wide(kind) / 2., "{kind:?}: {reach}");
        }
    }

    #[test]
    fn every_home_is_whole_and_carries_it() {
        for (look, kind) in Look::ALL
            .into_iter()
            .flat_map(|it| Kind::ALL.map(|kind| (it, kind)))
        {
            for dark in [false, true] {
                let (high, blocks) = home(look, dark, kind);
                assert!((3. ..=9.).contains(&high), "{look:?}");
                for &(x, y, w, h, _, part) in &blocks {
                    assert!(x >= 0. && x + w <= wide(kind), "{look:?} at {x}");
                    assert!(y >= 0. && y + h <= high, "{look:?} at {y}");
                    assert!([x, y, w, h].iter().all(|it| it.fract() == 0.));
                    assert!((0. ..=1.).contains(&part));
                }
                // Something is right below its feet.
                let below = blocks.iter().any(|&(x, y, w, h, ..)| {
                    x <= wide(kind) / 2. - 4. && x + w >= wide(kind) / 2. + 4. && y + h == high
                });
                assert!(below, "{look:?}");
            }
        }
    }

    #[test]
    fn it_steps_up_and_down_again() {
        assert_eq!(rise(4., 0., WIDE), 4.);
        assert_eq!(rise(4., 12., WIDE), 4.);
        assert_eq!(rise(4., 17., WIDE), 2.);
        assert_eq!(rise(4., -40., WIDE), 0.);
    }
}
