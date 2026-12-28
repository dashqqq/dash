//! The light that a playing video throws on the window around the page.
//!
//! This file decides the colors. It has no timers and knows no pages.

use std::time::Duration;

use engine::Colors;
use gpui::{
    Bounds, Pixels, Rgba, Window, fill, linear_color_stop, linear_gradient, point, px, size,
};

use crate::theme::{self, Theme};

/// One blend takes this many of them, which is slow enough to be felt rather than seen.
pub const FADE_STEP: Duration = Duration::from_millis(100);
const FADE_STEPS: u8 = 14;
/// How much of the way to a new color one blend goes. A cut in the film is not a flash
/// around it.
const PART: f32 = 0.6;
/// Between the end of a blend and the next look at the video.
pub const PAUSE: Duration = Duration::from_millis(900);
/// A smaller change than this is not worth drawing. Out of 255.
const NOTICEABLE: f32 = 6.;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Light {
    /// Left, top and right, from 0 to 255.
    colors: [[f32; 3]; 3],
    /// From 0 to 1.
    strength: f32,
}

const DARKNESS: Light = Light {
    colors: [[0.; 3]; 3],
    strength: 0.,
};

pub struct Glow {
    /// A video plays in view in the selected tab, and it can be read.
    pub playing: bool,
    from: Light,
    to: Light,
    /// How far the blend from `from` to `to` has come.
    step: u8,
}

impl Glow {
    pub fn new() -> Self {
        Self {
            playing: false,
            from: DARKNESS,
            to: DARKNESS,
            step: FADE_STEPS,
        }
    }

    /// The video ended, or belongs to another tab now.
    /// Someone watches a video now.
    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn stop(&mut self, still: bool) {
        self.playing = false;
        self.aim(None, still);
    }

    /// Sets what to blend to. With `still`, nothing changes over time.
    pub fn aim(&mut self, colors: Option<Colors>, still: bool) {
        let now = self.now();
        let to = match colors {
            Some(colors) => {
                let mut colors = colors.map(|color| color.map(f32::from));
                if now.strength > 0. && !still {
                    let old = now.colors.iter().flatten();
                    for (new, old) in colors.iter_mut().flatten().zip(old) {
                        *new = old + (*new - old) * PART;
                    }
                }
                Light {
                    colors,
                    strength: 1.,
                }
            }
            // The colors stay while the light goes out.
            None => Light {
                strength: 0.,
                ..now
            },
        };
        let parts = |light: Light| light.colors.into_iter().flatten();
        let same = to.strength == self.to.strength
            && (to.strength == 0.
                || parts(to)
                    .zip(parts(self.to))
                    .all(|(a, b)| (a - b).abs() < NOTICEABLE));
        if same {
            return;
        }
        self.from = if now.strength == 0. {
            // It appears in its own color, not out of black.
            Light { strength: 0., ..to }
        } else {
            now
        };
        self.to = to;
        self.step = if still { FADE_STEPS } else { 0 };
    }

    pub fn is_blending(&self) -> bool {
        self.step < FADE_STEPS
    }

    pub fn is_lit(&self) -> bool {
        self.now().strength > 0.
    }

    pub fn advance(&mut self) {
        self.step = (self.step + 1).min(FADE_STEPS);
    }

    fn now(&self) -> Light {
        let part = f32::from(self.step) / f32::from(FADE_STEPS);
        let mix = |a: f32, b: f32| a + (b - a) * part;
        let mut light = self.to;
        light.strength = mix(self.from.strength, self.to.strength);
        for (color, from) in light.colors.iter_mut().zip(self.from.colors) {
            for (value, from) in color.iter_mut().zip(from) {
                *value = mix(from, *value);
            }
        }
        light
    }

    /// `surface` in the light of the left, the top and the right of the video.
    pub fn on(&self, surface: Rgba, theme: &Theme) -> [Rgba; 3] {
        let light = self.now();
        light.colors.map(|[r, g, b]| {
            let color = Rgba {
                r: r / 255.,
                g: g / 255.,
                b: b / 255.,
                a: 1.,
            };
            let mut strength = theme.glow * light.strength;
            loop {
                let mixed = theme::mix(surface, color, strength);
                // Bright videos in the dark theme, and dark ones in the light
                // theme, would hide the text.
                if strength < 0.01 || theme.is_readable_on(surface, mixed) {
                    return if strength < 0.01 { surface } else { mixed };
                }
                strength *= 0.9;
            }
        })
    }
}

/// The areas around the page in the sidebar layout, which meet without a seam:
/// everything starts from the plain color at the top left.
pub fn paint_around_page(
    chrome: Rgba,
    [left, top, right]: [Rgba; 3],
    window_size: gpui::Size<Pixels>,
    page: Bounds<Pixels>,
    window: &mut Window,
) {
    let blend = |angle, from: Rgba, start, to: Rgba| {
        linear_gradient(
            angle,
            linear_color_stop(from, start),
            linear_color_stop(to, 1.),
        )
    };
    let mut area = |x: Pixels, y: Pixels, width: Pixels, height: Pixels, background| {
        let bounds = Bounds::new(point(x, y), size(width, height));
        window.paint_quad(fill(bounds, background));
    };
    let (zero, full) = (px(0.), window_size);
    let half = (full.width - page.left()) / 2.;
    area(
        zero,
        zero,
        page.left(),
        full.height,
        blend(180., chrome, 0.25, left),
    );
    area(
        page.left(),
        zero,
        half,
        page.top(),
        blend(90., chrome, 0., top),
    );
    area(
        page.left() + half,
        zero,
        half,
        page.top(),
        blend(90., top, 0., right),
    );
    let below = full.height - page.top();
    area(
        page.right(),
        page.top(),
        full.width - page.right(),
        below,
        right.into(),
    );
    let width = page.right() - page.left();
    area(
        page.left(),
        page.bottom(),
        width,
        full.height - page.bottom(),
        blend(90., left, 0., right),
    );
}

/// The tab strip in the horizontal layout.
pub fn along_strip([left, _, right]: [Rgba; 3]) -> gpui::Background {
    linear_gradient(
        90.,
        linear_color_stop(left, 0.),
        linear_color_stop(right, 1.),
    )
}

/// Its color at a part of its length.
pub fn on_strip([left, _, right]: [Rgba; 3], at: f32) -> Rgba {
    theme::mix(left, right, at.clamp(0., 1.))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Colors = [[250, 10, 10]; 3];

    #[test]
    fn a_blend_has_four_steps_and_then_rests() {
        let mut glow = Glow::new();
        assert!(!glow.is_blending() && !glow.is_lit());
        glow.aim(Some(RED), false);
        let mut steps = 0;
        while glow.is_blending() {
            glow.advance();
            steps += 1;
        }
        assert_eq!(steps, FADE_STEPS);
        assert_eq!(glow.now().colors[0], [250., 10., 10.]);
        // Almost the same color again needs no drawing.
        glow.aim(Some([[252, 12, 9]; 3]), false);
        assert!(!glow.is_blending());
        glow.stop(false);
        assert!(glow.is_blending() && glow.is_lit());
    }

    #[test]
    fn without_animations_colors_change_at_once() {
        let mut glow = Glow::new();
        glow.aim(Some(RED), true);
        assert!(glow.is_lit() && !glow.is_blending());
        glow.stop(true);
        assert!(!glow.is_lit() && !glow.is_blending());
    }

    #[test]
    fn text_stays_readable_in_any_light() {
        let shades = [0, 60, 128, 200, 255];
        for theme in theme::every() {
            for surface in [theme.chrome, theme.raised] {
                for (r, g, b) in shades.into_iter().flat_map(|r| {
                    shades
                        .into_iter()
                        .flat_map(move |g| shades.into_iter().map(move |b| (r, g, b)))
                }) {
                    let mut glow = Glow::new();
                    glow.aim(Some([[r, g, b], [b, r, g], [g, b, r]]), true);
                    let lit = glow.on(surface, theme);
                    // Also everywhere between two of the colors.
                    for (from, to) in [
                        (surface, lit[0]),
                        (surface, lit[1]),
                        (lit[1], lit[2]),
                        (lit[0], lit[2]),
                    ] {
                        for part in 0..=10 {
                            let place = theme::mix(from, to, part as f32 / 10.);
                            for &behind in theme.behind() {
                                let place = theme::over(place, gpui::rgb(behind));
                                for text in [theme.text, theme.muted] {
                                    assert!(theme::contrast(text, place) >= 4.5);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
