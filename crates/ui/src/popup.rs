//! The list shown in the popup window: address suggestions or a menu. It is a
//! separate native window, because a page always covers anything drawn in the
//! main window.

use gpui::{
    Context, EventEmitter, FontWeight, MouseMoveEvent, Pixels, Point, Rgba, Role, SharedString,
    TextOverflow, Window, div, prelude::*, px, relative, svg,
};
use storage::BookmarkId;
use tabs::TabId;

use std::time::{Duration, Instant};

use crate::{
    browser_window::{DownloadAction, Limit, Setting, Timer},
    commands::Command,
    icons,
    motion::{self, surface},
    scrolling::Smooth,
    text_input::FieldAction,
    theme::{self, Theme},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Open(String),
    SwitchTo(TabId),
    Run(Command),
    Tab(TabId, TabAction),
    /// In the text field that the menu is for.
    Field(FieldAction),
    ShowTimes(Timer),
    PageTools,
    /// In minutes. `None` is never.
    SetTimer(Timer, Option<u64>),
    MemoryLimit(Limit),
    Set(Setting),
    OpenNew(String),
    DeleteVisit(i64, String),
    DeleteSite(String),
    /// The last so many seconds.
    DeleteSince(i64),
    AskDeleteAll,
    DeleteAll,
    MoveBookmark(BookmarkId, Option<BookmarkId>),
    EditBookmark(BookmarkId),
    RemoveBookmark(BookmarkId),
    /// Asks first if there is something in it.
    DeleteBookmark(BookmarkId),
    /// For the bookmark that is being edited.
    ChooseFolder(Option<BookmarkId>),
    Download(i64, DownloadAction),
    DownloadLimit,
    /// Ask the site about the video of this page once more.
    LookAtFilm,
    /// This one of the offered qualities.
    SaveFilm(usize),
    /// The next speed, by day or at night.
    DownloadPace(bool),
    ClearDownloads,
    ResetPermissions,
    /// Fill in the login with this name.
    Fill(String),
    /// The login that was just chosen, although the form sends it to another site.
    FillAnyway,
    DeleteLogins,
    /// Block ads on the site of the selected tab, or not.
    BlockHere(bool),
    /// The heavy tab that the companion sits at: put it to sleep, or leave it.
    Care(TabId, bool),
    CompanionSettings,
    /// The keys for a video.
    Steer(crate::VideoStep),
    /// The steps that the companion holds.
    Guide(crate::GuideStep),
    News(crate::NewsStep),
    /// Only closes the menu.
    Nothing,
}

impl Choice {
    /// It cannot be taken back.
    fn is_final(&self) -> bool {
        matches!(
            self,
            Self::DeleteAll
                | Self::DeleteLogins
                | Self::RemoveBookmark(_)
                | Self::ResetPermissions
                | Self::Set(Setting::Delete(_))
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabAction {
    Pin(bool),
    Mute(bool),
    Duplicate,
    Close,
    CloseOthers,
    /// Those below, or to the right.
    CloseAfter,
    Reload,
    SleepNow,
    NeverSleep(bool),
}

pub enum Row {
    Item {
        icon: Option<&'static str>,
        label: SharedString,
        /// Shown on the right: a shortcut or a hint.
        detail: SharedString,
        choice: Choice,
    },
    /// It is always here, but cannot be chosen now.
    Off(SharedString, SharedString),
    Title(SharedString),
    /// Smaller, how large it is now, larger.
    Zoom(SharedString, [Choice; 3]),
    Download(DownloadRow),
    /// Explains why something is not offered.
    Note(SharedString),
    /// A note on so many lines. `show_popup` makes one of a note that needs it.
    Words(SharedString, usize),
    /// The whole name of a tab, on so many lines, and where it is from.
    Name {
        name: SharedString,
        detail: SharedString,
        lines: usize,
    },
    Separator,
}

pub struct DownloadRow {
    pub id: u64,
    pub name: SharedString,
    pub detail: SharedString,
    /// Which pieces are here, from 0 to 1.
    pub progress: Option<Vec<(f32, f32)>>,
    /// Draws them larger, so that each can be seen.
    pub wide: bool,
    /// A click shows or hides more about it.
    pub more: bool,
    pub buttons: Vec<RowButton>,
    /// What a click on the row does.
    pub open: Option<Choice>,
}

pub struct RowButton {
    pub icon: &'static str,
    pub label: &'static str,
    pub choice: Choice,
}

impl Row {
    pub fn new(
        label: impl Into<SharedString>,
        detail: impl Into<SharedString>,
        choice: Choice,
    ) -> Self {
        Self::Item {
            icon: None,
            label: label.into(),
            detail: detail.into(),
            choice,
        }
    }

    pub fn zoom(percent: f64) -> Self {
        let commands = [Command::ZoomOut, Command::ZoomReset, Command::ZoomIn];
        Self::Zoom(format!("{percent:.0}%").into(), commands.map(Choice::Run))
    }

    pub fn icon(mut self, name: &'static str) -> Self {
        if let Self::Item { icon, .. } = &mut self {
            *icon = Some(name);
        }
        self
    }

    fn choice(&self) -> Option<&Choice> {
        match self {
            Self::Item { choice, .. } => Some(choice),
            Self::Download(_)
            | Self::Title(_)
            | Self::Note(_)
            | Self::Off(..)
            | Self::Words(..)
            | Self::Zoom(..)
            | Self::Name { .. }
            | Self::Separator => None,
        }
    }

    /// Everything here that the arrow keys can reach.
    fn choices(&self) -> Vec<&Choice> {
        match self {
            Self::Download(row) => {
                let buttons = row.buttons.iter().map(|button| &button.choice);
                row.open.iter().chain(buttons).collect()
            }
            Self::Zoom(_, choices) => choices.iter().collect(),
            row => row.choice().into_iter().collect(),
        }
    }
}

/// A row, and which of its choices.
type Place = (usize, usize);

fn places(rows: &[Row]) -> Vec<Place> {
    let rows = rows.iter().enumerate();
    rows.flat_map(|(index, row)| (0..row.choices().len()).map(move |part| (index, part)))
        .collect()
}

const NAME_LINE: Pixels = px(18.);

/// How long it takes to go.
pub const LEAVES: Duration = Duration::from_millis(100);

pub struct Chosen(pub Choice);

/// The rows are on screen. Both times are since the user typed.
pub struct Shown {
    pub found: Duration,
    pub shown: Duration,
}

#[derive(Default)]
pub struct PopupList {
    rows: Vec<Row>,
    selected: Option<Place>,
    /// The pointer moved last, not the arrow keys. Only one of them marks a row.
    by_pointer: bool,
    pointer: Option<Point<Pixels>>,
    /// When the user typed what these rows answer, and how long the search took.
    typed: Option<(Instant, Duration)>,
    scroll: Smooth,
    /// Counts how often it was opened. Each time it comes in anew.
    turn: u64,
    leaving: bool,
}

impl EventEmitter<Chosen> for PopupList {}
impl EventEmitter<Shown> for PopupList {}

impl PopupList {
    pub fn arrive(&mut self, cx: &mut Context<Self>) {
        self.turn += 1;
        self.leaving = false;
        self.pointer = None;
        cx.notify();
    }

    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.leaving = true;
        cx.notify();
    }

    fn chosen(&self, choice: &Choice, cx: &mut Context<Self>) {
        if !self.leaving {
            cx.emit(Chosen(choice.clone()));
        }
    }

    pub fn set(&mut self, rows: Vec<Row>, selected: Option<usize>, cx: &mut Context<Self>) {
        self.rows = rows;
        self.selected = selected.map(|row| (row, 0));
        // It lies still over rows that have just changed below it.
        self.by_pointer = false;
        cx.notify();
    }

    /// As `set`, but what the user reached with the arrow keys stays marked.
    pub fn refresh(&mut self, rows: Vec<Row>, cx: &mut Context<Self>) {
        let selected = self.selected;
        self.rows = rows;
        self.selected = selected.filter(|place| places(&self.rows).contains(place));
        cx.notify();
    }

    pub fn select_first(&mut self, cx: &mut Context<Self>) {
        self.selected = places(&self.rows).first().copied();
        cx.notify();
    }

    pub fn select_none(&mut self, cx: &mut Context<Self>) {
        self.selected = None;
        cx.notify();
    }

    /// Whether these rows say the same as the present ones.
    pub fn shows(&self, rows: &[Row]) -> bool {
        let words = |row: &Row| match row {
            Row::Item { label, detail, .. } => Some((label.clone(), detail.clone(), true)),
            Row::Off(label, detail) => Some((label.clone(), detail.clone(), false)),
            _ => None,
        };
        self.rows.iter().map(words).eq(rows.iter().map(words))
    }

    /// Changes the size of the page that is shown, if it is.
    pub fn set_zoom(&mut self, zoom: Row, cx: &mut Context<Self>) {
        let mut rows = self.rows.iter_mut();
        if let Some(row) = rows.find(|row| matches!(row, Row::Zoom(..))) {
            *row = zoom;
            cx.notify();
        }
    }

    /// The choice of the first row that starts with this text.
    pub fn find(&self, text: &str) -> Option<Choice> {
        let starts = |row: &&Row| matches!(row, Row::Item { label, .. } if label.starts_with(text));
        self.rows.iter().find(starts)?.choice().cloned()
    }

    /// Reports when the present rows have been drawn.
    pub fn measure(&mut self, typed: Instant) {
        self.typed = Some((typed, typed.elapsed()));
    }

    pub fn height(&self) -> Pixels {
        self.top_of(self.rows.len()) + theme::SPACE_1
    }

    /// Where this row begins.
    fn top_of(&self, index: usize) -> Pixels {
        let rows = self.rows[..index].iter().map(|row| match row {
            Row::Item { .. } | Row::Note(_) | Row::Off(..) | Row::Zoom(..) => theme::ROW_HEIGHT,
            Row::Separator => theme::SEPARATOR_HEIGHT,
            Row::Title(_) => theme::TITLE_ROW,
            Row::Words(_, lines) => NAME_LINE * *lines as f32 + theme::SPACE_3,
            Row::Name { lines, detail, .. } => {
                let below = if detail.is_empty() { 0. } else { 1. };
                NAME_LINE * (*lines as f32 + below) + theme::SPACE_1
            }
            Row::Download(row) => download_height(row),
        });
        rows.fold(theme::SPACE_1, |total, row| total + row)
    }

    pub fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        // The keys go on from the row under the pointer.
        let pointed = self.by_pointer.then(|| self.pointed_row()).flatten();
        let from = self.selected.or(pointed.map(|row| (row, 0)));
        self.selected = next_place(&self.rows, from, forward);
        self.by_pointer = false;
        if let Some((row, _)) = self.selected {
            // The marker is a child too, and comes first.
            self.scroll.handle().scroll_to_item(row + 1);
        }
        cx.notify();
    }

    fn pointed_row(&self) -> Option<usize> {
        let at = self.pointer?.y - self.scroll.handle().offset().y;
        (0..self.rows.len()).find(|&row| (self.top_of(row)..self.top_of(row + 1)).contains(&at))
    }

    /// Windows also says that the pointer moves when a list opens below it.
    fn pointer_moved(&mut self, to: Point<Pixels>, cx: &mut Context<Self>) {
        let before = self.pointer.replace(to);
        if before.is_none_or(|before| before == to) || self.by_pointer {
            return;
        }
        self.by_pointer = true;
        self.selected = None;
        cx.notify();
    }

    pub fn selected_index(&self) -> Option<usize> {
        Some(self.selected?.0)
    }

    pub fn selected(&self) -> Option<Choice> {
        let (row, part) = self.selected?;
        self.rows.get(row)?.choices().get(part).copied().cloned()
    }
}

/// The next thing that can be chosen, wrapping around.
fn next_place(rows: &[Row], from: Option<Place>, forward: bool) -> Option<Place> {
    let places = places(rows);
    let last = places.len().checked_sub(1)?;
    let at = from.and_then(|from| places.iter().position(|&place| place == from));
    Some(
        places[match (at, forward) {
            (Some(at), true) if at < last => at + 1,
            (_, true) => 0,
            (Some(at), false) if at > 0 => at - 1,
            (_, false) => last,
        }],
    )
}

impl Render for PopupList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        motion::begin(window);
        self.scroll.step(window);
        let theme = Theme::of(window);
        // The color below the pointer, unless the keys have marked another row.
        let hover = match self.by_pointer {
            true => theme.hover,
            false => gpui::rgba(0),
        };
        if let Some((typed, found)) = self.typed.take() {
            // The next frame begins once this one is on its way to the screen.
            let list = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                let _ = list.update(cx, |_, cx| {
                    let shown = typed.elapsed();
                    cx.emit(Shown { found, shown });
                });
            });
        }
        let radius = (theme.shape.large - theme::SPACE_1).max(px(0.));
        let rows = self.rows.iter().enumerate().map(|(index, row)| match row {
            Row::Item {
                icon,
                label,
                detail,
                choice,
            } => {
                let choice = choice.clone();
                let is_final = choice.is_final();
                div()
                    .id(index)
                    .when(is_final, |row| row.text_color(theme.danger))
                    .role(Role::MenuItem)
                    // Its value too, or the one after it is only seen.
                    .aria_label(match detail.is_empty() {
                        true => label.clone(),
                        false => format!("{label}, {detail}").into(),
                    })
                    .h(theme::ROW_HEIGHT)
                    .mx(theme::SPACE_1)
                    .px(theme::SPACE_2)
                    .relative()
                    .flex()
                    .items_center()
                    .gap(theme::SPACE_3)
                    .child(surface(hover, theme.selected, radius))
                    .children(icon.map(|name| {
                        svg()
                            .relative()
                            .path(name)
                            .size(theme::ICON)
                            .flex_none()
                            .text_color(theme.muted)
                    }))
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_overflow(TextOverflow::Truncate("…".into()))
                            .child(label.clone()),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .text_size(theme::TEXT_SMALL)
                            .text_color(theme.muted)
                            .child(detail.clone()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.chosen(&choice, cx)))
                    .into_any_element()
            }
            Row::Title(text) => div()
                .id(index)
                .role(Role::Heading)
                .aria_label(text.clone())
                .h(theme::TITLE_ROW)
                .px(theme::SPACE_3)
                .flex()
                .items_center()
                .font_weight(FontWeight::SEMIBOLD)
                .child(text.clone())
                .into_any_element(),
            Row::Zoom(percent, choices) => {
                let marked = self.selected.filter(|&(at, _)| at == index);
                let marked = marked.map(|(_, part)| part);
                zoom(percent, choices, marked, hover, theme, cx)
            }
            Row::Download(row) => {
                let marked = self.selected.filter(|&(at, _)| at == index);
                download(row, marked.map(|(_, part)| part), hover, theme, cx)
            }
            Row::Note(text) => div()
                .id(index)
                // A label has no name of its own for a screen reader.
                .role(Role::Status)
                .aria_label(text.clone())
                .h(theme::ROW_HEIGHT)
                .mx(theme::SPACE_1)
                .px(theme::SPACE_2)
                .flex()
                .items_center()
                .text_color(theme.muted)
                .child(div().min_w_0().truncate().child(text.clone()))
                .into_any_element(),
            Row::Off(label, detail) => div()
                .id(index)
                .role(Role::MenuItem)
                .aria_label(format!("{label}, {detail}, not now"))
                .h(theme::ROW_HEIGHT)
                .mx(theme::SPACE_1)
                .px(theme::SPACE_2)
                .flex()
                .items_center()
                .gap(theme::SPACE_3)
                .opacity(0.45)
                .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                .child(div().text_size(theme::TEXT_SMALL).child(detail.clone()))
                .into_any_element(),
            Row::Words(text, lines) => div()
                .id(index)
                .role(Role::Status)
                .aria_label(text.clone())
                .h(NAME_LINE * *lines as f32 + theme::SPACE_3)
                .mx(theme::SPACE_1)
                .px(theme::SPACE_2)
                .py(theme::SPACE_3 / 2.)
                .line_height(NAME_LINE)
                .text_color(theme.muted)
                .child(text.clone())
                .into_any_element(),
            Row::Name {
                name,
                detail,
                lines,
            } => div()
                .px(theme::SPACE_3)
                .pt(px(2.))
                .line_height(NAME_LINE)
                .child(
                    div()
                        .max_h(NAME_LINE * *lines as f32)
                        .overflow_hidden()
                        .child(name.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(theme::TEXT_SMALL)
                        .text_color(theme.muted)
                        .child(detail.clone()),
                )
                .into_any_element(),
            Row::Separator => div()
                .h(theme::SEPARATOR_HEIGHT)
                .flex()
                .items_center()
                .child(div().h(px(1.)).w_full().bg(theme.border))
                .into_any_element(),
        });
        let rows: Vec<_> = rows.collect();
        // One marker slides between the rows that the arrow keys reach.
        let marked = self.selected.map(|(row, _)| row);
        let marked = marked.filter(|&row| matches!(self.rows.get(row), Some(Row::Item { .. })));
        let marker = marked.map(|row| {
            let top = f32::from(self.top_of(row));
            let top = motion::to(window, ("marker", self.turn), top, motion::TOUCH);
            div()
                .absolute()
                .top(px(top))
                .left(theme::SPACE_1)
                .right(theme::SPACE_1)
                .h(theme::ROW_HEIGHT)
                .rounded(radius)
                .bg(theme.selected)
                .border_1()
                .border_color(theme.accent)
        });
        let (start, end) = (0., f32::from(!self.leaving));
        let time = if self.leaving { LEAVES } else { motion::PANEL };
        let here = motion::from(window, ("here", self.turn), start, end, time).clamp(0., 1.);
        div()
            .size_full()
            .opacity(here)
            .pt(px(6.) * (1. - here))
            .text_color(theme.text)
            .text_size(theme::TEXT)
            .font_family(theme.shape.font)
            .child(
                div()
                    .size_full()
                    .overflow_hidden()
                    .rounded(theme.shape.large)
                    .bg(theme.raised)
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        this.pointer_moved(event.position, cx);
                    }))
                    .child(
                        div()
                            .id("popup")
                            .role(Role::Menu)
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(self.scroll.handle())
                            .py(theme::SPACE_1)
                            .children(marker)
                            .children(rows),
                    )
                    .child(self.scroll.bar(theme)),
            )
            // Above the rows, so that nothing in them can cover it.
            .child(
                div()
                    .absolute()
                    .top(px(6.) * (1. - here))
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .rounded(theme.shape.large)
                    .border(theme.shape.edge)
                    .border_color(theme.border),
            )
    }
}

/// The size of the page in one row: smaller, back to normal, larger.
fn zoom(
    percent: &SharedString,
    choices: &[Choice; 3],
    marked: Option<usize>,
    hover: Rgba,
    theme: &'static Theme,
    cx: &mut Context<PopupList>,
) -> gpui::AnyElement {
    const NAMES: [&str; 3] = ["Zoom out", "Reset zoom", "Zoom in"];
    let radius = theme.shape.small;
    let buttons = choices.iter().enumerate().map(|(index, choice)| {
        let choice = choice.clone();
        let sign = |name| {
            let sign = svg().relative().path(name).size(theme::ICON);
            sign.text_color(theme.text).into_any_element()
        };
        let face = match index {
            0 => sign(icons::MINUS),
            1 => div().relative().child(percent.clone()).into_any_element(),
            _ => sign(icons::PLUS),
        };
        let label = match index {
            1 => format!("{}, now {percent}", NAMES[index]),
            _ => NAMES[index].into(),
        };
        div()
            .id(("zoom", index))
            .role(Role::Button)
            .aria_label(label)
            .relative()
            .h(px(26.))
            .w(if index == 1 { px(50.) } else { px(30.) })
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius)
            .border_1()
            .border_color(if marked == Some(index) {
                theme.accent.into()
            } else {
                gpui::transparent_black()
            })
            .child(surface(hover, theme.selected, radius).grow(px(1.)))
            .child(face)
            .on_click(cx.listener(move |this, _, _, cx| this.chosen(&choice, cx)))
    });
    let buttons: Vec<_> = buttons.collect();
    div()
        .h(theme::ROW_HEIGHT)
        .mx(theme::SPACE_1)
        .pl(theme::SPACE_2)
        .flex()
        .items_center()
        .gap(theme::SPACE_3)
        .child(
            svg()
                .path(icons::FIND)
                .size(theme::ICON)
                .flex_none()
                .text_color(theme.muted),
        )
        .child(div().flex_1().child("Zoom"))
        .child(div().flex().gap(px(2.)).children(buttons))
        .into_any_element()
}

fn bar_height(row: &DownloadRow) -> Pixels {
    match row.wide {
        true => theme::PROGRESS_HEIGHT * 2.,
        false => theme::PROGRESS_HEIGHT,
    }
}

/// With the line around it.
fn download_height(row: &DownloadRow) -> Pixels {
    match row.progress {
        Some(_) => theme::DOWNLOAD_ROW + bar_height(row) + theme::SPACE_2,
        None => theme::DOWNLOAD_ROW,
    }
}

fn download(
    row: &DownloadRow,
    // Counts the row itself first, if it can be opened.
    marked: Option<usize>,
    hover: Rgba,
    theme: &'static Theme,
    cx: &mut Context<PopupList>,
) -> gpui::AnyElement {
    let first = usize::from(row.open.is_some());
    let ring = move |on| {
        if on {
            theme.accent.into()
        } else {
            gpui::transparent_black()
        }
    };
    let buttons = row.buttons.iter().enumerate().map(|(index, button)| {
        let choice = button.choice.clone();
        div()
            .id(("button", index))
            .role(Role::Button)
            .aria_label(button.label)
            .size(px(28.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.shape.radius)
            .border_2()
            .border_color(ring(marked == Some(first + index)))
            .relative()
            .child(surface(theme.selected, theme.border, theme.shape.radius).grow(px(2.)))
            .child(
                svg()
                    .relative()
                    .path(button.icon)
                    .size(theme::ICON)
                    .text_color(if button.icon == icons::WARNING {
                        theme.warning
                    } else {
                        theme.text
                    }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.chosen(&choice, cx);
            }))
    });
    let buttons: Vec<_> = buttons.collect();
    let open = row.open.clone();
    let height = bar_height(row);
    let progress = row.progress.as_ref().map(|pieces| {
        let piece = |&(from, to): &(f32, f32)| {
            div()
                .absolute()
                .top_0()
                .h_full()
                .left(relative(from))
                .w(relative(to - from))
                .bg(theme.accent)
        };
        div()
            .mb(theme::SPACE_2)
            .h(height)
            .w_full()
            .relative()
            .overflow_hidden()
            .rounded_full()
            .bg(theme.border)
            .children(pieces.iter().map(piece))
    });
    div()
        .id(("download", row.id))
        .role(Role::ListItem)
        .aria_label(format!("{}, {}", row.name, row.detail))
        .mx(theme::SPACE_1)
        .px(theme::SPACE_2)
        .h(download_height(row))
        .flex_none()
        .rounded(theme.shape.radius)
        .border_1()
        .border_color(ring(first == 1 && marked == Some(0)))
        .flex()
        .flex_col()
        .when_some(open, |line, open| {
            line.relative()
                .child(surface(hover, theme.selected, theme.shape.radius).grow(px(1.)))
                .on_click(cx.listener(move |this, _, _, cx| this.chosen(&open, cx)))
        })
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .gap(theme::SPACE_1)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(theme::SPACE_1)
                                .child(div().min_w_0().truncate().child(row.name.clone()))
                                // Shows that there is more to see.
                                .children(row.more.then(|| {
                                    svg()
                                        .path(if row.wide { icons::UP } else { icons::DOWN })
                                        .size(px(12.))
                                        .flex_none()
                                        .text_color(theme.muted)
                                })),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(theme::TEXT_SMALL)
                                .text_color(theme.muted)
                                .child(row.detail.clone()),
                        ),
                )
                .children(buttons),
        )
        .children(progress)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_selection_skips_separators_and_wraps() {
        let item = || Row::new("", "", Choice::Run(Command::Back));
        let rows = [item(), Row::Note("".into()), item()];
        let next = |from: Option<usize>, forward| {
            next_place(&rows, from.map(|row| (row, 0)), forward).map(|(row, _)| row)
        };
        assert_eq!(next(None, true), Some(0));
        assert_eq!(next(None, false), Some(2));
        assert_eq!(next(Some(0), true), Some(2));
        assert_eq!(next(Some(2), true), Some(0));
        assert_eq!(next(Some(0), false), Some(2));
        assert_eq!(next_place(&[], None, true), None);
        assert_eq!(next_place(&[Row::Separator], None, true), None);
    }

    #[test]
    fn the_buttons_of_a_download_can_be_reached() {
        let button = |choice| RowButton {
            icon: icons::CLOSE,
            label: "",
            choice,
        };
        let rows = [
            Row::Download(DownloadRow {
                id: 1,
                name: "".into(),
                detail: "".into(),
                progress: None,
                wide: false,
                more: false,
                buttons: vec![button(Choice::Nothing), button(Choice::DownloadLimit)],
                open: None,
            }),
            Row::new("", "", Choice::ClearDownloads),
        ];
        let mut place = None;
        let mut reached = Vec::new();
        for _ in 0..4 {
            place = next_place(&rows, place, true);
            reached.push(place.unwrap());
        }
        assert_eq!(reached, [(0, 0), (0, 1), (1, 0), (0, 0)]);
    }
}
