//! What can be seen of the tabs: how wide they are along the top, how far the list is
//! scrolled, and what their names look like when there is no room for them.
//!
//! The selected tab is always in view, however it got there or whatever changed around
//! it. Only the user can scroll it away, and the next change brings it back.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, App, Bounds, Context, MouseMoveEvent, Pixels, Rgba, SharedString, Size, Task,
    TextAlign, TextRun, Window, canvas, div, linear_color_stop, linear_gradient, point, prelude::*,
    px,
};
use tabs::{Tab, TabId};

use super::{BrowserWindow, geometry::Layout, popup::Anchor, sleep::capture_label, tab_label};
use crate::{address, popup::Row, theme, theme::Theme, until_free};

/// Between two tabs.
pub(super) const GAP: f32 = 2.;
/// The selected tab always shows some of its name.
const SELECTED: f32 = 120.;
/// Room for the icon, as a pinned tab has.
const SMALLEST: f32 = 40.;
/// Narrower tabs show only their icon.
const NAMED: f32 = 88.;
/// How far the end of the list fades, where more follows.
const EDGE: f32 = 28.;
/// How far the end of a name fades.
const NAME_EDGE: f32 = 36.;
/// The word "Private" in front of the tabs.
pub(super) const PRIVATE: Pixels = px(68.);
/// What there always is to drag the window by.
pub(super) const DRAG: Pixels = px(32.);
/// How long the pointer rests on a tab before its whole name appears.
const NAME_AFTER: Duration = Duration::from_millis(450);
const NAME_WIDEST: Pixels = px(360.);

/// The rows of the sidebar change places only when the pointer has been elsewhere for so long.
/// Before that somebody may be on the way to one.
const SETTLED: Duration = Duration::from_millis(1500);

/// Where the rows of the sidebar are.
#[derive(Default)]
pub(super) struct Rows {
    /// Below "Asleep", as it is shown now.
    low: HashMap<TabId, bool>,
    over: bool,
    /// When the pointer was last seen moving in dash's own area.
    moved: Option<Instant>,
    timer: Option<Task<()>>,
}

#[derive(Debug, PartialEq)]
enum Settled {
    Yes,
    WhenThePointerLeaves,
    In(Duration),
}

impl Rows {
    fn settle(&mut self, now: HashMap<TabId, bool>, at: Instant) -> Settled {
        let rest = self.moved.map(|moved| SETTLED.saturating_sub(at - moved));
        let rest = rest.filter(|rest| !rest.is_zero());
        if self.over || rest.is_some() {
            // New ones find their place, and the others keep theirs.
            self.low.retain(|id, _| now.contains_key(id));
            for (&id, &low) in &now {
                self.low.entry(id).or_insert(low);
            }
        } else {
            self.low = now;
            return Settled::Yes;
        }
        match rest {
            _ if self.low == now => Settled::Yes,
            Some(rest) if !self.over => Settled::In(rest),
            _ => Settled::WhenThePointerLeaves,
        }
    }
}

/// The tabs along the top that are not pinned.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Strip {
    pub selected: f32,
    pub other: f32,
    /// How much of the row is seen at once.
    pub view: f32,
    /// How long the row is.
    pub length: f32,
}

impl Strip {
    /// Tabs become narrower first. The row scrolls only when they cannot.
    fn new(room: f32, count: usize, with_selected: bool) -> Self {
        let room = room.max(0.);
        let widest = f32::from(theme::STRIP_TAB_WIDTH);
        let gaps = GAP * count.saturating_sub(1) as f32;
        let share = |room: f32, count: usize| (room / count.max(1) as f32).floor();
        let even = share(room - gaps, count).min(widest);
        let (selected, other) = if even >= SELECTED {
            (even, even)
        } else if with_selected {
            let other = share(room - gaps - SELECTED, count.saturating_sub(1));
            (SELECTED, other.max(SMALLEST))
        } else {
            (SELECTED, even.max(SMALLEST))
        };
        let wide = usize::from(with_selected && count > 0);
        let length = gaps + selected * wide as f32 + other * (count - wide) as f32;
        Self {
            selected,
            other,
            view: length.min(room),
            length,
        }
    }

    /// The offset nearest to `now` at which the whole tab is seen, and beside the edges
    /// that fade.
    fn show(&self, now: f32, index: usize, is_selected: bool, after_selected: bool) -> f32 {
        let extra = if after_selected {
            self.selected - self.other
        } else {
            0.
        };
        let left = index as f32 * (self.other + GAP) + extra;
        let wide = if is_selected {
            self.selected
        } else {
            self.other
        };
        let (first, last) = (left + wide + EDGE - self.view, left - EDGE);
        let there = if first <= last {
            now.clamp(first, last)
        } else {
            // There is no room for the edges too.
            left
        };
        there.clamp(0., (self.length - self.view).max(0.))
    }
}

/// Changes whenever something could have moved the selected tab out of sight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Around {
    tab: TabId,
    index: usize,
    count: usize,
    layout: Layout,
    window: Size<Pixels>,
    fullscreen: bool,
}

/// Which tab the list keeps in view.
#[derive(Default)]
pub(super) struct Follow {
    around: Option<Around>,
    /// The user has scrolled, and nothing has changed since.
    is_off: bool,
}

impl Follow {
    /// Returns whether to scroll to the tab.
    fn see(&mut self, around: Around) -> bool {
        if self.around.replace(around) != Some(around) {
            self.is_off = false;
        }
        !self.is_off
    }
}

impl BrowserWindow {
    /// The tab to keep in view: the one that the arrow keys reached, or the selected one.
    /// Its place is among those that scroll, and pinned tabs have none.
    fn followed(&self, window: &Window) -> (TabId, Option<usize>) {
        let id = self.marked_tab(window).unwrap_or(self.tabs.active().id);
        let grouped = self.layout == Layout::Vertical;
        let is_apart = |id| {
            let tab = self.tabs.get(id);
            grouped && tab.is_some_and(tabs::Tab::is_asleep)
        };
        let order = self.tab_order();
        let pinned = self.tabs.list().iter().filter(|tab| tab.pinned).count();
        let at = order.iter().position(|&other| other == id);
        let index = at.and_then(|at| at.checked_sub(pinned));
        // The heading above sleeping tabs is in the list too.
        (id, index.map(|index| index + usize::from(is_apart(id))))
    }

    /// Call before the tabs are laid out, each time.
    pub(super) fn keep_in_view(&self, window: &Window) {
        let (tab, index) = self.followed(window);
        let around = Around {
            tab,
            index: index.unwrap_or(usize::MAX),
            count: self.tabs.list().len(),
            layout: self.layout,
            window: window.viewport_size(),
            fullscreen: self.is_fullscreen(),
        };
        if !self.follow.borrow_mut().see(around) {
            return;
        }
        let Some(index) = index else { return };
        if self.layout == Layout::Vertical {
            self.tab_scroll.scroll_to_item(index);
            return;
        }
        let strip = self.strip_shape(window);
        let selected = self.tabs.active();
        let ahead = self.tab_order().iter().position(|&id| id == selected.id);
        let mine = self.tab_order().iter().position(|&id| id == tab);
        let after = !selected.pinned && mine > ahead;
        let now = -f32::from(self.tab_scroll.offset().x);
        let there = strip.show(now, index, tab == selected.id, after);
        self.tab_scroll.set_offset(point(px(-there), px(0.)));
    }

    /// The user scrolls the tabs.
    pub(super) fn tabs_scrolled(&mut self, cx: &mut Context<Self>) {
        self.follow.borrow_mut().is_off = true;
        self.hide_name(cx);
    }

    /// The room along the top for tabs that are not pinned.
    pub(super) fn strip_room(&self, window: &Window) -> Pixels {
        let gap = px(GAP);
        let pinned = self.tabs.list().iter().filter(|tab| tab.pinned).count();
        let new_tab = gap + theme::SPACE_1 + theme::CONTROL;
        let buttons = gap + theme::WINDOW_BUTTON * 3.;
        let mut used = theme::SPACE_2 + new_tab + gap + DRAG + buttons;
        used += (theme::PINNED_TAB + gap) * pinned as f32;
        if self.private {
            used += PRIVATE + gap;
        }
        window.viewport_size().width - used
    }

    pub(super) fn strip_shape(&self, window: &Window) -> Strip {
        let count = self.tabs.list().iter().filter(|tab| !tab.pinned).count();
        let room = f32::from(self.strip_room(window));
        Strip::new(room, count, !self.tabs.active().pinned)
    }

    /// How wide this tab is along the top, and whether there is room for its name.
    pub(super) fn strip_width(&self, id: TabId, window: &Window) -> (Pixels, bool) {
        let strip = self.strip_shape(window);
        let wide = if self.tabs.active().id == id {
            strip.selected
        } else {
            strip.other
        };
        (px(wide), wide >= NAMED)
    }

    /// Where the row of tabs is cut, it goes over into what lies behind it.
    pub(super) fn strip_edges(&self, theme: &Theme, window: &Window) -> Vec<AnyElement> {
        let strip = self.strip_shape(window);
        let at = -f32::from(self.tab_scroll.offset().x);
        let left = f32::from(self.tab_scroll.bounds().left());
        let whole = f32::from(window.viewport_size().width).max(1.);
        let edge = |is_left: bool| {
            let x = if is_left { left } else { left + strip.view };
            let color = self.strip_color(x / whole, theme);
            let clear = Rgba { a: 0., ..color };
            let (from, to) = if is_left {
                (color, clear)
            } else {
                (clear, color)
            };
            let fade = linear_gradient(90., linear_color_stop(from, 0.), linear_color_stop(to, 1.));
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(px(EDGE))
                .map(|edge| {
                    if is_left {
                        edge.left_0()
                    } else {
                        edge.right_0()
                    }
                })
                .bg(fade)
                .into_any_element()
        };
        let mut edges = Vec::new();
        if at > 0.5 {
            edges.push(edge(true));
        }
        if at < strip.length - strip.view - 0.5 {
            edges.push(edge(false));
        }
        edges
    }

    // Rows that stay under the pointer

    /// Whether the sidebar shows it among the sleeping tabs. While the pointer is over the
    /// sidebar, a tab that wakes or falls asleep keeps its row, or the next click would hit
    /// another one.
    pub(super) fn is_low(&self, tab: &Tab) -> bool {
        let shown = self.rows.low.get(&tab.id).copied();
        shown.unwrap_or(tab.is_asleep())
    }

    /// Notices the pointer over the sidebar. Its rows take the pointer for themselves, so the
    /// sidebar as an element hears nothing.
    pub(super) fn rows_held(cx: &Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let listen = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if !phase.capture() {
                    return;
                }
                let over = bounds.contains(&event.position);
                view.update(cx, |this, cx| {
                    this.rows.moved = Some(Instant::now());
                    if std::mem::replace(&mut this.rows.over, over) != over {
                        cx.notify();
                    }
                });
            });
        };
        canvas(|_, _, _| {}, listen).absolute().inset_0()
    }

    /// Whether a tab is above or below "Asleep" changes only while nobody is about to press one.
    /// Runs before drawing.
    pub(super) fn settle_rows(&mut self, window: &Window, cx: &mut Context<Self>) {
        let tabs = self.tabs.list().iter();
        let now: HashMap<TabId, bool> = tabs.map(|tab| (tab.id, tab.is_asleep())).collect();
        match self.rows.settle(now, Instant::now()) {
            Settled::Yes => self.rows.timer = None,
            Settled::WhenThePointerLeaves => {}
            Settled::In(rest) => {
                let timer = cx.background_executor().timer(rest);
                self.rows.timer = Some(cx.spawn_in(window, async move |this, cx| {
                    timer.await;
                    until_free(cx.window_handle(), cx).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                }));
            }
        }
    }

    // The whole name

    /// The pointer comes to a tab, or leaves it.
    pub(super) fn tab_pointed(
        &mut self,
        id: TabId,
        over: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !over {
            if self.named_tab == Some(id) {
                self.hide_name(cx);
            }
            return;
        }
        self.hide_name(cx);
        self.named_tab = Some(id);
        let timer = cx.background_executor().timer(NAME_AFTER);
        self.name_timer = Some(cx.spawn_in(window, async move |this, cx| {
            timer.await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |this, window, cx| this.show_name(id, window, cx));
        }));
    }

    pub(super) fn hide_name(&mut self, cx: &mut Context<Self>) {
        self.name_timer = None;
        self.named_tab = None;
        if self.popup.shows_name() {
            self.hide_popup(cx);
        }
    }

    /// Never in the place of a menu or a list that is open.
    fn show_name(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.name_timer = None;
        if self.popup.is_shown() || cx.has_active_drag() {
            return;
        }
        let Some(tab) = self.tabs.get(id) else { return };
        let Some(place) = self.tab_places.borrow().get(&id.0).copied() else {
            return;
        };
        let name: SharedString = one_line(tab_label(tab)).into();
        let site = address::authority(&tab.url);
        let mut detail = site.to_owned();
        if tab.is_asleep() {
            detail += match detail.is_empty() {
                true => "Asleep",
                false => " · asleep",
            };
            if let Some(mb) = tab.saved_mb() {
                detail += &format!(", ~{mb} MB saved");
            }
        }
        let captures = capture_label(tab.capture());
        if let Some(uses) = captures {
            if !detail.is_empty() {
                detail += " · ";
            }
            detail += uses;
        }
        let (width, lines) = Self::name_size(&name, &detail, window);
        // What can be read in the tab already is not worth covering the page for.
        let style = window.text_style();
        let run = style.to_run(name.len());
        let text = window.text_system();
        let whole = text
            .shape_line(name.clone(), theme::TEXT, &[run], None)
            .width;
        let sounds = tab.muted || self.live.get(&id).is_some_and(|live| live.playing);
        let beside = theme::SPACE_2 * 2. + theme::ICON + px(5.);
        let beside = beside + if sounds { theme::SMALL_CONTROL } else { px(0.) };
        let named = match self.layout {
            Layout::Vertical => !self.is_slim(),
            Layout::Horizontal => self.strip_width(id, window).1,
        };
        if named
            && captures.is_none()
            && !tab.pinned
            && !tab.is_asleep()
            && whole + beside <= place.size.width
        {
            return;
        }
        let at = match self.layout {
            Layout::Vertical => point(self.side_width - px(2.), place.top()),
            Layout::Horizontal => {
                // A tab that is partly scrolled away begins where the row does.
                let left = place.left().max(self.tab_scroll.bounds().left());
                let left = if tab.pinned { place.left() } else { left };
                let most = window.viewport_size().width - width - theme::SPACE_1;
                point(left.min(most), theme::STRIP_HEIGHT + px(2.))
            }
        };
        let row = Row::Name {
            name,
            detail: detail.into(),
            lines,
        };
        self.show_popup(Anchor::Name(at, width), vec![row], None, window, cx);
    }

    /// The width of the box for a name, and how many lines it takes there.
    fn name_size(name: &SharedString, detail: &str, window: &Window) -> (Pixels, usize) {
        const MOST: usize = 4;
        let theme = Theme::of(window);
        let mut style = window.text_style();
        style.font_family = theme.shape.font.into();
        let inside = NAME_WIDEST - theme::SPACE_3 * 2.;
        let wide = |text: SharedString, size| {
            let run = style.to_run(text.len());
            let line = window.text_system().shape_line(text, size, &[run], None);
            line.width
        };
        let detail = wide(detail.to_owned().into(), theme::TEXT_SMALL);
        let run = style.to_run(name.len());
        let lines = window
            .text_system()
            .shape_text(name.clone(), theme::TEXT, &[run], Some(inside), Some(MOST))
            .map_or(1, |lines| {
                let lines = lines.iter().map(|line| line.wrap_boundaries().len() + 1);
                lines.sum::<usize>().clamp(1, MOST)
            });
        let name = wide(name.clone(), theme::TEXT);
        // Rounding must not break a line that just fits.
        let width = name.max(detail).min(inside) + theme::SPACE_3 * 2. + px(2.);
        (width.ceil().max(px(80.)), lines)
    }

    /// For tests: whether all of the selected tab is seen, and how the tabs are drawn.
    pub fn describe_tabs(&self, window: &Window) -> String {
        let id = self.tabs.active().id;
        let place = self.tab_places.borrow().get(&id.0).copied();
        let size = window.viewport_size();
        let whole = Bounds::new(point(px(0.), px(0.)), size);
        let view = if self.tabs.active().pinned {
            whole
        } else {
            self.tab_scroll.bounds()
        };
        let slack = px(0.6);
        let seen = place.is_some_and(|place| {
            place.size.width > px(20.)
                && place.size.height > px(20.)
                && place.left() >= view.left() - slack
                && place.right() <= view.right() + slack
                && place.top() >= view.top() - slack
                && place.bottom() <= view.bottom() + slack
                && view.right() <= whole.right() + slack
                && view.bottom() <= whole.bottom() + slack
        });
        let scrolled = self.tab_scroll.offset();
        let most = self.tab_scroll.max_offset();
        let wide = place.map_or(0., |place| f32::from(place.size.width));
        format!(
            "selected {} seen {seen} wide {wide:.0} scrolled {:.0} of {:.0} window {:.0} {:.0}",
            id.0,
            -f32::from(scrolled.x + scrolled.y),
            f32::from(most.x + most.y),
            f32::from(size.width),
            f32::from(size.height),
        )
    }
}

fn one_line(text: &str) -> String {
    /// Pages choose their names. Nobody reads more than this.
    const LONGEST: usize = 300;
    let text = text.chars().take(LONGEST);
    text.map(|letter| if letter.is_control() { ' ' } else { letter })
        .collect()
}

/// How strong a letter is that ends so far before the edge. One that the edge would cut is
/// not seen at all. By steps, so that most letters share a run.
fn strength(before_edge: f32) -> f32 {
    let part = (before_edge / NAME_EDGE).clamp(0., 1.);
    (part * 12.).round() / 12.
}

/// One line of text whose end fades out if it does not fit. The letters fade
/// themselves, so it does not matter what is behind them.
pub(super) fn fading(text: &str) -> impl IntoElement {
    let text: SharedString = one_line(text).into();
    let shape = move |bounds: Bounds<Pixels>, window: &mut Window, _: &mut App| {
        let style = window.text_style();
        let size = style.font_size.to_pixels(window.rem_size());
        let run = style.to_run(text.len());
        let line = window
            .text_system()
            .shape_line(text.clone(), size, &[run], None);
        let wide = bounds.size.width;
        if line.width <= wide + px(0.5) {
            return line;
        }
        let end = line.closest_index_for_x(wide + px(8.));
        let shown: SharedString = text[..end].to_owned().into();
        let mut runs: Vec<TextRun> = Vec::new();
        for (at, letter) in shown.char_indices() {
            let after = line.x_for_index(at + letter.len_utf8());
            let part = strength(f32::from(wide - after));
            let mut color = style.color;
            color.a *= part;
            match runs.last_mut() {
                Some(run) if run.color == color => run.len += letter.len_utf8(),
                _ => runs.push(TextRun {
                    color,
                    ..style.to_run(letter.len_utf8())
                }),
            }
        }
        window.text_system().shape_line(shown, size, &runs, None)
    };
    canvas(shape, |bounds, line, window, cx| {
        let mask = gpui::ContentMask { bounds };
        window.with_content_mask(Some(mask), |window| {
            let _ = line.paint(
                bounds.origin,
                bounds.size.height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        });
    })
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every width of a window that can be, and more tabs than anyone has.
    fn all() -> impl Iterator<Item = (f32, usize)> {
        let rooms = (0..90).map(|step| 60. + step as f32 * 29.);
        rooms.flat_map(|room| [1, 2, 3, 5, 8, 13, 25, 40, 120].map(|count| (room, count)))
    }

    #[test]
    fn rows_change_places_only_when_nobody_is_about_to_press_one() {
        let start = Instant::now();
        let at = |milliseconds| start + Duration::from_millis(milliseconds);
        let tabs = |low: &[(u64, bool)]| low.iter().map(|&(id, low)| (TabId(id), low)).collect();
        let mut rows = Rows::default();
        assert_eq!(
            rows.settle(tabs(&[(1, false), (2, true)]), at(0)),
            Settled::Yes
        );

        // Over the rows, for as long as it takes. A new one comes, and a closed one goes.
        (rows.over, rows.moved) = (true, Some(at(0)));
        let woken = [(2, false), (3, true)];
        let wait = Settled::WhenThePointerLeaves;
        assert_eq!(rows.settle(tabs(&woken), at(9000)), wait);
        assert_eq!(rows.low, tabs(&[(2, true), (3, true)]));

        // It has just left, and may come back.
        (rows.over, rows.moved) = (false, Some(at(9000)));
        let rest = Settled::In(Duration::from_millis(500));
        assert_eq!(rows.settle(tabs(&woken), at(10_000)), rest);
        assert!(rows.low[&TabId(2)]);
        assert_eq!(rows.settle(tabs(&woken), at(10_500)), Settled::Yes);
        assert_eq!(rows.low, tabs(&woken));
        // Nothing to wait for.
        rows.moved = Some(at(11_000));
        assert_eq!(rows.settle(tabs(&woken), at(11_001)), Settled::Yes);
    }

    #[test]
    fn no_letter_is_cut_at_the_edge() {
        assert_eq!((strength(-3.), strength(0.5)), (0., 0.));
        assert!(strength(8.) < 0.3 && strength(20.) > 0.5);
        assert_eq!(strength(40.), 1.);
    }

    #[test]
    fn tabs_shrink_before_the_row_scrolls() {
        let few = Strip::new(1100., 4, true);
        assert_eq!((few.selected, few.other), (200., 200.));
        let many = Strip::new(1100., 25, true);
        assert_eq!((many.selected, many.other), (120., 40.));
        assert!(many.length <= 1130.);
        for (room, count) in all() {
            let strip = Strip::new(room, count, true);
            assert!(strip.selected >= strip.other && strip.other >= SMALLEST);
            if strip.length > room {
                let smallest = (strip.selected, strip.other) == (SELECTED, SMALLEST);
                assert!(smallest || count == 1, "{room} {count}: {strip:?}");
            }
        }
    }

    #[test]
    fn the_selected_tab_is_always_all_in_view() {
        for (room, count) in all() {
            let strip = Strip::new(room, count, true);
            for index in 0..count {
                for now in [0., 300., 5000.] {
                    let at = strip.show(now, index, true, false);
                    let left = index as f32 * (strip.other + GAP) - at;
                    let right = left + strip.selected;
                    let name = format!("{room} {count} {index}: {left} to {right} in {strip:?}");
                    assert!(left >= -0.01, "{name}");
                    if strip.view >= strip.selected {
                        assert!(right <= strip.view + 0.01, "{name}");
                    }
                    // Nor under an edge that fades.
                    if strip.view >= strip.selected + EDGE * 2. {
                        assert!(at == 0. || left >= EDGE - 0.01, "{name}");
                        let is_end = at >= strip.length - strip.view - 0.01;
                        assert!(is_end || right <= strip.view - EDGE + 0.01, "{name}");
                    }
                }
            }
        }
    }

    #[test]
    fn it_scrolls_no_farther_than_it_must() {
        let strip = Strip::new(600., 40, true);
        let there = strip.show(200., 8, true, false);
        assert_eq!(there, 200.);
        assert_eq!(strip.show(there, 8, true, false), there);
    }

    #[test]
    fn only_the_user_scrolls_the_selected_tab_away() {
        let around = Around {
            tab: TabId(1),
            index: 4,
            count: 9,
            layout: Layout::Horizontal,
            window: gpui::size(px(900.), px(600.)),
            fullscreen: false,
        };
        let mut follow = Follow::default();
        assert!(follow.see(around) && follow.see(around));
        follow.is_off = true;
        assert!(!follow.see(around));
        let window = gpui::size(px(500.), px(600.));
        for next in [
            Around {
                tab: TabId(2),
                ..around
            },
            Around { index: 3, ..around },
            Around {
                count: 10,
                ..around
            },
            Around {
                layout: Layout::Vertical,
                ..around
            },
            Around { window, ..around },
            Around {
                fullscreen: true,
                ..around
            },
        ] {
            let mut follow = Follow {
                around: Some(around),
                is_off: true,
            };
            assert!(follow.see(next), "{next:?}");
        }
    }

    #[test]
    fn a_name_from_a_page_is_one_line() {
        assert_eq!(one_line("a\nb\rc"), "a b c");
        assert_eq!(one_line(&"é".repeat(5000)).chars().count(), 300);
    }
}
