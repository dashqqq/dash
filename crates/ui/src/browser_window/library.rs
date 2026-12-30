//! The history and bookmarks pages. dash draws them itself, in a tab without a
//! page, so no website and no page script is involved.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    ops::Range,
};

use engine::{Data, EngineCommand};
use gpui::{
    AnyElement, ClickEvent, Context, Entity, FocusHandle, Focusable, FontWeight, MouseButton,
    MouseDownEvent, PathPromptOptions, Pixels, Point, Role, SharedString, Task,
    UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};
use storage::{Bookmark, BookmarkId, Page as Visit, Span};
use tabs::{Page, Tab, TabId};

use super::{
    BrowserWindow,
    moving::{count, number},
    popup::Anchor,
    settings::Section,
    views::{letter_tile, site_picture},
};
use crate::{
    Action, bookmark_file,
    commands::Command,
    controls::{field, main_button, quiet_button, small_button, text_button, title},
    icons,
    motion::surface,
    popup::{Choice, Row},
    scrolling::Smooth,
    text_input::TextInput,
    theme::{self, Theme},
    until_free,
};

pub(super) const LINE: Pixels = px(34.);
const WIDEST: Pixels = px(860.);
/// Folders offered in a menu.
const FOLDERS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Screen {
    History,
    Bookmarks,
    Permissions,
    Settings,
    Tasks,
    /// The way to a site, step by step.
    Path,
    /// What a page links to.
    Links,
}

impl Screen {
    /// Whether it is a list with a search box above it.
    pub fn has_search(self) -> bool {
        !matches!(self, Self::Settings | Self::Tasks | Self::Path)
    }

    /// Its name in the saved tabs. The others show something that is gone after a restart.
    pub(super) fn key(self) -> Option<&'static str> {
        Some(match self {
            Self::History => "history",
            Self::Bookmarks => "bookmarks",
            Self::Permissions => "permissions",
            Self::Settings => "settings",
            Self::Tasks => "tasks",
            Self::Path | Self::Links => return None,
        })
    }

    fn of_key(key: &str) -> Option<Self> {
        let all = [
            Self::History,
            Self::Bookmarks,
            Self::Permissions,
            Self::Settings,
            Self::Tasks,
        ];
        all.into_iter().find(|it| it.key() == Some(key))
    }

    /// The same as in the menu.
    pub(super) fn icon(self) -> &'static str {
        match self {
            Self::History => icons::CLOCK,
            Self::Bookmarks => icons::STAR,
            Self::Permissions => icons::SHIELD,
            Self::Settings => icons::SLIDERS,
            Self::Tasks => icons::CHART,
            Self::Path => icons::PATH,
            Self::Links => icons::DOWNLOAD,
        }
    }

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::History => "History",
            Self::Bookmarks => "Bookmarks",
            Self::Permissions => "Site permissions",
            Self::Settings => "Settings",
            Self::Tasks => "Task manager",
            Self::Path => "Why won't it load?",
            Self::Links => "Download links",
        }
    }
}

/// More icons of lines than this are not kept.
const MOST_ICONS: usize = 300;

/// The folder for bookmarks from files.
const IMPORTED: &str = "Imported";

/// One line of the history page.
enum Line {
    Day(SharedString),
    Visit(Visit),
    More,
}

/// The form for one bookmark or folder.
struct Editor {
    /// `None` for a new one.
    id: Option<BookmarkId>,
    is_folder: bool,
    folder: Option<BookmarkId>,
}

pub(super) struct Library {
    /// Tabs that show one of dash's own pages.
    screens: HashMap<TabId, Screen>,
    pub search: Entity<TextInput>,
    pub title: Entity<TextInput>,
    pub url: Entity<TextInput>,
    /// How far each page, and each section of the settings, is scrolled.
    places: RefCell<HashMap<(Screen, Option<Section>), Smooth>>,
    lists: RefCell<HashMap<Screen, (UniformListScrollHandle, Smooth)>>,
    /// The explanation why a page did not load, and the first steps.
    pub problem_scroll: Smooth,
    pub welcome_scroll: Smooth,
    /// The whole page, also one without a search box.
    pub page: FocusHandle,
    pub list: FocusHandle,
    /// The line that the arrow keys have reached.
    at: usize,
    history: Vec<Line>,
    pub bookmarks: Vec<Bookmark>,
    open: HashSet<BookmarkId>,
    editor: Option<Editor>,
    /// The result of an import or export.
    pub note: Option<SharedString>,
    importing: bool,
    searching: Option<Task<()>>,
}

impl Library {
    /// Whether a tab shows this page.
    pub fn shows(&self, screen: Screen) -> bool {
        self.screens.values().any(|&it| it == screen)
    }

    pub fn new(cx: &mut Context<BrowserWindow>) -> Self {
        Self {
            screens: HashMap::new(),
            search: cx.new(|cx| TextInput::new("Search", cx)),
            title: cx.new(|cx| TextInput::new("Name", cx)),
            url: cx.new(|cx| TextInput::new("Address", cx)),
            places: RefCell::default(),
            lists: RefCell::default(),
            problem_scroll: Smooth::default(),
            welcome_scroll: Smooth::default(),
            page: cx.focus_handle(),
            list: cx.focus_handle().tab_index(0).tab_stop(true),
            at: 0,
            history: Vec::new(),
            bookmarks: Vec::new(),
            open: HashSet::new(),
            editor: None,
            note: None,
            importing: false,
            searching: None,
        }
    }

    pub fn place(&self, screen: Screen, section: Option<Section>) -> Smooth {
        let mut places = self.places.borrow_mut();
        places.entry((screen, section)).or_default().clone()
    }

    fn list_place(&self, screen: Screen) -> (UniformListScrollHandle, Smooth) {
        let mut lists = self.lists.borrow_mut();
        let new = || {
            let list = UniformListScrollHandle::new();
            let smooth = Smooth::over(list.0.borrow().base_handle.clone());
            (list, smooth)
        };
        lists.entry(screen).or_insert_with(new).clone()
    }

    pub fn bookmark(&self, url: &str) -> Option<&Bookmark> {
        let mut all = self.bookmarks.iter();
        all.find(|bookmark| bookmark.url.as_deref() == Some(url))
    }

    fn get(&self, id: BookmarkId) -> Option<&Bookmark> {
        self.bookmarks.iter().find(|bookmark| bookmark.id == id)
    }

    /// Bookmarks and folders in the order of the page, with their depth.
    fn lines(&self, search: &str) -> Vec<(usize, &Bookmark)> {
        if !search.trim().is_empty() {
            let found = self.bookmarks.iter();
            let found = found.filter(|bookmark| matches(bookmark, search));
            return found.map(|bookmark| (0, bookmark)).collect();
        }
        let mut inside: HashMap<Option<BookmarkId>, Vec<&Bookmark>> = HashMap::new();
        for bookmark in &self.bookmarks {
            inside.entry(bookmark.folder).or_default().push(bookmark);
        }
        let mut lines = Vec::new();
        // The last one is next. Taking each folder out once ends any circle.
        let mut next: Vec<(usize, &Bookmark)> = Vec::new();
        let mut enter = |next: &mut Vec<_>, folder, depth| {
            let inside = inside.remove(&folder).unwrap_or_default();
            next.extend(inside.into_iter().rev().map(|bookmark| (depth, bookmark)));
        };
        enter(&mut next, None, 0);
        while let Some((depth, bookmark)) = next.pop() {
            lines.push((depth, bookmark));
            if bookmark.url.is_none() && self.open.contains(&bookmark.id) {
                enter(&mut next, Some(bookmark.id), depth + 1);
            }
        }
        lines
    }

    /// The folder itself and everything below it.
    fn below(&self, folder: BookmarkId) -> HashSet<BookmarkId> {
        let mut below = HashSet::from([folder]);
        loop {
            let before = below.len();
            for bookmark in &self.bookmarks {
                if bookmark
                    .folder
                    .is_some_and(|folder| below.contains(&folder))
                {
                    below.insert(bookmark.id);
                }
            }
            if below.len() == before {
                return below;
            }
        }
    }

    fn folder_name(&self, folder: Option<BookmarkId>) -> SharedString {
        match folder.and_then(|folder| self.get(folder)) {
            Some(folder) => folder.title.clone().into(),
            None => "Bookmarks".into(),
        }
    }
}

/// Every word must be in the name or the address.
pub(super) fn matches(bookmark: &Bookmark, search: &str) -> bool {
    let title = bookmark.title.to_lowercase();
    let url = bookmark.url.as_deref().unwrap_or("").to_lowercase();
    let mut words = search.split_whitespace().map(str::to_lowercase);
    words.all(|word| title.contains(&word) || url.contains(&word))
}

impl BrowserWindow {
    /// The page of dash's own that the selected tab shows.
    pub(super) fn screen(&self) -> Option<Screen> {
        self.screen_of(self.tabs.active())
    }

    pub(super) fn screen_of(&self, tab: &Tab) -> Option<Screen> {
        if !tab.url.is_empty() || tab.page != Page::Unloaded {
            return None;
        }
        self.library.screens.get(&tab.id).copied()
    }

    /// Goes along with the tabs, and tells them what to come back with after a restart.
    pub(super) fn know_screens(&mut self) {
        for tab in self.tabs.list() {
            if let Some(screen) = tab.own().and_then(Screen::of_key) {
                self.library.screens.entry(tab.id).or_insert(screen);
            }
        }
        let tabs = &self.tabs;
        let blank = |id: &TabId| tabs.get(*id).is_some_and(|tab| tab.url.is_empty());
        self.library.screens.retain(|id, _| blank(id));
        let open: HashSet<Screen> = self.library.screens.values().copied().collect();
        let places = self.library.places.get_mut();
        places.retain(|(screen, _), _| open.contains(screen));
        self.library
            .lists
            .get_mut()
            .retain(|it, _| open.contains(it));
    }

    fn scroll_list_to(&self, line: usize, how: gpui::ScrollStrategy) {
        if let Some(screen) = self.screen() {
            self.library.list_place(screen).0.scroll_to_item(line, how);
        }
    }

    pub(super) fn open_screen(
        &mut self,
        screen: Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hide_popup(cx);
        let mut open = self.library.screens.iter();
        let open = open.find(|&(_, &shown)| shown == screen).map(|(&id, _)| id);
        match open {
            Some(id) => self.select_tab(id, window, cx),
            None => {
                if !self.is_new_tab() {
                    self.open_tab(String::new(), false, window, cx);
                }
                let id = self.tabs.active().id;
                self.library.screens.insert(id, screen);
                self.tabs.set_title(id, screen.title().into());
                self.tabs.set_own(id, screen.key());
            }
        }
        self.library.note = None;
        self.library.at = 0;
        self.show_active_url(window, cx);
        self.refresh_screen(cx);
        self.tabs_changed(window, cx);
        self.focus_tab(window, cx);
    }

    /// Loads what the selected page of dash's own shows.
    pub(super) fn refresh_screen(&mut self, cx: &mut Context<Self>) {
        match self.screen() {
            Some(Screen::History) => self.search_history(cx),
            Some(Screen::Tasks) => {
                self.measure_memory();
                cx.notify();
            }
            Some(Screen::Settings) => {
                // Its section about memory may be next, and has its figure then.
                self.look_at_memory();
                cx.notify();
            }
            Some(Screen::Bookmarks | Screen::Permissions | Screen::Path | Screen::Links) => {
                cx.notify();
            }
            None if self.is_new_tab() => self.load_sites(cx),
            None => {}
        }
    }

    pub(super) fn library_edited(&mut self, cx: &mut Context<Self>) {
        self.library.at = 0;
        self.scroll_list_to(0, gpui::ScrollStrategy::Top);
        self.refresh_screen(cx);
    }

    fn search_history(&mut self, cx: &mut Context<Self>) {
        let search = self.library.search.read(cx).text().to_owned();
        let answer = self.store.search_history(search);
        // Replacing the task drops the question before it.
        let main = self.handle;
        self.library.searching = Some(cx.spawn(async move |this, cx| {
            let Ok(visits) = answer.await else { return };
            until_free(main, cx).await;
            let _ = this.update(cx, |this, cx| {
                this.library.history = lines(visits);
                cx.notify();
            });
        }));
    }

    // Deleting history

    pub(super) fn delete_history(
        &mut self,
        span: Span,
        url: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match &span {
            Span::Page(_) => {
                let url = url.unwrap_or_default();
                self.tabs.forget_history(|other| other == url);
            }
            Span::Site(name) => self.tabs.forget_history(|other| site_of(other) == *name),
            // Tabs do not know when they visited what.
            Span::Since(_) | Span::Everything => {
                self.forget_guide(cx);
                self.tabs.forget_history(|_| true);
            }
        }
        // It has the history from before an update.
        self.drop_safe_copy(cx);
        // The engine keeps its own list, and can only clear all of it.
        self.send(Action::Engine(EngineCommand::Clear(
            Data::History,
            Some(self.host),
        )));
        // Copies of pages say where the user was, too.
        if span == Span::Everything {
            self.send(Action::Engine(EngineCommand::Clear(
                Data::Cache,
                Some(self.host),
            )));
        }
        if matches!(span, Span::Since(_) | Span::Everything) {
            self.speeds.forget();
            self.forget_drafts(window, cx);
        }
        match &span {
            Span::Site(name) => self.forget_zooms(|site| site == name),
            Span::Everything => self.forget_zooms(|_| true),
            _ => {}
        }
        self.found.clear();
        // The click has taken the cursor out of the search.
        if self.screen().is_some() {
            window.focus(&self.library.search.focus_handle(cx), cx);
        }
        self.tabs_changed(window, cx);
        let done = self.store.delete_history(span);
        let main = self.handle;
        cx.spawn(async move |this, cx| {
            let deleted = done.await.is_ok();
            until_free(main, cx).await;
            let _ = this.update(cx, |this, cx| {
                if !deleted {
                    this.library.note = Some("The history could not be deleted.".into());
                }
                this.refresh_screen(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn show_delete_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let hours = |label: &'static str, hours: i64| {
            Row::new(label, "", Choice::DeleteSince(hours * 3600))
        };
        let rows = vec![
            Row::Note("Delete history from".into()),
            Row::Separator,
            hours("The last hour", 1),
            hours("The last 24 hours", 24),
            hours("The last 7 days", 7 * 24),
            hours("The last 4 weeks", 28 * 24),
            Row::new("The beginning", "Asks first", Choice::AskDeleteAll),
        ];
        self.show_popup(Anchor::Pointer(at), rows, None, window, cx);
    }

    pub(super) fn ask_delete_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = vec![
            Row::Note("Delete all history and the cache?".into()),
            Row::Separator,
            Row::new("Delete everything", "No undo", Choice::DeleteAll),
            Row::new("Keep it", "", Choice::Nothing),
        ];
        let at = self.menu_place(window);
        self.show_popup(Anchor::Pointer(at), rows, None, window, cx);
    }

    /// For a question that follows a choice in another menu.
    pub(super) fn menu_place(&self, window: &Window) -> Point<Pixels> {
        if window.last_input_was_keyboard() {
            self.line_menu_place()
        } else {
            window.mouse_position()
        }
    }

    fn show_visit_menu(
        &mut self,
        visit: &Visit,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let site = site_of(&visit.url);
        let rows = vec![
            Row::new("Open in new tab", "", Choice::OpenNew(visit.url.clone())),
            Row::Separator,
            Row::new(
                "Delete this page",
                "",
                Choice::DeleteVisit(visit.id, visit.url.clone()),
            ),
            Row::new(
                format!("Delete all from {site}"),
                "",
                Choice::DeleteSite(site.to_owned()),
            ),
        ];
        self.show_popup(Anchor::Pointer(at), rows, None, window, cx);
    }

    // Bookmarks

    pub(super) fn load_bookmarks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_bookmarks_then(window, cx, |_, _, _| {});
    }

    fn load_bookmarks_then(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let answer = self.store.bookmarks();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(bookmarks) = answer.await else { return };
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.library.bookmarks = bookmarks;
                then(this, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Adds the page on screen, or shows what can be done with its bookmark.
    pub(super) fn bookmark_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.tabs.active();
        if !bookmark_file::is_web(&tab.url) {
            return;
        }
        let (url, title) = (tab.url.clone(), super::tab_label(tab).to_owned());
        self.focus_for_menu(window, cx);
        if self.library.bookmark(&url).is_some() {
            self.show_bookmark_menu(&url, window, cx);
            return;
        }
        self.store.add_bookmarks(vec![Bookmark {
            id: BookmarkId(-1),
            folder: None,
            title,
            url: Some(url.clone()),
            added: storage::now(),
        }]);
        self.load_bookmarks_then(window, cx, move |this, window, cx| {
            if this.tabs.active().url == url {
                this.show_bookmark_menu(&url, window, cx);
            }
        });
    }

    fn show_bookmark_menu(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bookmark) = self.library.bookmark(url) else {
            return;
        };
        let (id, folder) = (bookmark.id, bookmark.folder);
        let mut rows = vec![Row::Note("Bookmarked in".into())];
        rows.extend(self.folder_rows(folder, &HashSet::new(), |folder| {
            Choice::MoveBookmark(id, folder)
        }));
        rows.extend([
            Row::Separator,
            Row::new("Edit bookmark", "", Choice::EditBookmark(id)),
            Row::new("Remove bookmark", "", Choice::RemoveBookmark(id)),
        ]);
        self.show_popup(Anchor::Star, rows, None, window, cx);
    }

    fn folder_rows(
        &self,
        current: Option<BookmarkId>,
        without: &HashSet<BookmarkId>,
        choice: impl Fn(Option<BookmarkId>) -> Choice,
    ) -> Vec<Row> {
        let all = self.library.bookmarks.iter();
        let folders = all.filter(|it| it.url.is_none() && !without.contains(&it.id));
        let folders = folders.map(|folder| Some(folder.id)).take(FOLDERS);
        let folders = std::iter::once(None).chain(folders);
        folders
            .map(|folder| {
                let detail = if folder == current { "Here" } else { "" };
                Row::new(self.library.folder_name(folder), detail, choice(folder))
            })
            .collect()
    }

    pub(super) fn move_bookmark(
        &mut self,
        id: BookmarkId,
        folder: Option<BookmarkId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(bookmark) = self.library.get(id) {
            let bookmark = Bookmark {
                folder,
                ..bookmark.clone()
            };
            self.store.change_bookmark(bookmark);
            self.load_bookmarks(window, cx);
        }
    }

    pub(super) fn remove_bookmark(
        &mut self,
        id: BookmarkId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = &self.library.editor
            && editor
                .id
                .is_some_and(|it| self.library.below(id).contains(&it))
        {
            self.library.editor = None;
        }
        self.store.delete_bookmark(id);
        self.load_bookmarks(window, cx);
    }

    /// A folder with something in it is not deleted by one click.
    pub(super) fn delete_bookmark(
        &mut self,
        id: BookmarkId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = self.library.below(id).len() - 1;
        if count == 0 {
            self.remove_bookmark(id, window, cx);
            return;
        }
        let rows = vec![
            Row::Note(format!("Also deletes {count} inside. No undo.").into()),
            Row::Separator,
            Row::new("Delete folder", "", Choice::RemoveBookmark(id)),
            Row::new("Keep it", "", Choice::Nothing),
        ];
        self.show_popup(Anchor::Pointer(at), rows, None, window, cx);
    }

    fn show_line_menu_for_bookmark(
        &mut self,
        id: BookmarkId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bookmark) = self.library.get(id) else {
            return;
        };
        let mut rows = Vec::new();
        if let Some(url) = &bookmark.url {
            let open = Choice::OpenNew(url.clone());
            rows.extend([Row::new("Open in new tab", "", open), Row::Separator]);
        }
        rows.extend([
            Row::new("Edit", "", Choice::EditBookmark(id)),
            Row::new("Delete", "", Choice::DeleteBookmark(id)),
        ]);
        self.show_popup(Anchor::Pointer(at), rows, None, window, cx);
    }

    // The keyboard in a list

    /// How many lines the list on screen has.
    fn line_count(&self, cx: &Context<Self>) -> usize {
        let search = self.library.search.read(cx).text();
        match self.screen() {
            Some(Screen::History) => self.library.history.len(),
            Some(Screen::Bookmarks) => self.library.lines(search).len(),
            Some(Screen::Permissions) => self.permissions.list(search).len(),
            Some(Screen::Links) => self.link_count(search),
            _ => 0,
        }
    }

    /// Whether the arrow keys can stop there. Headings of days are skipped.
    fn can_mark(&self, line: usize) -> bool {
        self.screen() != Some(Screen::History)
            || matches!(self.library.history.get(line), Some(Line::Visit(_)))
    }

    /// The marked line, moved to one that exists after the list has changed.
    fn marked_line(&self, cx: &Context<Self>) -> Option<usize> {
        let last = self.line_count(cx).checked_sub(1)?;
        let at = self.library.at.min(last);
        let mut near = (at..=last).chain((0..at).rev());
        near.find(|&line| self.can_mark(line))
    }

    pub(super) fn step_line(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(at) = self.marked_line(cx) else {
            return;
        };
        let count = self.line_count(cx);
        let next = if forward {
            (at + 1..count).find(|&line| self.can_mark(line))
        } else {
            (0..at).rev().find(|&line| self.can_mark(line))
        };
        self.library.at = next.unwrap_or(at);
        self.scroll_list_to(self.library.at, gpui::ScrollStrategy::Nearest);
        cx.notify();
    }

    /// Whether to draw this line as marked.
    pub(super) fn is_marked(&self, line: usize, window: &Window, cx: &Context<Self>) -> bool {
        self.library.list.is_focused(window)
            && window.last_input_was_keyboard()
            && self.marked_line(cx) == Some(line)
    }

    fn marked_bookmark(&self, cx: &Context<Self>) -> Option<Bookmark> {
        let lines = self.library.lines(self.library.search.read(cx).text());
        Some(lines.get(self.marked_line(cx)?)?.1.clone())
    }

    fn marked_visit(&self, cx: &Context<Self>) -> Option<Visit> {
        match self.library.history.get(self.marked_line(cx)?)? {
            Line::Visit(visit) => Some(visit.clone()),
            _ => None,
        }
    }

    pub(super) fn open_line(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.screen() {
            Some(Screen::History) => {
                if let Some(visit) = self.marked_visit(cx) {
                    self.open(visit.url, window, cx);
                }
            }
            Some(Screen::Bookmarks) => match self.marked_bookmark(cx) {
                Some(Bookmark { url: Some(url), .. }) => self.open(url, window, cx),
                Some(folder) => self.switch_folder(folder.id),
                None => {}
            },
            Some(Screen::Permissions) => {
                if let Some(line) = self.marked_line(cx) {
                    self.change_permission_line(line, cx);
                }
            }
            Some(Screen::Links) => {
                if let Some(line) = self.marked_line(cx) {
                    self.tick_link(line, cx);
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn remove_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.screen() {
            Some(Screen::History) => {
                if let Some(visit) = self.marked_visit(cx) {
                    self.delete_history(Span::Page(visit.id), Some(visit.url), window, cx);
                    window.focus(&self.library.list, cx);
                }
            }
            Some(Screen::Bookmarks) => {
                if let Some(bookmark) = self.marked_bookmark(cx) {
                    let at = self.line_menu_place();
                    self.delete_bookmark(bookmark.id, at, window, cx);
                }
            }
            Some(Screen::Permissions) => {
                if let Some(line) = self.marked_line(cx) {
                    self.forget_permission_line(line, cx);
                }
            }
            _ => {}
        }
    }

    pub(super) fn show_line_menu(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.screen() {
            Some(Screen::History) => {
                if let Some(visit) = self.marked_visit(cx) {
                    self.show_visit_menu(&visit, at, window, cx);
                }
            }
            Some(Screen::Bookmarks) => {
                if let Some(bookmark) = self.marked_bookmark(cx) {
                    self.show_line_menu_for_bookmark(bookmark.id, at, window, cx);
                }
            }
            _ => {}
        }
    }

    fn switch_folder(&mut self, id: BookmarkId) {
        if !self.library.open.remove(&id) {
            self.library.open.insert(id);
        }
    }

    pub(super) fn edit_bookmark(
        &mut self,
        id: BookmarkId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bookmark) = self.library.get(id).cloned() else {
            return;
        };
        if self.screen() != Some(Screen::Bookmarks) {
            self.open_screen(Screen::Bookmarks, window, cx);
        }
        let editor = Editor {
            id: Some(id),
            is_folder: bookmark.url.is_none(),
            folder: bookmark.folder,
        };
        let url = bookmark.url.unwrap_or_default();
        self.open_editor(editor, &bookmark.title, &url, window, cx);
    }

    fn open_editor(
        &mut self,
        editor: Editor,
        title: &str,
        url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.library.editor = Some(editor);
        self.library
            .title
            .update(cx, |input, cx| input.set_text(title, window, cx));
        self.library
            .url
            .update(cx, |input, cx| input.set_text(url, window, cx));
        window.focus(&self.library.title.focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn choose_folder(&mut self, folder: Option<BookmarkId>) {
        if let Some(editor) = &mut self.library.editor {
            editor.folder = folder;
        }
    }

    fn save_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.library.editor else {
            return;
        };
        let title = self.library.title.read(cx).text().trim().to_owned();
        let typed = self.library.url.read(cx).text().trim().to_owned();
        let url = if editor.is_folder {
            None
        } else {
            // The same rules as in the address bar, but never a search.
            match crate::address::typed_address(&typed) {
                Some(url) => Some(url),
                None => {
                    self.library.note = Some("That is not a web address.".into());
                    cx.notify();
                    return;
                }
            }
        };
        let title = match (title.is_empty(), &url) {
            (false, _) => title,
            (true, Some(url)) => url.clone(),
            (true, None) => "New folder".into(),
        };
        let bookmark = Bookmark {
            id: editor.id.unwrap_or(BookmarkId(-1)),
            folder: editor.folder,
            title,
            url,
            added: storage::now(),
        };
        if let Some(folder) = editor.folder {
            self.library.open.insert(folder);
        }
        if editor.id.is_some() {
            self.store.change_bookmark(bookmark);
        } else {
            self.store.add_bookmarks(vec![bookmark]);
        }
        self.library.editor = None;
        self.library.note = None;
        self.load_bookmarks(window, cx);
        self.focus_tab(window, cx);
    }

    /// Enter. Returns whether something on dash's own page took it.
    pub(super) fn submit_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let editing = [&self.library.title, &self.library.url]
            .iter()
            .any(|input| input.focus_handle(cx).is_focused(window));
        if editing {
            self.save_editor(window, cx);
        }
        editing || self.library.search.focus_handle(cx).is_focused(window)
    }

    /// Escape. Returns whether something on dash's own page took it.
    pub(super) fn cancel_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.screen().is_none() {
            return false;
        }
        if self.library.editor.take().is_some() {
            self.library.note = None;
            self.focus_tab(window, cx);
        } else if !self.library.search.read(cx).text().is_empty() {
            self.library
                .search
                .update(cx, |input, cx| input.set_text("", window, cx));
            self.refresh_screen(cx);
        } else {
            return false;
        }
        true
    }

    // Files

    pub(super) fn import_bookmarks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |this, window, cx| this.import_from(path, window, cx));
        })
        .detach();
    }

    pub(super) fn import_from(
        &mut self,
        path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.library.importing {
            return;
        }
        self.library.importing = true;
        self.library.note = Some("Reading the file…".into());
        cx.notify();
        let store = self.store.clone();
        let read = cx.background_spawn(async move { read_file(&path) });
        cx.spawn_in(window, async move |this, cx| {
            let (note, folder) = match read.await {
                Err(why) => (why, None),
                Ok(mut imported) => {
                    // The first is the folder for all others, which has its own name here.
                    imported.bookmarks.remove(0);
                    let brought = store.bring_bookmarks(IMPORTED.into(), imported.bookmarks);
                    match brought.await {
                        Ok(brought) => (imported_text(brought, imported.skipped), brought.folder),
                        Err(_) => (
                            "dash could not store the bookmarks. Nothing was imported.".into(),
                            None,
                        ),
                    }
                }
            };
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.library.importing = false;
                cx.emit(super::BrowserEvent::BroughtOver(format!("file {note}")));
                this.library.note = Some(note.into());
                cx.notify();
                // Show where they are.
                if let Some(folder) = folder {
                    this.library.open.insert(folder);
                    this.load_bookmarks(window, cx);
                }
            });
        })
        .detach();
    }

    fn export_bookmarks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = std::env::var_os("USERPROFILE").unwrap_or_default();
        let folder = std::path::Path::new(&folder).join("Documents");
        let chosen = cx.prompt_for_new_path(&folder, Some("bookmarks.html"));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(path))) = chosen.await {
                until_free(cx.window_handle(), cx).await;
                let _ = this.update(cx, |this, cx| this.export_to(path, cx));
            }
        })
        .detach();
    }

    pub(super) fn export_to(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        let bookmarks = self.library.bookmarks.clone();
        let count = bookmarks.iter().filter(|it| it.url.is_some()).count();
        let written = cx.background_spawn(async move {
            std::fs::write(path, bookmark_file::write(&bookmarks)).is_ok()
        });
        let main = self.handle;
        cx.spawn(async move |this, cx| {
            let written = written.await;
            until_free(main, cx).await;
            let _ = this.update(cx, |this, cx| {
                this.library.note = Some(if written {
                    format!("Exported {count} bookmarks.").into()
                } else {
                    "The file could not be written.".into()
                });
                cx.notify();
            });
        })
        .detach();
    }

    // Drawing

    pub(super) fn screen_page(
        &self,
        screen: Screen,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match screen {
            Screen::Settings => return self.settings_page(theme, window, cx),
            Screen::Tasks => return self.tasks_page(theme, window, cx),
            Screen::Path => return self.path_page(theme, window, cx),
            _ => {}
        }
        let has_text = !self.library.search.read(cx).text().trim().is_empty();
        let (count, empty) = match screen {
            Screen::History => (
                self.library.history.len(),
                if has_text {
                    "No page in the history matches."
                } else {
                    "Pages you visit appear here. dash keeps this list only on this PC."
                },
            ),
            Screen::Bookmarks => (
                self.library
                    .lines(self.library.search.read(cx).text())
                    .len(),
                if has_text {
                    "No bookmark matches."
                } else {
                    "Press Ctrl+D on a page to bookmark it."
                },
            ),
            Screen::Permissions => (
                self.permissions
                    .list(self.library.search.read(cx).text())
                    .len(),
                if has_text {
                    "No site matches."
                } else {
                    "Sites ask before they use your camera, microphone, location, \
                     notifications or clipboard. Your answers appear here."
                },
            ),
            Screen::Links => (
                self.link_count(self.library.search.read(cx).text()),
                self.links.as_ref().map_or(
                    "Open a page, then choose \"Download links\" under Page tools in the menu.",
                    |links| links.nothing(has_text),
                ),
            ),
            // Drawn above.
            Screen::Settings | Screen::Tasks | Screen::Path => (0, ""),
        };
        let list = match screen {
            Screen::History => uniform_list("history", count, cx.processor(Self::history_lines)),
            Screen::Bookmarks => {
                uniform_list("bookmarks", count, cx.processor(Self::bookmark_lines))
            }
            Screen::Links => uniform_list("links", count, cx.processor(Self::link_lines)),
            Screen::Permissions | Screen::Settings | Screen::Tasks | Screen::Path => {
                uniform_list("permissions", count, cx.processor(Self::permission_lines))
            }
        };
        let buttons = match screen {
            Screen::History => vec![
                text_button("delete-history", "Delete…", theme)
                    .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                        this.show_delete_menu(event.position(), window, cx);
                    }))
                    .into_any_element(),
            ],
            Screen::Settings | Screen::Tasks | Screen::Path | Screen::Links => Vec::new(),
            Screen::Permissions => vec![
                text_button("reset-permissions", "Reset all…", theme)
                    .on_click(Self::on_click(cx, |this, window, cx| {
                        this.ask_reset_permissions(window, cx);
                    }))
                    .into_any_element(),
            ],
            Screen::Bookmarks => {
                let new = |is_folder| Editor {
                    id: None,
                    is_folder,
                    folder: None,
                };
                vec![
                    text_button("new-bookmark", "Add", theme)
                        .on_click(Self::on_click(cx, move |this, window, cx| {
                            this.open_editor(new(false), "", "", window, cx);
                        }))
                        .into_any_element(),
                    text_button("new-folder", "New folder", theme)
                        .on_click(Self::on_click(cx, move |this, window, cx| {
                            this.open_editor(new(true), "", "", window, cx);
                        }))
                        .into_any_element(),
                    text_button("import", "Import", theme)
                        .on_click(Self::on_click(cx, |this, window, cx| {
                            this.import_bookmarks(window, cx);
                        }))
                        .into_any_element(),
                    text_button("export", "Export", theme)
                        .on_click(Self::on_click(cx, |this, window, cx| {
                            this.export_bookmarks(window, cx);
                        }))
                        .into_any_element(),
                ]
            }
        };
        let note = self.library.note.clone();
        let (scroll, smooth) = self.library.list_place(screen);
        smooth.step(window);
        div()
            .id("screen")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .px(theme::SPACE_6)
            .pt(theme::SPACE_6)
            .child(
                div()
                    .w_full()
                    .max_w(WIDEST)
                    .h_full()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(theme::SPACE_4)
                    .child(title(screen.title(), theme))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .flex_wrap()
                            .items_center()
                            .gap(theme::SPACE_2)
                            .child(field(&self.library.search, theme, window, cx).min_w(px(180.)))
                            .children(buttons),
                    )
                    .children(note.map(|note| {
                        div()
                            .id("library-note")
                            .role(Role::Status)
                            .aria_label(note.clone())
                            .flex_none()
                            .text_color(theme.muted)
                            .child(note)
                    }))
                    .children(self.editor(screen, theme, window, cx))
                    .children((screen == Screen::Links).then(|| self.links_bar(theme, cx)))
                    .child(if count == 0 {
                        div()
                            .pt(theme::SPACE_3)
                            .text_color(theme.muted)
                            .child(empty)
                            .into_any_element()
                    } else {
                        div()
                            .id("lines")
                            .key_context("List")
                            .role(Role::List)
                            .aria_label(screen.title())
                            .track_focus(&self.library.list)
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .child(
                                list.track_scroll(&scroll)
                                    .flex_1()
                                    .min_h_0()
                                    .pb(theme::SPACE_3),
                            )
                            .into_any_element()
                    }),
            )
            .children((count > 0).then(|| smooth.bar(theme)))
            .into_any_element()
    }

    fn editor(
        &self,
        screen: Screen,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let editor = self.library.editor.as_ref()?;
        if screen != Screen::Bookmarks {
            return None;
        }
        let folder = self.library.folder_name(editor.folder);
        let label = format!("Folder: {folder}");
        let form = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(theme::SPACE_2)
            .p(theme::SPACE_3)
            .rounded(theme.shape.large)
            .bg(theme.hover)
            .child(field(&self.library.title, theme, window, cx).min_w(px(160.)))
            .when(!editor.is_folder, |form| {
                form.child(field(&self.library.url, theme, window, cx).min_w(px(220.)))
            })
            .child(
                text_button("editor-folder", label, theme).on_click(cx.listener(
                    |this, event: &ClickEvent, window, cx| {
                        let Some(editor) = &this.library.editor else {
                            return;
                        };
                        let without = editor.id.map(|id| this.library.below(id));
                        let without = without.unwrap_or_default();
                        let rows = this.folder_rows(editor.folder, &without, Choice::ChooseFolder);
                        this.show_popup(Anchor::Pointer(event.position()), rows, None, window, cx);
                    },
                )),
            )
            .child(
                main_button("editor-save", "Save", theme)
                    .on_click(Self::on_click(cx, |this, window, cx| {
                        this.save_editor(window, cx)
                    })),
            )
            .child(
                quiet_button("editor-cancel", "Cancel", theme).on_click(Self::on_click(
                    cx,
                    |this, window, cx| {
                        this.cancel_screen(window, cx);
                    },
                )),
            );
        Some(form.into_any_element())
    }

    /// The icon of the site, or its letter.
    fn line_picture(&self, url: &str, theme: &'static Theme) -> AnyElement {
        match self.line_icons.get(site_of(url)) {
            Some(Some(icon)) => site_picture(icon, theme),
            _ => letter_tile(url, theme::ICON).into_any_element(),
        }
    }

    /// Asks for the icons of the lines on screen, once each.
    fn want_line_icons(&mut self, sites: Vec<String>, cx: &mut Context<Self>) {
        if self.private {
            return;
        }
        let new = |site: &String| !site.is_empty() && !self.line_icons.contains_key(site);
        let mut wanted: Vec<_> = sites.into_iter().filter(new).collect();
        if wanted.is_empty() {
            return;
        }
        wanted.sort();
        wanted.dedup();
        if self.line_icons.len() > MOST_ICONS {
            // Those on screen are asked for again.
            self.line_icons.clear();
        }
        self.line_icons
            .extend(wanted.iter().map(|site| (site.clone(), None)));
        self.load_icons(wanted, cx, |this, icons| this.line_icons.extend(icons));
    }

    fn history_lines(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = Theme::of(window);
        let visits = self.library.history.get(range.clone()).unwrap_or_default();
        let sites = visits.iter().filter_map(|line| match line {
            Line::Visit(visit) => Some(site_of(&visit.url).to_owned()),
            _ => None,
        });
        self.want_line_icons(sites.collect(), cx);
        let lines = range.filter_map(|index| Some((index, self.library.history.get(index)?)));
        let lines = lines.map(|(index, line)| match line {
            Line::Day(day) => div()
                .h(LINE)
                .flex()
                .items_end()
                .pb(theme::SPACE_1)
                .px(theme::SPACE_2)
                .font_weight(FontWeight::SEMIBOLD)
                .child(day.clone())
                .into_any_element(),
            Line::More => div()
                .h(LINE)
                .flex()
                .items_center()
                .px(theme::SPACE_2)
                .text_color(theme.muted)
                .child("Search to find older pages.")
                .into_any_element(),
            Line::Visit(visit) => {
                let (menu, gone) = (visit.clone(), visit.clone());
                let time = div()
                    .w(px(44.))
                    .flex_none()
                    .text_color(theme.muted)
                    .child(visit.time.clone());
                mark(
                    link_line(
                        self.line_picture(&visit.url, theme),
                        index,
                        &visit.title,
                        &visit.url,
                        theme,
                    ),
                    self.is_marked(index, window, cx),
                    theme,
                )
                .child(
                    small_button("delete-visit", icons::CLOSE, "Delete from history", theme)
                        .tab_stop(false)
                        .invisible()
                        .group_hover("line", |button| button.visible())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            let url = Some(gone.url.clone());
                            this.delete_history(Span::Page(gone.id), url, window, cx);
                        })),
                )
                .child(time)
                .on_click(open_link(visit.url.clone(), cx))
                .on_aux_click(open_link_aside(visit.url.clone(), cx))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        this.show_visit_menu(&menu, event.position, window, cx);
                    }),
                )
                .into_any_element()
            }
        });
        lines.collect()
    }

    fn bookmark_lines(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = Theme::of(window);
        let search = self.library.search.read(cx).text().to_owned();
        let lines = self.library.lines(&search);
        let shown = lines.get(range.clone()).unwrap_or_default().iter();
        let sites = shown.filter_map(|(_, it)| Some(site_of(it.url.as_ref()?).to_owned()));
        let sites = sites.collect();
        self.want_line_icons(sites, cx);
        let lines = self.library.lines(&search);
        let lines = lines.get(range.clone()).unwrap_or_default();
        let lines = lines.iter().zip(range).map(|(&(depth, bookmark), index)| {
            let id = bookmark.id;
            let edit = small_button("edit-bookmark", icons::EDIT, "Edit", theme)
                .tab_stop(false)
                .invisible()
                .group_hover("line", |button| button.visible())
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.edit_bookmark(id, window, cx);
                }));
            let delete = small_button("delete-bookmark", icons::CLOSE, "Delete", theme)
                .tab_stop(false)
                .invisible()
                .group_hover("line", |button| button.visible())
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.delete_bookmark(id, event.position(), window, cx);
                }));
            let line = match &bookmark.url {
                Some(url) => link_line(
                    self.line_picture(url, theme),
                    index,
                    &bookmark.title,
                    url,
                    theme,
                )
                .on_click(open_link(url.clone(), cx))
                .on_aux_click(open_link_aside(url.clone(), cx)),
                None => {
                    let open = self.library.open.contains(&id);
                    let label = SharedString::from(bookmark.title.clone());
                    line(index, theme)
                        .role(Role::Button)
                        .aria_label(label.clone())
                        .aria_expanded(open)
                        .child(crate::controls::icon(
                            if open { icons::DOWN } else { icons::RIGHT },
                            theme.muted,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(label),
                        )
                        .on_click(Self::on_click(cx, move |this, _, _| {
                            this.switch_folder(id);
                        }))
                }
            };
            let menu = cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                this.show_line_menu_for_bookmark(id, event.position, window, cx);
            });
            mark(line, self.is_marked(index, window, cx), theme)
                .on_mouse_down(MouseButton::Right, menu)
                .pl(theme::SPACE_2 + px(22.) * depth as f32)
                .child(edit)
                .child(delete)
                .into_any_element()
        });
        lines.collect()
    }

    pub(super) fn run_library_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            Command::History => self.open_screen(Screen::History, window, cx),
            Command::Bookmarks => self.open_screen(Screen::Bookmarks, window, cx),
            _ => self.bookmark_page(window, cx),
        }
    }
}

/// The bookmarks of a file, or in plain words why there are none.
fn read_file(path: &std::path::Path) -> Result<bookmark_file::Imported, String> {
    use bookmark_file::{LARGEST, MOST, Refused};
    let unreadable = |_| "dash could not open that file. Nothing was imported.".to_owned();
    let size = std::fs::metadata(path).map_err(unreadable)?.len();
    if size > LARGEST {
        return Err(format!(
            "That file is larger than {} MB, too large for a list of bookmarks. Nothing was \
             imported.",
            LARGEST >> 20
        ));
    }
    let html = std::fs::read(path).map_err(unreadable)?;
    let html = String::from_utf8_lossy(&html);
    let read = bookmark_file::read(&html, IMPORTED, storage::now());
    read.map_err(|why| match why {
        Refused::Other => "That file has no bookmarks to import.".into(),
        Refused::TooMany => format!(
            "That file has more than {} bookmarks, too many for dash. Nothing was imported. \
             Export fewer folders and try again.",
            number(MOST)
        ),
    })
}

fn imported_text(brought: storage::Brought, not_web: usize) -> String {
    let storage::Brought { added, already, .. } = brought;
    let mut text = match (added, already) {
        (0, 0) => "That file has no bookmarks to import.".to_owned(),
        (0, 1) => "Nothing new: you already have the bookmark in that file.".to_owned(),
        (0, _) => format!(
            "Nothing new: you already have all {} bookmarks in that file.",
            number(already)
        ),
        _ => format!("Imported {}.", count(added, "bookmark", "bookmarks")),
    };
    if added > 0 && already > 0 {
        text += &format!(" Skipped {} that you already have.", number(already));
    }
    match not_web {
        0 => {}
        1 => text += " Left out 1 that is not a web address.",
        _ => text += &format!(" Left out {} that are not web addresses.", number(not_web)),
    }
    text
}

fn site_of(url: &str) -> &str {
    crate::address::authority(url).trim_start_matches("www.")
}

/// Shows where the arrow keys are.
pub(super) fn mark(
    line: gpui::Stateful<gpui::Div>,
    marked: bool,
    theme: &'static Theme,
) -> gpui::Stateful<gpui::Div> {
    line.when(marked, |line| {
        line.bg(theme.selected)
            .border_1()
            .border_color(theme.accent)
            .aria_active_descendant()
    })
}

fn line(index: usize, theme: &'static Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(index)
        .group("line")
        .w_full()
        .h(LINE)
        .px(theme::SPACE_2)
        .flex()
        .items_center()
        .gap(theme::SPACE_2)
        .relative()
        .rounded(theme.shape.radius)
        .child(surface(theme.hover, theme.selected, theme.shape.radius))
}

fn link_line(
    picture: AnyElement,
    index: usize,
    title: &str,
    url: &str,
    theme: &'static Theme,
) -> gpui::Stateful<gpui::Div> {
    let place = crate::address::short(url);
    let title = if title.is_empty() { place } else { title };
    let label = SharedString::from(title.replace('\n', " "));
    line(index, theme)
        .role(Role::Link)
        .aria_label(label.clone())
        .child(picture)
        .child(div().max_w(gpui::relative(0.55)).truncate().child(label))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(theme::TEXT_SMALL)
                .text_color(theme.muted)
                .child(place.to_owned()),
        )
}

type OnClick = Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>;

/// Ctrl+click opens a new tab, as in a page.
fn open_link(url: String, cx: &Context<BrowserWindow>) -> OnClick {
    Box::new(
        cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
            if event.modifiers().control {
                this.open_tab(url.clone(), true, window, cx);
            } else {
                this.open(url.clone(), window, cx);
            }
        }),
    )
}

/// The middle button.
fn open_link_aside(url: String, cx: &Context<BrowserWindow>) -> OnClick {
    Box::new(
        cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
            if event.is_middle_click() {
                this.open_tab(url.clone(), true, window, cx);
            }
        }),
    )
}

/// Puts a heading before each day.
fn lines(visits: Vec<Visit>) -> Vec<Line> {
    let full = visits.len() >= storage::LISTED;
    let mut lines = Vec::new();
    let mut last = String::new();
    for visit in visits {
        if visit.day != last {
            last.clone_from(&visit.day);
            lines.push(Line::Day(visit.day.clone().into()));
        }
        lines.push(Line::Visit(visit));
    }
    if full {
        lines.push(Line::More);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bookmark(id: i64, folder: Option<i64>, title: &str, url: Option<&str>) -> Bookmark {
        Bookmark {
            id: BookmarkId(id),
            folder: folder.map(BookmarkId),
            title: title.into(),
            url: url.map(str::to_owned),
            added: 0,
        }
    }

    #[test]
    fn bookmarks_are_found_by_name_and_address() {
        let one = bookmark(
            1,
            None,
            "Größe der Welt",
            Some("https://maps.example/World"),
        );
        for search in [
            "größe",
            "GRÖSSE maps".replace("SS", "ß").as_str(),
            "world welt",
        ] {
            assert!(matches(&one, search), "{search}");
        }
        assert!(!matches(&one, "welt mond"));
    }

    #[test]
    fn an_import_says_what_came_and_what_did_not() {
        let text = |added, already, not_web| {
            let folder = None;
            let brought = storage::Brought {
                added,
                already,
                folder,
            };
            imported_text(brought, not_web)
        };
        assert_eq!(text(1, 0, 0), "Imported 1 bookmark.");
        assert_eq!(
            text(1200, 3, 1),
            "Imported 1,200 bookmarks. Skipped 3 that you already have. \
             Left out 1 that is not a web address."
        );
        assert_eq!(
            text(0, 12, 0),
            "Nothing new: you already have all 12 bookmarks in that file."
        );
        assert_eq!(
            text(0, 0, 2),
            "That file has no bookmarks to import. Left out 2 that are not web addresses."
        );
    }

    #[test]
    fn each_day_gets_one_heading() {
        let visit = |id, day: &str| Visit {
            id,
            url: "https://a.example/".into(),
            title: String::new(),
            visits: 1,
            last: 0,
            day: day.into(),
            time: "10:00".into(),
        };
        let lines = lines(vec![
            visit(3, "Today"),
            visit(2, "Today"),
            visit(1, "Yesterday"),
        ]);
        let shape: String = lines
            .iter()
            .map(|line| match line {
                Line::Day(_) => 'D',
                Line::Visit(_) => 'v',
                Line::More => 'm',
            })
            .collect();
        assert_eq!(shape, "DvvDv");
    }
}
