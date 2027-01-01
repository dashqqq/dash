//! Using dash with the keyboard: Tab goes from one control to the next and into the
//! page, arrow keys move inside lists, Enter opens and Delete removes.

use engine::ViewCommand;
use gpui::{Context, Entity, Focusable, Window, point, px};
use tabs::{Page, Tab, TabId};

use super::{BrowserWindow, geometry::Layout, popup::Anchor};
use crate::text_input::TextInput;

impl BrowserWindow {
    /// What had the keyboard can go away, for example the button that closes its own line.
    /// Then no shortcut would be heard any more, so the window takes it. A thing that has
    /// just appeared is known only after the next drawing, and gets the time for it.
    pub(super) fn keep_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.resting_focus.contains_focused(window, cx) {
            self.focus_missing = None;
            return;
        }
        let now = window.focused(cx);
        if now.is_none() || self.focus_missing == now {
            self.focus_missing = None;
            window.focus(&self.resting_focus, cx);
        } else {
            self.focus_missing = now;
            window.request_animation_frame();
        }
    }

    /// Tab and Shift+Tab.
    pub(super) fn step_control(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.popup.is_shown() && !self.popup.follows_typing() {
            // An open list has the keyboard, and Escape closes it.
            return self.step_selection(forward, window, cx);
        }
        self.hide_popup(cx);
        self.reveal.wanted.set(true);
        if forward && self.go_to_keep(window, cx) {
            return;
        }
        if forward {
            window.focus_next(cx);
        } else {
            window.focus_prev(cx);
        }
        // The last stop stands for the page.
        if self.page_stop.is_focused(window) {
            if self.page_is_shown() {
                self.focus_page_end(forward);
            } else if forward {
                window.focus_next(cx);
            } else {
                window.focus_prev(cx);
            }
        }
        if self.tab_list.is_focused(window) {
            self.tab_cursor = Some(self.tabs.active().id);
        }
        if self.address_focused(window, cx) {
            self.address
                .update(cx, |input, cx| input.select_everything(window, cx));
        }
        cx.notify();
    }

    pub(super) fn page_is_shown(&self) -> bool {
        self.tabs.active().page == Page::Loaded && self.problem().is_none()
    }

    fn focus_page_end(&mut self, forward: bool) {
        self.page_has_focus = true;
        self.command_active(ViewCommand::FocusEnd { forward });
    }

    /// From the engine's own list, to where the user was. The list may take the keyboard only a
    /// moment after it has opened, so dash looks more than once.
    pub(super) fn take_keyboard_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keyboard_stays();
        cx.spawn_in(window, async move |this, cx| {
            for wait in [100, 200, 400] {
                let wait = std::time::Duration::from_millis(wait);
                cx.background_executor().timer(wait).await;
                crate::until_free(cx.window_handle(), cx).await;
                if this.update(cx, |this, _| this.keyboard_stays()).is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn keyboard_stays(&self) {
        let page = engine::ViewId(self.tabs.active().id.0);
        self.send(crate::Action::KeyboardBack {
            window: self.host,
            page: self.page_has_focus.then_some(page),
        });
    }

    /// Tab was pressed at the end of the page.
    pub(super) fn focus_left_page(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.take_focus(window, cx);
        window.focus(&self.page_stop, cx);
        if forward {
            window.focus_next(cx);
        } else {
            window.focus_prev(cx);
        }
        if self.tab_list.is_focused(window) {
            self.tab_cursor = Some(self.tabs.active().id);
        }
        cx.notify();
    }

    /// Tabs in the order they are drawn in.
    pub(super) fn tab_order(&self) -> Vec<TabId> {
        let grouped = self.layout == Layout::Vertical;
        let group = |tab: &&Tab| {
            if tab.pinned {
                0
            } else {
                1 + u8::from(grouped && self.is_low(tab))
            }
        };
        let mut tabs: Vec<&Tab> = self.tabs.list().iter().collect();
        tabs.sort_by_key(group);
        tabs.iter().map(|tab| tab.id).collect()
    }

    /// The tab that the arrow keys have reached.
    pub(super) fn marked_tab(&self, window: &Window) -> Option<TabId> {
        let marked = self.tab_list.is_focused(window) && window.last_input_was_keyboard();
        let cursor = self
            .tab_cursor
            .filter(|&id| self.tabs.get(id).is_some())
            .unwrap_or(self.tabs.active().id);
        marked.then_some(cursor)
    }

    /// The arrow keys.
    pub(super) fn step_selection(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.popup.is_shown() {
            self.popup_list
                .update(cx, |list, cx| list.step(forward, cx));
        } else if self.tab_list.is_focused(window) {
            let order = self.tab_order();
            let cursor = self.tab_cursor.unwrap_or(self.tabs.active().id);
            let at = order.iter().position(|&id| id == cursor).unwrap_or(0);
            let next = if forward { at + 1 } else { at.wrapping_sub(1) };
            if let Some(&id) = order.get(next) {
                self.tab_cursor = Some(id);
            }
            cx.notify();
        } else if self.library.list.is_focused(window) {
            self.step_line(forward, cx);
        } else {
            cx.propagate();
        }
    }

    /// Enter on a list. Returns whether one had the focus.
    pub(super) fn submit_list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.tab_list.is_focused(window) {
            let id = self.tab_cursor.unwrap_or(self.tabs.active().id);
            if self.tabs.active().id == id {
                self.focus_tab(window, cx);
            } else {
                self.select_tab(id, window, cx);
            }
            return true;
        }
        self.library.list.is_focused(window) && self.open_line(window, cx)
    }

    /// The Delete key.
    pub(super) fn remove_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab_list.is_focused(window) {
            let order = self.tab_order();
            let id = self.tab_cursor.unwrap_or(self.tabs.active().id);
            let at = order.iter().position(|&other| other == id).unwrap_or(0);
            let next = order.get(at + 1).or(order.get(at.wrapping_sub(1)));
            self.tab_cursor = next.copied();
            self.close_tab(id, window, cx);
            // Closing the selected tab moves the focus to the next page. The user is
            // still busy with the list.
            self.take_focus(window, cx);
            window.focus(&self.tab_list, cx);
        } else if self.library.list.is_focused(window) {
            self.remove_line(window, cx);
        }
        cx.notify();
    }

    /// Shift+F10, or the menu key.
    pub(super) fn context_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab_list.is_focused(window) {
            let id = self.tab_cursor.unwrap_or(self.tabs.active().id);
            let at = self.tab_place.get().unwrap_or(point(px(60.), px(60.)));
            self.show_tab_menu(id, at, window, cx);
        } else if self.library.list.is_focused(window) {
            let at = self.line_menu_place();
            self.show_line_menu(at, window, cx);
        } else if let Some(field) = self.field_in_use(window, cx) {
            let at = field.read(cx).caret().unwrap_or(point(px(60.), px(60.)));
            self.show_field_menu(&field, at + point(px(0.), px(12.)), window, cx);
        }
        cx.notify();
    }

    /// Below the top of a list, for menus that no pointer opened.
    pub(super) fn line_menu_place(&self) -> gpui::Point<gpui::Pixels> {
        let (left, top) = self.page_origin();
        point(left + px(60.), top + px(110.))
    }

    /// The first row is marked if the menu was opened with the keyboard.
    pub(super) fn first_row(window: &Window, anchor: Anchor) -> bool {
        window.last_input_was_keyboard()
            && !matches!(anchor, Anchor::Address | Anchor::Search | Anchor::Tabs)
    }

    fn field_in_use(&self, window: &Window, cx: &Context<Self>) -> Option<Entity<TextInput>> {
        let fields = [
            &self.address,
            &self.search,
            &self.find_input,
            &self.tab_search.field,
            &self.library.search,
            &self.library.title,
            &self.library.url,
            &self.company.name,
            &self.choices.own_accent,
            &self.choices.own_engine,
        ];
        let mut fields = fields.into_iter();
        let field = fields.find(|field| field.focus_handle(cx).is_focused(window));
        field.cloned()
    }

    /// Whether a button of dash has the focus, so that it can keep it while its menu
    /// is open.
    pub(super) fn control_focused(&self, window: &Window, cx: &Context<Self>) -> bool {
        let field = [
            &self.address,
            &self.search,
            &self.find_input,
            &self.tab_search.field,
            &self.library.search,
        ]
        .into_iter()
        .any(|input| input.focus_handle(cx).is_focused(window));
        !self.page_has_focus
            && !field
            && window.last_input_was_keyboard()
            && window
                .focused(cx)
                .is_some_and(|focus| focus != self.resting_focus)
    }
}
