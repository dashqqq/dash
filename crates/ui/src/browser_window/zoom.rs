//! How large pages are shown. Each site keeps its size, in every tab and after a restart.
//! The engine says nothing when dash itself changes the size, so dash remembers it.

use std::collections::BTreeMap;

use engine::ViewCommand;
use gpui::Context;
use tabs::TabId;

use super::{BrowserWindow, views::site_of};

pub(super) const ZOOMS: &str = "site-zoom";

/// Only sites with another size than usual are in it.
#[derive(Default)]
pub(super) struct Zooms(BTreeMap<String, f64>);

impl Zooms {
    /// From lines like "150 example.com".
    pub fn read(text: &str) -> Self {
        let line = |line: &str| {
            let (percent, site) = line.split_once(' ')?;
            let percent = percent.parse::<u16>().ok()?;
            let fits = (25..=500).contains(&percent) && percent != 100 && !site.is_empty();
            fits.then(|| (site.to_owned(), f64::from(percent) / 100.))
        };
        Self(text.lines().filter_map(line).take(Self::MOST).collect())
    }

    const MOST: usize = 2000;

    fn write(&self) -> String {
        let lines = self.0.iter();
        let lines = lines.map(|(site, zoom)| format!("{:.0} {site}\n", zoom * 100.));
        lines.collect()
    }

    pub fn of(&self, url: &str) -> f64 {
        self.0.get(site_of(url)).copied().unwrap_or(1.)
    }

    /// Returns whether that is new.
    fn set(&mut self, url: &str, zoom: f64) -> bool {
        let site = site_of(url);
        if site.is_empty() || (self.of(url) - zoom).abs() < 0.001 {
            return false;
        }
        if (zoom - 1.).abs() < 0.001 {
            self.0.remove(site);
        } else if self.0.len() < Self::MOST || self.0.contains_key(site) {
            self.0.insert(site.to_owned(), zoom);
        }
        true
    }
}

impl BrowserWindow {
    /// The user wants this page larger or smaller, and with it all pages of its site.
    pub(super) fn zoom_site(&mut self, id: TabId, zoom: f64, cx: &mut Context<Self>) {
        let Some(url) = self.tabs.get(id).map(|tab| tab.url.clone()) else {
            return;
        };
        if self.zooms.set(&url, zoom) {
            self.save_setting(ZOOMS, self.zooms.write());
        }
        self.show_zoom(id, zoom, cx);
        let site = site_of(&url);
        let others = self.tabs.list().iter();
        let others = others.filter(|tab| tab.id != id && !site.is_empty());
        let others = others.filter(|tab| site_of(&tab.url) == site);
        let others: Vec<_> = others.map(|tab| tab.id).collect();
        for other in others {
            self.show_zoom(other, zoom, cx);
        }
    }

    fn show_zoom(&mut self, id: TabId, zoom: f64, cx: &mut Context<Self>) {
        let Some(live) = self.live.get_mut(&id) else {
            return;
        };
        if live.zoom != zoom {
            live.zoom = zoom;
            self.command_page(id, ViewCommand::SetZoom(zoom));
        }
        if self.tabs.active().id == id {
            self.zoom_changed(zoom, cx);
        }
    }

    /// Another page has arrived, perhaps of another site.
    pub(super) fn zoom_as_known(&mut self, id: TabId, url: &str, cx: &mut Context<Self>) {
        if !site_of(url).is_empty() {
            self.show_zoom(id, self.zooms.of(url), cx);
        }
    }

    /// The user turned the wheel with Ctrl, or pinched. The engine forgets that with the
    /// next page, unless dash asks for the same size.
    pub(super) fn page_zoomed(&mut self, id: TabId, zoom: f64, cx: &mut Context<Self>) {
        let zoom = (zoom * 100.).round() / 100.;
        let known = self.live.get(&id).map(|live| live.zoom);
        if known.is_none_or(|known| (known - zoom).abs() < 0.005) {
            return;
        }
        self.zoom_site(id, zoom, cx);
    }

    /// The list says where the user has been.
    pub(super) fn forget_zooms(&mut self, of: impl Fn(&str) -> bool) {
        let before = self.zooms.0.len();
        self.zooms.0.retain(|site, _| !of(site));
        if self.zooms.0.len() != before {
            self.save_setting(ZOOMS, self.zooms.write());
        }
    }

    pub(super) fn zoom_now(&self) -> f64 {
        self.active_live().map_or(1., |live| live.zoom) * 100.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_kept_for_each_site() {
        let mut zooms = Zooms::read("150 example.com\n33 a.org:81\nx y\n100 no\n900 b.org\n");
        assert_eq!(zooms.of("https://www.example.com/a?b"), 1.5);
        assert_eq!(zooms.of("http://a.org:81/"), 0.33);
        assert_eq!(zooms.of("https://b.org/"), 1.);
        assert!(zooms.set("https://b.org/x", 5.) && !zooms.set("https://b.org/y", 5.));
        assert!(zooms.set("https://example.com/", 1.));
        assert_eq!(zooms.write(), "33 a.org:81\n500 b.org\n");
        assert!(!zooms.set("about:blank", 2.));
        assert_eq!(Zooms::read(&zooms.write()).of("https://b.org"), 5.);
    }
}
