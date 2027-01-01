//! Everything the user can do by keyboard or menu, and the one table of
//! shortcuts.
//!
//! Shortcuts work in two places: GPUI handles them while dash has focus, and the
//! engine offers them to dash while the page has focus. Both use this table.

use engine::KeyChord;
use gpui::{App, KeyBinding, actions};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    FocusAddress,
    NewTab,
    CloseTab,
    ReopenTab,
    NextTab,
    PreviousTab,
    /// Counts from 1; 9 is the last tab.
    SelectTab(usize),
    MoveTab {
        forward: bool,
    },
    Back,
    Forward,
    Reload,
    /// Without what is kept from the last time.
    ReloadFresh,
    Find,
    FindNext,
    FindPrevious,
    /// Among the tabs of this window.
    FindTab,
    Print,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Fullscreen,
    DevTools,
    /// Finds out why the site does not load.
    WhyNot,
    CopyPage,
    CopySelection,
    SavePage,
    /// As the engine does it, with everything in it.
    SavePageAs,
    CloseWindow,
    /// To where browsing data is deleted.
    ClearData,
    /// Lists what the page links to.
    DownloadLinks,
    Menu,
    History,
    Bookmarks,
    BookmarkPage,
    Downloads,
    PrivateWindow,
    /// The window for an agent.
    Agent,
    Permissions,
    Settings,
    Tasks,
    SwitchLayout,
    /// Names, or icons only.
    SwitchSidebar,
    SwitchCompanion,
    SwitchGlow,
}

#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = browser, no_json)]
pub struct Run(pub Command);

actions!(
    browser,
    [
        Submit,
        /// In a new tab.
        SubmitAside,
        /// As www.….com.
        SubmitCompleted,
        Cancel,
        SelectNext,
        SelectPrevious,
        NextControl,
        PreviousControl,
        RemoveSelected,
        ContextMenu,
        /// In the gallery of themes, which has several in a row.
        TileUp,
        TileDown,
        TileLeft,
        TileRight,
    ]
);

/// GPUI's name for the key, the Windows virtual key code, and the command.
/// Keys that GPUI has no name for repeat the name of an equal shortcut.
#[rustfmt::skip]
const SHORTCUTS: &[(&str, u32, Command)] = &[
    ("ctrl-l", 'L' as u32, Command::FocusAddress),
    ("alt-d", 'D' as u32, Command::FocusAddress),
    ("ctrl-k", 'K' as u32, Command::FocusAddress),
    ("ctrl-e", 'E' as u32, Command::FocusAddress),
    ("f6", 0x75, Command::FocusAddress),
    ("ctrl-t", 'T' as u32, Command::NewTab),
    ("ctrl-shift-n", 'N' as u32, Command::PrivateWindow),
    ("ctrl-w", 'W' as u32, Command::CloseTab),
    ("ctrl-f4", 0x73, Command::CloseTab),
    ("ctrl-shift-t", 'T' as u32, Command::ReopenTab),
    ("ctrl-tab", 0x09, Command::NextTab),
    ("ctrl-pagedown", 0x22, Command::NextTab),
    ("ctrl-shift-tab", 0x09, Command::PreviousTab),
    ("ctrl-pageup", 0x21, Command::PreviousTab),
    ("ctrl-1", '1' as u32, Command::SelectTab(1)),
    ("ctrl-2", '2' as u32, Command::SelectTab(2)),
    ("ctrl-3", '3' as u32, Command::SelectTab(3)),
    ("ctrl-4", '4' as u32, Command::SelectTab(4)),
    ("ctrl-5", '5' as u32, Command::SelectTab(5)),
    ("ctrl-6", '6' as u32, Command::SelectTab(6)),
    ("ctrl-7", '7' as u32, Command::SelectTab(7)),
    ("ctrl-8", '8' as u32, Command::SelectTab(8)),
    ("ctrl-9", '9' as u32, Command::SelectTab(9)),
    ("ctrl-shift-pagedown", 0x22, Command::MoveTab { forward: true }),
    ("ctrl-shift-pageup", 0x21, Command::MoveTab { forward: false }),
    ("ctrl-shift-w", 'W' as u32, Command::CloseWindow),
    ("back", 0xA6, Command::Back),
    ("forward", 0xA7, Command::Forward),
    ("alt-left", 0x25, Command::Back),
    ("alt-right", 0x27, Command::Forward),
    ("ctrl-r", 'R' as u32, Command::Reload),
    ("f5", 0x74, Command::Reload),
    ("ctrl-shift-r", 'R' as u32, Command::ReloadFresh),
    ("ctrl-f5", 0x74, Command::ReloadFresh),
    ("shift-f5", 0x74, Command::ReloadFresh),
    ("ctrl-s", 'S' as u32, Command::SavePageAs),
    ("ctrl-f", 'F' as u32, Command::Find),
    ("ctrl-shift-a", 'A' as u32, Command::FindTab),
    ("f3", 0x72, Command::FindNext),
    ("ctrl-g", 'G' as u32, Command::FindNext),
    ("shift-f3", 0x72, Command::FindPrevious),
    ("ctrl-shift-g", 'G' as u32, Command::FindPrevious),
    ("ctrl-p", 'P' as u32, Command::Print),
    ("ctrl-=", 0xBB, Command::ZoomIn),
    ("ctrl-shift-=", 0xBB, Command::ZoomIn),
    ("ctrl-+", 0x6B, Command::ZoomIn),
    ("ctrl--", 0xBD, Command::ZoomOut),
    ("ctrl--", 0x6D, Command::ZoomOut),
    ("ctrl-0", '0' as u32, Command::ZoomReset),
    ("ctrl-0", 0x60, Command::ZoomReset),
    ("f11", 0x7A, Command::Fullscreen),
    ("f12", 0x7B, Command::DevTools),
    ("ctrl-shift-i", 'I' as u32, Command::DevTools),
    ("ctrl-shift-j", 'J' as u32, Command::DevTools),
    ("ctrl-shift-c", 'C' as u32, Command::DevTools),
    ("ctrl-shift-delete", 0x2E, Command::ClearData),
    ("ctrl-h", 'H' as u32, Command::History),
    ("ctrl-shift-o", 'O' as u32, Command::Bookmarks),
    ("ctrl-d", 'D' as u32, Command::BookmarkPage),
    ("ctrl-j", 'J' as u32, Command::Downloads),
    ("ctrl-,", 0xBC, Command::Settings),
    ("ctrl-shift-b", 'B' as u32, Command::SwitchSidebar),
    ("shift-escape", 0x1B, Command::Tasks),
    ("alt-f", 'F' as u32, Command::Menu),
];

pub fn bind_keys(cx: &mut App) {
    let browser = Some("Browser");
    cx.bind_keys(
        SHORTCUTS
            .iter()
            .map(|&(keys, _, command)| KeyBinding::new(keys, Run(command), browser)),
    );
    // The window of an agent has no shortcuts, only a way from button to button.
    cx.bind_keys([
        KeyBinding::new("tab", NextControl, Some("Agent")),
        KeyBinding::new("shift-tab", PreviousControl, Some("Agent")),
    ]);
    cx.bind_keys([
        KeyBinding::new("enter", Submit, browser),
        KeyBinding::new("alt-enter", SubmitAside, browser),
        KeyBinding::new("ctrl-enter", SubmitCompleted, browser),
        KeyBinding::new("shift-enter", Run(Command::FindPrevious), Some("FindBar")),
        KeyBinding::new("escape", Cancel, browser),
        KeyBinding::new("down", SelectNext, browser),
        KeyBinding::new("up", SelectPrevious, browser),
        KeyBinding::new("tab", NextControl, browser),
        KeyBinding::new("shift-tab", PreviousControl, browser),
        KeyBinding::new("left", SelectPrevious, Some("Strip")),
        KeyBinding::new("right", SelectNext, Some("Strip")),
        KeyBinding::new("up", TileUp, Some("Gallery")),
        KeyBinding::new("down", TileDown, Some("Gallery")),
        KeyBinding::new("left", TileLeft, Some("Gallery")),
        KeyBinding::new("right", TileRight, Some("Gallery")),
        KeyBinding::new("delete", RemoveSelected, Some("List")),
        KeyBinding::new("shift-f10", ContextMenu, browser),
        KeyBinding::new("menu", ContextMenu, browser),
    ]);
}

pub fn command(chord: KeyChord) -> Option<Command> {
    SHORTCUTS
        .iter()
        .find(|(keys, virtual_key, _)| {
            let has = |modifier| keys.contains(modifier);
            *virtual_key == chord.virtual_key
                && has("ctrl-") == chord.ctrl
                && has("shift-") == chord.shift
                && has("alt-") == chord.alt
        })
        .map(|&(_, _, command)| command)
}

/// Keys that dash takes before the page sees them.
pub fn claims_key(chord: KeyChord) -> bool {
    command(chord).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(virtual_key: u32, ctrl: bool, shift: bool, alt: bool) -> KeyChord {
        KeyChord {
            virtual_key,
            ctrl,
            shift,
            alt,
        }
    }

    #[test]
    fn dash_keys_are_claimed() {
        let cases = [
            (chord('L' as u32, true, false, false), Command::FocusAddress),
            (chord('D' as u32, false, false, true), Command::FocusAddress),
            (chord('T' as u32, true, true, false), Command::ReopenTab),
            (chord(0x09, true, true, false), Command::PreviousTab),
            (chord(0x74, false, false, false), Command::Reload),
            (chord('9' as u32, true, false, false), Command::SelectTab(9)),
        ];
        for (chord, expected) in cases {
            assert_eq!(command(chord), Some(expected));
        }
    }

    #[test]
    fn page_keys_are_left_alone() {
        // AltGr arrives as Ctrl+Alt and types characters on many keyboards.
        for chord in [
            chord('L' as u32, true, false, true),
            chord('C' as u32, true, false, false),
            chord('L' as u32, false, false, false),
            chord(0x09, false, false, false),
            chord(0x1B, false, false, false),
        ] {
            assert!(!claims_key(chord));
        }
    }

    #[test]
    fn no_key_has_two_meanings() {
        for (index, a) in SHORTCUTS.iter().enumerate() {
            for b in &SHORTCUTS[index + 1..] {
                assert!(a.0 != b.0 || a.2 == b.2, "{} is used twice", a.0);
            }
        }
    }
}
