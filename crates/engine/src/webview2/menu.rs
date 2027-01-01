//! The engine's own menu for the right mouse button, with what a browser with tabs needs.
//!
//! The menu stays the engine's: it knows spelling, pictures and what can be copied. dash adds
//! a few rows and takes out two that are wrong here. What a row opens comes from the
//! page, so only addresses of the web are offered.

use std::{cell::RefCell, rc::Rc};

use webview2_com::{
    ContextMenuRequestedEventHandler, CustomItemSelectedEventHandler,
    Microsoft::Web::WebView2::Win32::*,
};
use windows::{
    Win32::System::Com::IStream,
    core::{HSTRING, Interface, Result},
};

use super::{ReadyView, ViewEvents, read_bool, read_string};
use crate::{EngineEvent, MenuChoice, ViewId};

/// dash opens such a link in a tab, and has a row that says so.
const NEW_WINDOW: &str = "openLinkInNewWindow";

/// Opens a window of Edge that dash knows nothing of, and that keeps the engine running after
/// dash has closed. The engine has no name for it, only this number, which may change, and
/// what it says in English.
const IMPORT_PASSWORDS: (i32, &str) = (52999, "Import passwords");

/// More than anybody searches for.
const LONGEST: usize = 500;

/// More than thirty long steps.
const MOST_GIVEN: usize = 60_000;

/// How much of it the row shows.
const SHOWN: usize = 30;

pub fn extend(
    id: ViewId,
    core: &ICoreWebView2,
    environment: &ICoreWebView2Environment,
    view: &ReadyView,
    helper: &Rc<RefCell<Option<String>>>,
) -> Result<()> {
    let environment = environment.cast::<ICoreWebView2Environment9>()?;
    let (events, private) = (view.events.clone(), view.private);
    let (saves_page, helper) = (view.saves_page.clone(), helper.clone());
    let asked = ContextMenuRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        // SAFETY: Getters on live event arguments.
        let (rows, target) = unsafe { (args.MenuItems()?, args.ContextMenuTarget()?) };
        take_out(&rows)?;
        saves_page.set(is_of_page(&target)?);
        for (at, choice) in choices(&target, private)?.into_iter().enumerate() {
            let name = helper.borrow().clone();
            if matches!(choice, MenuChoice::Give(_)) && name.is_none() {
                continue;
            }
            let label = label(&choice, name.as_deref().unwrap_or_default());
            let row = row(&environment, id, choice, &label, &events)?;
            // SAFETY: Both are live, and the list has at least as many rows as were added.
            unsafe { rows.InsertValueAtIndex(at as u32, &row) }?;
        }
        Ok(())
    }));
    let mut token = 0;
    // SAFETY: The handler lives as long as the view, and `token` is a valid out pointer.
    unsafe {
        core.cast::<ICoreWebView2_11>()?
            .add_ContextMenuRequested(&asked, &mut token)
    }
}

/// Whether the menu is about the page and nothing in it, so that "Save as" means all of it.
fn is_of_page(target: &ICoreWebView2ContextMenuTarget) -> Result<bool> {
    let mut kind = COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND::default();
    // SAFETY: `kind` is a valid out pointer.
    unsafe { target.Kind(&mut kind) }?;
    // SAFETY: `read_bool` passes a valid out pointer.
    let on_link = read_bool(|out| unsafe { target.HasLinkUri(out) })?;
    let on_thing = [
        COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_IMAGE,
        COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_AUDIO,
        COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_VIDEO,
    ];
    Ok(!on_link && !on_thing.contains(&kind))
}

fn take_out(rows: &ICoreWebView2ContextMenuItemCollection) -> Result<()> {
    let mut count = 0;
    // SAFETY: `count` is a valid out pointer.
    unsafe { rows.Count(&mut count) }?;
    for index in (0..count).rev() {
        // SAFETY: The index is below the count, as rows are only taken from the end.
        let row = unsafe { rows.GetValueAtIndex(index) }?;
        // SAFETY: `read_string` passes a valid out pointer.
        let name = read_string(|out| unsafe { row.Name(out) })?;
        // SAFETY: As above.
        let label = read_string(|out| unsafe { row.Label(out) })?;
        let mut number = 0;
        // SAFETY: `number` is a valid out pointer.
        unsafe { row.CommandId(&mut number) }?;
        if is_wrong(&name, number, &label) {
            // SAFETY: As above.
            unsafe { rows.RemoveValueAtIndex(index) }?;
        }
    }
    Ok(())
}

fn is_wrong(name: &str, number: i32, label: &str) -> bool {
    let (imports, says) = IMPORT_PASSWORDS;
    name == NEW_WINDOW || (name == "other" && (number == imports || label.replace('&', "") == says))
}

fn choices(target: &ICoreWebView2ContextMenuTarget, private: bool) -> Result<Vec<MenuChoice>> {
    let mut choices = Vec::new();
    // SAFETY: `read_bool` passes a valid out pointer.
    if read_bool(|out| unsafe { target.HasLinkUri(out) })? {
        // SAFETY: `read_string` passes a valid out pointer.
        let link = read_string(|out| unsafe { target.LinkUri(out) })?;
        if is_web(&link) {
            choices.push(MenuChoice::OpenLink(link.clone()));
            if !private {
                choices.push(MenuChoice::OpenPrivately(link));
            }
        }
    }
    let mut kind = COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND::default();
    // SAFETY: `kind` is a valid out pointer.
    unsafe { target.Kind(&mut kind) }?;
    if kind == COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_IMAGE {
        // `HasSourceUri` says no even when there is one.
        // SAFETY: `read_string` passes a valid out pointer.
        let picture = read_string(|out| unsafe { target.SourceUri(out) })?;
        if is_web(&picture) {
            choices.push(MenuChoice::OpenPicture(picture));
        }
    }
    // SAFETY: `read_bool` passes a valid out pointer.
    if read_bool(|out| unsafe { target.HasSelection(out) })? {
        // SAFETY: `read_string` passes a valid out pointer.
        let words = read_string(|out| unsafe { target.SelectionText(out) })?;
        choices.extend(words_of(&words).map(MenuChoice::Search));
        // What is typed into a field, and above all a password, stays there.
        // SAFETY: `read_bool` passes a valid out pointer.
        let typed = read_bool(|out| unsafe { target.IsEditable(out) })?;
        // A picture among the selected steps belongs to them.
        let is_text = [
            COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_SELECTED_TEXT,
            COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_IMAGE,
        ]
        .contains(&kind);
        if !private && !typed && is_text && words.chars().any(|it| !it.is_whitespace()) {
            let fits = words.chars().nth(MOST_GIVEN).is_none();
            choices.push(MenuChoice::Give(fits.then_some(words)));
        }
    }
    Ok(choices)
}

fn row(
    environment: &ICoreWebView2Environment9,
    id: ViewId,
    choice: MenuChoice,
    label: &str,
    events: &ViewEvents,
) -> Result<ICoreWebView2ContextMenuItem> {
    let label = HSTRING::from(label);
    let kind = COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND;
    // SAFETY: The label outlives the call, and a row may have no picture.
    let row = unsafe { environment.CreateContextMenuItem(&label, None::<&IStream>, kind) }?;
    let events = events.clone();
    let chosen = CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
        let _ = events.unbounded_send(EngineEvent::MenuChosen(id, choice.clone()));
        Ok(())
    }));
    let mut token = 0;
    // SAFETY: The handler lives as long as the row, and `token` is a valid out pointer.
    unsafe { row.add_CustomItemSelected(&chosen, &mut token) }?;
    Ok(row)
}

fn label(choice: &MenuChoice, helper: &str) -> String {
    match choice {
        MenuChoice::Give(_) => {
            // The user may have given it any name.
            let name: String = helper.chars().filter(|it| !it.is_control()).collect();
            format!("Give to {}", name.replace('&', "&&"))
        }
        MenuChoice::OpenLink(_) => "Open link in new tab".into(),
        MenuChoice::OpenPrivately(_) => "Open link in private window".into(),
        MenuChoice::OpenPicture(_) => "Open image in new tab".into(),
        MenuChoice::Search(words) => {
            let mut shown: String = words.chars().take(SHOWN).collect();
            if words.chars().count() > SHOWN {
                shown.truncate(shown.trim_end().len());
                shown.push('…');
            }
            // Windows would underline the letter after a single one.
            format!("Search for “{}”", shown.replace('&', "&&"))
        }
    }
}

fn is_web(url: &str) -> bool {
    let starts = |start: &str| {
        url.get(..start.len())
            .is_some_and(|begin| begin.eq_ignore_ascii_case(start))
    };
    starts("http://") || starts("https://")
}

/// On one line, and without letters that nobody can see.
fn words_of(selected: &str) -> Option<String> {
    let clean = |it: char| if it.is_control() { ' ' } else { it };
    let words: String = selected.chars().take(LONGEST).map(clean).collect();
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    (!words.is_empty()).then_some(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_web_is_offered() {
        assert!(is_web("https://a.example/") && is_web("HTTP://a.example/"));
        for url in [
            "file:///C:/x",
            "javascript:alert(1)",
            "data:text/html,x",
            "ms-x:y",
            "é",
        ] {
            assert!(!is_web(url), "{url}");
        }
    }

    #[test]
    fn what_is_wrong_here_goes() {
        assert!(is_wrong("openLinkInNewWindow", 50101, "x"));
        assert!(is_wrong("other", 52999, "Passwörter importieren"));
        assert!(is_wrong("other", 1, "&Import passwords"));
        for (name, number) in [("other", 57328), ("other", -1), ("copy", 52999)] {
            assert!(!is_wrong(name, number, "Writing direction"));
        }
    }

    #[test]
    fn the_helper_has_the_name_that_the_user_chose() {
        let give = MenuChoice::Give(None);
        assert_eq!(label(&give, "Bo"), "Give to Bo");
        assert_eq!(label(&give, "R&B\t\0"), "Give to R&&B");
    }

    #[test]
    fn a_row_shows_a_short_line() {
        let search = |words: &str| label(&MenuChoice::Search(words_of(words).unwrap()), "");
        assert_eq!(search(" cats\n&\tdogs\0"), "Search for “cats && dogs”");
        assert_eq!(
            search("one two three four five six seven eight"),
            "Search for “one two three four five six se…”"
        );
        assert_eq!(words_of(" \n "), None);
        assert_eq!(
            words_of(&"é".repeat(9000)).unwrap().chars().count(),
            LONGEST
        );
    }
}
