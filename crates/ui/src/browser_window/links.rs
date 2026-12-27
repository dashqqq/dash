//! "Download links on this page": what a page links to, with ticks and filters. The files then
//! go through the same queue as every other download.

use std::{ops::Range, time::Duration};

use engine::{FileKind, PageLink, ViewCommand};
use gpui::{AnyElement, Context, Role, SharedString, Toggled, Window, div, prelude::*, px};
use tabs::{Page, TabId};

use super::{BrowserEvent, BrowserWindow, library, library::Screen, tab_label};
use crate::{
    address::host_in,
    controls::{icon, main_button, text_button},
    icons,
    motion::surface,
    theme::{self, Theme},
    until_free,
};

/// A page that has not answered by then will not.
const PATIENCE: Duration = Duration::from_secs(6);
const LONGEST: usize = 120;

pub(super) struct Link {
    url: String,
    /// Of the file, as far as the address says.
    name: String,
    words: String,
    kind: Option<FileKind>,
    is_file: bool,
    on: bool,
}

/// Which links are listed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shown {
    #[default]
    Files,
    Kind(FileKind),
    /// Most of them are pages, but not all.
    Others,
}

pub(super) enum State {
    Asking,
    Silent,
    Known(Vec<Link>),
}

pub(super) struct Links {
    tab: TabId,
    title: SharedString,
    state: State,
    shown: Shown,
    /// So many were just put into the queue.
    added: usize,
}

impl Link {
    fn new(link: PageLink) -> Self {
        let name = file_name(&link.url);
        let kind = FileKind::of(&name);
        let words = clean(&link.words);
        Self {
            name: match name.is_empty() {
                false => name,
                true if !words.is_empty() => words.clone(),
                true => host_in(&link.url).to_owned(),
            },
            is_file: link.is_file || kind.is_some(),
            url: link.url,
            words,
            kind,
            on: false,
        }
    }

    fn fits(&self, shown: Shown, search: &str) -> bool {
        let belongs = match shown {
            Shown::Files => self.is_file,
            Shown::Kind(kind) => self.kind == Some(kind),
            Shown::Others => !self.is_file,
        };
        let has = |word: &str| {
            let word = word.to_lowercase();
            [&self.name, &self.words, &self.url]
                .iter()
                .any(|text| text.to_lowercase().contains(&word))
        };
        belongs && search.split_whitespace().all(has)
    }
}

/// Text of a page, without what could make it look like something else.
fn clean(text: &str) -> String {
    let hidden = |letter: char| {
        letter.is_control()
            || matches!(letter, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}')
    };
    let text = text.chars().filter(|&letter| !hidden(letter));
    text.take(LONGEST).collect()
}

/// The last part of the path, without the marks for special letters.
fn file_name(url: &str) -> String {
    let rest = url.split_once("://").map_or("", |(_, rest)| rest);
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    let name = path.split_once('/').map_or("", |(_, path)| path);
    let name = name.rsplit('/').next().unwrap_or_default();
    let mut bytes = Vec::new();
    let mut rest = name.as_bytes();
    while let Some((&byte, more)) = rest.split_first() {
        let digit = |at: usize| (*more.get(at)? as char).to_digit(16);
        if byte == b'%'
            && let (Some(high), Some(low)) = (digit(0), digit(1))
        {
            bytes.push((high * 16 + low) as u8);
            rest = &more[2..];
        } else {
            bytes.push(byte);
            rest = more;
        }
    }
    let name = clean(&String::from_utf8_lossy(&bytes));
    // It becomes the name of a row, which ends at the last of these.
    name.replace(['\\', '/'], "_")
}

impl Links {
    fn list(&self) -> &[Link] {
        match &self.state {
            State::Known(list) => list,
            _ => &[],
        }
    }

    fn list_mut(&mut self) -> &mut [Link] {
        match &mut self.state {
            State::Known(list) => list,
            _ => &mut [],
        }
    }

    /// The numbers of those on screen.
    fn lines(&self, search: &str) -> Vec<usize> {
        let list = self.list().iter().enumerate();
        list.filter(|(_, link)| link.fits(self.shown, search))
            .map(|(at, _)| at)
            .collect()
    }

    fn chosen(&self) -> usize {
        self.list().iter().filter(|link| link.on).count()
    }

    /// What to say in place of a list.
    pub fn nothing(&self, searches: bool) -> &'static str {
        match self.state {
            State::Asking => "Reading the page…",
            State::Silent => {
                "The page does not answer. Go back to it, reload it, and try once more."
            }
            State::Known(_) if searches => "No link matches.",
            State::Known(ref list) if list.is_empty() => "This page has no links.",
            State::Known(_) => {
                "No link here says that it leads to a file. Look under \"Other links\"."
            }
        }
    }
}

impl BrowserWindow {
    /// For the selected tab.
    pub(super) fn show_links(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hide_popup(cx);
        let tab = self.tabs.active();
        if tab.page != Page::Loaded || self.problem().is_some() {
            return;
        }
        let (id, title) = (tab.id, tab_label(tab).to_owned().into());
        self.links = Some(Links {
            tab: id,
            title,
            state: State::Asking,
            shown: Shown::Files,
            added: 0,
        });
        self.command_active(ViewCommand::ReadLinks);
        self.library
            .search
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.open_screen(Screen::Links, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(PATIENCE).await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(links) = &mut this.links
                    && links.tab == id
                    && matches!(links.state, State::Asking)
                {
                    links.state = State::Silent;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn links_read(
        &mut self,
        tab: TabId,
        found: Option<Vec<PageLink>>,
        cx: &mut Context<Self>,
    ) {
        let Some(links) = self.links.as_mut().filter(|links| links.tab == tab) else {
            return;
        };
        if matches!(links.state, State::Known(_)) {
            return;
        }
        links.state = match found {
            Some(found) => State::Known(found.into_iter().map(Link::new).collect()),
            None => State::Silent,
        };
        self.say_links(cx);
        cx.notify();
    }

    fn say_links(&self, cx: &mut Context<Self>) {
        if let Some(links) = &self.links {
            let search = self.library.search.read(cx).text();
            let (shown, on) = (links.lines(search).len(), links.chosen());
            let all = links.list().len();
            cx.emit(BrowserEvent::Links(format!(
                "{shown} of {all}, {on} chosen"
            )));
        }
    }

    pub(super) fn link_count(&self, search: &str) -> usize {
        let count = |links: &Links| links.lines(search).len();
        self.links.as_ref().map_or(0, count)
    }

    pub(super) fn filter_links(&mut self, shown: Shown, cx: &mut Context<Self>) {
        if let Some(links) = &mut self.links {
            links.shown = shown;
        }
        self.library_edited(cx);
        self.say_links(cx);
    }

    /// Ticks this line, or takes the tick away.
    pub(super) fn tick_link(&mut self, line: usize, cx: &mut Context<Self>) {
        let search = self.library.search.read(cx).text().to_owned();
        if let Some(links) = &mut self.links
            && let Some(&at) = links.lines(&search).get(line)
        {
            links.added = 0;
            let link = &mut links.list_mut()[at];
            link.on = !link.on;
        }
        self.say_links(cx);
        cx.notify();
    }

    /// All that are on screen, or none of them if they are ticked.
    pub(super) fn tick_links(&mut self, cx: &mut Context<Self>) {
        let search = self.library.search.read(cx).text().to_owned();
        if let Some(links) = &mut self.links {
            links.added = 0;
            let lines = links.lines(&search);
            let list = links.list_mut();
            let on = !lines.iter().all(|&at| list[at].on);
            for at in lines {
                list[at].on = on;
            }
        }
        self.say_links(cx);
        cx.notify();
    }

    pub(super) fn download_links(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(links) = &mut self.links else { return };
        let ticked = links.list_mut().iter_mut().filter(|link| link.on);
        let wanted = ticked.map(|link| {
            link.on = false;
            (link.url.clone(), link.name.clone())
        });
        let wanted: Vec<_> = wanted.collect();
        links.added = wanted.len();
        let tab = links.tab;
        let page = self.live.get(&tab).map(|live| live.arrived.clone());
        self.queue_downloads(wanted, &page.unwrap_or_default(), window, cx);
        self.say_links(cx);
        cx.notify();
    }

    /// Below the search box: what to list, and what to do with it.
    pub(super) fn links_bar(&self, theme: &'static Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(links) = &self.links else {
            return div().into_any_element();
        };
        let search = self.library.search.read(cx).text().to_owned();
        let count = |shown| {
            let list = links.list().iter();
            list.filter(|link| link.fits(shown, "")).count()
        };
        let mut kinds = vec![(Shown::Files, "All files")];
        kinds.extend(FileKind::ALL.map(|kind| (Shown::Kind(kind), kind.name())));
        kinds.push((Shown::Others, "Other links"));
        let kinds = kinds
            .into_iter()
            .enumerate()
            .filter_map(|(index, (shown, name))| {
                let count = count(shown);
                let chosen = links.shown == shown;
                if count == 0 && !chosen && shown != Shown::Files {
                    return None;
                }
                let label = format!("{name}  {count}");
                Some(
                    text_button("links-of", label, theme)
                        .id(("links-of", index))
                        .role(Role::RadioButton)
                        .aria_label(format!("Show: {name}, {count}"))
                        .aria_selected(chosen)
                        .when(chosen, |it| it.bg(theme.accent).text_color(theme.on_accent))
                        .on_click(Self::on_click(cx, move |this, _, cx| {
                            this.filter_links(shown, cx);
                        })),
                )
            });
        let kinds: Vec<_> = kinds.collect();
        let lines = links.lines(&search);
        let all = !lines.is_empty() && lines.iter().all(|&at| links.list()[at].on);
        let chosen = links.chosen();
        let files = |count: usize| match count {
            1 => "1 file".to_owned(),
            _ => format!("{count} files"),
        };
        let says = match (links.added, chosen) {
            (0, 0) => "Tick what you want to download.".to_owned(),
            (0, _) => String::new(),
            (added, _) => format!("Added {} to your downloads.", files(added)),
        };
        let known = matches!(links.state, State::Known(_));
        div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(theme::SPACE_3)
            .child(
                div()
                    .truncate()
                    .text_color(theme.muted)
                    .child(format!("On \"{}\"", links.title)),
            )
            .when(known, |bar| {
                bar.child(div().flex().flex_wrap().gap(theme::SPACE_2).children(kinds))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .min_h(theme::CONTROL)
                            .gap(theme::SPACE_3)
                            .when(!lines.is_empty(), |row| {
                                let label = match all {
                                    true => "Untick all".to_owned(),
                                    false => format!("Tick all {}", lines.len()),
                                };
                                row.child(text_button("tick-all", label, theme).on_click(
                                    Self::on_click(cx, |this, _, cx| this.tick_links(cx)),
                                ))
                            })
                            .when(chosen > 0, |row| {
                                let label = format!("Download {}", files(chosen));
                                row.child(main_button("download-links", label, theme).on_click(
                                    Self::on_click(cx, |this, window, cx| {
                                        this.download_links(window, cx);
                                    }),
                                ))
                            })
                            .child(
                                div()
                                    .id("links-note")
                                    .role(Role::Status)
                                    .aria_label(says.clone())
                                    .text_color(theme.muted)
                                    .child(says),
                            ),
                    )
            })
            .into_any_element()
    }

    pub(super) fn link_lines(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = Theme::of(window);
        let search = self.library.search.read(cx).text().to_owned();
        let Some(links) = &self.links else {
            return Vec::new();
        };
        let lines = links.lines(&search);
        let shown = lines.get(range.clone()).unwrap_or_default();
        let lines = shown.iter().zip(range).map(|(&at, line)| {
            let link = &links.list()[at];
            let host = host_in(&link.url).to_owned();
            let about = match link.words.is_empty() || link.words == link.name {
                true => host.clone(),
                false => format!("{}  ·  {host}", link.words),
            };
            let tick = div()
                .size(px(18.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme.shape.small.min(px(5.)))
                .border_1()
                .border_color(if link.on { theme.accent } else { theme.muted })
                .when(link.on, |it| {
                    it.bg(theme.accent)
                        .child(icon(icons::CHECK, theme.on_accent))
                });
            let row = div()
                .id(("link", line))
                .role(Role::CheckBox)
                .aria_label(format!("{}, from {host}", link.name))
                .aria_toggled(if link.on {
                    Toggled::True
                } else {
                    Toggled::False
                })
                .w_full()
                .h(library::LINE)
                .px(theme::SPACE_2)
                .flex()
                .items_center()
                .gap(theme::SPACE_3)
                .relative()
                .rounded(theme.shape.radius)
                .child(surface(theme.hover, theme.selected, theme.shape.radius))
                .child(tick)
                .child(
                    div()
                        .max_w(gpui::relative(0.6))
                        .truncate()
                        .child(link.name.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(theme::TEXT_SMALL)
                        .text_color(theme.muted)
                        .child(about),
                )
                .on_click(Self::on_click(cx, move |this, _, cx| {
                    this.tick_link(line, cx);
                }));
            library::mark(row, self.is_marked(line, window, cx), theme).into_any_element()
        });
        lines.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_names_the_file() {
        for (url, name) in [
            ("https://a.example/b/My%20Film.mp4?x=/y.zip", "My Film.mp4"),
            ("https://a.example/", ""),
            ("https://a.example", ""),
            ("https://a.example/100%", "100%"),
            ("https://a.example/a%2f..%5cb.exe", "a_.._b.exe"),
            // It would read "exe.jpg" with these letters.
            ("https://a.example/a%E2%80%AEgpj.exe", "agpj.exe"),
        ] {
            assert_eq!(file_name(url), name, "{url}");
        }
    }

    #[test]
    fn links_are_sorted_out() {
        let link = |url: &str, is_file| {
            Link::new(PageLink {
                url: url.into(),
                words: "Get it".into(),
                is_file,
            })
        };
        let picture = link("https://a.example/one.png", false);
        assert!(picture.fits(Shown::Files, "") && picture.fits(Shown::Files, "ONE get"));
        assert!(picture.fits(Shown::Kind(FileKind::Picture), ""));
        assert!(!picture.fits(Shown::Files, "two") && !picture.fits(Shown::Others, ""));
        let page = link("https://a.example/", false);
        assert!(page.fits(Shown::Others, "") && !page.fits(Shown::Files, ""));
        assert_eq!(page.name, "Get it");
        assert!(link("https://a.example/get?id=1", true).fits(Shown::Files, ""));
    }
}
