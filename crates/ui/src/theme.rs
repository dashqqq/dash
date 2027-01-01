//! Design tokens: every color, size and duration the interface uses.
//!
//! What they are for is written in `docs/design/SYSTEM.md`. A view asks for a role, such
//! as "raised", and each theme says what that looks like.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
};

use gpui::{AnyWindowHandle, Corners, Pixels, Rgba, Window, WindowAppearance, WindowId, px};

use crate::motion;

#[derive(Clone, Debug)]
pub struct Theme {
    /// Sidebar, tab strip and toolbar. See-through in one theme.
    pub chrome: Rgba,
    /// dash's own pages, where a page of the web would be.
    pub page: Rgba,
    /// Fields and popups, which sit above the others.
    pub raised: Rgba,
    pub hover: Rgba,
    pub selected: Rgba,
    pub border: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub accent: Rgba,
    /// Text on the accent.
    pub on_accent: Rgba,
    /// Behind selected text.
    pub highlight: Rgba,
    pub warning: Rgba,
    pub danger: Rgba,
    /// How much of a video's color the chrome takes on, at most.
    pub glow: f32,
    pub shape: Shape,
}

/// What a theme does with corners, edges and letters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// Small buttons inside a row.
    pub small: Pixels,
    /// Buttons, fields, tabs and rows.
    pub radius: Pixels,
    /// Panels, menus and the page area.
    pub large: Pixels,
    /// The width of borders.
    pub edge: Pixels,
    pub font: &'static str,
    /// The corners of the selected tab.
    pub tab: Corners<Pixels>,
    /// A line in the accent marks the selected tab.
    pub bar: bool,
    /// Titles are drawn in large pixels, and things move in steps.
    pub pixels: bool,
    /// The edge of the address bar stands out as much as a button.
    pub framed: bool,
}

const ROUND: Shape = Shape {
    small: px(5.),
    radius: px(8.),
    large: px(10.),
    edge: px(1.),
    font: "Segoe UI Variable Text",
    tab: every_corner(8.),
    bar: false,
    pixels: false,
    framed: false,
};

/// Tabs like pills.
const GLASSY: Shape = Shape {
    tab: every_corner(16.),
    ..ROUND
};

/// Almost straight, and one bright line.
const DRAWN: Shape = Shape {
    small: px(2.),
    radius: px(4.),
    large: px(6.),
    tab: every_corner(4.),
    bar: true,
    ..ROUND
};

/// Soft as a cushion.
const SOFT: Shape = Shape {
    small: px(7.),
    radius: px(12.),
    large: px(16.),
    tab: every_corner(12.),
    ..ROUND
};

/// Tabs like leaves.
const LEAFY: Shape = Shape {
    tab: Corners {
        top_left: px(14.),
        top_right: px(4.),
        bottom_right: px(14.),
        bottom_left: px(4.),
    },
    ..ROUND
};

/// Chipped stone. The selected tab has the shoulders of an arch.
const CHIPPED: Shape = Shape {
    small: px(2.),
    radius: px(4.),
    large: px(8.),
    tab: Corners {
        top_left: px(16.),
        top_right: px(16.),
        bottom_right: px(2.),
        bottom_left: px(2.),
    },
    bar: true,
    framed: true,
    ..ROUND
};

/// Letters, with one turned corner.
const POSTAL: Shape = Shape {
    small: px(6.),
    radius: px(11.),
    large: px(14.),
    tab: Corners {
        top_left: px(11.),
        top_right: px(18.),
        bottom_right: px(11.),
        bottom_left: px(11.),
    },
    framed: true,
    ..ROUND
};

/// Soft, like a chair that one stays in.
const HOMELY: Shape = Shape {
    small: px(5.),
    radius: px(9.),
    large: px(12.),
    tab: every_corner(9.),
    bar: true,
    framed: true,
    ..ROUND
};

/// Straight, with one corner cut.
const WIRED: Shape = Shape {
    small: px(2.),
    radius: px(3.),
    large: px(4.),
    tab: Corners {
        top_left: px(2.),
        top_right: px(14.),
        bottom_right: px(2.),
        bottom_left: px(2.),
    },
    bar: true,
    framed: true,
    ..ROUND
};

/// Round, with one pointed end like a petal.
const PETAL: Shape = Shape {
    small: px(7.),
    radius: px(13.),
    large: px(16.),
    tab: Corners {
        top_left: px(16.),
        top_right: px(3.),
        bottom_right: px(16.),
        bottom_left: px(16.),
    },
    framed: true,
    ..ROUND
};

/// Like something that has grown: large above, small below.
const GROWN: Shape = Shape {
    small: px(8.),
    radius: px(12.),
    large: px(18.),
    tab: Corners {
        top_left: px(18.),
        top_right: px(18.),
        bottom_right: px(6.),
        bottom_left: px(6.),
    },
    framed: true,
    ..ROUND
};

/// Cut like ice.
const FACET: Shape = Shape {
    small: px(3.),
    radius: px(5.),
    large: px(6.),
    tab: Corners {
        top_left: px(12.),
        top_right: px(3.),
        bottom_right: px(12.),
        bottom_left: px(3.),
    },
    framed: true,
    ..ROUND
};

/// Round like a porthole.
const DOCKED: Shape = Shape {
    small: px(9.),
    radius: px(16.),
    large: px(20.),
    tab: every_corner(18.),
    framed: true,
    ..ROUND
};

/// As round as it gets.
const GLOSSY: Shape = Shape {
    small: px(10.),
    radius: px(17.),
    large: px(22.),
    tab: Corners {
        top_left: px(18.),
        top_right: px(18.),
        bottom_right: px(18.),
        bottom_left: px(4.),
    },
    framed: true,
    ..ROUND
};

/// Like the back of a book.
const BOUND: Shape = Shape {
    small: px(3.),
    radius: px(6.),
    large: px(8.),
    tab: Corners {
        top_left: px(3.),
        top_right: px(10.),
        bottom_right: px(10.),
        bottom_left: px(3.),
    },
    bar: true,
    framed: true,
    ..ROUND
};

const fn every_corner(radius: f32) -> Corners<Pixels> {
    Corners {
        top_left: px(radius),
        top_right: px(radius),
        bottom_right: px(radius),
        bottom_left: px(radius),
    }
}

const SQUARE: Shape = Shape {
    small: px(0.),
    radius: px(0.),
    large: px(0.),
    edge: px(2.),
    font: "Cascadia Mono",
    tab: every_corner(0.),
    bar: false,
    pixels: true,
    framed: false,
};

/// The colors that a theme chooses. The others follow from them.
struct Paint {
    dark: bool,
    chrome: u32,
    page: u32,
    raised: u32,
    hover: u32,
    selected: u32,
    border: u32,
    text: u32,
    muted: u32,
    accent: u32,
    glow: f32,
    shape: Shape,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Look {
    #[default]
    Dash,
    /// What is behind the window shows through, blurred by Windows.
    Glass,
    Ink,
    Dusk,
    Monsoon,
    Arcade,
    Gothic,
    Berry,
    AfterHours,
    Neon,
    Sakura,
    Meadow,
    Frost,
    Orbit,
    Lagoon,
    Library,
}

impl Look {
    pub const ALL: [Self; 16] = [
        Self::Dash,
        Self::Glass,
        Self::Ink,
        Self::Dusk,
        Self::Monsoon,
        Self::Arcade,
        Self::Gothic,
        Self::Berry,
        Self::AfterHours,
        Self::Neon,
        Self::Sakura,
        Self::Meadow,
        Self::Frost,
        Self::Orbit,
        Self::Lagoon,
        Self::Library,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Dash => "Dash",
            Self::Glass => "Glass",
            Self::Ink => "Ink",
            Self::Dusk => "Dusk",
            Self::Monsoon => "Monsoon",
            Self::Arcade => "Arcade",
            Self::Gothic => "Gothic Midnight",
            Self::Berry => "Berry Post",
            Self::AfterHours => "After Hours",
            Self::Neon => "Neon Circuit",
            Self::Sakura => "Sakura Station",
            Self::Meadow => "Meadow Mail",
            Self::Frost => "Frostline",
            Self::Orbit => "Orbit",
            Self::Lagoon => "Lagoon",
            Self::Library => "Velvet Library",
        }
    }

    /// The first steps show these. All of them are in Settings.
    pub const FIRST: [Self; 6] = [
        Self::Dash,
        Self::Glass,
        Self::Ink,
        Self::Dusk,
        Self::Monsoon,
        Self::Arcade,
    ];

    /// Came with this version.
    pub fn is_new(self) -> bool {
        matches!(
            self,
            Self::Gothic
                | Self::Berry
                | Self::AfterHours
                | Self::Neon
                | Self::Sakura
                | Self::Meadow
                | Self::Frost
                | Self::Orbit
                | Self::Lagoon
                | Self::Library
        )
    }

    /// Whether there is a picture around the ledge in the sidebar as well.
    pub fn has_ledge_scene(self) -> bool {
        self.is_new()
    }

    pub fn has_light(self) -> bool {
        self != Self::Ink
    }

    /// Its picture is made of large pixels.
    pub fn is_pixel(self) -> bool {
        self == Self::Arcade || self.is_new()
    }

    /// In a few words, for Settings.
    pub fn about(self) -> &'static str {
        match self {
            Self::Dash => "Ink, paper and sea green",
            Self::Glass => "Your desktop shines through",
            Self::Ink => "True black, always dark",
            Self::Dusk => "Warm paper, glowing embers",
            Self::Monsoon => "Wet leaves and rain",
            Self::Arcade => "Square, bold, a bit silly",
            Self::Gothic => "A ruin, a large moon, lit windows",
            Self::Berry => "Stamps, letters and strawberries",
            Self::AfterHours => "One lamp, rain on the window",
            Self::Neon => "Night train, wet streets",
            Self::Sakura => "A cherry tree beside the railway",
            Self::Meadow => "Mossy roof, tall sunflowers",
            Self::Frost => "Clear ice below northern lights",
            Self::Orbit => "Rings, stars, an observatory",
            Self::Lagoon => "A coral reef and clear bubbles",
            Self::Library => "Old books, brass and a red chair",
        }
    }

    pub fn setting(self) -> String {
        self.name().to_lowercase().replace(' ', "-")
    }

    pub fn from_setting(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|look| look.setting() == text)
    }

    fn paint(self, dark: bool) -> Paint {
        match (self, dark) {
            (Self::Dash, true) => Paint {
                dark: true,
                chrome: 0x1b1e22ff,
                page: 0x212529ff,
                raised: 0x2a2f35ff,
                hover: 0x2c3138ff,
                selected: 0x363c45ff,
                border: 0x3d444dff,
                text: 0xe9ebeeff,
                muted: 0xa3abb7ff,
                accent: 0x5cc8a8,
                glow: 0.8,
                shape: ROUND,
            },
            (Self::Dash, false) => Paint {
                dark: false,
                chrome: 0xeef0eeff,
                page: 0xfafbfaff,
                raised: 0xffffffff,
                hover: 0xe2e6e3ff,
                selected: 0xd5dcd8ff,
                border: 0xcdd4d0ff,
                text: 0x1c2321ff,
                muted: 0x55605bff,
                accent: 0x0f7a5c,
                glow: 0.3,
                shape: ROUND,
            },
            (Self::Glass, true) => Paint {
                dark: true,
                chrome: 0x14171b99,
                page: 0x1e2226ff,
                raised: 0x282d33ff,
                hover: 0xffffff10,
                selected: 0xffffff1a,
                border: 0x474e58ff,
                text: 0xf4f6f8ff,
                muted: 0xd3d9e0ff,
                accent: 0x8ab8ff,
                glow: 0.6,
                shape: GLASSY,
            },
            (Self::Glass, false) => Paint {
                dark: false,
                chrome: 0xf4f6f88c,
                page: 0xfafbfcff,
                raised: 0xffffffff,
                hover: 0x0000000c,
                selected: 0x00000014,
                border: 0xc9d0d8ff,
                text: 0x101418ff,
                muted: 0x343b42ff,
                accent: 0x1d5fbf,
                glow: 0.3,
                shape: GLASSY,
            },
            // It has no light side.
            (Self::Ink, _) => Paint {
                dark: true,
                chrome: 0x000000ff,
                page: 0x000000ff,
                raised: 0x101012ff,
                hover: 0x1a1a1dff,
                selected: 0x27272bff,
                border: 0x3a3a41ff,
                text: 0xf3f2efff,
                muted: 0xa4a3a8ff,
                accent: 0xf0e2c4,
                glow: 0.7,
                shape: DRAWN,
            },
            (Self::Dusk, true) => Paint {
                dark: true,
                chrome: 0x231b19ff,
                page: 0x2a211eff,
                raised: 0x352a26ff,
                hover: 0x392d29ff,
                selected: 0x483931ff,
                border: 0x57463dff,
                text: 0xf5eae0ff,
                muted: 0xc4aea0ff,
                accent: 0xf2935c,
                glow: 0.7,
                shape: SOFT,
            },
            (Self::Dusk, false) => Paint {
                dark: false,
                chrome: 0xf4ece2ff,
                page: 0xfdf9f4ff,
                raised: 0xfffdfaff,
                hover: 0xebdfd2ff,
                selected: 0xe2d3c2ff,
                border: 0xd8c8b5ff,
                text: 0x2b211aff,
                muted: 0x665548ff,
                accent: 0xb0481f,
                glow: 0.3,
                shape: SOFT,
            },
            (Self::Monsoon, true) => Paint {
                dark: true,
                chrome: 0x0f201aff,
                page: 0x142821ff,
                raised: 0x1b342bff,
                hover: 0x1d382eff,
                selected: 0x28483cff,
                border: 0x35594aff,
                text: 0xe6f2ecff,
                muted: 0xa3c0b3ff,
                accent: 0x7cc4f0,
                glow: 0.7,
                shape: LEAFY,
            },
            (Self::Monsoon, false) => Paint {
                dark: false,
                chrome: 0xe6efe9ff,
                page: 0xf6faf7ff,
                raised: 0xffffffff,
                hover: 0xd9e6deff,
                selected: 0xcaddd2ff,
                border: 0xb9cdc1ff,
                text: 0x12261dff,
                muted: 0x435b4fff,
                accent: 0x1f6a9c,
                glow: 0.3,
                shape: LEAFY,
            },
            (Self::Arcade, true) => Paint {
                dark: true,
                chrome: 0x181330ff,
                page: 0x1f193cff,
                raised: 0x2a224eff,
                hover: 0x31285aff,
                selected: 0x40336fff,
                border: 0x7c6cc4ff,
                text: 0xf4f0ffff,
                muted: 0xc3b9e6ff,
                accent: 0xffd23f,
                glow: 0.6,
                shape: SQUARE,
            },
            (Self::Arcade, false) => Paint {
                dark: false,
                chrome: 0xe0dcd0ff,
                page: 0xf1eee4ff,
                raised: 0xfcfaf3ff,
                hover: 0xd3cebfff,
                selected: 0xc5bfadff,
                border: 0x5b5470ff,
                text: 0x1d1a26ff,
                muted: 0x464152ff,
                accent: 0xb3124f,
                glow: 0.3,
                shape: SQUARE,
            },
            (Self::Gothic, true) => Paint {
                dark: true,
                chrome: 0x171320ff,
                page: 0x1c1728ff,
                raised: 0x272036ff,
                hover: 0x292239ff,
                selected: 0x382f4eff,
                border: 0x4b4066ff,
                text: 0xf0eaf4ff,
                muted: 0xb8adcbff,
                accent: 0xcba9ff,
                glow: 0.7,
                shape: CHIPPED,
            },
            (Self::Gothic, false) => Paint {
                dark: false,
                chrome: 0xe4deecff,
                page: 0xf3eff7ff,
                raised: 0xfcfafeff,
                hover: 0xd8d0e3ff,
                selected: 0xcac0d9ff,
                border: 0xb5a9c8ff,
                text: 0x211a2fff,
                muted: 0x4f4562ff,
                accent: 0x6a3fb0,
                glow: 0.3,
                shape: CHIPPED,
            },
            (Self::Berry, true) => Paint {
                dark: true,
                chrome: 0x2b1b26ff,
                page: 0x36212eff,
                raised: 0x432b3aff,
                hover: 0x412a38ff,
                selected: 0x54374aff,
                border: 0x69475dff,
                text: 0xfbedf1ff,
                muted: 0xd3b4c2ff,
                accent: 0xffaac9,
                glow: 0.7,
                shape: POSTAL,
            },
            (Self::Berry, false) => Paint {
                dark: false,
                chrome: 0xfbe0e8ff,
                page: 0xfff1f5ff,
                raised: 0xfffcfcff,
                hover: 0xf6d0dbff,
                selected: 0xf0c0ceff,
                border: 0xe0a9baff,
                text: 0x3a1624ff,
                muted: 0x6e3f50ff,
                accent: 0xb3264f,
                glow: 0.3,
                shape: POSTAL,
            },
            (Self::AfterHours, true) => Paint {
                dark: true,
                chrome: 0x151729ff,
                page: 0x1a1c33ff,
                raised: 0x25284aff,
                hover: 0x272a4aff,
                selected: 0x343863ff,
                border: 0x454a7cff,
                text: 0xf0edf9ff,
                muted: 0xb4b3d3ff,
                accent: 0xabb4ff,
                glow: 0.7,
                shape: HOMELY,
            },
            (Self::AfterHours, false) => Paint {
                dark: false,
                chrome: 0xd8deefff,
                page: 0xeff2fbff,
                raised: 0xfdfcffff,
                hover: 0xcad2e8ff,
                selected: 0xb6c1e2ff,
                border: 0x9fabd0ff,
                text: 0x1d1f36ff,
                muted: 0x3c4163ff,
                accent: 0x4a53b8,
                glow: 0.3,
                shape: HOMELY,
            },
            (Self::Neon, true) => Paint {
                dark: true,
                chrome: 0x080e1bff,
                page: 0x0c1424ff,
                raised: 0x142036ff,
                hover: 0x16243cff,
                selected: 0x1e3352ff,
                border: 0x2c4a6cff,
                text: 0xe6f6f8ff,
                muted: 0xa3bccbff,
                accent: 0x5ce9e1,
                glow: 0.7,
                shape: WIRED,
            },
            (Self::Neon, false) => Paint {
                dark: false,
                chrome: 0xd5e8edff,
                page: 0xedf7f9ff,
                raised: 0xfbfeffff,
                hover: 0xc6dee5ff,
                selected: 0xb2d0d9ff,
                border: 0x93bac6ff,
                text: 0x0c222aff,
                muted: 0x38545eff,
                accent: 0x0a6c74,
                glow: 0.3,
                shape: WIRED,
            },
            (Self::Library, true) => Paint {
                dark: true,
                chrome: 0x1e1413ff,
                page: 0x271b1aff,
                raised: 0x332423ff,
                hover: 0x3c2a27ff,
                selected: 0x55322fff,
                border: 0x7a5140ff,
                text: 0xf6ebd7ff,
                muted: 0xcdb79cff,
                accent: 0xe9bb77,
                glow: 0.7,
                shape: BOUND,
            },
            (Self::Library, false) => Paint {
                dark: false,
                chrome: 0xe9d8b9ff,
                page: 0xf6ebd7ff,
                raised: 0xfefaf0ff,
                hover: 0xdfcaa4ff,
                selected: 0xd3b688ff,
                border: 0xb3925fff,
                text: 0x2e1d18ff,
                muted: 0x5a4032ff,
                accent: 0x7f2a38,
                glow: 0.3,
                shape: BOUND,
            },
            (Self::Lagoon, true) => Paint {
                dark: true,
                chrome: 0x071f23ff,
                page: 0x0b292dff,
                raised: 0x11373bff,
                hover: 0x143f43ff,
                selected: 0x1a5557ff,
                border: 0x2a7776ff,
                text: 0xe2fbf4ff,
                muted: 0x9fcfc6ff,
                accent: 0x67e2bd,
                glow: 0.7,
                shape: GLOSSY,
            },
            (Self::Lagoon, false) => Paint {
                dark: false,
                chrome: 0xb9efdfff,
                page: 0xe2fbf4ff,
                raised: 0xfafffdff,
                hover: 0xa5e6d3ff,
                selected: 0x86dac2ff,
                border: 0x5cb9a0ff,
                text: 0x0a2b2cff,
                muted: 0x2f5553ff,
                accent: 0x04665a,
                glow: 0.3,
                shape: GLOSSY,
            },
            (Self::Orbit, true) => Paint {
                dark: true,
                chrome: 0x0b0a19ff,
                page: 0x100f22ff,
                raised: 0x1a1833ff,
                hover: 0x1f1c3dff,
                selected: 0x2d2859ff,
                border: 0x4a438aff,
                text: 0xefedffff,
                muted: 0xb3aed4ff,
                accent: 0xb7acff,
                glow: 0.7,
                shape: DOCKED,
            },
            (Self::Orbit, false) => Paint {
                dark: false,
                chrome: 0xdcd5fcff,
                page: 0xf1edffff,
                raised: 0xfdfcffff,
                hover: 0xcabff6ff,
                selected: 0xb8abf1ff,
                border: 0x9b8ce0ff,
                text: 0x1e1a38ff,
                muted: 0x3f3869ff,
                accent: 0x4a35a8,
                glow: 0.3,
                shape: DOCKED,
            },
            (Self::Frost, true) => Paint {
                dark: true,
                chrome: 0x081a28ff,
                page: 0x0b2032ff,
                raised: 0x122c43ff,
                hover: 0x15344dff,
                selected: 0x1d4766ff,
                border: 0x2f6488ff,
                text: 0xe8f7ffff,
                muted: 0xa6c6d9ff,
                accent: 0x91d9ff,
                glow: 0.7,
                shape: FACET,
            },
            (Self::Frost, false) => Paint {
                dark: false,
                chrome: 0xd3eafaff,
                page: 0xeef8ffff,
                raised: 0xfcfeffff,
                hover: 0xc3e0f3ff,
                selected: 0xaad2ecff,
                border: 0x88bbdbff,
                text: 0x0d2838ff,
                muted: 0x3a5a6dff,
                accent: 0x0b6394,
                glow: 0.3,
                shape: FACET,
            },
            (Self::Meadow, true) => Paint {
                dark: true,
                chrome: 0x13211cff,
                page: 0x182a23ff,
                raised: 0x21372dff,
                hover: 0x263f33ff,
                selected: 0x34533fff,
                border: 0x4b7056ff,
                text: 0xf1f4dfff,
                muted: 0xb4c6a9ff,
                accent: 0xb9de88,
                glow: 0.7,
                shape: GROWN,
            },
            (Self::Meadow, false) => Paint {
                dark: false,
                chrome: 0xe2e8c8ff,
                page: 0xf4f7e6ff,
                raised: 0xfdfef6ff,
                hover: 0xd6deb8ff,
                selected: 0xc5d2a2ff,
                border: 0xa8b985ff,
                text: 0x22301fff,
                muted: 0x475840ff,
                accent: 0x3f6b22,
                glow: 0.3,
                shape: GROWN,
            },
            (Self::Sakura, true) => Paint {
                dark: true,
                chrome: 0x1e1a2bff,
                page: 0x251f35ff,
                raised: 0x31293fff,
                hover: 0x372e48ff,
                selected: 0x4a3a58ff,
                border: 0x65506fff,
                text: 0xfff1eaff,
                muted: 0xcdb7c4ff,
                accent: 0xf9a6bb,
                glow: 0.7,
                shape: PETAL,
            },
            (Self::Sakura, false) => Paint {
                dark: false,
                chrome: 0xf9e8dcff,
                page: 0xfff3eeff,
                raised: 0xfffcfaff,
                hover: 0xf4dacfff,
                selected: 0xf2c9caff,
                border: 0xdba5adff,
                text: 0x36212cff,
                muted: 0x6f4d5bff,
                accent: 0xb0325a,
                glow: 0.3,
                shape: PETAL,
            },
        }
    }
}

/// Where the accent color comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Accent {
    #[default]
    OfTheme,
    OfWindows,
    /// As 0xRRGGBB.
    Own(u32),
}

impl Accent {
    pub fn setting(self) -> String {
        match self {
            Self::OfTheme => "theme".into(),
            Self::OfWindows => "windows".into(),
            Self::Own(color) => format!("{color:06x}"),
        }
    }

    pub fn from_setting(text: &str) -> Option<Self> {
        match text {
            "theme" => Some(Self::OfTheme),
            "windows" => Some(Self::OfWindows),
            _ => Some(Self::Own(read_color(text)?)),
        }
    }
}

/// Six hexadecimal digits, with or without "#".
pub fn read_color(text: &str) -> Option<u32> {
    let digits = text.trim().trim_start_matches('#');
    let fits = digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit());
    u32::from_str_radix(digits, 16).ok().filter(|_| fits)
}

/// What the user has chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Chosen {
    pub look: Look,
    /// `None` follows Windows.
    pub dark: Option<bool>,
    pub accent: Accent,
}

/// What keeps Windows from blurring what is behind a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Solid {
    TurnedOff,
    SavesEnergy,
    OldWindows,
}

impl Solid {
    pub fn why(self) -> &'static str {
        match self {
            Self::TurnedOff => {
                "Glass is solid now, because Windows has transparency effects turned off: \
                 Windows Settings, Personalization, Colors."
            }
            Self::SavesEnergy => "Glass is solid now, because Windows is saving energy.",
            Self::OldWindows => "Glass is solid here, because it needs Windows 11, version 22H2.",
        }
    }
}

/// What keeps Glass from being see-through now.
pub fn solid_glass() -> Option<Solid> {
    SYSTEM.get().solid
}

/// What Windows says about looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemLook {
    /// As 0xRRGGBB.
    pub accent: Option<u32>,
    /// Why nothing can shine through a window.
    pub solid: Option<Solid>,
}

/// The colors that Windows uses in high contrast, as 0xRRGGBB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemColors {
    pub window: u32,
    pub text: u32,
    pub highlight: u32,
}

type Key = (Look, bool, Option<u32>, bool);

thread_local! {
    static PRIVATE_WINDOWS: RefCell<HashSet<WindowId>> = RefCell::default();
    static HIGH_CONTRAST: Cell<Option<(SystemColors, &'static Theme)>> = const { Cell::new(None) };
    static CHOSEN: Cell<Chosen> = Cell::new(Chosen::default());
    static SYSTEM: Cell<SystemLook> = Cell::new(SystemLook::default());
    /// Every theme that was shown so far. Each is a few hundred bytes.
    static BUILT: RefCell<HashMap<Key, &'static Theme>> = RefCell::default();
}

/// Also for the popup of such a window.
pub fn mark_private(window: AnyWindowHandle) {
    PRIVATE_WINDOWS.with_borrow_mut(|windows| windows.insert(window.window_id()));
}

/// `None` ends high contrast. Returns whether anything changed.
pub fn set_high_contrast(colors: Option<SystemColors>) -> bool {
    let now = HIGH_CONTRAST.get();
    if now.map(|(colors, _)| colors) == colors {
        return false;
    }
    // Only when the user changes the Windows setting.
    let theme = |colors| &*Box::leak(Box::new(Theme::high_contrast(colors)));
    HIGH_CONTRAST.set(colors.map(|colors| (colors, theme(colors))));
    true
}

pub fn system_accent() -> Option<u32> {
    SYSTEM.get().accent
}

/// Returns whether anything changed.
pub fn set_system_look(look: SystemLook) -> bool {
    SYSTEM.replace(look) != look
}

pub fn choose(chosen: Chosen) {
    CHOSEN.set(chosen);
    motion::set_stepped(chosen.look == Look::Arcade);
}

/// The theme of this name, for a picture of it in Settings.
pub fn build(look: Look, dark: bool, accent: Option<u32>, glass: bool) -> &'static Theme {
    let key = (
        look,
        dark || look == Look::Ink,
        accent,
        glass || look != Look::Glass,
    );
    BUILT.with_borrow_mut(|built| {
        let make = || &*Box::leak(Box::new(Theme::new(key)));
        *built.entry(key).or_insert_with(make)
    })
}

/// The accent that is in use now, if it is not the theme's own.
pub fn accent_now() -> Option<u32> {
    match CHOSEN.get().accent {
        Accent::OfTheme => None,
        Accent::OfWindows => SYSTEM.get().accent,
        Accent::Own(color) => Some(color),
    }
}

const WHITE: Rgba = color(0xffffffff);
const BLACK: Rgba = color(0x000000ff);

/// Private windows always look like this, whatever theme is chosen.
static PRIVATE: Theme = Theme {
    chrome: color(0x2a1f3dff),
    page: color(0x31254aff),
    raised: color(0x3b2d56ff),
    hover: color(0x40315cff),
    selected: color(0x4c3b6cff),
    border: color(0x5b4980ff),
    text: color(0xf1ecfaff),
    muted: color(0xc0b3d8ff),
    accent: color(0xc4a5ffff),
    on_accent: color(0x1d1330ff),
    highlight: color(0xc4a5ff55),
    warning: color(0xf5bd6dff),
    danger: color(0xffa79eff),
    glow: 0.,
    shape: ROUND,
};

/// Every theme that text has to be readable in.
#[cfg(test)]
pub fn every() -> Vec<&'static Theme> {
    let mut all = vec![&PRIVATE];
    // Also with accents that need help.
    for accent in [None, Some(0xffff00), Some(0x000080), Some(0x808080)] {
        for look in Look::ALL {
            for dark in [true, false] {
                all.push(build(look, dark, accent, true));
                all.push(build(look, dark, accent, false));
            }
        }
    }
    all
}

impl Theme {
    fn new((look, dark, accent, glass): Key) -> Self {
        let paint = look.paint(dark);
        let mut chrome = color(paint.chrome);
        if !glass {
            chrome.a = 1.;
        }
        let [page, raised] = [paint.page, paint.raised].map(color);
        let wanted = accent.unwrap_or(paint.accent);
        let accent = seen_on(color((wanted << 8) | 0xff), &[solid(chrome), page, raised]);
        let part = if paint.dark { 0.33 } else { 0.25 };
        Self {
            chrome,
            page,
            raised,
            hover: color(paint.hover),
            selected: color(paint.selected),
            border: color(paint.border),
            text: color(paint.text),
            muted: color(paint.muted),
            accent,
            // One of pure black and white can always be read.
            on_accent: [color(0x0c0f12ff), WHITE, BLACK]
                .into_iter()
                .find(|&text| contrast(text, accent) >= 4.5)
                .unwrap_or(BLACK),
            highlight: Rgba { a: part, ..accent },
            // Through Glass, more can be behind them.
            warning: color(match (paint.dark, look) {
                (true, Look::Glass) => 0xf8cf95ff,
                (true, _) => 0xf2b866ff,
                (false, Look::Glass) => 0x6b3c00ff,
                (false, _) => 0x8a4e00ff,
            }),
            danger: color(match (paint.dark, look) {
                (true, Look::Glass) => 0xffc2bcff,
                (true, _) => 0xffa198ff,
                (false, Look::Glass) => 0x99201aff,
                (false, _) => 0xb3261eff,
            }),
            glow: paint.glow,
            shape: paint.shape,
        }
    }

    /// Whether all text can be read on `lit` and on the way there from `surface`.
    /// Slightly more than the 4.5 that WCAG asks for.
    pub fn is_readable_on(&self, surface: Rgba, lit: Rgba) -> bool {
        let readable = |place: Rgba| {
            self.behind().iter().all(|&behind| {
                let place = over(place, color((behind << 8) | 0xff));
                contrast(self.text, place) >= 4.6 && contrast(self.muted, place) >= 4.6
            })
        };
        readable(lit) && readable(mix(surface, lit, 0.5))
    }

    /// Only the user's own colors: text on window, and borders around everything.
    fn high_contrast(colors: SystemColors) -> Self {
        let [window, text, highlight] =
            [colors.window, colors.text, colors.highlight].map(|rgb| color((rgb << 8) | 0xff));
        // Some highlight colors are made to be seen only behind other text.
        let accent = if contrast(highlight, window) >= 3. {
            highlight
        } else {
            text
        };
        Self {
            chrome: window,
            page: window,
            raised: window,
            hover: mix(window, text, 0.15),
            selected: mix(window, text, 0.25),
            border: text,
            text,
            muted: text,
            accent,
            on_accent: if contrast(accent, window) >= 4.5 {
                window
            } else if contrast(accent, BLACK) > contrast(accent, WHITE) {
                BLACK
            } else {
                WHITE
            },
            highlight: mix(window, text, 0.3),
            warning: text,
            danger: text,
            glow: 0.,
            shape: ROUND,
        }
    }

    /// What can lie behind the window's own color, as 0xRRGGBB. Windows shows no more than this
    /// of a black, a white or a strongly colored desktop: measured on Windows 11 build 26300.
    pub(crate) fn behind(&self) -> &'static [u32] {
        const BRIGHT: [u32; 11] = [
            0x878787, 0xe3e3e3, 0xff7b7b, 0x8484ff, 0xf3f300, 0x45ffff, 0x5fff5f, 0xff73ff,
            0xb5b5b5, 0x8484d5, 0xffbf4b,
        ];
        const DARK: [u32; 11] = [
            0x363636, 0x929292, 0xff0707, 0x2828ff, 0x989800, 0x00a9a9, 0x00b700, 0xdf00df,
            0x646464, 0x2c2cb7, 0xab6e00,
        ];
        match (self.is_glass(), self.is_dark()) {
            (false, _) => &[0x000000, 0xffffff],
            (true, false) => &BRIGHT,
            (true, true) => &DARK,
        }
    }

    pub fn is_dark(&self) -> bool {
        contrast(solid(self.chrome), WHITE) > 4.5
    }

    /// Then only borders tell surfaces apart.
    pub fn is_high_contrast(&self) -> bool {
        self.border == self.text
    }

    /// Windows blurs what is behind the window.
    pub fn is_glass(&self) -> bool {
        self.chrome.a < 1.
    }

    /// The page area has the color of what is around it, and needs an edge.
    /// The line around the address bar. In a light theme the bar and what is around it
    /// are nearly the same white, so the line has to show where it is.
    pub fn field_line(&self) -> Rgba {
        if self.is_high_contrast() || self.shape.pixels || self.is_flat() {
            self.border
        } else if self.shape.framed {
            seen_on(self.border, &[solid(self.chrome), self.raised, self.page])
        } else if self.is_dark() {
            self.raised
        } else {
            mix(self.border, self.muted, 0.5)
        }
    }

    pub fn field_edge(&self) -> Pixels {
        self.shape.edge.max(px(1.))
    }

    pub fn is_flat(&self) -> bool {
        self.page == self.chrome
    }

    pub fn dark() -> &'static Self {
        build(Look::Dash, true, None, true)
    }

    pub fn light() -> &'static Self {
        build(Look::Dash, false, None, true)
    }

    pub fn of(window: &Window) -> &'static Self {
        if let Some((_, theme)) = HIGH_CONTRAST.get() {
            return theme;
        }
        let id = Window::window_handle(window).window_id();
        if PRIVATE_WINDOWS.with_borrow(|windows| windows.contains(&id)) {
            return &PRIVATE;
        }
        let look = CHOSEN.get().look;
        build(
            look,
            wants_dark(window),
            accent_now(),
            SYSTEM.get().solid.is_none(),
        )
    }
}

/// Whether a theme with both sides shows its dark one.
pub fn wants_dark(window: &Window) -> bool {
    CHOSEN.get().dark.unwrap_or(matches!(
        window.appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    ))
}

/// This color, or the nearest that can be seen on all of these.
fn seen_on(wanted: Rgba, surfaces: &[Rgba]) -> Rgba {
    let seen = |color: &Rgba| {
        surfaces
            .iter()
            .all(|&place| contrast(*color, place) >= 3.05)
    };
    let dark = surfaces.iter().all(|&place| contrast(place, WHITE) > 4.5);
    let end = if dark { WHITE } else { BLACK };
    let steps = (0..=50).map(|step| mix(wanted, end, step as f32 / 50.));
    steps.into_iter().find(seen).unwrap_or(end)
}

fn solid(color: Rgba) -> Rgba {
    Rgba { a: 1., ..color }
}

/// What is seen where `color` lies on something solid.
pub fn over(color: Rgba, behind: Rgba) -> Rgba {
    mix(behind, solid(color), color.a)
}

const fn color(rgba: u32) -> Rgba {
    const fn part(rgba: u32, shift: u32) -> f32 {
        ((rgba >> shift) & 0xff) as f32 / 255.
    }
    Rgba {
        r: part(rgba, 24),
        g: part(rgba, 16),
        b: part(rgba, 8),
        a: part(rgba, 0),
    }
}

/// Behind the white first letter of a site that has no icon.
static TILES: [Rgba; 8] = [
    color(0x2f62b0ff),
    color(0xa9485cff),
    color(0x4a525eff),
    color(0x127a5cff),
    color(0x2b6a9eff),
    color(0x6b4a9aff),
    color(0x8f5400ff),
    color(0x4a6b2aff),
];

/// Always the same color for the same site.
pub fn tile(site: &str) -> Rgba {
    let mix = |hash: u32, byte: u8| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    let hash = site.bytes().fold(0x811c_9dc5, mix);
    TILES[(hash >> 13) as usize % TILES.len()]
}

/// WCAG contrast ratio.
pub fn contrast(a: Rgba, b: Rgba) -> f32 {
    let light = |c: Rgba| {
        let part = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(c.r) + 0.7152 * part(c.g) + 0.0722 * part(c.b)
    };
    let (a, b) = (light(a) + 0.05, light(b) + 0.05);
    a.max(b) / a.min(b)
}

/// `part` of the way from one color to another.
pub fn mix(from: Rgba, to: Rgba, part: f32) -> Rgba {
    let mix = |from: f32, to: f32| from + (to - from) * part;
    Rgba {
        r: mix(from.r, to.r),
        g: mix(from.g, to.g),
        b: mix(from.b, to.b),
        a: mix(from.a, to.a),
    }
}

// Spacing

pub const SPACE_1: Pixels = px(4.);
pub const SPACE_2: Pixels = px(8.);
pub const SPACE_3: Pixels = px(12.);
pub const SPACE_4: Pixels = px(16.);
pub const SPACE_5: Pixels = px(24.);
pub const SPACE_6: Pixels = px(32.);

// Type

pub const TEXT: Pixels = px(13.);
pub const TEXT_SMALL: Pixels = px(12.);
pub const TEXT_HEADING: Pixels = px(15.);
pub const TEXT_TITLE: Pixels = px(24.);
pub const TEXT_HERO: Pixels = px(40.);

// Sizes

pub const SIDEBAR_WIDTH: Pixels = px(228.);
pub const STRIP_HEIGHT: Pixels = px(38.);
/// Minimize, maximize and close, each.
pub const WINDOW_BUTTON: Pixels = px(46.);
pub const TOOLBAR_HEIGHT: Pixels = px(42.);
/// The find bar and notices.
pub const BAR_HEIGHT: Pixels = px(38.);
/// Tabs in the sidebar.
pub const TAB_AWAKE: Pixels = px(36.);
pub const TAB_ASLEEP: Pixels = px(32.);
/// Tabs in the strip. The active one reaches the toolbar.
pub const STRIP_TAB: Pixels = px(32.);
pub const STRIP_TAB_WIDTH: Pixels = px(200.);
pub const PINNED_TAB: Pixels = px(40.);
/// Beside the page in the sidebar layout.
pub const PAGE_LEFT: Pixels = px(4.);
pub const PAGE_EDGE: Pixels = px(10.);
/// The foot of the sidebar: room for the companion, the line it stands on, a status.
pub const LEDGE_HEIGHT: Pixels = px(72.);
pub const LEDGE_LINE: Pixels = px(2.);
pub const STATUS_HEIGHT: Pixels = px(38.);
/// Buttons and fields.
pub const CONTROL: Pixels = px(32.);
/// Buttons inside a row.
pub const SMALL_CONTROL: Pixels = px(24.);
/// One column of settings or text.
pub const COLUMN: Pixels = px(640.);
pub const ICON: Pixels = px(16.);
pub const MENU_WIDTH: Pixels = px(272.);
pub const DOWNLOADS_WIDTH: Pixels = px(360.);
pub const DOWNLOAD_ROW: Pixels = px(46.);
pub const PROGRESS_HEIGHT: Pixels = px(4.);
pub const TITLE_ROW: Pixels = px(34.);
pub const ROW_HEIGHT: Pixels = px(32.);
pub const SEPARATOR_HEIGHT: Pixels = px(9.);

// Motion that does not come from something the user does

/// The file that the companion drops at the downloads button.
pub const DROP: std::time::Duration = std::time::Duration::from_millis(420);
/// One beat of the loading mark.
pub const PULSE: std::time::Duration = std::time::Duration::from_millis(1100);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_bar_can_be_seen_in_every_light_theme() {
        for look in Look::ALL {
            let theme = build(look, false, None, true);
            if theme.is_dark() {
                continue;
            }
            assert!(theme.field_edge() >= px(1.));
            // Around it: the window in the sidebar layout, the toolbar in the other one.
            for around in [theme.chrome, theme.raised, theme.page] {
                let found = contrast(theme.field_line(), over(around, gpui::white().into()));
                assert!(found >= 2., "{look:?}: {found}");
            }
        }
    }

    /// The rule for themes since beta.4, light and dark. The older ones are as they were approved.
    #[test]
    fn the_address_bar_of_new_themes_stands_out() {
        for look in Look::ALL.into_iter().filter(|look| look.is_new()) {
            for dark in [true, false] {
                let theme = build(look, dark, None, true);
                for around in [theme.chrome, theme.raised, theme.page] {
                    let around = over(around, gpui::white().into());
                    let found = contrast(theme.field_line(), around);
                    println!("{look:?} dark {dark}: {found:.2}");
                    assert!(found >= 3., "{look:?} dark {dark}: {found}");
                }
            }
        }
    }

    #[test]
    fn high_contrast_uses_only_readable_colors() {
        for (window, text, highlight) in [
            (0x000000, 0xffffff, 0x1aebff),
            (0xffffff, 0x000000, 0x37006e),
            (0x202020, 0xffffff, 0x303030),
            (0xfffaef, 0x3d3d3d, 0x903909),
        ] {
            let theme = Theme::high_contrast(SystemColors {
                window,
                text,
                highlight,
            });
            for surface in [theme.chrome, theme.raised, theme.hover, theme.selected] {
                assert!(contrast(theme.text, surface) >= 4.5);
                assert!(contrast(theme.muted, surface) >= 4.5);
            }
            assert!(contrast(theme.accent, theme.raised) >= 3.);
            assert!(contrast(theme.on_accent, theme.accent) >= 4.5);
            assert!(contrast(theme.border, theme.raised) >= 4.5);
        }
    }

    #[test]
    fn text_is_readable_on_every_surface() {
        for theme in every() {
            for &behind in theme.behind() {
                let chrome = over(theme.chrome, color((behind << 8) | 0xff));
                for base in [chrome, theme.page, theme.raised] {
                    for surface in [base, over(theme.hover, base), over(theme.selected, base)] {
                        for (name, text) in [("text", theme.text), ("muted", theme.muted)] {
                            let found = contrast(text, surface);
                            assert!(found >= 4.5, "{name} {found} on {surface:?} in {theme:?}");
                        }
                    }
                    let found = contrast(theme.warning, base).min(contrast(theme.danger, base));
                    assert!(found >= 4.5, "warning {found} on {base:?} in {theme:?}");
                }
            }
            for base in [solid(theme.chrome), theme.page, theme.raised] {
                assert!(contrast(theme.accent, base) >= 3., "{theme:?}");
            }
            assert!(contrast(theme.on_accent, theme.accent) >= 4.5, "{theme:?}");
        }
        for tile in TILES {
            assert!(contrast(WHITE, tile) >= 4.5);
        }
    }

    #[test]
    fn choices_survive_saving() {
        for look in Look::ALL {
            assert_eq!(Look::from_setting(&look.setting()), Some(look));
        }
        for accent in [Accent::OfTheme, Accent::OfWindows, Accent::Own(0x00a1ff)] {
            assert_eq!(Accent::from_setting(&accent.setting()), Some(accent));
        }
        assert_eq!(read_color("#5cC8a8"), Some(0x5cc8a8));
        for text in ["", "5cc8a", "5cc8a8ff", "+5cc8a", "gggggg", "ääx"] {
            assert_eq!(read_color(text), None, "{text}");
        }
    }

    #[test]
    fn much_of_the_desktop_comes_through_glass() {
        for (dark, least) in [(true, 25.), (false, 30.)] {
            let theme = build(Look::Glass, dark, None, true);
            let shown = theme.behind()[..2].iter();
            let shown: Vec<f32> = shown
                .map(|&behind| over(theme.chrome, color((behind << 8) | 0xff)).g * 255.)
                .collect();
            assert!((shown[0] - shown[1]).abs() > least, "{shown:?}");
        }
    }

    #[test]
    fn glass_can_be_solid() {
        let glass = |allowed| build(Look::Glass, true, None, allowed).is_glass();
        assert!(glass(true) && !glass(false));
        assert!(!build(Look::Dash, true, None, true).is_glass());
    }
}
