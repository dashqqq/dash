//! Runs the one popup window, and decides what its list contains.

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use engine::{HostWindow, ViewRect};
use gpui::{
    Bounds, Context, Entity, FocusHandle, Focusable, Pixels, Point, SharedString, Window,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, point, px, size,
};
use tabs::{Page, TabId};

use super::{
    BrowserWindow, Timer,
    geometry::physical,
    library::matches as matches_bookmark,
    native_handle,
    sleep::{after, site},
    tab_label, views,
};
use crate::{
    Action, address,
    commands::Command,
    icons,
    popup::{Choice, Row, TabAction},
    text_input::{self, FieldAction, TextInput},
    theme::{self, Theme},
    until_free,
};

#[derive(Default)]
pub(super) struct PopupWindow {
    state: State,
    /// Where it is shown, or `None` while hidden.
    anchor: Option<Anchor>,
    /// Counts how often it was opened, so that a late end does not hide a new one.
    turn: u64,
    /// Counts the lists shown in it, so that a notice does not take a later one away.
    pub(super) lists: u64,
    /// What the last mouse press closed. The button of a menu must not open it
    /// again.
    pub(super) just_closed: Option<Anchor>,
    /// The page had the keyboard when it opened, and gets it back.
    pub(super) page_waits: bool,
    /// While a row that was clicked is carried out. The window itself does not see that click.
    pub(super) clicked: bool,
    /// What had the keyboard in dash then, such as the button that opened it.
    from: Option<FocusHandle>,
    /// A mouse button is down in dash's own area.
    pub(super) pressing: bool,
    since: Option<Instant>,
    /// The text field that the open menu is for.
    field: Option<Entity<TextInput>>,
    /// The tab that the open menu is for.
    tab: Option<TabId>,
}

#[derive(Default)]
enum State {
    #[default]
    None,
    Opening,
    Open(HostWindow),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Anchor {
    Address,
    /// Below the field that finds a tab.
    Tabs,
    /// The search box of a new tab.
    Search,
    MainMenu,
    /// Below the star in the address bar.
    Star,
    Shield,
    /// Below the key in the address bar.
    Key,
    Film,
    Downloads,
    /// Below the button for the steps that the companion holds.
    Guide,
    /// What an update has brought. It comes by itself, so the page keeps the keyboard.
    News,
    Pointer(Point<Pixels>),
    /// The menu of a text field, which keeps the keyboard.
    Field(Point<Pixels>),
    /// Says that something is done, where the main menu opens. It is only looked at: whatever
    /// is pressed meanwhile does what it always does.
    Notice,
    /// The whole name of a tab, here and this wide. It is only looked at.
    Name(Point<Pixels>, Pixels),
}

/// The window goes once its last frame has been drawn.
const LAST_FRAMES: Duration = Duration::from_millis(40);

/// The most suggestions from the history.
const FROM_HISTORY: usize = 5;

fn on_off(on: bool) -> &'static str {
    if on { "On" } else { "Off" }
}

impl PopupWindow {
    /// Something that can be used, so not the name of a tab or a notice.
    pub(super) fn is_shown(&self) -> bool {
        self.anchor.is_some() && !self.shows_name() && !self.is_at(Anchor::Notice)
    }

    /// Its rows go with what is being typed, and Enter fits the text.
    pub(super) fn follows_typing(&self) -> bool {
        matches!(
            self.anchor,
            Some(Anchor::Address | Anchor::Search | Anchor::Tabs)
        )
    }

    pub(super) fn shows_name(&self) -> bool {
        matches!(self.anchor, Some(Anchor::Name(..)))
    }

    pub(super) fn is_open(&self) -> bool {
        self.anchor.is_some()
    }

    pub(super) fn is_at(&self, anchor: Anchor) -> bool {
        self.anchor == Some(anchor)
    }
}

impl BrowserWindow {
    // Contents

    pub(super) fn address_edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.address_typed = true;
        self.note_draft(cx);
        let text = self.address.read(cx).text().to_owned();
        self.show_suggestions(&text, Anchor::Address, window, cx);
    }

    pub(super) fn search_edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.note_draft(cx);
        let text = self.search.read(cx).text().to_owned();
        self.show_suggestions(&text, Anchor::Search, window, cx);
        let caret = self.search.read(cx).caret();
        self.companion_watches(caret, window, cx);
    }

    fn show_suggestions(
        &mut self,
        text: &str,
        anchor: Anchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Dropping the task takes back the question before this one.
        self.suggesting = None;
        // What is known already comes at once, so that Enter always fits the text.
        let rows = self.suggest(text);
        if rows.is_empty() {
            self.hide_popup(cx);
            return;
        }
        self.show_popup(anchor, rows, Some(0), window, cx);
        let (typed, text) = (Instant::now(), text.to_owned());
        let answer = self.store.suggest(text.clone(), FROM_HISTORY as u32);
        self.suggesting = Some(cx.spawn_in(window, async move |this, cx| {
            let Ok(found) = answer.await else { return };
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.found = found;
                if !this.popup.is_at(anchor) {
                    return;
                }
                let rows = this.suggest(&text);
                let selected = this.popup_list.read(cx).selected_index();
                this.popup_list.update(cx, |list, _| list.measure(typed));
                this.show_popup(anchor, rows, selected, window, cx);
            });
        }));
    }

    /// The typed text itself, then open tabs, bookmarks and history that match.
    fn suggest(&self, text: &str) -> Vec<Row> {
        let engine = &self.choices.engine;
        if let Some(why) = address::refusal(text) {
            return vec![Row::Note(why.into())];
        }
        let Some(url) = engine.resolve(text) else {
            return Vec::new();
        };
        let search = engine.search(text);
        let mut rows = Vec::new();
        if url != search {
            rows.push(Row::new(text.trim().to_owned(), "Open", Choice::Open(url)));
        }
        rows.push(Row::new(
            text.trim().to_owned(),
            format!("Search {}", engine.name()),
            Choice::Open(search),
        ));
        let needle = text.trim().to_lowercase();
        let active = self.tabs.active().id;
        let matches = self.tabs.list().iter().filter(|tab| {
            tab.id != active
                && (tab.title.to_lowercase().contains(&needle) || tab.url.contains(&needle))
        });
        let mut shown = HashSet::new();
        rows.extend(matches.take(3).map(|tab| {
            shown.insert(tab.url.as_str());
            Row::new(
                tab_label(tab).to_owned(),
                "Switch to tab",
                Choice::SwitchTo(tab.id),
            )
        }));
        let mut add = |title: &str, url, detail| {
            if shown.insert(url) {
                let place = address::short(url);
                let label = match title {
                    "" => place.to_owned(),
                    title => format!("{title} – {place}"),
                };
                rows.push(Row::new(label, detail, Choice::Open(url.to_owned())));
            }
        };
        let bookmarks = self.library.bookmarks.iter();
        let bookmarks = bookmarks.filter_map(|bookmark| Some((bookmark, bookmark.url.as_deref()?)));
        let bookmarks = bookmarks.filter(|(bookmark, _)| matches_bookmark(bookmark, text));
        for (bookmark, url) in bookmarks.take(3) {
            add(&bookmark.title, url, "Bookmark");
        }
        // Until the answer comes, the last one is still good for most of the text.
        let still = |visit: &&storage::Page| {
            let (title, url) = (visit.title.to_lowercase(), visit.url.to_lowercase());
            let mut words = needle.split_whitespace();
            words.all(|word| title.contains(word) || url.contains(word))
        };
        for visit in self.found.iter().filter(still) {
            add(&visit.title, &visit.url, "History");
        }
        rows
    }

    pub(super) fn show_main_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let run = |icon, label: &'static str, keys: &'static str, command| {
            Row::new(label, keys, Choice::Run(command)).icon(icon)
        };
        let mut rows = Vec::new();
        if self.steer.tab().is_some() {
            rows.extend(self.steer_row(self.tabs.active().id));
            rows.push(Row::Separator);
        }
        rows.push(run(icons::PLUS, "New tab", "Ctrl+T", Command::NewTab));
        if self.tabs.can_reopen() {
            rows.push(run(
                icons::AGAIN,
                "Reopen closed tab",
                "Ctrl+Shift+T",
                Command::ReopenTab,
            ));
        }
        rows.push(run(
            icons::FIND,
            "Find a tab",
            "Ctrl+Shift+A",
            Command::FindTab,
        ));
        rows.push(run(
            icons::MASK,
            "New private window",
            "Ctrl+Shift+N",
            Command::PrivateWindow,
        ));
        rows.push(Row::Separator);
        if let Some(live) = self.active_live() {
            rows.push(Row::zoom(live.zoom * 100.));
            rows.push(Row::new("Page tools", "›", Choice::PageTools).icon(icons::TOOLS));
            rows.push(Row::Separator);
        }
        if !self.private {
            rows.extend([
                run(icons::CLOCK, "History", "Ctrl+H", Command::History),
                run(icons::STAR, "Bookmarks", "Ctrl+Shift+O", Command::Bookmarks),
            ]);
        }
        rows.extend([
            run(icons::DOWNLOAD, "Downloads", "Ctrl+J", Command::Downloads),
            Row::Separator,
            run(icons::LOCK, "Site permissions", "", Command::Permissions),
            run(icons::CHART, "Task manager", "Shift+Esc", Command::Tasks),
        ]);
        if !self.private {
            if self.choices.agent {
                rows.push(run(icons::AGENT, "Agent mode…", "", Command::Agent));
            }
            rows.push(run(icons::SLIDERS, "Settings", "Ctrl+,", Command::Settings));
            let news = Choice::News(crate::NewsStep::Show);
            rows.push(Row::new("What's new", "", news).icon(icons::STAR));
        }
        rows.push(run(icons::EXPAND, "Fullscreen", "F11", Command::Fullscreen));
        // A private window has no settings page. Elsewhere these are only there.
        if self.private {
            let plain = |label: &'static str, state: &'static str, command| {
                Row::new(label, state, Choice::Run(command))
            };
            rows.extend([
                Row::Separator,
                plain(self.chosen_layout.switch_label(), "", Command::SwitchLayout),
                plain(
                    "Companion",
                    on_off(self.company.it.is_some()),
                    Command::SwitchCompanion,
                ),
                plain(
                    "Video glow",
                    on_off(self.glow.is_some()),
                    Command::SwitchGlow,
                ),
                Row::Separator,
            ]);
            rows.extend([Timer::Suspend, Timer::Unload].map(|timer| {
                let label = timer.label(self.sleep.minutes(timer));
                Row::new(label, "Change", Choice::ShowTimes(timer))
            }));
        }
        self.focus_for_menu(window, cx);
        self.show_popup(Anchor::MainMenu, rows, None, window, cx);
    }

    /// What can be done with this page, in place of the main menu.
    pub(super) fn show_page_tools(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let run = |icon, label: &'static str, keys: &'static str, command| {
            Row::new(label, keys, Choice::Run(command)).icon(icon)
        };
        let mut rows = vec![
            Row::Title("Page tools".into()),
            run(icons::FIND, "Find in page", "Ctrl+F", Command::Find),
            run(icons::PRINT, "Print", "Ctrl+P", Command::Print),
            Row::Separator,
            run(
                icons::COPY,
                "Copy page as clean text",
                "",
                Command::CopyPage,
            ),
            run(
                icons::COPY,
                "Copy selection as clean text",
                "",
                Command::CopySelection,
            ),
            run(icons::SAVE, "Save page as…", "Ctrl+S", Command::SavePageAs),
            run(
                icons::SAVE,
                "Save page as clean text…",
                "",
                Command::SavePage,
            ),
            Row::Separator,
            run(
                icons::DOWNLOAD,
                "Download links…",
                "",
                Command::DownloadLinks,
            ),
            Row::Separator,
        ];
        if let Some(row) = self.steer_row(self.tabs.active().id) {
            let at = rows.len() - 1;
            rows.insert(at, row);
        }
        let url = &self.tabs.active().url;
        if netcheck::Target::of(url).is_some() {
            rows.push(run(icons::PATH, "Why won't it load?", "", Command::WhyNot));
        }
        rows.push(run(
            icons::CODE,
            "Developer tools",
            "F12",
            Command::DevTools,
        ));
        self.show_popup(Anchor::MainMenu, rows, None, window, cx);
    }

    /// The menu stays open while the user makes the page larger or smaller.
    pub(super) fn zoom_changed(&mut self, zoom: f64, cx: &mut Context<Self>) {
        if self.popup.is_at(Anchor::MainMenu) {
            self.popup_list
                .update(cx, |list, cx| list.set_zoom(Row::zoom(zoom * 100.), cx));
        }
    }

    /// The times to choose from, also in place of the main menu.
    pub(super) fn show_times(
        &mut self,
        timer: Timer,
        anchor: Anchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = match timer {
            Timer::Suspend => "Pause background tabs",
            Timer::Unload => "Close their pages to free memory",
        };
        let current = self.sleep.minutes(timer);
        let choices = timer.choices().iter().map(|&minutes| {
            let detail = if minutes == current { "Current" } else { "" };
            Row::new(after(minutes), detail, Choice::SetTimer(timer, minutes))
        });
        let mut rows = vec![Row::Note(title.into()), Row::Separator];
        rows.extend(choices);
        self.show_popup(anchor, rows, None, window, cx);
    }

    pub(super) fn show_tab_menu(
        &mut self,
        id: TabId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = self.tab_menu(id);
        if !rows.is_empty() {
            self.popup.tab = Some(id);
            self.show_popup(Anchor::Pointer(at), rows, None, window, cx);
        }
    }

    /// What is true of a tab can change while its menu is open.
    pub fn refresh_tab_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(id), Some(Anchor::Pointer(_))) = (self.popup.tab, self.popup.anchor) else {
            return;
        };
        let rows = self.tab_menu(id);
        if rows.is_empty() {
            self.hide_popup(cx);
        } else if !self.popup_list.read(cx).shows(&rows) {
            self.popup_list
                .update(cx, |list, cx| list.refresh(rows, cx));
            self.place_popup(window, cx);
        }
    }

    /// Empty if there is no such tab.
    fn tab_menu(&self, id: TabId) -> Vec<Row> {
        let Some(tab) = self.tabs.get(id) else {
            return Vec::new();
        };
        let item = |label: &'static str, keys: &'static str, action| {
            Row::new(label, keys, Choice::Tab(id, action))
        };
        let pin = if tab.pinned { "Unpin tab" } else { "Pin tab" };
        let mute = if tab.muted { "Unmute tab" } else { "Mute tab" };
        let mut rows = vec![
            item(pin, "", TabAction::Pin(!tab.pinned)),
            item("Duplicate tab", "", TabAction::Duplicate),
            Row::Separator,
        ];
        // One that is asleep or unloaded is loaded again when it is opened.
        if tab.page == Page::Loaded && !tab.is_asleep() {
            rows.insert(0, item("Reload tab", "", TabAction::Reload));
        }
        // dash's own pages make no sound.
        if !tab.url.is_empty() || tab.muted {
            rows.insert(rows.len() - 2, item(mute, "", TabAction::Mute(!tab.muted)));
        }
        if self.steer.tab() == Some(id) {
            rows.extend(self.steer_row(id));
        }
        if tab.page == Page::Loaded && !tab.is_asleep() {
            rows.push(match self.tabs.sleep_blocker(id) {
                Some(_) => Row::Off("Sleep now".into(), "Developer tools open".into()),
                None => item("Sleep now", "", TabAction::SleepNow),
            });
        }
        if !site(&tab.url).is_empty() {
            let never = self.sleep.keeps_awake(&tab.url);
            let label = if never {
                "Let this site sleep"
            } else {
                "Never sleep this site"
            };
            rows.push(item(label, "", TabAction::NeverSleep(!never)));
            rows.push(Row::Separator);
        }
        rows.extend([
            item("Close tab", "Middle click", TabAction::Close),
            item("Close other tabs", "", TabAction::CloseOthers),
        ]);
        if !self.tabs_after(id).is_empty() {
            let label = match self.layout {
                super::Layout::Vertical => "Close tabs below",
                super::Layout::Horizontal => "Close tabs to the right",
            };
            rows.push(item(label, "", TabAction::CloseAfter));
        }
        if self.tabs.can_reopen() {
            rows.push(Row::Separator);
            rows.push(Row::new(
                "Reopen closed tab",
                "Ctrl+Shift+T",
                Choice::Run(Command::ReopenTab),
            ));
        }
        rows
    }

    /// The menu of a text field, the same everywhere. What cannot be done now is gray.
    pub(super) fn show_field_menu(
        &mut self,
        field: &Entity<TextInput>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let item = |can: bool, label: &'static str, keys: &'static str, action| match can {
            true => Row::new(label, keys, Choice::Field(action)),
            false => Row::Off(label.into(), keys.into()),
        };
        let input = field.read(cx);
        let selected = input.has_selection();
        let copied = text_input::copied(cx).is_some_and(|text| !text.trim().is_empty());
        let mut rows = vec![
            item(input.can_undo(), "Undo", "Ctrl+Z", FieldAction::Undo),
            Row::Separator,
            item(selected, "Cut", "Ctrl+X", FieldAction::Cut),
            item(selected, "Copy", "Ctrl+C", FieldAction::Copy),
            item(copied, "Paste", "Ctrl+V", FieldAction::Paste),
        ];
        // Only where something can be opened.
        if *field == self.address || *field == self.search {
            rows.push(item(copied, "Paste and go", "", FieldAction::PasteAndGo));
        }
        rows.push(Row::Separator);
        let any = !input.text().is_empty();
        rows.push(item(any, "Select all", "Ctrl+A", FieldAction::SelectAll));
        self.popup.field = Some(field.clone());
        self.show_popup(Anchor::Field(at), rows, None, window, cx);
    }

    pub(super) fn act_on_field(
        &mut self,
        action: FieldAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = self.popup.field.take() else {
            return;
        };
        if action == FieldAction::PasteAndGo {
            let text = text_input::copied(cx).unwrap_or_default();
            let text = text_input::in_one_line(&text);
            if let Some(url) = self.choices.engine.resolve(&text) {
                self.open(url, window, cx);
            } else if address::refusal(&text).is_some() {
                // What it is about stays in sight.
                window.focus(&field.focus_handle(cx), cx);
                field.update(cx, |input, cx| input.set_text(&text, window, cx));
                match field == self.search {
                    true => self.search_edited(window, cx),
                    false => self.address_edited(window, cx),
                }
            }
            return;
        }
        window.focus(&field.focus_handle(cx), cx);
        field.update(cx, |input, cx| input.act(action, window, cx));
    }

    /// What Enter would choose, if a popup is open.
    pub(super) fn popup_choice(&self, cx: &Context<Self>) -> Option<Choice> {
        self.popup.anchor?;
        self.popup_list.read(cx).selected()
    }

    // Window

    pub(super) fn show_popup(
        &mut self,
        anchor: Anchor,
        rows: Vec<Row>,
        selected: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Any menu ends typing in the address bar. The full name of a tab is only looked at.
        let only_seen = matches!(anchor, Anchor::Name(..) | Anchor::Notice | Anchor::News);
        let for_tab = self.popup.tab.take();
        let in_field = matches!(anchor, Anchor::Address | Anchor::Field(_));
        if self.address_focused(window, cx) && !only_seen && !in_field {
            self.take_focus(window, cx);
        }
        // The arrow keys and Enter belong to the list, wherever it was opened from.
        match anchor {
            Anchor::Name(..) | Anchor::Notice | Anchor::News => {}
            // The user has gone to a field to type.
            Anchor::Address | Anchor::Search | Anchor::Tabs | Anchor::Field(_) => {
                self.popup.page_waits = false
            }
            _ => {
                if self.page_has_focus {
                    self.popup.page_waits = true;
                    self.take_focus(window, cx);
                }
                self.popup.from = window.focused(cx);
            }
        }
        if self.popup.is_at(Anchor::Key) && anchor != Anchor::Key {
            self.keep_logins(None);
        }
        if self.popup.is_at(Anchor::Film) && anchor != Anchor::Film {
            self.film_closed();
        }
        let wide = match anchor {
            Anchor::Downloads => theme::DOWNLOADS_WIDTH,
            _ => theme::MENU_WIDTH,
        };
        let rows = rows.into_iter().map(|row| match row {
            Row::Note(text) => match Self::lines_of(&text, wide, window) {
                1 => Row::Note(text),
                lines => Row::Words(text, lines),
            },
            row => row,
        });
        let rows: Vec<_> = rows.collect();
        // The downloads panel is filled again while the user works in it.
        self.popup.lists += 1;
        let again = matches!(anchor, Anchor::Downloads) && self.popup.is_at(anchor);
        self.popup_list.update(cx, |list, cx| {
            if again {
                list.refresh(rows, cx);
                return;
            }
            list.set(rows, selected, cx);
            if selected.is_none() && Self::first_row(window, anchor) {
                list.select_first(cx);
            }
        });
        // Another list in the same place only changes. It does not appear again.
        if self.popup.anchor != Some(anchor) {
            if anchor == Anchor::Search {
                self.company.aside = Some(true);
                cx.notify();
            }
            self.popup.turn += 1;
            self.popup.since = Some(Instant::now());
            self.popup_list.update(cx, |list, cx| list.arrive(cx));
        }
        self.popup.anchor = Some(anchor);
        self.popup.tab = for_tab.filter(|_| matches!(anchor, Anchor::Pointer(_)));
        // The button that it belongs to looks pressed now.
        cx.notify();
        if matches!(self.popup.state, State::None) {
            self.popup.state = State::Opening;
            self.create_popup(window, cx);
        }
        self.place_popup(window, cx);
    }

    /// How many lines a note takes in a menu of this width.
    fn lines_of(text: &SharedString, wide: Pixels, window: &Window) -> usize {
        let mut style = window.text_style();
        style.font_family = Theme::of(window).shape.font.into();
        // The menu's edge, and a little for rounding.
        let inside = wide - (theme::SPACE_1 + theme::SPACE_2) * 2. - px(4.);
        let run = style.to_run(text.len());
        let shaped =
            window
                .text_system()
                .shape_text(text.clone(), theme::TEXT, &[run], Some(inside), None);
        shaped.map_or(1, |lines| {
            let lines = lines.iter().map(|line| line.wrap_boundaries().len() + 1);
            lines.sum::<usize>().max(1)
        })
    }

    /// Shows the popup, or moves it along with the window.
    pub(super) fn place_popup(&mut self, window: &Window, cx: &Context<Self>) {
        if let (State::Open(popup), Some(anchor)) = (&self.popup.state, self.popup.anchor) {
            self.send(Action::PlacePopup {
                popup: *popup,
                owner: self.host,
                rect: self.popup_rect(anchor, window, cx),
            });
        }
    }

    fn popup_rect(&self, anchor: Anchor, window: &Window, cx: &Context<Self>) -> ViewRect {
        let viewport = window.viewport_size();
        let height = self.popup_list.read(cx).height();
        let (tabs_width, tabs_height) = self.tabs_size();
        let beside = self.beside_toolbar();
        let below_toolbar = tabs_height + theme::TOOLBAR_HEIGHT - px(3.);
        let (left, top, width) = match anchor {
            Anchor::Address => {
                let left = tabs_width + views::ADDRESS_LEFT;
                let right = views::ADDRESS_RIGHT + self.guide_button_width(window);
                let width = viewport.width - right - beside - left;
                (left, below_toolbar, width.max(px(160.)))
            }
            Anchor::Tabs => {
                let (left, width) = self.tab_search_place(window);
                (
                    left,
                    tabs_height + theme::TOOLBAR_HEIGHT + theme::BAR_HEIGHT,
                    width,
                )
            }
            Anchor::Search => {
                let (left, bottom, width) = self.search_box(window);
                (left, bottom + theme::SPACE_1, width)
            }
            Anchor::MainMenu | Anchor::Notice | Anchor::Guide | Anchor::News => {
                let left = viewport.width - theme::MENU_WIDTH - theme::SPACE_2 - beside;
                (left, below_toolbar, theme::MENU_WIDTH)
            }
            Anchor::Star | Anchor::Shield | Anchor::Key | Anchor::Film => {
                let right = views::ADDRESS_RIGHT + self.guide_button_width(window);
                let right = viewport.width - right - beside;
                (right - theme::MENU_WIDTH, below_toolbar, theme::MENU_WIDTH)
            }
            Anchor::Downloads => {
                let left = viewport.width - theme::DOWNLOADS_WIDTH - theme::SPACE_2 - beside;
                (left, below_toolbar, theme::DOWNLOADS_WIDTH)
            }
            Anchor::Pointer(at) | Anchor::Field(at) => {
                let left = at.x.min(viewport.width - theme::MENU_WIDTH);
                let top = at.y.min(viewport.height - height).max(px(0.));
                (left, top, theme::MENU_WIDTH)
            }
            Anchor::Name(at, width) => (at.x, at.y, width),
        };
        let left = left.max(px(0.));
        let height = height.min((viewport.height - top - theme::SPACE_1).max(theme::ROW_HEIGHT));
        ViewRect {
            left: physical(window, left),
            top: physical(window, top),
            right: physical(window, left + width),
            bottom: physical(window, top + height),
        }
    }

    fn create_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let list = self.popup_list.clone();
        let options = WindowOptions {
            // The real position is set in physical pixels by `PlacePopup`.
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.), px(0.)),
                size(theme::MENU_WIDTH, theme::ROW_HEIGHT),
            ))),
            titlebar: None,
            focus: false,
            show: false,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            // GPUI draws windows without focus only 30 times a second. This one
            // never has it, and draws only when its rows change.
            inactive_frame_interval: None,
            // It fades in and out, with round corners of its own.
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };
        let opened = cx.open_window(options, move |_, _| list);
        let private = self.private;
        cx.spawn_in(window, async move |this, cx| {
            let opened = opened.await;
            until_free(cx.window_handle(), cx).await;
            if private && let Ok(popup) = &opened {
                theme::mark_private((*popup).into());
            }
            let handle = match opened {
                Ok(popup) => popup.update(cx, |_, window, _| native_handle(window)),
                Err(error) => Err(error),
            };
            let updated = this.update_in(cx, |this, window, cx| match handle {
                Ok(Some(popup)) => {
                    this.popup.state = State::Open(popup);
                    this.send(Action::AdoptPopup {
                        popup,
                        owner: this.host,
                    });
                    this.place_popup(window, cx);
                }
                _ => {
                    tracing::error!("the popup window could not be opened");
                    this.popup = PopupWindow::default();
                }
            });
            if updated.is_err() {
                tracing::debug!("the window closed while its popup was opening");
            }
        })
        .detach();
    }

    pub(super) fn hide_popup(&mut self, cx: &mut Context<Self>) {
        let Some(anchor) = self.popup.anchor.take() else {
            return;
        };
        // The button that it belongs to is itself again.
        cx.notify();
        if anchor == Anchor::Search {
            self.company.aside = Some(false);
            cx.notify();
        }
        if anchor == Anchor::Key {
            self.keep_logins(None);
        }
        if anchor == Anchor::Film {
            self.film_closed();
        }
        let State::Open(popup) = self.popup.state else {
            return;
        };
        if self.reduced_motion {
            self.send(Action::HidePopup(popup));
            return;
        }
        self.popup_list.update(cx, |list, cx| list.leave(cx));
        let turn = self.popup.turn;
        let (main, gone) = (
            self.handle,
            cx.background_executor()
                .timer(crate::popup::LEAVES + LAST_FRAMES),
        );
        cx.spawn(async move |this, cx| {
            gone.await;
            until_free(main, cx).await;
            let _ = this.update(cx, |this, _| {
                if this.popup.turn == turn && this.popup.anchor.is_none() {
                    this.send(Action::HidePopup(popup));
                }
            });
        })
        .detach();
    }

    /// Once a list has closed, the page has the keyboard again, unless something of dash has
    /// taken it. Runs while drawing, when it is clear what the choice has led to.
    pub(super) fn give_back_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.popup.page_waits || self.popup.is_shown() || self.popup.pressing {
            return;
        }
        self.popup.page_waits = false;
        let from = self.popup.from.take();
        let is_free =
            self.resting_focus.is_focused(window) || from.is_some() && from == window.focused(cx);
        if !is_free || !self.page_is_shown() {
            return;
        }
        if window.is_window_active() {
            self.focus_page(window, cx);
        } else {
            // It gets it when the window is the active one again.
            self.page_has_focus = true;
        }
    }

    /// The page says that it has the keyboard. That can be an old message: it had just got
    /// it back when a list opened, which has it now.
    pub(super) fn page_took_focus(&mut self, cx: &mut Context<Self>) -> bool {
        const LATE: Duration = Duration::from_millis(250);
        let is_new = self.popup.since.is_some_and(|since| since.elapsed() < LATE);
        if self.popup.is_shown() && is_new {
            self.send(Action::FocusHost(self.host));
            return false;
        }
        self.popup.page_waits = false;
        self.page_has_focus = true;
        self.page_goes_first(cx);
        true
    }

    /// The user goes on with the page. A notice can still be read meanwhile.
    pub(super) fn page_goes_first(&mut self, cx: &mut Context<Self>) {
        if !self.popup.is_at(Anchor::Notice) && !self.popup.is_at(Anchor::News) {
            self.hide_popup(cx);
        }
    }

    /// Any mouse press in dash's own area closes the popup.
    pub(super) fn close_popup_on_press(&mut self, cx: &mut Context<Self>) {
        self.popup.just_closed = self.popup.anchor;
        self.hide_popup(cx);
    }
}
