//! "Find a tab": a bar with a field, and below it the tabs of this window whose name or site has
//! the typed words. It only reads what dash knows already. Nothing wakes until the user chooses.

use gpui::{Context, Entity, Focusable, IntoElement, Pixels, Window, prelude::*, px};
use tabs::{KeepAwake, Tab, TabId};

use super::{BrowserWindow, popup::Anchor, tab_label, views::site_of};
use crate::{
    address,
    controls::icon_button,
    icons,
    popup::{Choice, Row},
    text_input::TextInput,
    theme::{self, Theme},
};

/// More would not fit below the bar in a small window.
const MOST: usize = 9;
pub(super) const FIELD: Pixels = px(340.);

pub(super) struct TabSearch {
    pub field: Entity<TextInput>,
    pub open: bool,
}

/// Whether every word is in the name or in the site. Not in the rest of the address: that is not
/// shown, so nobody would know why the tab is there.
fn fits(tab: &Tab, typed: &str) -> bool {
    let name = tab_label(tab).to_lowercase();
    let site = address::host_in(&tab.url).to_lowercase();
    let typed = typed.to_lowercase();
    let mut words = typed.split_whitespace();
    words.all(|word| name.contains(word) || site.contains(word))
}

impl BrowserWindow {
    pub(super) fn open_tab_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.fullscreen_chosen {
            self.fullscreen_chosen = false;
        }
        // Both have the same place.
        if self.find.is_some() {
            self.close_find(window, cx);
        }
        self.tab_search.open = true;
        self.take_focus(window, cx);
        self.tab_search
            .field
            .update(cx, |input, cx| input.set_text("", window, cx));
        window.focus(&self.tab_search.field.focus_handle(cx), cx);
        self.place_page(window, cx);
        self.show_found_tabs(false, window, cx);
        cx.notify();
    }

    /// Without giving the keyboard to anybody.
    pub(super) fn end_tab_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.tab_search.open) {
            return;
        }
        if self.popup.is_at(Anchor::Tabs) {
            self.hide_popup(cx);
        }
        self.tab_search
            .field
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.place_page(window, cx);
        cx.notify();
    }

    pub(super) fn tab_search_focused(&self, window: &Window, cx: &Context<Self>) -> bool {
        let field = &self.tab_search.field;
        self.tab_search.open && field.focus_handle(cx).is_focused(window)
    }

    /// What a tab does, in a word or two.
    fn tab_state(&self, tab: &Tab) -> &'static str {
        match self.tabs.busy(tab.id) {
            Some(KeepAwake::Audio) => "Playing",
            Some(KeepAwake::Capture) => "Uses camera, mic or screen",
            Some(KeepAwake::Call) => "In a call",
            Some(KeepAwake::Download) => "Downloading",
            Some(KeepAwake::Steered) => "Video shortcuts on",
            _ if tab.is_asleep() => "Asleep",
            _ if tab.id == self.tabs.active().id => "This tab",
            _ if tab.pinned => "Pinned",
            _ => "",
        }
    }

    /// `stays` if the tabs have changed and not the words: the marked tab stays marked.
    pub(super) fn show_found_tabs(
        &mut self,
        stays: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.tab_search.open {
            return;
        }
        let typed = self.tab_search.field.read(cx).text().to_owned();
        let found = self.tabs.list().iter().filter(|tab| fits(tab, &typed));
        let found: Vec<&Tab> = found.collect();
        let mut rows: Vec<Row> = found
            .iter()
            .take(MOST)
            .map(|tab| {
                let site = site_of(&tab.url);
                let label = match tab_label(tab) {
                    name if site.is_empty() || name == site => name.to_owned(),
                    name => format!("{name} – {site}"),
                };
                Row::new(label, self.tab_state(tab), Choice::SwitchTo(tab.id))
            })
            .collect();
        if found.is_empty() {
            rows.push(Row::Note("No tab with these words".into()));
        } else if found.len() > MOST {
            let more = found.len() - MOST;
            rows.push(Row::Note(format!("And {more} more. Type a word.").into()));
        }
        let marked = match self.popup_choice(cx) {
            Some(Choice::SwitchTo(id)) if stays => Some(id),
            _ => None,
        };
        let at = |id: TabId| found.iter().take(MOST).position(|tab| tab.id == id);
        let first = (!found.is_empty()).then_some(0);
        // Without typed words Enter must not go to just any tab, so the present one is marked.
        let usual = match typed.trim() {
            "" => at(self.tabs.active().id).or(first),
            _ => first,
        };
        let selected = marked.and_then(at).or(usual);
        if stays && self.popup_list.read(cx).shows(&rows) {
            return;
        }
        self.show_popup(Anchor::Tabs, rows, selected, window, cx);
    }

    pub(super) fn tab_search_bar(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        self.tab_search.open.then(|| {
            Self::bar()
                .key_context("TabSearch")
                .child(
                    Self::bar_field(self.tab_search_focused(window, cx), theme)
                        .w(FIELD)
                        .min_w_0()
                        .child(self.tab_search.field.clone()),
                )
                .child(gpui::div().flex_1())
                .child(
                    icon_button("tab-search-close", icons::CLOSE, "Close", theme).on_click(
                        Self::on_click(cx, |this, window, cx| {
                            this.end_tab_search(window, cx);
                            this.focus_page(window, cx);
                        }),
                    ),
                )
        })
    }

    /// The left edge and the width of the list below the field.
    pub(super) fn tab_search_place(&self, window: &Window) -> (Pixels, Pixels) {
        let left = self.tabs_size().0 + theme::SPACE_3;
        let room = window.viewport_size().width - left - theme::SPACE_3;
        (left, (FIELD + px(120.)).min(room))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_is_in_the_name_or_the_site() {
        let mut tabs = tabs::Tabs::default();
        let id = tabs.active().id;
        tabs.set_url(id, "https://wiki.example/secret?q=portal".into());
        tabs.set_title(id, "Käse und Brot".into());
        let tab = tabs.active();
        for typed in ["", "käse", "BROT  wiki", "example", "KÄS bro"] {
            assert!(fits(tab, typed), "{typed}");
        }
        // The rest of the address cannot be seen in the list.
        for typed in ["secret", "portal", "https", "käse milch"] {
            assert!(!fits(tab, typed), "{typed}");
        }
    }
}
