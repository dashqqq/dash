//! dash's own icons, drawn for this project on a 16 by 16 grid.

use std::borrow::Cow;

use gpui::{AssetSource, SharedString};

macro_rules! icons {
    ($($name:ident = $body:literal;)*) => {
        $(pub const $name: &str = stringify!($name);)*

        fn find(path: &str) -> Option<&'static str> {
            match path {
                $($name => Some(concat!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" "#,
                    r#"stroke="black" stroke-width="1.4" stroke-linecap="round" "#,
                    r#"stroke-linejoin="round">"#,
                    $body,
                    "</svg>"
                )),)*
                _ => None,
            }
        }

        #[cfg(test)]
        const ALL: &[&str] = &[$($name),*];
    };
}

icons! {
    BACK = r#"<path d="M13 8H3.5M7.5 3.8 3.3 8l4.2 4.2"/>"#;
    FORWARD = r#"<path d="M3 8h9.5M8.5 3.8 12.7 8l-4.2 4.2"/>"#;
    RELOAD = r#"<path d="M12.9 9.3A5 5 0 1 1 12.4 5.6M12.8 2.8v3.1H9.7"/>"#;
    SIDEBAR = r#"<rect x="2.4" y="3.2" width="11.2" height="9.6" rx="1.8"/><path d="M6.3 3.2v9.6"/>"#;
    STOP = r#"<path d="M4 4l8 8M12 4l-8 8"/>"#;
    CLOSE = r#"<path d="M5 5l6 6M11 5l-6 6"/>"#;
    PLUS = r#"<path d="M8 3.5v9M3.5 8h9"/>"#;
    MENU = r#"<path d="M8 3.6v.1M8 8v.1M8 12.4v.1" stroke-width="2.2"/>"#;
    LOCK = r#"<rect x="3.8" y="7.2" width="8.4" height="5.8" rx="1.4"/><path d="M5.7 7V5.3a2.3 2.3 0 0 1 4.6 0V7"/>"#;
    KEY = r#"<path d="M5.4 13a2.9 2.9 0 1 0 0-5.8 2.9 2.9 0 0 0 0 5.8zM7.5 8.1l5.3-5.3M10.4 5.2l2 2"/>"#;
    WARNING = r#"<path d="M8 2.9 13.6 12.8H2.4zM8 6.6v2.8M8 11.1v.1"/>"#;
    SOUND = r#"<path d="M2.8 6.4v3.2h2L8 12.2V3.8L4.8 6.4zM10.3 6a2.9 2.9 0 0 1 0 4M12 4.3a5.2 5.2 0 0 1 0 7.4"/>"#;
    CAMERA = r#"<rect x="2.2" y="4.6" width="7.8" height="6.8" rx="1.5"/><path d="M10 7.3l3.8-2v5.4l-3.8-2z"/>"#;
    MICROPHONE = r#"<rect x="6.1" y="2.4" width="3.8" height="6.8" rx="1.9"/><path d="M3.9 7.6a4.1 4.1 0 0 0 8.2 0M8 11.7v2"/>"#;
    SCREEN = r#"<rect x="2.4" y="3.4" width="11.2" height="7.2" rx="1.3"/><path d="M8 10.6v2.6M5.4 13.2h5.2"/>"#;
    MUTED = r#"<path d="M2.8 6.4v3.2h2L8 12.2V3.8L4.8 6.4zM10.4 6.4l3 3.2M13.4 6.4l-3 3.2"/>"#;
    RIGHT = r#"<path d="M6 4l4 4-4 4"/>"#;
    DOWNLOAD = r#"<path d="M8 2.8v7M4.9 7 8 10.1 11.1 7M3 11v2.2h10V11"/>"#;
    PAUSE = r#"<path d="M5.8 4v8M10.2 4v8" stroke-width="2"/>"#;
    RESUME = r#"<path d="M5.5 3.6 12 8l-6.5 4.4z"/>"#;
    FOLDER = r#"<path d="M2.4 12.4V3.9h4l1.4 1.7h5.8v6.8z"/>"#;
    CHECK = r#"<path d="M3.4 8.6 6.6 11.7 12.8 4.8"/>"#;
    EDIT = r#"<path d="M3 13l.6-2.8 7-7 2.2 2.2-7 7z"/>"#;
    PIN = r#"<path d="M6 2.8h4M6.6 2.8v4L4.6 9h6.8L9.4 6.8v-4M8 9v4.4"/>"#;
    STAR = r#"<path d="M8 2.5l1.7 3.5 3.8.5-2.8 2.6.7 3.8L8 11.1l-3.4 1.8.7-3.8L2.5 6.5 6.3 6z"/>"#;
    STARRED = r#"<path fill="black" d="M8 2.5l1.7 3.5 3.8.5-2.8 2.6.7 3.8L8 11.1l-3.4 1.8.7-3.8L2.5 6.5 6.3 6z"/>"#;
    SHIELD = r#"<path d="M8 2.4 12.8 4v4c0 2.8-2 4.7-4.8 5.7C5.2 12.7 3.2 10.8 3.2 8V4zM5.9 7.9l1.5 1.5 2.8-3"/>"#;
    SHIELD_OFF = r#"<path d="M8 2.4 12.8 4v4c0 2.8-2 4.7-4.8 5.7C5.2 12.7 3.2 10.8 3.2 8V4zM6.3 6.2l3.4 3.4M9.7 6.2 6.3 9.6"/>"#;
    PAPER = r#"<path d="M4 2.6h5.4L12 5.2v8.2H4zM9.2 2.8v2.6h2.6M6 8h4M6 10.6h3"/>"#;
    FOLD = r#"<path d="M4 6l4 4 4-4"/>"#;
    UNFOLD = r#"<path d="M4 10l4-4 4 4"/>"#;
    AGAIN = r#"<path d="M3.2 5.6v3h3M3.5 8.4A5 5 0 1 1 5 11.7"/>"#;
    MASK = r#"<path d="M2.4 5.2c3.6 1.2 7.6 1.2 11.2 0 .3 3.6-.9 6.3-3.1 6.3-1.4 0-1.6-1.5-2.5-1.5s-1.1 1.5-2.5 1.5c-2.2 0-3.4-2.7-3.1-6.3zM5.2 8h1.2M9.6 8h1.2"/>"#;
    FIND = r#"<path d="M7.1 11.4a4.3 4.3 0 1 0 0-8.6 4.3 4.3 0 0 0 0 8.6zM10.3 10.3l3 3"/>"#;
    MOON = r#"<path fill="black" d="M9.6 2.2A6 6 0 1 0 13.9 10 5.4 5.4 0 0 1 9.6 2.2z"/>"#;
    CLOCK = r#"<path d="M8 13.4A5.4 5.4 0 1 0 8 2.6a5.4 5.4 0 0 0 0 10.8zM8 5v3.2l2.1 1.4"/>"#;
    TOOLS = r#"<path d="M13 5.1a3.1 3.1 0 0 1-4.1 3.6l-4.3 4.3-1.6-1.6 4.3-4.3A3.1 3.1 0 0 1 10.9 3L9.3 4.7l2 2z"/>"#;
    FILM = r#"<rect x="2.4" y="3.4" width="11.2" height="6.2" rx="1.4"/><path d="M8 7v6.4M5.7 11.2 8 13.5l2.3-2.3"/>"#;
    PRINT = r#"<path d="M4.8 5.6V2.8h6.4v2.8M4.8 11.2H2.8V5.6h10.4v5.6h-2M4.8 9.4h6.4v4H4.8z"/>"#;
    CODE = r#"<path d="M5.4 4.6 2 8l3.4 3.4M10.6 4.6 14 8l-3.4 3.4"/>"#;
    CHART = r#"<path d="M2.6 13.2h10.8M4.2 10.6V7.8M8 10.6V3.4M11.8 10.6V5.8" stroke-width="1.6"/>"#;
    SLIDERS = r#"<path d="M2.6 5h5.6M11.6 5h1.8M2.6 11h1.8M7.8 11h5.6M9.9 6.7a1.7 1.7 0 1 0 0-3.4 1.7 1.7 0 0 0 0 3.4zM6.1 12.7a1.7 1.7 0 1 0 0-3.4 1.7 1.7 0 0 0 0 3.4z"/>"#;
    EXPAND = r#"<path d="M3 6.2V3h3.2M9.8 3H13v3.2M13 9.8V13H9.8M6.2 13H3V9.8"/>"#;
    AGENT = r#"<path d="M3.2 9V7.6a4.8 4.8 0 0 1 9.6 0V9M12.8 11.4c0 1.4-1.4 2-3.2 2"/><rect x="2.4" y="8.6" width="2.4" height="3.6" rx="1"/><rect x="11.2" y="8.6" width="2.4" height="3.6" rx="1"/>"#;
    MINUS = r#"<path d="M3.5 8h9"/>"#;
    MINIMIZE = r#"<path d="M3.5 8.5h9" stroke-width="1"/>"#;
    MAXIMIZE = r#"<rect x="3.5" y="3.5" width="9" height="9" rx="1" stroke-width="1"/>"#;
    RESTORE = r#"<path d="M5.5 5.5v-1a1 1 0 0 1 1-1h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1h-1M4.5 5.5h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1h-5a1 1 0 0 1-1-1v-5a1 1 0 0 1 1-1z" stroke-width="1"/>"#;
    LEAVE = r#"<path d="M3.8 3.8l8.4 8.4M12.2 3.8l-8.4 8.4" stroke-width="1"/>"#;
    COPY = r#"<rect x="5.5" y="5.5" width="7.5" height="8" rx="1.5"/><path d="M10.5 5.5v-1.5a1.5 1.5 0 0 0-1.5-1.5h-4.5a1.5 1.5 0 0 0-1.5 1.5v5a1.5 1.5 0 0 0 1.5 1.5h1"/>"#;
    SAVE = r#"<path d="M9 2.5h-4a1.5 1.5 0 0 0-1.5 1.5v8a1.5 1.5 0 0 0 1.5 1.5h6a1.5 1.5 0 0 0 1.5-1.5v-6zM9 2.5v3.5h3.5M6 9h4M6 11.2h2.5"/>"#;
    PATH = r#"<circle cx="3.5" cy="12" r="1.5"/><circle cx="12.5" cy="4" r="1.5"/><path d="M5 12h4a2 2 0 0 0 2-2v-1M11 4h-4a2 2 0 0 0-2 2v1"/>"#;
    OPEN = r#"<path d="M9.4 3H13v3.6M13 3 7.6 8.4M11.4 9.4v3.2H3.4v-8h3.2"/>"#;
    UP = r#"<path d="M4 10l4-4 4 4"/>"#;
    DOWN = r#"<path d="M4 6l4 4 4-4"/>"#;
}

pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(find(path).map(|icon| Cow::Borrowed(icon.as_bytes())))
    }

    fn list(&self, _: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_a_complete_image() {
        for name in ALL {
            let icon = find(name).unwrap();
            assert!(icon.starts_with("<svg") && icon.ends_with("</svg>"));
        }
        assert!(find("missing").is_none());
    }
}
