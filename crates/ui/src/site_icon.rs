//! Finds site icons that would disappear on dash's own surface, such as black
//! ones in the dark theme.

use std::sync::Arc;

use gpui::{Image, Pixels, Rgba, px};

use crate::theme::{Theme, contrast};

/// Below this contrast, a pixel can hardly be seen.
const VISIBLE: f32 = 1.9;
/// How many of its pixels an icon can lose before nobody recognizes it.
const LOST: f32 = 0.7;
/// Icons that fill their square bring their own background.
const FILLED: f32 = 0.92;

#[derive(Clone)]
pub struct SiteIcon {
    pub image: Arc<Image>,
    /// Its width in pixels.
    pixels: f32,
    /// Needs something light behind it in the dark theme.
    fades_on_dark: bool,
    fades_on_light: bool,
}

impl SiteIcon {
    /// `pixels` is blue, green, red and opacity for each pixel.
    pub fn new(image: Arc<Image>, pixels: &[u8]) -> Self {
        let fades = |theme: &Theme| fades(pixels, theme.chrome) || fades(pixels, theme.selected);
        Self {
            image,
            pixels: ((pixels.len() / 4) as f32).sqrt(),
            fades_on_dark: fades(Theme::dark()),
            fades_on_light: fades(Theme::light()),
        }
    }

    /// The width to draw it at. Enlarging a small one a little only makes it blurred.
    pub fn side(&self, most: Pixels) -> Pixels {
        if self.pixels * 1.3 < f32::from(most) {
            px(self.pixels)
        } else {
            most
        }
    }

    /// The color to put behind it, if it needs one.
    pub fn plate(&self, theme: &'static Theme) -> Option<Rgba> {
        if theme.is_dark() {
            self.fades_on_dark.then_some(Theme::light().chrome)
        } else {
            self.fades_on_light.then_some(Theme::dark().selected)
        }
    }
}

fn fades(pixels: &[u8], surface: Rgba) -> bool {
    let part = |value: u8| f32::from(value) / 255.;
    let (mut drawn, mut lost, mut all) = (0., 0., 0.);
    for pixel in pixels.as_chunks::<4>().0 {
        all += 1.;
        let opacity = part(pixel[3]);
        drawn += opacity;
        let color = Rgba {
            r: part(pixel[2]),
            g: part(pixel[1]),
            b: part(pixel[0]),
            a: 1.,
        };
        if opacity > 0.1 && contrast(color, surface) < VISIBLE {
            lost += opacity;
        }
    }
    drawn > 0. && drawn < all * FILLED && lost / drawn >= LOST
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 16 by 16 icon with a disc of this color in the middle.
    fn icon(color: [u8; 3], radius: i32) -> SiteIcon {
        let mut pixels = Vec::new();
        for place in 0..256 {
            let (x, y) = (place % 16 - 8, place / 16 - 8);
            let inside = x * x + y * y <= radius * radius;
            pixels.extend(color);
            pixels.push(if inside { 255 } else { 0 });
        }
        SiteIcon::new(Arc::new(Image::empty()), &pixels)
    }

    #[test]
    fn only_icons_that_would_vanish_get_a_plate() {
        let plates = |icon: SiteIcon| {
            let plate = |theme| icon.plate(theme).is_some();
            (plate(Theme::dark()), plate(Theme::light()))
        };
        assert_eq!(plates(icon([0, 0, 0], 7)), (true, false));
        assert_eq!(plates(icon([30, 25, 24], 7)), (true, false));
        assert_eq!(plates(icon([255, 255, 255], 7)), (false, true));
        assert_eq!(plates(icon([40, 40, 220], 7)), (false, false));
        // It covers its whole square, so its own drawing is on it.
        assert_eq!(plates(icon([0, 0, 0], 20)), (false, false));
    }

    #[test]
    fn a_plate_makes_the_icon_visible() {
        let black = icon([0, 0, 0], 7);
        let plate = black.plate(Theme::dark()).unwrap();
        assert!(contrast(gpui::black().into(), plate) > 10.);
    }
}
