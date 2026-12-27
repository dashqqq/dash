//! "Save this video": a small button in the address bar while a page plays an ordinary video.
//! `docs/SAVE-VIDEO.md` says what counts as ordinary, and where there is no button.

use engine::{
    EngineCommand, Faster, Film, FilmOffers, FilmSource, ViewCommand, ViewId, film_as, film_in,
    speed,
    video::{
        Trouble,
        save::{Offer, Sure},
    },
};
use gpui::{AnyElement, Context, Window, prelude::*};
use tabs::{Page, TabId};

use super::{BrowserEvent, BrowserWindow, popup::Anchor, tab_label};
use crate::{
    Action, address::host_in, controls::small_button, downloads::size, icons, popup::Choice,
    popup::Row, theme::Theme,
};

const REMINDED: &str = "film-reminder";

/// Sites whose terms do not allow it, as far as dash's makers know, and the servers that send
/// their films. Everything below these names belongs to them. Keep `docs/SAVE-VIDEO.md` equal.
const NOT_HERE: &[&str] = &[
    "youtube.com",
    "youtu.be",
    "youtube-nocookie.com",
    "youtubekids.com",
    "googlevideo.com",
    "netflix.com",
    "nflxvideo.net",
    "primevideo.com",
    "aiv-cdn.net",
    "disneyplus.com",
    "hotstar.com",
    "jiohotstar.com",
    "hulu.com",
    "max.com",
    "hbomax.com",
    "peacocktv.com",
    "paramountplus.com",
    "tv.apple.com",
    "crunchyroll.com",
    "sonyliv.com",
    "zee5.com",
    "mubi.com",
    "bbc.co.uk",
    "spotify.com",
    "soundcloud.com",
    "twitch.tv",
    "ttvnw.net",
    "kick.com",
    "tiktok.com",
    "tiktokcdn.com",
    "instagram.com",
    "cdninstagram.com",
    "facebook.com",
    "fbcdn.net",
    "threads.net",
    "x.com",
    "twitter.com",
    "twimg.com",
    "snapchat.com",
    "linkedin.com",
    "licdn.com",
    "pinterest.com",
    "pinimg.com",
    "reddit.com",
    "redd.it",
    "vimeo.com",
    "vimeocdn.com",
    "dailymotion.com",
    "dmcdn.net",
    "bilibili.com",
    "udemy.com",
    "coursera.org",
    "skillshare.com",
    "masterclass.com",
];

/// What the open panel shows.
pub(super) struct Panel {
    tab: TabId,
    state: State,
}

enum State {
    Looking,
    Found(FilmOffers),
    Failed(Trouble),
}

fn is_excluded(host: &str) -> bool {
    let host = host.rsplit_once(':').map_or(host, |(name, port)| {
        match port.bytes().all(|it| it.is_ascii_digit()) {
            true => name,
            false => host,
        }
    });
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    // The shop has a name in every country, and its films are on the same pages.
    let amazon = host.split('.').any(|part| part == "amazon");
    let below = |name: &&str| {
        let rest = host.strip_suffix(*name);
        rest.is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    };
    amazon || NOT_HERE.iter().any(below)
}

fn may_save(page: &str, source: &FilmSource) -> bool {
    let all = source.file.iter().chain(&source.lists);
    !is_excluded(host_in(page)) && !all.map(|url| host_in(url)).any(is_excluded)
}

fn minutes(seconds: f64) -> String {
    let seconds = seconds.round() as u64;
    match seconds {
        3600.. => format!("{} h {} min", seconds / 3600, seconds % 3600 / 60),
        60.. if seconds.is_multiple_of(60) => format!("{} min", seconds / 60),
        60.. => format!("{} min {} s", seconds / 60, seconds % 60),
        _ => format!("{seconds} s"),
    }
}

fn how_large(offer: &Offer) -> String {
    let size = size(offer.size as i64);
    match (offer.size, offer.sure) {
        (0, _) => "Size unknown".into(),
        (_, Sure::Exact) => size,
        (_, Sure::About) => format!("About {size}"),
        (_, Sure::AtMost) => format!("Up to {size}"),
    }
}

/// What happened, and what to do next.
fn why_not(trouble: &Trouble) -> &'static str {
    match trouble {
        Trouble::Protected => {
            "This video is protected against copying. dash does not save such videos."
        }
        Trouble::Live => "This is a live broadcast. If the site keeps it, save it when it is over.",
        Trouble::NoTools => {
            "This edition of Windows comes without media tools, which dash needs for this video. \
             Windows Settings offers them as an optional feature, the Media Feature Pack."
        }
        Trouble::Unknown | Trouble::Broken => {
            "This site sends the video in a way that dash cannot put into one file. There is \
             nothing you can change about that."
        }
        Trouble::Web(speed::Trouble::Certificate) => {
            "The site that sends the video could not prove who it is, so dash asked it for nothing."
        }
        Trouble::Web(speed::Trouble::Refused(_)) => {
            "The site did not give the video to dash. Reload the page, play the video, and try \
             again."
        }
        Trouble::Web(speed::Trouble::Busy(_)) => "The site asks to try again later.",
        _ => "The site did not answer. Check your connection, and try again.",
    }
}

impl BrowserWindow {
    /// A video began to play in the selected tab.
    pub(super) fn find_film(&self, tab: TabId) {
        let page = self.live.get(&tab).map(|live| live.arrived.as_str());
        if page.is_some_and(|page| !is_excluded(host_in(page))) {
            self.command_page(tab, ViewCommand::FindFilm);
        }
    }

    pub(super) fn film_found(
        &mut self,
        id: ViewId,
        found: Option<FilmSource>,
        cx: &mut Context<Self>,
    ) {
        let Some(live) = self.live.get_mut(&TabId(id.0)) else {
            return;
        };
        let found = found.filter(|found| may_save(&live.arrived, found));
        let there = if found.is_some() { "there" } else { "none" };
        live.film = found;
        cx.emit(BrowserEvent::Film(there.into()));
        cx.notify();
    }

    /// The page went elsewhere, perhaps to another video, without loading anew.
    pub(super) fn film_moved(&mut self, tab: TabId, cx: &mut Context<Self>) {
        if self
            .live
            .get_mut(&tab)
            .and_then(|live| live.film.take())
            .is_some()
        {
            if self.popup.is_at(Anchor::Film) && self.tabs.active().id == tab {
                self.hide_popup(cx);
            }
            self.find_film(tab);
            cx.notify();
        }
    }

    pub(super) fn film_button(
        &self,
        theme: &'static Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let tab = self.tabs.active();
        if tab.page != Page::Loaded || self.problem().is_some() {
            return None;
        }
        self.active_live()?.film.as_ref()?;
        let button = small_button("film", icons::FILM, "Save this video", theme);
        let button = button.on_click(Self::on_click(cx, |this, window, cx| {
            if this.popup.just_closed != Some(Anchor::Film) {
                this.show_film(window, cx);
            }
        }));
        Some(button.into_any_element())
    }

    /// Asks the site what there is. Before this, dash has asked it for nothing.
    pub(super) fn show_film(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.tabs.active().id;
        // The page can have gone on to another video since then.
        let Some(source) = self.active_live().and_then(|live| live.film.clone()) else {
            return;
        };
        self.film = Some(Panel {
            tab,
            state: State::Looking,
        });
        self.send(Action::Engine(EngineCommand::LookAtFilm {
            view: ViewId(tab.0),
            source,
            private: self.private,
        }));
        self.show_film_panel(window, cx);
    }

    pub(super) fn film_read(
        &mut self,
        id: ViewId,
        found: Result<FilmOffers, Trouble>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.film.as_mut().filter(|panel| panel.tab == TabId(id.0)) else {
            return;
        };
        let said = match &found {
            Ok((_, _, offers)) => {
                let each = offers.iter().map(|it| format!("{} {}", it.height, it.size));
                each.collect::<Vec<_>>().join(", ")
            }
            Err(trouble) => format!("{trouble:?}"),
        };
        panel.state = match found {
            Ok(offers) => State::Found(offers),
            Err(trouble) => State::Failed(trouble),
        };
        cx.emit(BrowserEvent::Film(format!("offers {said}")));
        self.show_film_panel(window, cx);
    }

    fn show_film_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = &self.film else { return };
        let seconds = self.active_live().and_then(|live| live.film.as_ref());
        let seconds = seconds.map_or(0., |film| film.seconds);
        let mut rows = vec![Row::Title("Save this video".into())];
        match &panel.state {
            State::Looking => {
                rows.push(Row::Note("Asking the site what there is…".into()));
                rows.push(Row::new("Cancel", "", Choice::Nothing).icon(icons::CLOSE));
            }
            State::Failed(trouble) => {
                rows.push(Row::Note(why_not(trouble).into()));
                if matches!(trouble, Trouble::Web(_)) {
                    let again = Row::new("Try again", "", Choice::LookAtFilm);
                    rows.push(again.icon(icons::RELOAD));
                }
            }
            State::Found((_, is_file, offers)) => {
                for (number, offer) in offers.iter().enumerate() {
                    let label = match offer.height {
                        0 if *is_file => "Save the file".into(),
                        0 => "Save the video".into(),
                        height => format!("{height}p"),
                    };
                    let choice = Choice::SaveFilm(number);
                    rows.push(Row::new(label, how_large(offer), choice).icon(icons::DOWNLOAD));
                }
                if seconds > 0. {
                    rows.push(Row::Note(
                        format!("It is {} long.", minutes(seconds)).into(),
                    ));
                }
                if !self.settings.contains_key(REMINDED) {
                    rows.push(Row::Separator);
                    rows.push(Row::Note(
                        "Save only videos that you are allowed to save.".into(),
                    ));
                }
            }
        }
        self.show_popup(Anchor::Film, rows, None, window, cx);
    }

    /// The panel closed.
    pub(super) fn film_closed(&mut self) {
        if let Some(panel) = &self.film
            && matches!(panel.state, State::Looking)
        {
            let view = ViewId(panel.tab.0);
            self.film = None;
            self.send(Action::Engine(EngineCommand::StopLooking(view)));
        }
    }

    pub(super) fn choose_film(
        &mut self,
        number: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Panel {
            tab,
            state: State::Found((url, is_file, offers)),
        }) = self.film.take()
        else {
            return;
        };
        let Some(offer) = offers.get(number) else {
            return;
        };
        self.save_setting(REMINDED, "said");
        let page = self.live.get(&tab).map(|live| live.arrived.clone());
        let page = page.unwrap_or_default();
        let title = self.tabs.get(tab).map(|tab| tab_label(tab).to_owned());
        let title = title.unwrap_or_default().replace(['\\', '/'], " ");
        if is_file {
            // An ordinary download, with everything that WebView2 checks.
            self.queue_downloads(vec![(url, title)], &page, window, cx);
        } else {
            let saved = film_as(offer.height, host_in(&page), &url);
            let id = self
                .downloads
                .add(saved, format!("{title}.mp4"), storage::now());
            let mut fetch = self.speeds.place("");
            // Known as soon as the engine has said where the film goes.
            fetch.part = String::new();
            if !self.private {
                fetch.page = page;
            }
            if let Some(item) = self.downloads.get_mut(id) {
                item.fetch = Some(fetch);
            }
            self.save_download(id);
            self.download_changed(id, cx);
            self.queue_downloads(Vec::new(), "", window, cx);
        }
        self.say_done("Saving the video. See Downloads.", window, cx);
    }

    /// The engine needs a page to ask as the browser would, and none is open.
    pub(super) fn film_refused(&mut self, helper: ViewId) {
        self.open_page_for(helper, "about:blank".into());
    }

    pub(super) fn film_page_ready(&mut self, helper: ViewId) {
        if let Some(url) = self
            .downloads
            .by_helper(helper)
            .map(|item| item.url.clone())
        {
            self.open_film(helper, &url);
        }
    }

    /// Lets the engine save the film of this row. Returns whether it is one.
    pub(super) fn open_film(&mut self, helper: ViewId, url: &str) -> bool {
        let Some((height, page, url)) = film_in(url) else {
            return false;
        };
        let limit = self.pace_limit();
        let private = self.private;
        let speeds = &mut self.speeds;
        let Some(item) = self.downloads.by_helper(helper) else {
            return true;
        };
        let fetch = item.fetch.get_or_insert_with(|| {
            let mut fetch = speeds.place("");
            fetch.part = String::new();
            fetch
        });
        let name = item.path.rsplit(['\\', '/']).next().unwrap_or_default();
        let film = Film {
            url: url.to_owned(),
            height,
            page: page.to_owned(),
            name: name.strip_suffix(".mp4").unwrap_or(name).to_owned(),
            how: Faster {
                part: fetch.part.clone().into(),
                notes: fetch.notes.clone().into(),
                connections: None,
                most: speed::MOST,
                limit,
                line: None,
                private,
                by_user: false,
                page: String::new(),
            },
        };
        self.send(Action::Engine(EngineCommand::SaveFilm(helper, film)));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn some_sites_have_no_button() {
        for host in [
            "youtube.com",
            "www.youtube.com",
            "M.YouTube.com.",
            "rr3---sn.googlevideo.com:443",
            "www.amazon.co.uk",
            "x.com",
        ] {
            assert!(is_excluded(host), "{host}");
        }
        for host in [
            "notyoutube.com",
            "youtube.com.example.org",
            "netflix.example",
            "ax.com",
            "",
        ] {
            assert!(!is_excluded(host), "{host}");
        }
        // Also not when another site shows their film.
        let source = |list: &str| FilmSource {
            file: None,
            lists: vec![list.into()],
            seconds: 1.,
        };
        assert!(!may_save(
            "https://a.example/",
            &source("https://a.googlevideo.com/x.m3u8")
        ));
        assert!(may_save(
            "https://a.example/",
            &source("https://b.example/x.m3u8")
        ));
    }

    #[test]
    fn every_trouble_says_what_happened() {
        for trouble in [
            Trouble::Protected,
            Trouble::Live,
            Trouble::Unknown,
            Trouble::NoTools,
            Trouble::Web(speed::Trouble::Network),
            Trouble::Web(speed::Trouble::Refused(403)),
        ] {
            assert!(why_not(&trouble).ends_with('.'));
        }
        assert_eq!(minutes(59.6), "1 min");
        assert_eq!(minutes(3725.), "1 h 2 min");
    }
}
