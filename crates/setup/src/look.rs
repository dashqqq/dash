//! Colors, letters and shapes of the window, as docs/design/SYSTEM.md has them.

use std::ptr::null_mut;

use windows::{
    Win32::{
        Foundation::{COLORREF, RECT},
        Graphics::{
            Gdi::{
                BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, COLOR_BTNFACE, COLOR_GRAYTEXT,
                COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT,
                CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreateSolidBrush,
                DEFAULT_CHARSET, DRAW_TEXT_FORMAT, DT_CALCRECT, DT_NOPREFIX, DT_WORDBREAK,
                DeleteDC, DeleteObject, DrawTextW, FillRect, GetSysColor, GetTextFaceW, HDC, HFONT,
                OUT_DEFAULT_PRECIS, SRCCOPY, SYS_COLOR_INDEX, SelectObject, SetBkMode,
                SetTextColor, TRANSPARENT,
            },
            GdiPlus::{
                DashCapRound, FillModeAlternate, GdipAddPathArc, GdipClosePathFigure,
                GdipCreateFromHDC, GdipCreatePath, GdipCreatePen1, GdipCreateSolidFill,
                GdipDeleteBrush, GdipDeleteGraphics, GdipDeletePath, GdipDeletePen, GdipDrawLines,
                GdipDrawPath, GdipFillPath, GdipSetPenLineCap197819, GdipSetPenLineJoin,
                GdipSetPixelOffsetMode, GdipSetSmoothingMode, GdiplusStartup, GdiplusStartupInput,
                GpGraphics, GpPath, GpPen, GpSolidFill, LineCapRound, LineJoinRound,
                PixelOffsetModeHalf, PointF, SmoothingModeAntiAlias, UnitPixel,
            },
        },
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            WindowsAndMessaging::{
                SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
            },
        },
    },
    core::HSTRING,
};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

use crate::bo::{Bo, HEIGHT, WIDTH};

/// 0xRRGGBB. The values of the theme Dash in `crates/ui/src/theme.rs`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors {
    pub is_dark: bool,
    pub chrome: u32,
    pub raised: u32,
    pub hover: u32,
    pub selected: u32,
    pub border: u32,
    /// The edge of what can be filled in, with 3:1.
    pub edge: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub on_accent: u32,
    pub danger: u32,
    pub on_danger: u32,
}

pub const LIGHT: Colors = Colors {
    is_dark: false,
    chrome: 0xeef0ee,
    raised: 0xffffff,
    hover: 0xe2e6e3,
    selected: 0xd5dcd8,
    border: 0xcdd4d0,
    edge: 0x7d8883,
    text: 0x1c2321,
    muted: 0x55605b,
    accent: 0x0f7a5c,
    on_accent: 0xffffff,
    danger: 0xb3261e,
    on_danger: 0xffffff,
};

pub const DARK: Colors = Colors {
    is_dark: true,
    chrome: 0x1b1e22,
    raised: 0x2a2f35,
    hover: 0x2c3138,
    selected: 0x363c45,
    border: 0x3d444d,
    edge: 0x7e8794,
    text: 0xe9ebee,
    muted: 0xa3abb7,
    accent: 0x5cc8a8,
    on_accent: 0x0c0f12,
    danger: 0xffa198,
    on_danger: 0x0c0f12,
};

/// As Windows is set now.
pub fn colors() -> Colors {
    if let Some(colors) = high_contrast() {
        return colors;
    }
    const SET: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    let light = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(SET)
        .and_then(|it| it.get_value::<u32, _>("AppsUseLightTheme"));
    if light.is_ok_and(|it| it == 0) {
        DARK
    } else {
        LIGHT
    }
}

fn high_contrast() -> Option<Colors> {
    let mut set = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: The structure says how large it is.
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            set.cbSize,
            Some((&raw mut set).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .ok()?;
    if !set.dwFlags.contains(HCF_HIGHCONTRASTON) {
        return None;
    }
    // SAFETY: Only asks.
    let color = |index: SYS_COLOR_INDEX| swap(unsafe { GetSysColor(index) });
    let (window, text) = (color(COLOR_WINDOW), color(COLOR_WINDOWTEXT));
    Some(Colors {
        is_dark: contrast(window, 0xffffff) > 4.5,
        chrome: window,
        raised: window,
        hover: color(COLOR_BTNFACE),
        selected: color(COLOR_BTNFACE),
        border: text,
        edge: text,
        text,
        muted: if contrast(window, color(COLOR_GRAYTEXT)) > 4.5 {
            color(COLOR_GRAYTEXT)
        } else {
            text
        },
        accent: color(COLOR_HIGHLIGHT),
        on_accent: color(COLOR_HIGHLIGHTTEXT),
        danger: color(COLOR_HIGHLIGHT),
        on_danger: color(COLOR_HIGHLIGHTTEXT),
    })
}

/// Windows has red at the other end.
pub fn swap(color: u32) -> u32 {
    (color & 0xff) << 16 | color & 0xff00 | color >> 16 & 0xff
}

pub fn colorref(color: u32) -> COLORREF {
    COLORREF(swap(color))
}

/// As WCAG counts it.
pub fn contrast(one: u32, two: u32) -> f64 {
    let light = |color: u32| {
        let part = |shift: u32| {
            let value = f64::from(color >> shift & 0xff) / 255.;
            if value <= 0.040_45 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
    };
    let (one, two) = (light(one) + 0.05, light(two) + 0.05);
    one.max(two) / one.min(two)
}

/// `part` of the way from one color to another.
pub fn mix(from: u32, to: u32, part: f32) -> u32 {
    let one = |shift: u32| {
        let (a, b) = ((from >> shift & 0xff) as f32, (to >> shift & 0xff) as f32);
        ((a + (b - a) * part).round() as u32) << shift
    };
    one(16) | one(8) | one(0)
}

#[derive(Clone, Copy)]
pub struct Fonts {
    pub title: HFONT,
    pub body: HFONT,
    pub strong: HFONT,
    pub small: HFONT,
}

impl Fonts {
    pub fn new(dpi: u32) -> Self {
        let font = |size: i32, names: &[(&str, i32)]| {
            let made = names.iter().map(|&(name, weight)| {
                // SAFETY: The name outlives the call. Without the font, Windows takes another.
                let font = unsafe {
                    CreateFontW(
                        -(size * dpi as i32 + 48) / 96,
                        0,
                        0,
                        0,
                        weight,
                        0,
                        0,
                        0,
                        DEFAULT_CHARSET,
                        OUT_DEFAULT_PRECIS,
                        CLIP_DEFAULT_PRECIS,
                        CLEARTYPE_QUALITY,
                        0,
                        &HSTRING::from(name),
                    )
                };
                (font, is_there(font, name))
            });
            let mut last = HFONT::default();
            for (font, right) in made {
                delete(last);
                last = font;
                if right {
                    break;
                }
            }
            last
        };
        let regular = [("Segoe UI Variable Text", 400), ("Segoe UI", 400)];
        let strong = [
            ("Segoe UI Variable Text Semibold", 600),
            ("Segoe UI Semibold", 600),
        ];
        let title = [
            ("Segoe UI Variable Display Semib", 600),
            ("Segoe UI Semibold", 600),
        ];
        Self {
            title: font(24, &title),
            body: font(14, &regular),
            strong: font(15, &strong),
            small: font(12, &regular),
        }
    }

    pub fn delete(self) {
        for font in [self.title, self.body, self.strong, self.small] {
            delete(font);
        }
    }
}

fn delete(font: HFONT) {
    if !font.is_invalid() {
        // SAFETY: Made here, and no control uses it any more.
        let _ = unsafe { DeleteObject(font.into()) };
    }
}

fn is_there(font: HFONT, name: &str) -> bool {
    let mut face = [0; 64];
    // SAFETY: A drawing surface in memory, given back below.
    let count = unsafe {
        let dc = CreateCompatibleDC(None);
        let before = SelectObject(dc, font.into());
        let count = GetTextFaceW(dc, Some(&mut face));
        SelectObject(dc, before);
        let _ = DeleteDC(dc);
        count
    };
    let count = (count.max(1) - 1) as usize;
    String::from_utf16_lossy(&face[..count]) == name
}

/// How high this text is in such a width.
pub fn height_of(text: &str, font: HFONT, width: i32) -> i32 {
    let mut place = RECT {
        right: width,
        ..Default::default()
    };
    if text.is_empty() {
        return 0;
    }
    // SAFETY: As in `is_there`.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let before = SelectObject(dc, font.into());
        let mut text: Vec<u16> = text.encode_utf16().collect();
        DrawTextW(
            dc,
            &mut text,
            &raw mut place,
            DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX,
        );
        SelectObject(dc, before);
        let _ = DeleteDC(dc);
    }
    place.bottom
}

/// Starts what draws round corners. It ends with the program.
pub fn start() {
    let input = GdiplusStartupInput {
        GdiplusVersion: 1,
        ..Default::default()
    };
    let mut token = 0;
    // SAFETY: Without its own thread, no output is needed.
    unsafe { GdiplusStartup(&raw mut token, &raw const input, null_mut()) };
}

/// Draws in memory first, so that nothing flickers.
pub fn paint(dc: HDC, place: RECT, draw: impl FnOnce(&Canvas)) {
    let (wide, high) = (place.right - place.left, place.bottom - place.top);
    // SAFETY: Everything made here is given back here, and used only in between.
    unsafe {
        let memory = CreateCompatibleDC(Some(dc));
        let bitmap = CreateCompatibleBitmap(dc, wide, high);
        let before = SelectObject(memory, bitmap.into());
        SetBkMode(memory, TRANSPARENT);
        draw(&Canvas { dc: memory });
        let _ = BitBlt(
            dc,
            place.left,
            place.top,
            wide,
            high,
            Some(memory),
            0,
            0,
            SRCCOPY,
        );
        SelectObject(memory, before);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
    }
}

pub struct Canvas {
    dc: HDC,
}

fn opaque(color: u32) -> u32 {
    0xff00_0000 | color
}

impl Canvas {
    pub fn fill(&self, place: RECT, color: u32) {
        // SAFETY: The brush is given back at once.
        unsafe {
            let brush = CreateSolidBrush(colorref(color));
            FillRect(self.dc, &raw const place, brush);
            let _ = DeleteObject(brush.into());
        }
    }

    pub fn text(
        &self,
        text: &str,
        mut place: RECT,
        font: HFONT,
        color: u32,
        how: DRAW_TEXT_FORMAT,
    ) {
        if text.is_empty() {
            // Windows reads one letter even then, if it is to shorten the text.
            return;
        }
        let mut text: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: The text outlives the call.
        unsafe {
            let before = SelectObject(self.dc, font.into());
            SetTextColor(self.dc, colorref(color));
            DrawTextW(self.dc, &mut text, &raw mut place, how | DT_NOPREFIX);
            SelectObject(self.dc, before);
        }
    }

    fn smooth(&self, draw: impl FnOnce(*mut GpGraphics)) {
        let mut graphics = null_mut();
        // SAFETY: Given back after drawing.
        unsafe {
            GdipCreateFromHDC(self.dc, &raw mut graphics);
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
            draw(graphics);
            GdipDeleteGraphics(graphics);
        }
    }

    /// Round corners, filled, or as a line of this width that stays inside.
    pub fn round(&self, place: RECT, radius: f32, color: u32, line: Option<f32>) {
        self.smooth(|graphics| {
            let half = line.unwrap_or(0.) / 2.;
            let (x, y) = (place.left as f32 + half, place.top as f32 + half);
            let (w, h) = (
                (place.right - place.left) as f32 - half * 2.,
                (place.bottom - place.top) as f32 - half * 2.,
            );
            let d = ((radius - half) * 2.).min(w).min(h).max(0.1);
            let mut path: *mut GpPath = null_mut();
            // SAFETY: Everything made here is given back here.
            unsafe {
                GdipCreatePath(FillModeAlternate, &raw mut path);
                GdipAddPathArc(path, x, y, d, d, 180., 90.);
                GdipAddPathArc(path, x + w - d, y, d, d, 270., 90.);
                GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0., 90.);
                GdipAddPathArc(path, x, y + h - d, d, d, 90., 90.);
                GdipClosePathFigure(path);
                if let Some(width) = line {
                    let mut pen: *mut GpPen = null_mut();
                    GdipCreatePen1(opaque(color), width, UnitPixel, &raw mut pen);
                    GdipDrawPath(graphics, pen, path);
                    GdipDeletePen(pen);
                } else {
                    let mut brush: *mut GpSolidFill = null_mut();
                    GdipCreateSolidFill(opaque(color), &raw mut brush);
                    GdipFillPath(graphics, brush.cast(), path);
                    GdipDeleteBrush(brush.cast());
                }
                GdipDeletePath(path);
            }
        });
    }

    pub fn line(&self, points: &[(f32, f32)], width: f32, color: u32) {
        let points: Vec<_> = points.iter().map(|&(x, y)| PointF { X: x, Y: y }).collect();
        self.smooth(|graphics| {
            let mut pen: *mut GpPen = null_mut();
            // SAFETY: The points outlive the call, and the pen is given back.
            unsafe {
                GdipCreatePen1(opaque(color), width, UnitPixel, &raw mut pen);
                GdipSetPenLineCap197819(pen, LineCapRound, LineCapRound, DashCapRound);
                GdipSetPenLineJoin(pen, LineJoinRound);
                GdipDrawLines(graphics, pen, points.as_ptr(), points.len() as i32);
                GdipDeletePen(pen);
            }
        });
    }

    /// Bo with the middle at `x` and the feet at `bottom`. `dot` is whole pixels of the screen, so
    /// that every edge is sharp.
    pub fn bo(&self, bo: &Bo, x: i32, bottom: i32, dot: i32) {
        let (left, top) = (x - WIDTH * dot / 2, bottom - HEIGHT * dot);
        for &(column, row, long, color) in bo {
            let (x, y) = (left + i32::from(column) * dot, top + i32::from(row) * dot);
            let place = RECT {
                left: x,
                top: y,
                right: x + i32::from(long) * dot,
                bottom: y + dot,
            };
            self.fill(place, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_can_be_read() {
        for it in [LIGHT, DARK] {
            for place in [it.chrome, it.raised, it.hover, it.selected] {
                assert!(contrast(it.text, place) >= 4.5);
                assert!(contrast(it.muted, place) >= 4.5);
            }
            assert!(contrast(it.on_accent, it.accent) >= 4.5);
            assert!(contrast(it.on_danger, it.danger) >= 4.5);
            for mark in [it.accent, it.danger, it.edge] {
                assert!(contrast(mark, it.chrome) >= 3.);
                assert!(contrast(mark, it.raised) >= 3.);
            }
        }
    }

    #[test]
    fn a_button_without_words_can_be_drawn() {
        use windows::Win32::Graphics::Gdi::{DT_END_ELLIPSIS, DT_SINGLELINE, GetDC, ReleaseDC};

        let place = RECT {
            right: 40,
            bottom: 20,
            ..Default::default()
        };
        start();
        let fonts = Fonts::new(96);
        // SAFETY: Given back below. Nothing is drawn on the screen, only in memory.
        let screen = unsafe { GetDC(None) };
        // SAFETY: As above.
        let memory = unsafe { CreateCompatibleDC(Some(screen)) };
        paint(memory, place, |canvas| {
            canvas.text("", place, fonts.body, 0, DT_SINGLELINE | DT_END_ELLIPSIS);
            canvas.round(place, 8., 0, None);
        });
        // SAFETY: As above.
        unsafe {
            let _ = DeleteDC(memory);
            ReleaseDC(None, screen);
        }
        fonts.delete();
    }

    #[test]
    fn the_colors_are_those_of_dash() {
        let theme = include_str!("../../ui/src/theme.rs");
        for (it, head) in [(LIGHT, "(Self::Dash, false)"), (DARK, "(Self::Dash, true)")] {
            let start = theme.find(head).unwrap();
            let part = &theme[start..start + 700];
            for (name, color) in [
                ("chrome", it.chrome),
                ("raised", it.raised),
                ("hover", it.hover),
                ("selected", it.selected),
                ("border", it.border),
                ("text", it.text),
                ("muted", it.muted),
            ] {
                assert!(part.contains(&format!("{name}: 0x{color:06x}ff")), "{name}");
            }
            assert!(part.contains(&format!("accent: 0x{:06x}", it.accent)));
        }
    }
}
