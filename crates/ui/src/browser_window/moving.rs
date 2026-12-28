//! Moving in: brings bookmarks, history, the search and open tabs from another browser.
//! The `movein` crate finds and reads them. Here they are shown first, then stored, and can
//! be taken out again with one click.

use std::path::PathBuf;

use gpui::{AnyElement, Context, FontWeight, Role, Window, div, prelude::*, px};
use movein::{Bookmark, Found, Places, Source, Trouble, Visited};
use storage::{BookmarkId, Brought, Move, OldPage};
use tabs::{Page, SavedTab};

use super::{BrowserEvent, BrowserWindow};
use crate::{
    address::SearchEngine,
    companion::News,
    controls::{icon, main_button, quiet_button, switch, text_button},
    icons,
    motion::{self, surface},
    theme::{self, Theme},
    until_free,
};

/// History is stored in parts of this many pages, so that other work gets its turn.
const PART: usize = 500;

/// Bookmarks, history, search and tabs, in this order everywhere.
const KINDS: [&str; 4] = ["Bookmarks", "History", "Search", "Open tabs"];

/// One read profile, before anything is stored.
pub(super) struct Offer {
    /// To look again, after the user has closed that browser.
    source: Option<Source>,
    name: String,
    found: Found,
    wants: [bool; 4],
}

pub(super) struct Outcome {
    name: String,
    /// What came of each that was wanted, and whether it is there.
    results: Vec<(&'static str, String, Came)>,
}

/// What became of one kind.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Came {
    Yes,
    /// There was nothing, or the user did not want it.
    NotAsked,
    No,
}

#[derive(Default)]
pub(super) enum Stage {
    /// Which browser.
    #[default]
    Choose,
    Reading(String),
    Offered(Box<Offer>),
    /// Which kind it is at, and how much of all is done.
    Working(String, &'static str, f32),
    Done(Outcome),
}

pub(super) struct Moving {
    /// `None` finds nothing: in private windows, and in tests that name no folder.
    places: Option<Places>,
    /// For the copies.
    scratch: PathBuf,
    /// `None` until dash has looked.
    sources: Option<Vec<Source>>,
    looking: bool,
    stage: Stage,
    /// What can be undone.
    last: Option<Move>,
    undoing: bool,
    /// Counts what was begun, so that an answer to something older does nothing.
    turn: u64,
    help: bool,
}

impl Moving {
    pub fn new(places: Option<Places>, scratch: PathBuf) -> Self {
        Self {
            places,
            scratch,
            sources: None,
            looking: false,
            stage: Stage::default(),
            last: None,
            undoing: false,
            turn: 0,
            help: false,
        }
    }
}

/// 12,345
pub(super) fn number(count: usize) -> String {
    let digits = count.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

pub(super) fn count(count: usize, one: &str, more: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        _ => format!("{} {more}", number(count)),
    }
}

/// The month of a time, for people. After Howard Hinnant's "days_from_civil".
fn month(seconds: i64) -> String {
    const NAMES: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let days = seconds.div_euclid(86_400) + 719_468;
    let era = days.div_euclid(146_097);
    let day = days.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let of_year = day - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let (month, next) = if month < 10 {
        (month + 2, 0)
    } else {
        (month - 10, 1)
    };
    format!("{} {}", NAMES[month as usize], year + era * 400 + next)
}

fn trouble(trouble: Trouble, name: &str) -> String {
    match trouble {
        Trouble::InUse => format!("Locked, because {name} is still open"),
        Trouble::Unknown => "Kept in a way that dash cannot read.".into(),
    }
}

/// Folders do not count.
impl Moving {
    /// The head of its step in the welcome.
    pub fn head(&self) -> (&'static str, &'static str) {
        match self.stage {
            _ if self.nothing_found() => (
                "Bring your bookmarks",
                "From a file, now or later in Settings.",
            ),
            Stage::Offered(_) => (
                "What should come along?",
                "What is switched on comes to dash.",
            ),
            Stage::Done(_) => (
                "What came along",
                "You can bring more at any time in Settings.",
            ),
            _ => (
                "Choose your browser",
                "dash brings your bookmarks, history and open tabs from it.",
            ),
        }
    }

    /// It has looked, and there is no other browser.
    pub fn nothing_found(&self) -> bool {
        self.sources.as_ref().is_some_and(Vec::is_empty)
    }
}

fn bookmarks_came(brought: Brought, folder: &str) -> String {
    let already = count(brought.already, "was here already", "were here already");
    match brought {
        Brought { added: 0, .. } => "All of them were here already".into(),
        Brought { already: 0, .. } => format!("{} in \"{folder}\"", number(brought.added)),
        _ => format!("{} in \"{folder}\", {already}", number(brought.added)),
    }
}

fn links(bookmarks: &[Bookmark]) -> usize {
    bookmarks.iter().filter(|it| it.url.is_some()).count()
}

impl Offer {
    fn new(name: String, found: Found) -> Self {
        let mut offer = Self {
            source: None,
            name,
            found,
            wants: [false; 4],
        };
        offer.wants = std::array::from_fn(|index| offer.about(index).1);
        offer
    }

    /// Why a kind cannot be read.
    fn trouble(&self, index: usize) -> Option<Trouble> {
        let found = &self.found;
        match index {
            0 => found.bookmarks.as_ref().err(),
            1 => found.history.as_ref().err(),
            2 => found.engine.as_ref().err(),
            _ => found.tabs.as_ref().err(),
        }
        .copied()
    }

    /// The kinds that the other browser does not let go of, for a sentence.
    fn locked(&self) -> Option<String> {
        let kinds = KINDS.iter().enumerate();
        let kinds = kinds.filter(|(index, _)| self.trouble(*index) == Some(Trouble::InUse));
        let kinds: Vec<_> = kinds.map(|(_, kind)| kind.to_lowercase()).collect();
        let (last, more) = kinds.split_last()?;
        Some(match more {
            [] => last.clone(),
            _ => format!("{} and {last}", more.join(", ")),
        })
    }

    /// What to say at the end about the kinds that do not come.
    fn left_out(&self, index: usize) -> Option<(&'static str, String, Came)> {
        let (about, can) = self.about(index);
        let kind = KINDS[index];
        match self.trouble(index) {
            _ if self.wants[index] => None,
            Some(Trouble::InUse) => {
                let words = format!("Did not come: {} was still open", self.name);
                Some((kind, words, Came::No))
            }
            Some(Trouble::Unknown) => Some((kind, format!("Did not come. {about}"), Came::No)),
            None if can => Some((kind, "Left out, as you chose".into(), Came::NotAsked)),
            None => Some((kind, about, Came::NotAsked)),
        }
    }

    /// The address of the search, if dash can use it.
    fn engine(&self) -> Option<SearchEngine> {
        let address = self.found.engine.as_ref().ok()?.as_ref()?;
        SearchEngine::brought(address)
    }

    /// What there is of a kind, and whether that can be brought.
    fn about(&self, index: usize) -> (String, bool) {
        let found = &self.found;
        let nothing = || ("None there".to_owned(), false);
        let problem = |it: &Trouble| (trouble(*it, &self.name), false);
        match index {
            0 => match &found.bookmarks {
                Ok(list) if links(list) == 0 => nothing(),
                Ok(list) => {
                    let folders = list.len() - links(list);
                    let folders = match folders {
                        0 => String::new(),
                        _ => format!(" in {}", count(folders, "folder", "folders")),
                    };
                    let links = count(links(list), "bookmark", "bookmarks");
                    (format!("{links}{folders}"), true)
                }
                Err(it) => problem(it),
            },
            1 => match &found.history {
                Ok(pages) if pages.is_empty() => nothing(),
                Ok(pages) => {
                    let first = pages.iter().flat_map(|page| &page.times).min();
                    let since = first.map(|&time| month(time)).unwrap_or_default();
                    let mut text = format!("{} since {since}", count(pages.len(), "page", "pages"));
                    if found.older > 0 {
                        text += ", without the oldest ones";
                    }
                    (text, true)
                }
                Err(it) => problem(it),
            },
            2 => match (&found.engine, self.engine()) {
                (Err(it), _) => problem(it),
                (_, Some(engine)) => (format!("Search with {}", engine.name()), true),
                _ => ("dash cannot tell which one it uses".into(), false),
            },
            _ => match &found.tabs {
                Ok(tabs) if tabs.is_empty() => nothing(),
                Ok(tabs) => {
                    let tabs = count(tabs.len(), "tab", "tabs");
                    (format!("{tabs}, asleep until you open them"), true)
                }
                Err(it) => problem(it),
            },
        }
    }
}

fn full_name(source: &Source) -> String {
    format!("{}, {}", source.browser.name(), source.profile)
}

impl BrowserWindow {
    /// Looks for other browsers once. Nothing of them is read before the user picks one,
    /// except how they call their profiles.
    pub(super) fn look_for_browsers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.moving.looking || self.moving.sources.is_some() {
            return;
        }
        let Some(places) = self.moving.places.clone() else {
            self.moving.sources = Some(Vec::new());
            cx.emit(BrowserEvent::BroughtOver("found ".into()));
            return;
        };
        self.moving.looking = true;
        let scratch = self.moving.scratch.clone();
        let found = cx.background_spawn(async move {
            movein::clean(&scratch);
            movein::detect(&places)
        });
        let last = self.store.last_move();
        cx.spawn_in(window, async move |this, cx| {
            let found = found.await;
            let last = last.await.ok().flatten();
            until_free(cx.window_handle(), cx).await;
            let _ = this.update(cx, |this, cx| {
                this.moving.looking = false;
                this.moving.last = last;
                let names: Vec<_> = found.iter().map(full_name).collect();
                cx.emit(BrowserEvent::BroughtOver(format!(
                    "found {}",
                    names.join(" | ")
                )));
                this.moving.sources = Some(found);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn read_browser(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sources = self.moving.sources.as_deref().unwrap_or_default();
        let Some(source) = sources.get(index).cloned() else {
            return;
        };
        self.read_source(source, window, cx);
    }

    /// The user has closed the other browser, or says so.
    fn read_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Stage::Offered(offer) = &self.moving.stage
            && let Some(source) = offer.source.clone()
        {
            self.read_source(source, window, cx);
        }
    }

    fn read_source(&mut self, source: Source, window: &mut Window, cx: &mut Context<Self>) {
        let name = source.browser.name().to_owned();
        self.moving.stage = Stage::Reading(name.clone());
        self.moving.turn += 1;
        let turn = self.moving.turn;
        let scratch = self.moving.scratch.clone();
        let again = source.clone();
        let read = cx.background_spawn(async move { movein::read(&source, &scratch) });
        cx.spawn_in(window, async move |this, cx| {
            let found = read.await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update(cx, |this, cx| {
                if this.moving.turn != turn {
                    return;
                }
                let found = found.unwrap_or_else(|error| {
                    tracing::error!(%error, "another browser could not be read");
                    Found {
                        bookmarks: Err(Trouble::Unknown),
                        history: Err(Trouble::Unknown),
                        older: 0,
                        engine: Err(Trouble::Unknown),
                        tabs: Err(Trouble::Unknown),
                    }
                });
                let mut offer = Offer::new(name, found);
                offer.source = Some(again);
                let about: Vec<_> = (0..KINDS.len()).map(|it| offer.about(it).0).collect();
                cx.emit(BrowserEvent::BroughtOver(format!(
                    "offered {}",
                    about.join(" | ")
                )));
                this.moving.stage = Stage::Offered(Box::new(offer));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Stores what the user wants of the offer.
    pub(super) fn bring_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.moving.stage, Stage::Offered(_)) {
            return;
        }
        let Stage::Offered(offer) = std::mem::take(&mut self.moving.stage) else {
            return;
        };
        let engine = offer.engine();
        let left_out: Vec<_> = (0..KINDS.len())
            .filter_map(|it| offer.left_out(it))
            .collect();
        let Offer {
            name, found, wants, ..
        } = *offer;
        self.moving.stage = Stage::Working(name.clone(), KINDS[0], 0.);
        self.tell_news(News::DownloadStarted, window, cx);
        let store = self.store.clone();
        cx.spawn_in(window, async move |this, cx| {
            let mut results = Vec::new();
            let begun = store.begin_move(name.clone()).await;
            let mut done = Move {
                name: name.clone(),
                ..Move::default()
            };
            if let Ok(id) = begun {
                done.id = id;
                if let (true, Ok(list)) = (wants[0], found.bookmarks) {
                    let folder = format!("From {name}");
                    let stored = store
                        .move_bookmarks(id, folder.clone(), to_store(list))
                        .await;
                    results.push(match stored {
                        Ok(brought) => (KINDS[0], bookmarks_came(brought, &folder), Came::Yes),
                        Err(_) => (KINDS[0], "They could not be stored.".into(), Came::No),
                    });
                }
                if let (true, Ok(pages)) = (wants[1], found.history) {
                    let all = pages.len();
                    let mut there = 0;
                    let mut new = 0;
                    let mut whole = true;
                    let mut pages = pages.into_iter();
                    while there < all {
                        let part: Vec<_> = pages.by_ref().take(PART).map(old_page).collect();
                        there += part.len();
                        match store.move_history(id, part).await {
                            Ok(more) => new += more,
                            Err(_) => whole = false,
                        }
                        until_free(cx.window_handle(), cx).await;
                        let part = there as f32 / all as f32;
                        let _ = this.update(cx, |this, cx| {
                            this.moving.stage = Stage::Working(name.clone(), KINDS[1], part);
                            cx.notify();
                        });
                    }
                    results.push(match (whole, new) {
                        (true, 0) => (KINDS[1], "All of it was here already".into(), Came::Yes),
                        (true, _) => (KINDS[1], count(new, "page", "pages"), Came::Yes),
                        _ => (KINDS[1], "Not all of it could be stored.".into(), Came::No),
                    });
                }
            }
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if begun.is_err() {
                    results.push(("Nothing", "dash could not store anything.".into(), Came::No));
                } else {
                    if let (true, Some(engine)) = (wants[2], engine) {
                        let before = this.choices.engine.address().to_owned();
                        let brought = format!("{}, as in {name}", engine.name());
                        done.engine = Some((before, engine.address().to_owned()));
                        this.use_engine(engine, cx);
                        results.push((KINDS[2], brought, Came::Yes));
                    }
                    if let (true, Ok(tabs)) = (wants[3], found.tabs) {
                        let mut saved = Vec::new();
                        for tab in tabs {
                            done.tabs.push(tab.url.clone());
                            saved.push(SavedTab {
                                url: tab.url,
                                title: tab.title,
                                pinned: tab.pinned,
                                ..SavedTab::default()
                            });
                        }
                        results.push((KINDS[3], count(saved.len(), "tab", "tabs"), Came::Yes));
                        this.tabs.add_unloaded(saved);
                        this.tabs_changed(window, cx);
                    }
                    results.extend(left_out);
                    // In the order of the list that the user has just seen.
                    let place = |kind| KINDS.iter().position(|it| *it == kind);
                    results.sort_by_key(|(kind, ..)| place(*kind));
                    this.store.note_move(done.clone());
                    this.moving.last = Some(done);
                }
                let lines: Vec<_> = results
                    .iter()
                    .map(|(kind, result, _)| format!("{kind}: {result}"))
                    .collect();
                cx.emit(BrowserEvent::BroughtOver(format!(
                    "done {}",
                    lines.join(" | ")
                )));
                let ok = results.iter().all(|(_, _, came)| *came != Came::No);
                this.tell_news(News::DownloadEnded(ok), window, cx);
                this.moving.stage = Stage::Done(Outcome { name, results });
                this.load_bookmarks(window, cx);
                this.load_sites(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Takes out what came last. What the user did with dash since then stays.
    pub(super) fn undo_moving(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.moving.undoing || matches!(self.moving.stage, Stage::Working(..)) {
            return;
        }
        let Some(last) = self.moving.last.take() else {
            return;
        };
        self.moving.undoing = true;
        if let Some((before, brought)) = &last.engine
            && self.choices.engine.address() == brought
            && let Some(engine) = SearchEngine::new(before)
        {
            self.use_engine(engine, cx);
        }
        // A tab that was opened since then is the user's own now.
        let mut brought = last.tabs;
        let unopened: Vec<_> = self
            .tabs
            .list()
            .iter()
            .filter(|tab| tab.page == Page::Unloaded && tab.id != self.tabs.active().id)
            .filter_map(|tab| {
                let at = brought.iter().position(|url| *url == tab.url)?;
                brought.swap_remove(at);
                Some(tab.id)
            })
            .collect();
        for id in unopened {
            let effects = self.tabs.close(id);
            self.apply(effects, window, cx);
        }
        self.tabs_changed(window, cx);
        let store = self.store.clone();
        cx.spawn_in(window, async move |this, cx| {
            let undone = store.undo_move(last.id).await.is_ok();
            let next = store.last_move().await.ok().flatten();
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.moving.undoing = false;
                this.moving.last = next;
                this.moving.stage = Stage::Choose;
                cx.emit(BrowserEvent::BroughtOver(format!("undone {undone}")));
                this.load_bookmarks(window, cx);
                this.load_sites(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Back to the list of browsers, which may have changed.
    pub(super) fn choose_browser_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.moving.stage = Stage::Choose;
        self.moving.sources = None;
        self.moving.turn += 1;
        self.look_for_browsers(window, cx);
        cx.notify();
    }

    /// Whether there is still something to bring, so that not doing it is a choice.
    pub(super) fn moving_waits(&self) -> bool {
        let choose = matches!(self.moving.stage, Stage::Choose);
        matches!(self.moving.stage, Stage::Reading(_) | Stage::Offered(_))
            || choose && !self.moving.nothing_found()
    }

    // How it looks

    /// The same in the first steps and in the settings.
    pub(super) fn moving_view(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match &self.moving.stage {
            Stage::Choose => self.browsers_view(theme, cx),
            Stage::Reading(name) => working(&format!("Looking at {name}…"), None, theme, window),
            Stage::Offered(offer) => self.offer_view(offer, theme, cx),
            Stage::Working(name, kind, part) => {
                let words = format!("Bringing {} from {name}…", kind.to_lowercase());
                working(&words, Some(*part), theme, window)
            }
            Stage::Done(outcome) => self.outcome_view(outcome, theme, cx),
        }
    }

    fn browsers_view(&self, theme: &'static Theme, cx: &mut Context<Self>) -> AnyElement {
        let sources = self.moving.sources.as_deref();
        let several = |source: &Source| {
            let all = sources.unwrap_or_default().iter();
            all.filter(|it| it.browser == source.browser).count() > 1
        };
        let rows = sources.unwrap_or_default().iter().enumerate();
        let rows: Vec<_> = rows
            .map(|(index, source)| {
                let name = source.browser.name();
                let profile = several(source).then(|| source.profile.clone());
                div()
                    .id(("browser", index))
                    .role(Role::Button)
                    .aria_label(format!("Look at {}", full_name(source)))
                    .relative()
                    .w_full()
                    .h(px(48.))
                    .px(theme::SPACE_3)
                    .flex()
                    .items_center()
                    .gap(theme::SPACE_3)
                    .rounded(theme.shape.radius)
                    .border_2()
                    .border_color(gpui::transparent_black())
                    .tab_index(0)
                    .focus_visible(|row| row.border_color(theme.accent))
                    .bg(theme.hover)
                    .child(surface(theme.selected, theme.border, theme.shape.radius))
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .gap(theme::SPACE_2)
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                            .children(profile.map(|profile| {
                                div().truncate().text_color(theme.muted).child(profile)
                            })),
                    )
                    .child(div().relative().child(icon(icons::FORWARD, theme.muted)))
                    .on_click(Self::on_click(cx, move |this, window, cx| {
                        this.read_browser(index, window, cx);
                    }))
            })
            .collect();
        let empty = match sources {
            _ if self.private => Some("A private window keeps nothing. Do this in a normal one."),
            None => Some("Looking for other browsers…"),
            Some([]) => Some("dash found no other browser on this PC."),
            Some(_) => None,
        };
        let undo = self.moving.last.as_ref().map(|last| {
            text_button(
                "undo-move",
                format!("Undo what came from {}", last.name),
                theme,
            )
            .on_click(Self::on_click(cx, |this, window, cx| {
                this.undo_moving(window, cx);
            }))
        });
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::SPACE_2)
            .children(empty.map(|words| div().py(theme::SPACE_3).child(words)))
            .children(rows)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .ml(-theme::SPACE_3)
                    .when(!self.private, |row| {
                        row.child(
                            match self.moving.nothing_found() {
                                // Then it is the one thing to do here.
                                true => text_button("move-file", "Open a bookmark file…", theme)
                                    .ml(theme::SPACE_3),
                                false => quiet_button(
                                    "move-file",
                                    "Open a bookmark file instead…",
                                    theme,
                                ),
                            }
                            .on_click(Self::on_click(
                                cx,
                                |this, window, cx| {
                                    this.import_bookmarks(window, cx);
                                },
                            )),
                        )
                    })
                    .child(
                        quiet_button("move-passwords", "What about passwords?", theme).on_click(
                            Self::on_click(cx, |this, _, cx| {
                                this.moving.help = !this.moving.help;
                                cx.notify();
                            }),
                        ),
                    ),
            )
            .children(self.library.note.clone().map(|note| div().child(note)))
            .when(self.moving.help, |view| {
                view.child(div().text_color(theme.muted).child(
                    "dash never takes passwords or sign-ins out of another browser. Sign in once \
                     on each site. Your other browser keeps its own passwords, so nothing is lost. \
                     If you have many, dash can fill in those that you export to a file: \
                     Settings, Privacy, \"Passwords\".",
                ))
            })
            .children(undo.map(|undo| div().flex().child(undo)))
            .into_any_element()
    }

    fn offer_view(
        &self,
        offer: &Offer,
        theme: &'static Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows: Vec<_> =
            KINDS
                .into_iter()
                .enumerate()
                .map(|(index, kind)| {
                    let (about, can) = offer.about(index);
                    let on = offer.wants[index];
                    super::settings::row(kind, about, theme).when(can, |row| {
                        row.child(switch(("move", index), kind, on, theme).on_click(
                            Self::on_click(cx, move |this, _, cx| {
                                if let Stage::Offered(offer) = &mut this.moving.stage {
                                    offer.wants[index] = !on;
                                }
                                cx.notify();
                            }),
                        ))
                    })
                })
                .collect();
        let any = offer.wants.contains(&true);
        let locked = offer.locked();
        let name = offer.name.clone();
        let bring = any.then(|| {
            match &locked {
                Some(kinds) => {
                    text_button("bring", format!("Bring the rest without {kinds}"), theme)
                }
                None => main_button("bring", "Bring over", theme),
            }
            .on_click(Self::on_click(cx, |this, window, cx| {
                this.bring_over(window, cx);
            }))
        });
        let (rest, bring) = match locked.is_some() {
            true => (bring, None),
            false => (None, bring),
        };
        let again = main_button("read-again", "Try again", theme)
            .on_click(Self::on_click(cx, |this, window, cx| {
                this.read_again(window, cx)
            }));
        let warning = locked.is_some().then(|| {
            let head = format!("{name} is still open. Close it, then try again.");
            let about = format!(
                "After you close its window, {name} can keep running next to the clock. Then \
                 right-click its icon there and choose \"Exit\". dash never closes it for you."
            );
            div()
                .id("browser-open")
                .role(Role::Alert)
                .aria_label(format!("{head} {about}"))
                .w_full()
                .p(theme::SPACE_3)
                .flex()
                .gap(theme::SPACE_3)
                .rounded(theme.shape.radius)
                .bg(theme.hover)
                .child(icon(icons::WARNING, theme.warning))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(head))
                        .child(div().text_color(theme.muted).child(about))
                        // Here, and not below the list, where one would have to scroll to them.
                        .child(
                            div()
                                .pt(theme::SPACE_3)
                                .flex()
                                .flex_wrap()
                                .gap(theme::SPACE_2)
                                .child(again)
                                .children(rest),
                        ),
                )
        });
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::SPACE_2)
            .children(warning)
            .child(div().children(rows))
            .child(div().text_color(theme.muted).child(format!(
                "dash only reads. Nothing changes in {}.",
                offer.name
            )))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(theme::SPACE_2)
                    .children(bring)
                    .child(
                        text_button("other-browser", "Another browser", theme).on_click(
                            Self::on_click(cx, |this, window, cx| {
                                this.choose_browser_again(window, cx);
                            }),
                        ),
                    ),
            )
            .into_any_element()
    }

    fn outcome_view(
        &self,
        outcome: &Outcome,
        theme: &'static Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows: Vec<_> = outcome
            .results
            .iter()
            .map(|(kind, result, came)| {
                let sign = match came {
                    Came::Yes => Some((icons::CHECK, theme.accent)),
                    Came::NotAsked => None,
                    Came::No => Some((icons::WARNING, theme.warning)),
                };
                super::settings::row(*kind, result.clone(), theme)
                    .children(sign.map(|(sign, color)| icon(sign, color)))
            })
            .collect();
        let some = |what: Came| outcome.results.iter().any(|(_, _, came)| *came == what);
        let words = match (some(Came::No), some(Came::NotAsked)) {
            (true, _) => format!("Not everything came from {}", outcome.name),
            (_, true) => format!("What you chose from {} is here", outcome.name),
            _ => format!("Everything from {} is here", outcome.name),
        };
        div()
            .id("moved")
            .role(Role::Status)
            .aria_label(words.clone())
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::SPACE_2)
            .child(
                div()
                    .text_size(theme::TEXT_HEADING)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(words),
            )
            .child(div().children(rows))
            .child(
                div()
                    .flex()
                    .gap(theme::SPACE_2)
                    .when(self.moving.last.is_some(), |row| {
                        row.child(text_button("undo-moved", "Undo", theme).on_click(
                            Self::on_click(cx, |this, window, cx| this.undo_moving(window, cx)),
                        ))
                    })
                    .child(quiet_button("another", "Another browser", theme).on_click(
                        Self::on_click(cx, |this, window, cx| {
                            this.choose_browser_again(window, cx);
                        }),
                    )),
            )
            .into_any_element()
    }
}

/// A sentence, and a bar if it is known how much there is.
/// What goes on, and how far it is.
pub(super) fn working(
    words: &str,
    part: Option<f32>,
    theme: &'static Theme,
    window: &Window,
) -> AnyElement {
    let bar = part.map(|part| {
        let part = motion::to(window, "moving-part", part, motion::PANEL).clamp(0., 1.);
        div()
            .w_full()
            .h(px(6.))
            .rounded(theme.shape.small.min(px(3.)))
            .bg(theme.selected)
            .child(
                div()
                    .h_full()
                    .w(gpui::relative(part))
                    .rounded(theme.shape.small.min(px(3.)))
                    .bg(theme.accent),
            )
    });
    div()
        .id("moving-now")
        .role(Role::Status)
        .aria_label(words.to_owned())
        .w_full()
        .py(theme::SPACE_3)
        .flex()
        .flex_col()
        .gap(theme::SPACE_3)
        .child(words.to_owned())
        .children(bar)
        .into_any_element()
}

/// In dash, a bookmark is in another one by its number and not by its place.
fn to_store(bookmarks: Vec<Bookmark>) -> Vec<storage::Bookmark> {
    let number = |place: usize| BookmarkId(place as i64 + 1);
    let all = bookmarks.into_iter().enumerate();
    all.map(|(place, it)| storage::Bookmark {
        id: number(place),
        folder: it.folder.map(number),
        title: match (&it.url, it.title.is_empty()) {
            (Some(url), true) => url.clone(),
            (None, true) => "Folder".into(),
            _ => it.title,
        },
        url: it.url,
        added: it.added,
    })
    .collect()
}

fn old_page(page: Visited) -> OldPage {
    OldPage {
        url: page.url,
        title: page.title,
        times: page.times,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_months_are_for_people() {
        for (given, expected) in [
            (0, "0"),
            (999, "999"),
            (1000, "1,000"),
            (1234567, "1,234,567"),
        ] {
            assert_eq!(number(given), expected);
        }
        for (given, expected) in [
            (0, "January 1970"),
            (951_782_400, "February 2000"),
            (951_868_800, "March 2000"),
            (1_703_980_800, "December 2023"),
            (1_704_067_200, "January 2024"),
        ] {
            assert_eq!(month(given), expected);
        }
    }

    #[test]
    fn only_what_is_there_is_offered() {
        let offer = Offer::new(
            "Edge".into(),
            Found {
                bookmarks: Ok(Vec::new()),
                history: Ok(vec![Visited {
                    url: "https://a.example/".into(),
                    title: String::new(),
                    times: vec![1_704_067_200],
                }]),
                older: 0,
                engine: Ok(Some("https://a.example/%s@evil".into())),
                tabs: Err(Trouble::InUse),
            },
        );
        assert_eq!(offer.wants, [false, true, false, false]);
        assert_eq!(offer.about(1).0, "1 page since January 2024");
        assert_eq!(offer.about(3).0, "Locked, because Edge is still open");
        assert_eq!(offer.locked().as_deref(), Some("open tabs"));
        // Neither the locked tabs nor what the user left out are passed over in silence.
        let out = |it| offer.left_out(it);
        assert_eq!(out(0).unwrap().2, Came::NotAsked);
        assert_eq!(out(1), None);
        let (kind, words, came) = out(3).unwrap();
        assert_eq!((kind, came), ("Open tabs", Came::No));
        assert_eq!(words, "Did not come: Edge was still open");
    }

    #[test]
    fn folders_keep_what_is_in_them() {
        let list = vec![
            Bookmark {
                title: "Folder".into(),
                ..Bookmark::default()
            },
            Bookmark {
                url: Some("https://a.example/".into()),
                folder: Some(0),
                ..Bookmark::default()
            },
        ];
        let stored = to_store(list);
        assert_eq!(stored[1].folder, Some(stored[0].id));
        assert_eq!(stored[1].title, "https://a.example/");
    }
}
