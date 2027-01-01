//! The page of a tab that has no address yet: a search box, and the sites visited
//! most according to the history on this PC. Nothing is loaded for it.

use std::{collections::HashMap, sync::Arc};

use gpui::{
    AnyElement, Bounds, Context, Image, ImageFormat, Pixels, Role, Window, div, img, point,
    prelude::*, px, size,
};
use storage::Site;

use super::{BrowserWindow, company::Stage, geometry::Layout, views::letter_tile};
use crate::{
    controls::{hero, quiet_button, small_button},
    icons,
    motion::{self, surface},
    scene::scene,
    site_icon::SiteIcon,
    site_name::site_name,
    theme::{self, Theme},
    until_free,
};

const COLUMNS: usize = 4;
pub(super) const SITES: usize = 2 * COLUMNS;

const TITLE_HEIGHT: Pixels = px(48.);
const SEARCH_HEIGHT: Pixels = px(52.);
/// Between the search box and the sites.
const BELOW_SEARCH: Pixels = px(20.);
const SITE_HEIGHT: Pixels = px(104.);
const SITE_ICON: Pixels = px(42.);
/// The words for a window without sites, and the button for those that were removed.
const NOTE_HEIGHT: Pixels = px(72.);
const RESTORE_HEIGHT: Pixels = px(40.);
const WIDEST: Pixels = px(640.);
/// The companion is up to this wide.
const COMPANION: Pixels = px(170.);

/// About as wide as the title is drawn, and some room. The companion never stands on it.
fn title_width(words: &str, theme: &Theme) -> Pixels {
    let letter = if theme.shape.pixels { 30. } else { 22. };
    px(letter * words.chars().count() as f32) + theme::SPACE_3
}

fn heading(private: bool) -> &'static str {
    if private {
        "Private window"
    } else {
        "Where to?"
    }
}
/// From the group to the edge of the panel below it, where the desktop shows through.
const PANEL_EDGE: Pixels = px(28.);

/// The title, the search box and the sites are one group in the middle of the page area.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    left: Pixels,
    top: Pixels,
    width: Pixels,
    height: Pixels,
    /// How many rows of sites there is room for.
    rows: usize,
}

impl Place {
    /// `rows` is how many are wanted, and `below` the height of what follows them.
    fn in_area(width: Pixels, height: Pixels, rows: usize, below: Pixels) -> Self {
        let wide = (width - theme::SPACE_5 * 2.).clamp(px(160.), WIDEST);
        let head = TITLE_HEIGHT + theme::SPACE_3 + SEARCH_HEIGHT;
        let high = |rows: usize| {
            let gaps = theme::SPACE_2 * rows.saturating_sub(1) as f32;
            head + BELOW_SEARCH + SITE_HEIGHT * rows as f32 + gaps + below
        };
        let rows = (0..=rows)
            .rev()
            .find(|&rows| high(rows) + theme::SPACE_3 * 2. <= height)
            .unwrap_or(0);
        Self {
            left: (width - wide) / 2.,
            top: ((height - high(rows)) / 2.).max(theme::SPACE_3),
            width: wide,
            height: high(rows),
            rows,
        }
    }

    fn tile(&self) -> Pixels {
        (self.width - theme::SPACE_2 * (COLUMNS - 1) as f32) / COLUMNS as f32
    }

    /// One to three sites are in the middle. With a second row, the columns matter more.
    fn tile_left(&self, column: usize, count: usize, is_alone: bool) -> Pixels {
        let step = self.tile() + theme::SPACE_2;
        let free = if is_alone { COLUMNS - count } else { 0 };
        step * column as f32 + step * free as f32 / 2.
    }

    fn search_top(&self) -> Pixels {
        self.top + TITLE_HEIGHT + theme::SPACE_3
    }
}

/// The companion is never higher than this many of its own pixels.
pub(super) const HIGH: f32 = 31.;

/// How large the companion is where it has this much room, if it fits there at all.
pub(super) fn stage_dot(width: Pixels, above: Pixels) -> Option<f32> {
    if width < px(460.) {
        return None;
    }
    [5., 4.].into_iter().find(|dot| above >= px(dot * HIGH))
}

impl BrowserWindow {
    pub(super) fn is_new_tab(&self) -> bool {
        self.tabs.active().url.is_empty() && self.screen().is_none()
    }

    pub(super) fn load_sites(&self, cx: &mut Context<Self>) {
        let answer = self.store.top_sites(SITES);
        let main = self.handle;
        cx.spawn(async move |this, cx| {
            let Ok(sites) = answer.await else { return };
            until_free(main, cx).await;
            let known = this.update(cx, |this, cx| {
                let known = this.sites == sites;
                if !known {
                    this.sites = sites.clone();
                    cx.notify();
                }
                (known, cx.svg_renderer())
            });
            let Ok((false, renderer)) = known else { return };
            let icons = cx.background_spawn(async move {
                let icons = sites.list.into_iter().filter_map(|site| {
                    let png = site.icon?.to_vec();
                    let image = Arc::new(Image::from_bytes(ImageFormat::Png, png));
                    let pixels = image.to_image_data(renderer.clone()).ok()?;
                    Some((site.host, SiteIcon::new(image, pixels.as_bytes(0)?)))
                });
                icons.collect::<HashMap<_, _>>()
            });
            let icons = icons.await;
            until_free(main, cx).await;
            let _ = this.update(cx, |this, cx| {
                this.site_icons = icons;
                cx.notify();
            });
        })
        .detach();
    }

    /// Looks for the icons of tabs that have none of their own yet. A private window
    /// leaves nothing on the disk, and asks for nothing from it.
    pub(super) fn load_tab_icons(&mut self, cx: &mut Context<Self>) {
        if self.private {
            return;
        }
        let mut wanted = Vec::new();
        for tab in self.tabs.list() {
            let has_one = self.live.contains_key(&tab.id) || self.resting.contains_key(&tab.id);
            let site = super::views::site_of(&tab.url);
            if !has_one && !site.is_empty() && !self.tab_icons.contains_key(site) {
                self.tab_icons.insert(site.to_owned(), None);
                wanted.push(site.to_owned());
            }
        }
        if !wanted.is_empty() {
            self.load_icons(wanted, cx, |this, icons| this.tab_icons.extend(icons));
        }
    }

    /// The saved icons of these sites.
    pub(super) fn load_icons(
        &self,
        wanted: Vec<String>,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Vec<(String, Option<SiteIcon>)>) + 'static,
    ) {
        let answer = self.store.icons(wanted);
        let (main, renderer) = (self.handle, cx.svg_renderer());
        cx.spawn(async move |this, cx| {
            let Ok(found) = answer.await else { return };
            let look = cx.background_spawn(async move {
                let icons = found.into_iter().filter_map(|(site, png)| {
                    let image = Arc::new(Image::from_bytes(ImageFormat::Png, png));
                    let pixels = image.to_image_data(renderer.clone()).ok()?;
                    Some((site, Some(SiteIcon::new(image, pixels.as_bytes(0)?))))
                });
                icons.collect::<Vec<_>>()
            });
            let icons = look.await;
            until_free(main, cx).await;
            let _ = this.update(cx, |this, cx| {
                then(this, icons);
                cx.notify();
            });
        })
        .detach();
    }

    /// Whether a scene lies behind this page: not in high contrast or in private.
    pub(super) fn has_scene(&self, theme: &Theme) -> bool {
        self.may_have_scenes(theme) && self.is_new_tab()
    }

    pub(super) fn may_have_scenes(&self, theme: &Theme) -> bool {
        !self.private && !theme.is_high_contrast() && self.choices.scenes
    }

    /// What is behind the window is the scene of this theme.
    pub(super) fn shows_desktop(&self, theme: &Theme) -> bool {
        theme.is_glass() && self.has_scene(theme) && !self.is_fullscreen()
    }

    pub(super) fn pin_site(&mut self, site: &Site, cx: &mut Context<Self>) {
        self.store.pin_site(site.clone(), !site.pinned);
        self.load_sites(cx);
    }

    pub(super) fn hide_site(&mut self, site: &Site, cx: &mut Context<Self>) {
        self.store.hide_site(site.clone());
        self.load_sites(cx);
    }

    fn site_tile(
        &self,
        index: usize,
        site: &Site,
        // How many there are in its row, and whether that is the only one.
        (count, is_alone): (usize, bool),
        place: Place,
        theme: &'static Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let name = Self::name_of(site);
        // Two that are called the same are told apart by their addresses.
        let name = match self
            .sites
            .list
            .iter()
            .filter(|it| Self::name_of(it) == name)
            .count()
        {
            0 | 1 => name,
            _ => site.host.clone(),
        };
        // The middle of its picture, for the companion to look at.
        let (left, top) = self.page_origin();
        let (row, column) = (index / COLUMNS, index % COLUMNS);
        let wide = place.tile();
        let middle = point(
            left + place.left + place.tile_left(column, count, is_alone) + wide / 2.,
            top + place.search_top()
                + SEARCH_HEIGHT
                + BELOW_SEARCH
                + (SITE_HEIGHT + theme::SPACE_2) * row as f32
                + SITE_HEIGHT * 0.4,
        );
        let url = site.url.clone();
        let (pin, hide) = (site.clone(), site.clone());
        let pinned = site.pinned;
        let small = |button: gpui::Stateful<gpui::Div>| {
            button
                .absolute()
                .top(theme::SPACE_1)
                .group_hover("site", |button| button.opacity(1.))
                .focus_visible(|button| button.opacity(1.).border_color(theme.accent))
        };
        let pin_label = if pinned { "Unpin" } else { "Pin" };
        let pin = small(small_button("pin", icons::PIN, pin_label, theme))
            .aria_label(format!("{pin_label} {name}"))
            .left(theme::SPACE_1)
            .when(!pinned, |button| button.opacity(0.))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.pin_site(&pin, cx);
            }));
        let hide = small(small_button("hide", icons::CLOSE, "Remove", theme))
            .aria_label(format!("Remove {name}"))
            .right(theme::SPACE_1)
            .opacity(0.)
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.hide_site(&hide, cx);
            }));
        div()
            .id(("site", index))
            .group("site")
            .relative()
            .role(Role::Link)
            .aria_label(format!("{name}, {}", site.host))
            .w(wide)
            .flex_none()
            .h(SITE_HEIGHT)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(theme::SPACE_2)
            .rounded(theme.shape.radius)
            .tab_index(0)
            .border_2()
            .border_color(gpui::transparent_black())
            .focus_visible(|site| site.border_color(theme.accent))
            .child(surface(theme.hover, theme.selected, theme.shape.radius).grow(px(2.)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open(url.clone(), window, cx);
            }))
            .on_hover(cx.listener(move |this, over: &bool, window, cx| {
                this.companion_watches(over.then_some(middle), window, cx);
            }))
            .child(self.site_picture(site, theme))
            .child(div().max_w_full().px(theme::SPACE_1).truncate().child(name))
            .child(pin)
            .child(hide)
    }

    /// Its icon on a quiet tile, or the first letter of its name.
    fn site_picture(&self, site: &Site, theme: &'static Theme) -> gpui::Div {
        let Some(icon) = self.site_icons.get(&site.host) else {
            return letter_tile(&site.url, SITE_ICON)
                .rounded(theme.shape.radius)
                .text_size(px(18.));
        };
        div()
            .relative()
            .size(SITE_ICON)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.shape.radius)
            .bg(icon.plate(theme).unwrap_or(theme.raised))
            .border(theme.shape.edge)
            .border_color(theme.border)
            .child(img(icon.image.clone()).size(icon.side(px(24.))))
    }

    fn new_tab_place(&self, window: &Window) -> Place {
        let area = self.page_area(window);
        let rows = self.sites.list.len().div_ceil(COLUMNS);
        let below = match (rows, self.sites.hidden) {
            (0, false) => NOTE_HEIGHT,
            (0, true) => NOTE_HEIGHT + RESTORE_HEIGHT,
            (_, true) => RESTORE_HEIGHT,
            (_, false) => px(0.),
        };
        Place::in_area(area.0, area.1, rows, below)
    }

    pub(super) fn page_area(&self, window: &Window) -> (Pixels, Pixels) {
        let (left, top) = self.page_origin();
        let (right, bottom) = self.page_margins();
        let size = window.viewport_size();
        (size.width - left - right, size.height - top - bottom)
    }

    fn name_of(site: &Site) -> String {
        site_name(&site.host, &site.titles, site.home.as_deref())
    }

    /// Where the companion is drawn large: on the search box, or on the panel of the
    /// first steps.
    pub(super) fn stage(&self, window: &Window) -> Option<Stage> {
        if !self.is_new_tab() || self.is_fullscreen() || !self.companion_is_free() {
            return None;
        }
        let (left, top) = self.page_origin();
        if self.shows_welcome() {
            let panel = self.welcome_place(window);
            return Some(Stage {
                left: left + panel.left,
                ground: top + panel.top,
                width: panel.width,
                dot: panel.dot?,
            });
        }
        let place = self.new_tab_place(window);
        let title = title_width(heading(self.private), Theme::of(window));
        let width = place.width - title;
        if width < COMPANION {
            return None;
        }
        Some(Stage {
            left: left + place.left + title,
            ground: top + place.search_top(),
            width,
            dot: stage_dot(place.width, place.search_top())?,
        })
    }

    /// The left, bottom and width of the search box, in the window. The list of
    /// suggestions lines up with it in another window.
    pub(super) fn search_box(&self, window: &Window) -> (Pixels, Pixels, Pixels) {
        let (left, top) = self.page_origin();
        let place = self.new_tab_place(window);
        let bottom = top + place.search_top() + SEARCH_HEIGHT;
        (left + place.left, bottom, place.width)
    }

    pub(super) fn new_tab_page(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let round = match self.layout {
            Layout::Vertical if !self.is_fullscreen() => theme.shape.large,
            _ => px(0.),
        };
        let picture = self.has_scene(theme).then(|| {
            let group = if self.shows_welcome() {
                // Nothing can be seen through it, so hills may go on behind it.
                let panel = self.welcome_place(window);
                let half = size(panel.width, panel.height / 2.);
                Bounds::new(point(panel.left, panel.top), half)
            } else {
                let place = self.new_tab_place(window);
                Bounds::new(
                    point(place.left, place.top),
                    size(place.width, place.height),
                )
            };
            let who = self.company.it.as_ref();
            let who = who.map(|it| (it.kind, self.coat_of(it.kind)));
            let place = self.new_tab_place(window);
            // The companion and the picture are made of the same pixels.
            let dot = stage_dot(place.width, place.search_top()).unwrap_or(4.);
            scene(self.choices.looks.look, theme, round, group, who, dot)
        });
        let page = div()
            .id("new-tab-page")
            .relative()
            .size_full()
            .overflow_hidden()
            .children(picture);
        if self.shows_welcome() {
            return page
                .child(self.welcome(theme, window, cx))
                .into_any_element();
        }
        let place = self.new_tab_place(window);
        let focused = self.search_focused(window, cx);
        // Not the color of the page, so that it is seen as a field.
        let field = if theme.is_dark() {
            theme.chrome
        } else {
            theme.raised
        };
        let field = theme::over(field, theme.page);
        let ring = motion::to(window, "search", f32::from(focused), motion::TOUCH);
        let heading = heading(self.private);
        let note = if self.private {
            "Pages, searches, cookies and typed text are forgotten when the last private \
                 window closes. Files you download stay on this PC. Your network, the \
                 sites you visit and Microsoft's SmartScreen can still see where you go."
        } else {
            "Sites you visit often will appear here."
        };
        let is_alone = self.sites.list.len() <= COLUMNS;
        let rows = self.sites.list.chunks(COLUMNS).take(place.rows).enumerate();
        let rows = rows.map(|(row, sites)| {
            let tiles = sites.iter().enumerate();
            let tiles = tiles
                .map(|(column, site)| {
                    let index = row * COLUMNS + column;
                    self.site_tile(index, site, (sites.len(), is_alone), place, theme, cx)
                })
                .collect::<Vec<_>>();
            div()
                .flex()
                .when(is_alone, |row| row.justify_center())
                .gap(theme::SPACE_2)
                .children(tiles)
        });
        let rows: Vec<_> = rows.collect();
        let restore = self.sites.hidden.then(|| {
            div().flex().justify_center().mt(theme::SPACE_2).child(
                quiet_button("show-hidden", "Show removed sites", theme)
                    .text_size(theme::TEXT_SMALL)
                    .on_click(Self::on_click(cx, |this, _, cx| {
                        this.store.show_hidden_sites();
                        this.load_sites(cx);
                    })),
            )
        });
        let hint = self.sites.list.is_empty().then(|| {
            div()
                .h(NOTE_HEIGHT)
                .text_center()
                .text_color(theme.muted)
                .child(note)
        });
        let shares_room = self.stage(window).is_some();
        let panel = self.shows_desktop(theme).then(|| {
            // A narrow window shows the desktop beside it too.
            let side = PANEL_EDGE.min(place.left - theme::SPACE_2);
            div()
                .absolute()
                .left(place.left - side)
                .top(place.top - PANEL_EDGE)
                .w(place.width + side * 2.)
                .h(place.height + PANEL_EDGE * 2.)
                .rounded(theme.shape.large * 1.6)
                .bg(theme.chrome)
        });
        page.children(panel)
            .child(
                div()
                    .absolute()
                    .left(place.left)
                    .top(place.top)
                    .w(place.width)
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(TITLE_HEIGHT)
                            .flex()
                            .items_center()
                            .when(!shares_room, |title| title.justify_center())
                            .child(hero(heading, theme)),
                    )
                    .child(
                        div()
                            .h(SEARCH_HEIGHT)
                            .mt(theme::SPACE_3)
                            .mb(BELOW_SEARCH)
                            .pl(px(12.))
                            .pr(px(18.))
                            .flex()
                            .items_center()
                            .gap(theme::SPACE_2)
                            .rounded(theme.shape.large)
                            .bg(field)
                            .border_2()
                            .border_color(theme::mix(theme.border, theme.accent, ring))
                            .text_size(px(16.))
                            .child(self.engine_button(
                                "engine-search",
                                theme,
                                cx,
                                |this, window| {
                                    let (left, bottom, _) = this.search_box(window);
                                    point(left, bottom + theme::SPACE_1)
                                },
                            ))
                            .child(div().flex_1().min_w_0().child(self.search.clone())),
                    )
                    .child(div().flex().flex_col().gap(theme::SPACE_2).children(rows))
                    .children(hint)
                    .children(restore),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_group_is_in_the_middle_of_small_and_large_windows() {
        for (width, height, rows) in [
            (300., 200., 0),
            (560., 360., 1),
            (900., 700., 2),
            (2400., 1300., 2),
        ] {
            let place = Place::in_area(px(width), px(height), 2, px(0.));
            assert_eq!(place.rows, rows, "{height}");
            assert!((place.left * 2. + place.width - px(width)).abs() < px(1.));
            assert!(place.search_top() + SEARCH_HEIGHT < px(height));
            if rows > 0 {
                assert!((place.top * 2. + place.height - px(height)).abs() < px(1.));
            }
        }
    }

    #[test]
    fn a_few_sites_are_in_the_middle() {
        let place = Place::in_area(px(1000.), px(800.), 1, px(0.));
        for count in 1..=COLUMNS {
            let left = place.tile_left(0, count, true);
            let right = place.tile_left(count - 1, count, true) + place.tile();
            assert!((left + right - place.width).abs() < px(0.1), "{count}");
        }
        assert_eq!(place.tile_left(0, 1, false), px(0.));
    }

    #[test]
    fn the_companion_is_only_there_if_it_fits() {
        assert_eq!(stage_dot(px(640.), px(240.)), Some(5.));
        assert_eq!(stage_dot(px(640.), px(130.)), Some(4.));
        assert_eq!(stage_dot(px(640.), px(100.)), None);
        assert_eq!(stage_dot(px(300.), px(240.)), None);
    }
}
